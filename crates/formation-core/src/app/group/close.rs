//! Verify group close against a suspended roster, a pinned inventory and durable evidence.

mod fence;
pub(super) mod unused;

use cw_base::{Error, Kind};
use formation_store::contract::duty::Action;
use formation_store::contract::handoff::{ArchivedHandoffGap, HandoffDraft};
use formation_store::contract::roster::Rank;
use formation_store::contract::{
    ArtifactAccess, ArtifactAttribution, ArtifactFileName, ArtifactId, ArtifactRecord,
    ArtifactSource, ArtifactVisibility, CloseGroup, GroupChangeKind, GroupCloseKind, GroupClosure,
    GroupLifecycle, GroupSeatState, PrivateStatus, RequestState, SeatHistoryEntry,
    SeatHistoryEvent, SeatStartState, WatchState, bounded_identifier, rfc3339,
};
use formation_store::{GroupSnapshot, HomeStore, SessionId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use super::{handoff, staffing};
use crate::app::artifact;
use crate::app::roster::authorize_structural;
use crate::app::unit;
use crate::app::{duty, redact};
use crate::composition;
use crate::runtime::Ctx;
use fence::{Confirmation, Fence, Quiet};

pub use fence::{FencePort, host_close_fence};
pub use unused::{PlainCloseRequest, UnusedGroup};

const MAX_INVENTORY_BYTES: u64 = 64 * 1024;

/// How long a `hook_busy` mark without new seat activity still blocks group close.
/// Matches the one-hour stale-turn window in `watch::unread`.
const STALE_BUSY_SECONDS: i64 = 60 * 60;

/// A confirmed close tied to the group revision covered by its inventory.
pub struct CloseRequest {
    /// Group ID.
    pub group: String,
    /// Suspended group revision reconciled by the closing authority.
    pub revision: u64,
    /// Stored inventory artifact ID.
    pub inventory: String,
    /// Operator's explanation when closing with gaps.
    pub incomplete: Option<String>,
    /// Read-only host port for the external admission fence.
    pub host: Box<dyn FencePort>,
}

/// Prepare one input to the close workflow at a suspended revision.
pub struct CloseEvidenceRequest {
    /// Source group ID.
    pub group: String,
    /// Suspended group revision.
    pub revision: u64,
    /// Operation-specific evidence.
    pub input: CloseEvidenceInput,
}

/// Evidence created by an authorized participant in the close workflow.
pub enum CloseEvidenceInput {
    /// Inventory file verified by the closing seat.
    Inventory(PathBuf),
    /// Exact gap accepted by the joined successor.
    Acceptance(String),
}

/// Which close input a receipt identifies.
pub enum CloseEvidenceKind {
    /// Pass the bare artifact ID to close confirmation.
    Inventory,
    /// Cite the qualified reference in the inventory.
    Acceptance,
}

/// Immutable receipt for an input to the existing ID-based close workflow.
#[derive(Serialize)]
pub struct CloseEvidenceReceipt {
    /// Owning group.
    pub group: String,
    /// Suspended revision covered by the evidence.
    pub revision: u64,
    /// Saved artifact ID.
    pub artifact_id: String,
    /// Qualified reference for use in the inventory.
    pub reference: String,
    /// Evidence type for rendering the receipt.
    #[serde(skip)]
    pub kind: CloseEvidenceKind,
}

/// Final archive identity and its close evidence.
#[derive(Serialize)]
pub struct ClosedGroup {
    /// Archived group.
    pub group: String,
    /// Final group revision.
    pub revision: u64,
    /// Recorded verified or incomplete outcome.
    pub closure: GroupClosure,
    /// Referenced evidence.
    pub evidence: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    /// Fence named by the external work owner, for a host with a fence checker.
    #[serde(default)]
    admission_fence: Option<Fence>,
    /// The closer's own word, for a host without one.
    #[serde(default)]
    closer_confirmation: Option<Confirmation>,
    /// True only after verifying the group's claim, worktree and candidate inventory.
    reconciled: bool,
    /// External owners still writing. A successor cannot waive an active writer.
    active_writers: Vec<String>,
    /// Evidence IDs needed by the archive in addition to the pinned duty evidence.
    evidence: Vec<String>,
    /// Outstanding work that has an accepting successor and next action.
    outstanding: Vec<Handoff>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    item: String,
    successor: String,
    next_action: String,
    /// The receiver's acceptance evidence, from the original group.
    acceptance: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Acceptance {
    group: String,
    revision: u64,
    item: String,
}

#[derive(Clone, PartialEq, Eq)]
struct Gap {
    id: String,
    message: String,
}

impl Gap {
    fn new(id: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
        }
    }
}

struct Review {
    gaps: Vec<Gap>,
    evidence: Vec<ArtifactRecord>,
    reports: Vec<HandoffDraft>,
}

/// Closing duty obligations selected at one group revision, before verifying retained bytes.
pub(super) struct ClosingDuties {
    bound: Option<GroupSeatState>,
    items: Vec<DutyItem>,
}

enum DutyItem {
    Gap(Gap),
    Verified {
        seat: String,
        record: Box<ArtifactRecord>,
    },
}

/// Which seats duty evidence covers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum DutyParticipants {
    /// Planned seats and seat rows that have not retired, for starting reminders.
    StartingCurrentSeats,
    /// Seats that have participated, for the close review.
    CloseReview,
}

pub(super) fn save_evidence(
    ctx: &Ctx<'_>,
    request: CloseEvidenceRequest,
) -> Result<CloseEvidenceReceipt, Error> {
    let id = formation_store::GroupId::try_new(request.group)
        .map_err(|_| refusal("invalid group ID"))?;
    let session = composition::known_session(ctx.env)?
        .ok_or_else(|| refusal("save close evidence from a joined seat"))?;
    let store = staffing::existing_group(ctx.env, &id)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&id)?;
    require_suspended(&group, request.revision)?;
    let seat = snapshot
        .session_route(&session)?
        .filter(|seat| seat.group_id == id)
        .ok_or_else(|| refusal("save close evidence from a joined seat in this group"))?;
    if matches!(&request.input, CloseEvidenceInput::Inventory(_)) {
        authorize_structural(
            Some(&session),
            |caller| snapshot.session_route(caller),
            &id,
            &group.roster().seats()?,
            unit::STRUCTURAL_RULE,
        )?;
    }
    drop(snapshot);
    let (file_name, bytes, kind) = match request.input {
        CloseEvidenceInput::Inventory(path) => {
            let path = artifact::local_path(ctx, &path)?;
            let bytes = formation_store::scaffold::read_owned(&path, MAX_INVENTORY_BYTES)?
                .ok_or_else(|| refusal("close inventory file does not exist"))?;
            let inventory: Inventory = serde_json::from_slice(&bytes)
                .map_err(|error| refusal(&format!("inventory file: {error}")))?;
            validate_inventory(&inventory, request.revision)?;
            ("close-inventory.json", bytes, CloseEvidenceKind::Inventory)
        }
        CloseEvidenceInput::Acceptance(item) => {
            if !valid_gap_id(&item) {
                return Err(refusal("supply an exact close gap ID"));
            }
            let bytes = serde_json::to_vec(&Acceptance {
                group: id.to_string(),
                revision: request.revision,
                item,
            })
            .map_err(|_| refusal("could not encode acceptance"))?;
            (
                "close-acceptance.json",
                bytes,
                CloseEvidenceKind::Acceptance,
            )
        }
    };
    let file_name = ArtifactFileName::try_new(file_name)
        .map_err(|_| refusal("invalid close evidence filename"))?;
    let record = artifact::save(
        ctx,
        &store,
        &seat,
        request.revision,
        ArtifactVisibility::GroupPrivate,
        ArtifactSource::Bytes {
            bytes: &bytes,
            file_name: &file_name,
        },
    )?;
    Ok(CloseEvidenceReceipt {
        group: id.to_string(),
        revision: request.revision,
        artifact_id: record.artifact_id.to_string(),
        reference: format!("{id}/{}", record.artifact_id),
        kind,
    })
}

pub(super) fn run(ctx: &Ctx<'_>, request: CloseRequest) -> Result<ClosedGroup, Error> {
    let id = formation_store::GroupId::try_new(request.group)
        .map_err(|_| refusal("invalid group ID"))?;
    let session = composition::known_session(ctx.env)?;
    let store = staffing::existing_group(ctx.env, &id)?;
    let snapshot = store.read_compat()?;
    let group = snapshot.group(&id)?;
    let inventory_id = artifact_id(&request.inventory)?;
    let kind = request
        .incomplete
        .as_ref()
        .map_or(GroupCloseKind::Verified, |_| GroupCloseKind::Incomplete);

    if let GroupLifecycle::Closed(closure) = &group.record().lifecycle {
        return replay(
            &group,
            closure,
            session.as_ref(),
            request.revision,
            kind,
            &inventory_id,
        );
    }
    require_suspended(&group, request.revision)?;
    let actor = authorize_structural(
        session.as_ref(),
        |caller| snapshot.session_route(caller),
        &id,
        &group.roster().seats()?,
        unit::STRUCTURAL_RULE,
    )?;
    let bound = session
        .as_ref()
        .map(|caller| snapshot.session_route(caller))
        .transpose()?
        .flatten();
    let access = reader_access(&id, bound.as_ref(), session.as_ref())
        .ok_or_else(|| refusal("closing seat changed during verification"))?;
    let colonels = group
        .roster()
        .seats()?
        .into_iter()
        .filter(|seat| seat.role == Rank::Colonel.as_str())
        .map(|seat| seat.name)
        .collect::<BTreeSet<_>>();
    let at = (ctx.clock)().unix_timestamp();
    let initial = local_review(&group, &actor, at)?;
    let inventory_record = group
        .artifacts()
        .get(&inventory_id)?
        .filter(|row| row.group_revision == Some(request.revision))
        .filter(|row| {
            row.byte_size
                .is_some_and(|size| size <= MAX_INVENTORY_BYTES)
        })
        .ok_or_else(|| refusal("save a bounded inventory artifact for this suspended revision"))?;
    drop(snapshot);

    let (record, bytes) = store.read_artifact_bytes(&id, &inventory_id, access)?;
    if record != inventory_record {
        return Err(refusal("inventory artifact changed during verification"));
    }
    let inventory: Inventory = serde_json::from_slice(&bytes)
        .map_err(|_| refusal("inventory artifact does not have the documented JSON fields"))?;
    let successors = validate_inventory(&inventory, request.revision)?;
    let mut gaps = initial.gaps.clone();
    let checked = verify_evidence(
        &store,
        access,
        &inventory,
        &inventory_record,
        &initial,
        &mut gaps,
    )?;
    for handoff in &inventory.outstanding {
        if !gaps.iter().any(|gap| gap.id == handoff.item) {
            gaps.push(Gap::new(&handoff.item, "external work remains"));
        }
    }
    let mut reason = close_reason(
        ctx,
        request.incomplete.as_deref(),
        &gaps,
        &inventory.outstanding,
    )?;
    let quiet = fence::quiet(
        inventory.admission_fence.as_ref(),
        inventory.closer_confirmation.as_ref(),
        request.host.as_ref(),
        id.as_str(),
        request.revision,
        (ctx.clock)().unix_timestamp(),
    )?;
    if matches!(quiet, Quiet::Stated) {
        let statement = statement(
            &inventory_record,
            bound.as_ref(),
            &colonels,
            request.revision,
        )?;
        reason = format!("{reason}. {statement}");
    }

    let mut evidence = vec![request.inventory];
    evidence.extend(
        checked
            .iter()
            .map(|record| format!("{}/{}", record.group_id, record.artifact_id)),
    );
    let result = store.write(|tx| {
        let group = tx.group(&id)?;
        let view = group.snapshot()?;
        require_suspended(&view, request.revision)?;
        if let (Some(caller), Some(seat)) = (&session, &bound)
            && !tx.verify_session_route(&id, &actor, seat.generation, caller)?
        {
            return Err(refusal("closing seat changed during verification"));
        }
        let latest = local_review(&view, &actor, (ctx.clock)().unix_timestamp())?;
        if initial.gaps != latest.gaps
            || initial.evidence != latest.evidence
            || initial.reports != latest.reports
        {
            return Err(refusal(
                "duties, handoff reports or closing obligations changed during verification",
            ));
        }
        for expected in std::iter::once(&inventory_record).chain(&checked) {
            if tx
                .artifact_record(&expected.group_id, &expected.artifact_id)?
                .as_ref()
                != Some(expected)
            {
                return Err(refusal("evidence changed during verification"));
            }
        }
        if quiet.expired((ctx.clock)().unix_timestamp()) {
            return Err(refusal(
                "external fence expired before the archive could commit",
            ));
        }
        let accepted_gaps = inventory
            .outstanding
            .iter()
            .map(|item| ArchivedHandoffGap {
                id: item.item.clone(),
                successor: item.successor.clone(),
            })
            .collect::<Vec<_>>();
        let archived = tx.groups().close_with_handoff_gaps(
            &id,
            &CloseGroup {
                expected_revision: request.revision,
                kind,
                at,
                actor: Some(&actor),
                reason: &reason,
                successors: &successors,
                affected_ids: &group.seats().all_names()?,
                evidence_refs: &evidence,
            },
            &accepted_gaps,
        )?;
        if quiet.expired((ctx.clock)().unix_timestamp()) {
            return Err(refusal(
                "external fence expired before the archive could commit",
            ));
        }
        Ok(archived)
    });
    let record = match result {
        Ok(record) => record,
        Err(error) => {
            let snapshot = store.read_compat()?;
            let group = snapshot.group(&id)?;
            if let GroupLifecycle::Closed(closure) = &group.record().lifecycle {
                return replay(
                    &group,
                    closure,
                    session.as_ref(),
                    request.revision,
                    kind,
                    &inventory_id,
                );
            }
            return Err(error);
        }
    };
    // A deferred passive checkpoint cannot invalidate the archive.
    let _ = store.maintain_wal_passive(Duration::ZERO);
    let GroupLifecycle::Closed(closure) = record.lifecycle else {
        return Err(refusal("close did not produce an archive"));
    };
    Ok(ClosedGroup {
        group: id.to_string(),
        revision: record.revision,
        closure,
        evidence,
    })
}

fn refusal(message: &str) -> Error {
    Error::new(
        Kind::Refused,
        "group_close_refused",
        std::io::Error::other(message.to_owned()),
    )
}

fn artifact_id(id: &str) -> Result<ArtifactId, Error> {
    ArtifactId::try_new(id).map_err(|_| refusal("invalid evidence artifact ID"))
}

fn require_suspended(group: &GroupSnapshot<'_>, revision: u64) -> Result<(), Error> {
    if group.record().revision != revision {
        return Err(refusal("group revision changed; read the current revision"));
    }
    if !matches!(group.record().lifecycle, GroupLifecycle::Suspended(_)) {
        return Err(refusal("suspend new assignments before closing the group"));
    }
    Ok(())
}

fn replay(
    group: &GroupSnapshot<'_>,
    closure: &GroupClosure,
    session: Option<&SessionId>,
    revision: u64,
    kind: GroupCloseKind,
    inventory: &ArtifactId,
) -> Result<ClosedGroup, Error> {
    if let Some(session) = session {
        let Some(actor) = &closure.by else {
            return Err(refusal(
                "only the original closing seat or general can repeat a close",
            ));
        };
        let was_closer = group.seats().history(actor)?.last().is_some_and(|event| {
            event.event == SeatHistoryEvent::GroupClose
                && event.replaced_session_id.as_ref() == Some(session)
        });
        if !was_closer {
            return Err(refusal(
                "only the original closing seat or general can repeat a close",
            ));
        }
    }
    let record = group.record();
    let change = group
        .history_page(Some(revision), 1)?
        .into_iter()
        .next()
        .filter(|change| {
            record.revision.checked_sub(1) == Some(revision)
                && closure.kind == kind
                && change.kind == GroupChangeKind::Close
                && change
                    .evidence_refs
                    .first()
                    .is_some_and(|value| value == inventory.as_str())
        })
        .ok_or_else(|| refusal("group already has a different closure"))?;
    Ok(ClosedGroup {
        group: record.id.to_string(),
        revision: record.revision,
        closure: closure.clone(),
        evidence: change.evidence_refs,
    })
}

fn local_review(group: &GroupSnapshot<'_>, actor: &str, now: i64) -> Result<Review, Error> {
    let leases = group.watch().readers(now)?;
    if leases
        .reader
        .as_ref()
        .is_some_and(|reader| reader.expires_at > now)
        || !leases.standbys.is_empty()
        || group.hook_waiter().has_live_waiter(now)?
    {
        let detail = match duty_gaps(group, DutyParticipants::CloseReview) {
            Ok(gaps) => gaps.join("; "),
            Err(_) => "duty gaps unavailable".to_owned(),
        };
        return Err(refusal(&format!(
            "reader, standby or hook waiter leases are still live{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!("; {detail}")
            }
        )));
    }
    if group
        .seat_starts()?
        .iter()
        .any(|start| start.state == SeatStartState::Starting)
    {
        return Err(refusal(
            "a host start or replacement still needs reconciliation",
        ));
    }
    let seats = group.seats().list()?;
    if let Some(message) = blocking_seats_refusal(&seats, actor, group.group_id().as_str(), now) {
        return Err(refusal(&message));
    }
    let mut review = Review {
        gaps: Vec::new(),
        evidence: Vec::new(),
        reports: group.handoff_drafts()?,
    };
    if group
        .watch()
        .list()?
        .iter()
        .any(|watch| watch.state == WatchState::On)
    {
        review
            .gaps
            .push(Gap::new("watches", "enabled watches remain"));
    }
    for request in group.requests().list()? {
        if matches!(request.state, RequestState::Open { .. }) {
            review
                .gaps
                .push(Gap::new(format!("request/{}", request.id), "open request"));
        }
    }
    for helper in group.unit_privates(None)? {
        if helper.status == PrivateStatus::Active {
            review.gaps.push(Gap::new(
                format!("helper/{}", helper.private_id),
                "private helper results remain unreconciled",
            ));
        }
    }
    let units = group.units()?;
    for unit in &units {
        if let Some(raw) = group.mode_checkpoint(&unit.unit_id)?
            && unit::mode::pending(&raw)?
        {
            review.gaps.push(Gap::new(
                format!("mode/{}", unit.unit_id),
                "pending platoon mode handoff",
            ));
        }
    }
    for gap in handoff::coverage(group, &units, &review.reports, true)? {
        review.gaps.push(Gap::new(gap.id, gap.message));
    }
    // Close verifies the bytes of every collected record itself.
    duty_evidence(group, &seats, &mut review, DutyParticipants::CloseReview)?;
    Ok(review)
}

fn duty_evidence(
    group: &GroupSnapshot<'_>,
    seats: &[GroupSeatState],
    review: &mut Review,
    participants: DutyParticipants,
) -> Result<(), Error> {
    collect_duties(group, seats, participants, false, |item| match item {
        DutyItem::Gap(gap) => review.gaps.push(gap),
        DutyItem::Verified { record, .. } => review.evidence.push(*record),
    })
}

fn collect_duties(
    group: &GroupSnapshot<'_>,
    seats: &[GroupSeatState],
    participants: DutyParticipants,
    closing_only: bool,
    mut on_item: impl FnMut(DutyItem),
) -> Result<(), Error> {
    let Some(pin) = group.pinned_duty()? else {
        on_item(DutyItem::Gap(Gap::new(
            "duty-pin",
            "pinned duties unavailable",
        )));
        return Ok(());
    };
    if duty::digest(pin.text.as_bytes()) != pin.digest {
        return Err(refusal("pinned duties failed integrity verification"));
    }
    let duties = duty::parse(&pin.text).map_err(|_| refusal("pinned duties are unreadable"))?;
    for member in group.roster().seats()? {
        let Some(seat) = seats.iter().find(|seat| seat.name == member.name) else {
            if participants == DutyParticipants::StartingCurrentSeats && !closing_only {
                let scope =
                    duty::Scope::parse(&member.role).ok_or_else(|| refusal("unknown duty rank"))?;
                for _assignment in duties.assigned(scope).iter().filter(|duty| {
                    !duty.instructions.is_empty() && matches!(duty.phase, duty::Phase::Starting)
                }) {
                    on_item(DutyItem::Gap(Gap::new(
                        format!("duty/{}/starting", member.name),
                        format!(
                            "{} starting duty lacks current verified evidence",
                            member.name
                        ),
                    )));
                }
            }
            continue;
        };
        if participants == DutyParticipants::StartingCurrentSeats && seat.retired_at.is_some() {
            continue;
        }
        let history = group.duty_history(&seat.name)?;
        if participants == DutyParticipants::CloseReview
            && seat.session_id.is_none()
            && history.is_empty()
            && group
                .seats()
                .history(&seat.name)?
                .iter()
                .all(planned_retirement)
        {
            continue;
        }
        let scope = duty::Scope::parse(&member.role).ok_or_else(|| refusal("unknown duty rank"))?;
        let occupant_generation = if seat.session_id.is_some() {
            seat.generation
        } else {
            group
                .seats()
                .history(&seat.name)?
                .iter()
                .rev()
                .find(|event| event.session_id.is_some())
                .map_or(seat.generation, |event| event.generation)
        };
        for assignment in duties.assigned(scope).iter().filter(|duty| {
            !duty.instructions.is_empty()
                && if closing_only {
                    matches!(duty.phase, duty::Phase::Closing)
                } else {
                    matches!(duty.phase, duty::Phase::Starting | duty::Phase::Closing)
                }
        }) {
            let phase = assignment.phase.name();
            let latest = history.iter().rev().find(|event| {
                event.phase == phase
                    && event.generation == occupant_generation
                    && event.digest == pin.digest
                    && event.rank == member.role
            });
            let verified = latest
                .filter(|event| event.action == Action::Verify)
                .and_then(|event| event.artifact.as_deref());
            let record = match verified {
                Some(key) => group.artifacts().get(&artifact_id(key)?)?,
                None => None,
            };
            match record {
                Some(record) => on_item(DutyItem::Verified {
                    seat: seat.name.clone(),
                    record: Box::new(record),
                }),
                None => on_item(DutyItem::Gap(Gap::new(
                    format!("duty/{}/{phase}", seat.name),
                    format!("{} {phase} duty lacks current verified evidence", seat.name),
                ))),
            }
        }
    }
    Ok(())
}

/// The record left by retiring a seat that never joined. Retiring a seat that has joined, even
/// after it is unbound, records a later generation.
fn planned_retirement(event: &SeatHistoryEntry) -> bool {
    event.event == SeatHistoryEvent::Retire && event.generation == 1
}

pub(in crate::app) fn duty_gaps(
    group: &GroupSnapshot<'_>,
    participants: DutyParticipants,
) -> Result<Vec<String>, Error> {
    let mut review = Review {
        gaps: Vec::new(),
        evidence: Vec::new(),
        reports: Vec::new(),
    };
    duty_evidence(group, &group.seats().list()?, &mut review, participants)?;
    Ok(review.gaps.iter().map(describe).collect())
}

/// Select closing duty gaps and closing artifact records from `group` without opening a second
/// reader or reading any artifact file. `bound` is the caller's seat at the same revision.
pub(super) fn select_closing_duties(
    group: &GroupSnapshot<'_>,
    seats: &[GroupSeatState],
    bound: Option<GroupSeatState>,
) -> Result<ClosingDuties, Error> {
    let mut items = Vec::new();
    collect_duties(group, seats, DutyParticipants::CloseReview, true, |item| {
        items.push(item);
    })?;
    Ok(ClosingDuties { bound, items })
}

/// Verify retained bytes of closing artifacts selected earlier, counting verified evidence only
/// while its retained bytes still verify for the suspending caller.
pub(super) fn verify_closing_duties(
    store: &HomeStore,
    id: &formation_store::GroupId,
    session: Option<&SessionId>,
    duties: ClosingDuties,
) -> Vec<String> {
    verify_closing_duties_with(store, id, session, duties, verified_record)
}

#[cfg(test)]
pub(super) fn verify_closing_duties_with_hooks(
    store: &HomeStore,
    id: &formation_store::GroupId,
    session: Option<&SessionId>,
    duties: ClosingDuties,
    before_verify: &mut dyn FnMut(&ArtifactRecord),
) -> Vec<String> {
    verify_closing_duties_with(store, id, session, duties, |store, record, access| {
        before_verify(record);
        verified_record(store, record, access)
    })
}

fn verify_closing_duties_with<F>(
    store: &HomeStore,
    id: &formation_store::GroupId,
    session: Option<&SessionId>,
    duties: ClosingDuties,
    mut verify: F,
) -> Vec<String>
where
    F: FnMut(&HomeStore, &ArtifactRecord, ArtifactAccess<'_>) -> Option<ArtifactRecord>,
{
    let Some(access) = reader_access(id, duties.bound.as_ref(), session) else {
        return vec!["closing duty gaps unavailable".into()];
    };
    duties
        .items
        .into_iter()
        .filter_map(|item| match item {
            DutyItem::Gap(gap) => Some(describe(&gap)),
            DutyItem::Verified { seat, record } => {
                verify(store, &record, access).is_none().then(|| {
                    describe(&Gap::new(
                        format!("duty/{seat}/closing"),
                        format!(
                            "{seat} closing duty evidence {}/{} is unavailable or failed \
                             integrity checks",
                            record.group_id, record.artifact_id
                        ),
                    ))
                })
            }
        })
        .collect()
}

fn reader_access<'a>(
    id: &'a formation_store::GroupId,
    bound: Option<&'a GroupSeatState>,
    session: Option<&'a SessionId>,
) -> Option<ArtifactAccess<'a>> {
    match (session, bound) {
        (None, None) => Some(ArtifactAccess::Operator),
        (Some(caller), Some(seat))
            if seat.group_id == *id && seat.session_id.as_ref() == Some(caller) =>
        {
            Some(ArtifactAccess::VerifiedSeat {
                group_id: id,
                seat_id: &seat.name,
                occupant_generation: seat.generation,
                session_id: Some(caller),
            })
        }
        _ => None,
    }
}

/// The stored record, when its retained bytes still verify as `record` describes them.
fn verified_record(
    store: &HomeStore,
    record: &ArtifactRecord,
    access: ArtifactAccess<'_>,
) -> Option<ArtifactRecord> {
    store
        .verify_artifact(&record.group_id, &record.artifact_id, access)
        .ok()
        .filter(|result| result.record == *record && result.verified_sha256.is_some())
        .map(|result| result.record)
}

fn describe(gap: &Gap) -> String {
    format!("{} ({})", gap.id, gap.message)
}

fn blocking_seats_refusal(
    seats: &[GroupSeatState],
    actor: &str,
    group_id: &str,
    now: i64,
) -> Option<String> {
    let details = seats
        .iter()
        .filter_map(|seat| {
            if seat.name == actor || seat.session_id.is_none() {
                return None;
            }
            let busy = seat.hook_busy == Some(true)
                && seat.seen > 0
                && now.saturating_sub(seat.seen) < STALE_BUSY_SECONDS;
            let state = match (busy, seat.wake_requested) {
                (true, true) => "busy and has a wake reservation",
                (true, false) => "busy",
                (false, true) => "has a wake reservation",
                (false, false) => return None,
            };
            let seen = rfc3339(seat.seen)
                .filter(|_| seat.seen > 0)
                .unwrap_or_else(|| "never".to_owned());
            Some(format!(
                "{} ({state}, last seen {seen}; retire with `formation roster retire {} \
                 --confirm --group {group_id}`)",
                seat.name, seat.name,
            ))
        })
        .collect::<Vec<_>>();
    (!details.is_empty()).then(|| {
        format!(
            "a bound seat is busy or has a wake reservation (busy marks expire after 1 hour \
             without activity): {}",
            details.join("; ")
        )
    })
}

/// Who confirmed that outside writers are quiet, when and for which revision, from the stored
/// inventory's own record: its author must be the closing seat, or the colonel when the general
/// closes from a terminal.
fn statement(
    inventory: &ArtifactRecord,
    closer: Option<&GroupSeatState>,
    colonels: &BTreeSet<String>,
    revision: u64,
) -> Result<String, Error> {
    let ArtifactAttribution::VerifiedSeat {
        seat_id,
        occupant_generation,
        ..
    } = &inventory.attribution;
    let own = match closer {
        Some(seat) => seat.name == *seat_id && seat.generation == *occupant_generation,
        None => colonels.contains(seat_id.as_str()),
    };
    if !own {
        return Err(refusal(
            "the closer's confirmation must be in an inventory saved by the closing seat",
        ));
    }
    let at = rfc3339(inventory.created_at)
        .ok_or_else(|| refusal("the closer's confirmation has no valid time"))?;
    Ok(format!(
        "Stated by {seat_id} at {at} for revision {revision}: no outside writer still works for \
         this group. This is the closer's statement, not a verified observation"
    ))
}

fn validate_inventory(inventory: &Inventory, revision: u64) -> Result<Vec<String>, Error> {
    if !inventory.reconciled {
        return Err(refusal("inventory must certify reconciliation"));
    }
    if inventory
        .closer_confirmation
        .as_ref()
        .is_some_and(|confirmation| !confirmation.covers(revision))
    {
        return Err(refusal(
            "closer_confirmation must say no_outside_writers: true for the suspended revision",
        ));
    }
    if !inventory.active_writers.is_empty() {
        return Err(refusal("external claim or worktree writers remain active"));
    }
    let mut items = BTreeSet::new();
    let mut successors = BTreeSet::new();
    for handoff in &inventory.outstanding {
        if !valid_gap_id(&handoff.item)
            || !items.insert(&handoff.item)
            || !bounded_identifier(&handoff.successor)
            || handoff.next_action.trim().is_empty()
        {
            return Err(refusal(
                "each outstanding item needs a unique ID, successor and next action",
            ));
        }
        successors.insert(handoff.successor.clone());
    }
    Ok(successors.into_iter().collect())
}

fn valid_gap_id(item: &str) -> bool {
    item.split('/').count() <= 3 && item.split('/').all(bounded_identifier)
}

fn verify_evidence(
    store: &HomeStore,
    access: ArtifactAccess<'_>,
    inventory: &Inventory,
    inventory_record: &ArtifactRecord,
    review: &Review,
    gaps: &mut Vec<Gap>,
) -> Result<Vec<ArtifactRecord>, Error> {
    let mut verified = Vec::new();
    let mut seen = BTreeSet::new();
    for record in &review.evidence {
        if !seen.insert((record.group_id.to_string(), record.artifact_id.to_string())) {
            continue;
        }
        match verified_record(store, record, access) {
            Some(record) => verified.push(record),
            None => gaps.push(Gap::new(
                format!("evidence/{}/{}", record.group_id, record.artifact_id),
                "required duty evidence is unavailable or failed integrity checks",
            )),
        }
    }
    for reference in review.reports.iter().flat_map(|report| &report.evidence) {
        if !seen.insert((reference.group.to_string(), reference.artifact.to_string())) {
            continue;
        }
        match handoff::verify_citation(store, access, reference) {
            Ok(record) => verified.push(record),
            Err(_) => gaps.push(Gap::new(
                format!("evidence/{}/{}", reference.group, reference.artifact),
                "required handoff evidence is unavailable or failed integrity checks",
            )),
        }
    }
    for handoff in &inventory.outstanding {
        let (group_id, key) = reference(&handoff.acceptance)?;
        let (record, bytes) = store
            .read_artifact_bytes(&group_id, &key, access)
            .map_err(|_| refusal("a successor acceptance artifact cannot be verified"))?;
        if record.group_revision != inventory_record.group_revision {
            return Err(refusal(
                "successor acceptance must be stored at the inventory revision",
            ));
        }
        let acceptance: Acceptance = serde_json::from_slice(&bytes)
            .map_err(|_| refusal("invalid successor acceptance artifact"))?;
        if group_id != inventory_record.group_id
            || record.author() != Some(handoff.successor.as_str())
            || acceptance.group != inventory_record.group_id.as_str()
            || Some(acceptance.revision) != inventory_record.group_revision
            || acceptance.item != handoff.item
        {
            return Err(refusal(
                "successor acceptance must name this group, revision and item",
            ));
        }
        if seen.insert((group_id.to_string(), key.to_string())) {
            verified.push(record);
        }
    }
    for raw in &inventory.evidence {
        let (group_id, key) = reference(raw)?;
        if seen.insert((group_id.to_string(), key.to_string())) {
            if let Ok(result) = store.verify_artifact(&group_id, &key, access)
                && result.verified_sha256.is_some()
            {
                verified.push(result.record);
            } else {
                gaps.push(Gap::new(
                    format!("evidence/{group_id}/{key}"),
                    "required inventory evidence is unavailable or failed integrity checks",
                ));
            }
        }
    }
    Ok(verified)
}

fn reference(raw: &str) -> Result<(formation_store::GroupId, ArtifactId), Error> {
    let (group, key) = raw
        .split_once('/')
        .ok_or_else(|| refusal("cite evidence as GROUP/ARTIFACT"))?;
    let group = formation_store::GroupId::try_new(group)
        .map_err(|_| refusal("invalid originating group ID"))?;
    Ok((group, artifact_id(key)?))
}

fn close_reason(
    ctx: &Ctx<'_>,
    incomplete: Option<&str>,
    gaps: &[Gap],
    handoffs: &[Handoff],
) -> Result<String, Error> {
    if let Some(reason) = incomplete {
        if reason.trim().is_empty() || reason.len() > 2048 || handoffs.is_empty() {
            return Err(refusal(
                "incomplete close requires a reason and named accepting successors",
            ));
        }
        let unresolved = gaps
            .iter()
            .filter(|gap| !handoffs.iter().any(|handoff| handoff.item == gap.id))
            .map(describe)
            .collect::<Vec<_>>();
        if !unresolved.is_empty() {
            return Err(refusal(&format!(
                "missing successor acceptance for {}",
                unresolved.join(", "),
            )));
        }
        let detail = gaps.iter().map(describe).collect::<Vec<_>>().join("; ");
        return Ok(redact::persisted(
            ctx.env,
            &format!("{reason}. Recorded gaps: {detail}"),
        ));
    }
    if !gaps.is_empty() {
        let detail = gaps.iter().map(describe).collect::<Vec<_>>().join("; ");
        return Err(refusal(&format!("verified close is blocked: {detail}")));
    }
    Ok("verified close".into())
}
