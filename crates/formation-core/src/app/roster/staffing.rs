//! Opening, plan application, suspension and resumption of versioned groups.
//!
//! An opening validates the plan and reads `duty.toml` once before any write, then commits the
//! group, its opening attempt, the pinned duty snapshot, the planned seats and their pending host
//! starts in one transaction. Nothing here starts a host, binds a session or creates a group
//! directory: pending starts stay recorded until a seat joins.

use cw_base::{Error, Kind};
use formation_store::contract::roster::{PlatoonPlan, Rank, UnitKind};
use formation_store::contract::{
    GENERAL, GROUP_FORMAT_VERSION, GroupChangeKind, GroupId, GroupIdOrigin, GroupIdentityRequest,
    GroupLifecycle, GroupPlanRecord, GroupSeatState, GroupTransition, GroupUpdate, NewSeatStart,
    OpenGroup, OpeningAttempt, PinnedDuty, SeatStart, SeatStartState, StageOpening, rfc3339,
};
use formation_store::{
    GroupRosterSeats, GroupSnapshot, GroupTx, HomeStore, HomeTx, RosterSeat, SessionId,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

use super::group::GroupStatus;
use super::plan::{self, ExpandedPlan, ExpandedSeat};
use super::predecessor::{self, PredecessorBrief};
use super::{AssignableKind, check_assignable, decode_stored_plan, retired_among_tx};
use crate::app::duty;
use crate::composition;
use crate::runtime::{Ctx, holds_session};

/// Longest accepted group title, in bytes.
const MAX_TITLE_LEN: usize = 200;

/// Open a group from a platoon plan, or resume the group its opening attempt created.
pub struct OpenRequest {
    /// Opening-attempt key bound uniquely within the Formation home.
    pub attempt: String,
    /// Group ID returned by Scribe; without it a unique local ID is allocated.
    pub scribe_id: Option<String>,
    /// Optional scope title.
    pub title: Option<String>,
    /// Explicitly chosen historical source.
    pub from: Option<String>,
    /// Platoon plan JSON.
    pub plan: Vec<u8>,
}

/// Preview or apply a full platoon plan at an expected group revision.
pub struct ApplyRequest {
    /// Target group ID.
    pub group: String,
    /// Revision the plan was prepared against.
    pub revision: u64,
    /// Commit the change; without it the command only previews.
    pub confirm: bool,
    /// Platoon plan JSON.
    pub plan: Vec<u8>,
}

/// One metadata or lifecycle change made by `group update`.
pub enum UpdateChange {
    /// Replace the title, or clear it with `None`.
    Title(Option<String>),
    /// Suspend an active group, with an optional reason.
    Suspend(Option<String>),
    /// Resume a suspended group, with an optional reason.
    Resume(Option<String>),
}

/// Change a group's title or lifecycle at an expected revision.
pub struct UpdateRequest {
    /// Target group ID.
    pub group: String,
    /// Revision the change was prepared against.
    pub revision: u64,
    /// The change.
    pub change: UpdateChange,
}

/// Whether an opening created a group or resumed the one its attempt recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningOutcome {
    /// A new group was committed.
    Created,
    /// The attempt already created this group; nothing new was written.
    Resumed,
}

impl OpeningOutcome {
    /// Stable wire token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Resumed => "resumed",
        }
    }
}

/// The `duty.toml` snapshot a group pinned when it opened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DutyPin {
    /// `sha256:` digest of the pinned text.
    pub digest: String,
    /// Path the text was read from.
    pub source: String,
    /// When the text was pinned.
    pub pinned_at: Option<String>,
}

/// One planned seat with its pending host work.
#[derive(Clone, Debug, Serialize)]
pub struct StaffedSeat {
    /// Seat ID.
    pub name: String,
    /// Full rank name.
    pub rank: &'static str,
    /// Commanded unit, if any.
    pub unit: Option<String>,
    /// Advisory subject of a major.
    pub subject: Option<String>,
    /// Reporting target (`general` for the colonel).
    pub reports_to: String,
    /// Repository covered by the seat.
    pub repo: Option<String>,
    /// Provider family.
    pub provider: Option<String>,
    /// Requested model.
    pub model: Option<String>,
    /// Requested effort.
    pub effort: Option<String>,
    /// `online` when the verified session of a host pickup holds the seat, `joined` when another
    /// session holds it, else the recorded start state.
    pub start: String,
    /// Operator action that completes a pending start.
    pub action: Option<String>,
}

/// A group's staffing: tree commanders, pinned duties and planned seats.
#[derive(Clone, Debug, Serialize)]
pub struct Staffing {
    /// Group ID.
    pub group: String,
    /// How the ID was issued (`scribe` or `local`).
    pub id_origin: &'static str,
    /// Opening-attempt key.
    pub opening_attempt: String,
    /// Committed revision.
    pub revision: u64,
    /// Lifecycle status.
    pub status: GroupStatus,
    /// Scope title.
    pub title: Option<String>,
    /// The group's sole battalion.
    pub battalion: String,
    /// The opening colonel's seat.
    pub colonel: String,
    /// Digest of the current plan.
    pub plan_digest: String,
    /// The pinned `duty.toml` snapshot.
    pub duty: Option<DutyPin>,
    /// Planned agent seats.
    pub agent_seats: usize,
    /// Seats whose host start is still pending.
    pub pending_starts: usize,
    /// Planned seats in hierarchy order.
    pub seats: Vec<StaffedSeat>,
    /// Always `false`: staffing grants no authority.
    pub grants_authority: bool,
    /// Always `false`: staffing grants no routes.
    pub grants_routes: bool,
}

/// What `group add` reports.
#[derive(Clone, Debug, Serialize)]
pub struct GroupOpening {
    /// Whether the group was created or resumed.
    pub outcome: OpeningOutcome,
    /// Opening attempt's immutable prior group, if one was selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<PredecessorBrief>,
    /// The group's staffing after the opening.
    #[serde(flatten)]
    pub staffing: Staffing,
}

/// What `group apply` reports.
#[derive(Clone, Debug, Serialize)]
pub struct PlanApplication {
    /// Whether the plan was committed.
    pub applied: bool,
    /// Whether `--confirm` is still needed to commit the previewed change.
    pub confirm_required: bool,
    /// Revision the plan was prepared against.
    pub expected_revision: u64,
    /// Seats the plan adds.
    pub added: Vec<String>,
    /// Seats whose rank, unit or assignment the plan changes.
    pub changed: Vec<String>,
    /// Planned seats the plan removes.
    pub removed: Vec<String>,
    /// Seats the plan leaves unchanged.
    pub unchanged: usize,
    /// The group's staffing: committed after an apply, proposed in a preview.
    #[serde(flatten)]
    pub staffing: Staffing,
}

/// What `group update` reports.
#[derive(Clone, Debug, Serialize)]
pub struct GroupChangeReport {
    /// Group ID.
    pub group: String,
    /// `title`, `suspend` or `resume`.
    pub change: &'static str,
    /// Committed revision.
    pub revision: u64,
    /// Lifecycle status.
    pub status: GroupStatus,
    /// Scope title.
    pub title: Option<String>,
    /// Suspension time, if suspended.
    pub suspended_at: Option<String>,
    /// Suspension reason, if suspended.
    pub suspended_reason: Option<String>,
    /// Planned agent seats, unchanged by the update.
    pub agent_seats: usize,
    /// Seats a session holds, unchanged by the update.
    pub joined_seats: usize,
    /// Closing duty gaps at suspension, using verified-close rules.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closing_duty_gaps: Vec<String>,
    /// Always `false`: an update grants no authority.
    pub grants_authority: bool,
    /// Always `false`: an update grants no routes.
    pub grants_routes: bool,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{1}")]
    Usage(&'static str, String),
    #[error("{1}")]
    Refused(&'static str, String),
    #[error("group `{0}` not found")]
    NotFound(String),
    #[error("group `{0}` has an unreadable staffing plan: {1}")]
    CorruptPlan(String, String),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::Usage(code, _) => (Kind::Usage, *code),
            Failure::Refused(code, _) => (Kind::Refused, *code),
            Failure::NotFound(_) => (Kind::NotFound, "group_not_found"),
            Failure::CorruptPlan(..) => (Kind::Corrupt, "group_corrupt"),
        };
        Self::new(kind, code, error)
    }
}

/// A validated plan with its canonical text and digest.
pub(super) struct Checked {
    pub(super) expanded: ExpandedPlan,
    canonical: String,
    digest: String,
}

impl Checked {
    pub(super) fn from_plan(plan: &PlatoonPlan) -> Result<Self, plan::PlanError> {
        let expanded = plan::validate_plan(plan)?;
        // Serializing the decoded plan ignores layout, so a replay with other whitespace matches.
        let canonical = serde_json::to_string(plan).unwrap_or_default();
        let digest = duty::digest(canonical.as_bytes());
        Ok(Self {
            expanded,
            canonical,
            digest,
        })
    }

    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let plan = plan::decode_plan(bytes).map_err(super::plan_error)?;
        Self::from_plan(&plan).map_err(super::plan_error)
    }

    pub(super) fn replace_plan(&self, group: &GroupTx<'_>, revision: u64) -> Result<(), Error> {
        group.replace_plan(&self.digest, &self.canonical, revision)
    }

    pub(super) fn colonel(&self) -> &str {
        self.expanded
            .seats
            .iter()
            .find(|seat| seat.rank == Rank::Colonel)
            .map_or("", |seat| seat.name.as_str())
    }

    fn battalion(&self) -> &str {
        self.expanded
            .units
            .iter()
            .find(|unit| unit.kind == UnitKind::Battalion)
            .map_or("", |unit| unit.id.as_str())
    }

    fn roster(&self) -> Vec<RosterSeat> {
        self.expanded.seats.iter().map(roster_seat).collect()
    }
}

/// Seat changes between the applied plan and a proposed plan.
struct Diff {
    added: Vec<String>,
    changed: Vec<String>,
    reassigned: Vec<String>,
    refresh_starts: Vec<String>,
    invalidated: Vec<String>,
    removed: Vec<String>,
    unit_changes: Vec<String>,
    unchanged: usize,
}

impl Diff {
    fn of(current: &ExpandedPlan, proposed: &ExpandedPlan) -> Self {
        let before: BTreeMap<&str, &ExpandedSeat> = current
            .seats
            .iter()
            .map(|seat| (seat.name.as_str(), seat))
            .collect();
        let after: BTreeSet<&str> = proposed
            .seats
            .iter()
            .map(|seat| seat.name.as_str())
            .collect();
        let mut diff = Self {
            added: Vec::new(),
            changed: Vec::new(),
            reassigned: Vec::new(),
            refresh_starts: Vec::new(),
            invalidated: Vec::new(),
            removed: Vec::new(),
            unit_changes: super::unit::unit_diff_ids(current, proposed),
            unchanged: 0,
        };
        for seat in &proposed.seats {
            match before.get(seat.name.as_str()) {
                None => diff.added.push(seat.name.clone()),
                Some(old) if same_assignment(old, seat) => diff.unchanged += 1,
                Some(old) => {
                    if old.rank != seat.rank || old.unit != seat.unit {
                        diff.reassigned.push(seat.name.clone());
                    }
                    if old.provider != seat.provider || old.rank != seat.rank {
                        diff.refresh_starts.push(seat.name.clone());
                    }
                    if !same_launch_assignment(old, seat) {
                        diff.invalidated.push(seat.name.clone());
                    }
                    diff.changed.push(seat.name.clone());
                }
            }
        }
        diff.removed = current
            .seats
            .iter()
            .filter(|seat| !after.contains(seat.name.as_str()))
            .map(|seat| seat.name.clone())
            .collect();
        diff.invalidated.extend(diff.removed.iter().cloned());
        diff
    }

    fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.changed.is_empty()
            && self.removed.is_empty()
            && self.unit_changes.is_empty()
    }

    fn affected(&self) -> Vec<String> {
        let mut affected: Vec<String> = self
            .added
            .iter()
            .chain(&self.changed)
            .chain(&self.removed)
            .chain(&self.unit_changes)
            .cloned()
            .collect();
        affected.sort_unstable();
        affected.dedup();
        affected
    }

    fn into_application(
        self,
        confirmed: bool,
        expected_revision: u64,
        staffing: Staffing,
    ) -> PlanApplication {
        let empty = self.is_empty();
        PlanApplication {
            applied: confirmed && !empty,
            confirm_required: !confirmed && !empty,
            expected_revision,
            added: self.added,
            changed: self.changed,
            removed: self.removed,
            unchanged: self.unchanged,
            staffing,
        }
    }
}

/// Open a group, or resume the group the opening attempt already created.
pub(super) fn open(ctx: &Ctx<'_>, request: OpenRequest) -> Result<GroupOpening, Error> {
    let attempt = OpeningAttempt::try_new(request.attempt)
        .map_err(|error| Failure::Usage("invalid_opening_attempt", error.to_string()))?;
    let scribe = request
        .scribe_id
        .map(GroupId::try_new)
        .transpose()
        .map_err(|error| Failure::Usage("invalid_group", error.to_string()))?;
    let title = request.title.as_deref().map(check_title).transpose()?;
    let from = request.from.as_deref().map(group_id).transpose()?;
    let checked = Checked::read(&request.plan)?;
    let planned_group = checked
        .expanded
        .group
        .clone()
        .map(GroupId::try_new)
        .transpose()
        .map_err(|error| Failure::Usage("invalid_plan", error.to_string()))?;
    let identity = match (scribe.as_ref(), planned_group.as_ref()) {
        (Some(scribe), Some(planned)) if scribe != planned => {
            return Err(Failure::Usage(
                "invalid_plan",
                format!("plan group {planned:?} does not match --scribe-id {scribe:?}"),
            )
            .into());
        }
        (Some(scribe), _) => GroupIdentityRequest::Scribe(scribe),
        (None, planned) => GroupIdentityRequest::Local(planned),
    };
    let now = (ctx.clock)().unix_timestamp();

    // A retry resumes the recorded attempt from the pinned snapshot without reading duty.toml.
    let existing = composition::open_existing_home_store(ctx.env)?;
    let existing_snapshot = existing.as_ref().map(HomeStore::read_compat).transpose()?;
    if let (Some(store), Some(snapshot)) = (&existing, &existing_snapshot)
        && snapshot.groups().opening_attempt(&attempt)?.is_some()
    {
        drop(existing_snapshot);
        let id =
            store.write(|tx| resume(tx, &attempt, identity, title, &checked, from.as_ref()))?;
        return opening(store, &id, OpeningOutcome::Resumed);
    }

    // The first opening validates one complete read of duty.toml before anything is written.
    let duty_file = duty::load(ctx.env)?;
    let explicit = match identity {
        GroupIdentityRequest::Scribe(id) | GroupIdentityRequest::Local(Some(id)) => Some(id),
        GroupIdentityRequest::Local(None) => None,
    };
    if let Some(id) = explicit
        && composition::legacy_room_exists(ctx.env, id.as_str())?
    {
        return Err(Failure::Refused(
            "group_identity_conflict",
            format!(
                "group id {id} names a legacy room under rooms/; choose another id or keep that \
                 room on its existing writer"
            ),
        )
        .into());
    }
    let operator = ctx.env.is_terminal() && composition::known_session(ctx.env)?.is_none();
    if from.is_some() && !operator {
        return Err(Failure::Refused(
            "predecessor_operator_required",
            "open from the local operator terminal to pin a historical handoff".to_owned(),
        )
        .into());
    }
    let source = if operator {
        predecessor::choose(
            ctx.env,
            existing_snapshot.as_ref(),
            from.as_ref(),
            &checked.expanded,
        )?
    } else {
        None
    };
    drop(existing_snapshot);
    let store = composition::create_home_store(ctx.env)?;
    let colonel = checked.colonel().to_owned();
    let affected: Vec<String> = checked
        .expanded
        .seats
        .iter()
        .map(|seat| seat.name.clone())
        .collect();
    let evidence = vec![checked.digest.clone(), duty_file.digest.clone()];
    let duty_source = duty_file.path.display().to_string();
    let (outcome, id) = store.write(|tx| {
        if tx.groups().opening_attempt(&attempt)?.is_some() {
            let id = resume(tx, &attempt, identity, title, &checked, from.as_ref())?;
            return Ok((OpeningOutcome::Resumed, id));
        }
        let record = tx
            .groups()
            .open_with_predecessor(
                &OpenGroup {
                    format_version: GROUP_FORMAT_VERSION,
                    opening_attempt: &attempt,
                    identity,
                    title,
                    actor: Some(&colonel),
                    reason: "group add",
                    at: now,
                    affected_ids: &affected,
                    evidence_refs: &evidence,
                },
                source.as_ref(),
            )?
            .into_record();
        let actions: Vec<String> = checked
            .expanded
            .seats
            .iter()
            .map(|seat| start_action(&record.id, &seat.name, seat.rank, seat.provider.as_deref()))
            .collect();
        let starts: Vec<NewSeatStart<'_>> = checked
            .expanded
            .seats
            .iter()
            .zip(&actions)
            .map(|(seat, action)| NewSeatStart {
                seat: &seat.name,
                action,
            })
            .collect();
        let group = tx.group(&record.id)?;
        group.stage_opening(&StageOpening {
            duty_source: &duty_source,
            duty_digest: &duty_file.digest,
            duty_text: &duty_file.text,
            plan_digest: &checked.digest,
            plan: &checked.canonical,
            starts: &starts,
            at: now,
        })?;
        group
            .roster()
            .apply_seats(&checked.roster(), now, Some(&colonel), None)?;
        for seat in &checked.expanded.seats {
            if let Some(unit) = seat.unit.as_deref() {
                group.roster().set_unit(&seat.name, Some(unit))?;
            }
        }
        super::unit::seed_units_from_expanded(&group, &checked.expanded, now, Some(&colonel))?;
        Ok((OpeningOutcome::Created, record.id))
    })?;
    opening(&store, &id, outcome)
}

/// Preview a full plan against an open group, or apply it with `confirm`.
pub(super) fn apply(ctx: &Ctx<'_>, request: ApplyRequest) -> Result<PlanApplication, Error> {
    let id = group_id(&request.group)?;
    let checked = Checked::read(&request.plan)?;
    let store = existing_group(ctx.env, &id)?;
    let snapshot = store.read()?;
    let group = snapshot.group(&id)?;
    let current = staffed_plan(&group)?;
    let session = composition::known_session(ctx.env)?;
    let colonel = current.colonel().to_owned();
    authorize(
        session.as_ref(),
        |session| snapshot.session_route(session),
        &id,
        &colonel,
    )?;
    keep_command(&current, &checked)?;
    check_revision(request.revision, group.record().revision)?;
    check_assignable(group.record(), AssignableKind::Staffing)?;
    let seats = group.seats().list()?;
    let diff = Diff::of(&current.expanded, &checked.expanded);
    guard_membership(&diff, |name| {
        Ok(seats.iter().find(|seat| seat.name == name).cloned())
    })?;
    guard_handoff(&current, &checked)?;
    let existing_seats = roster_seat_map(group.roster().seats()?);
    guard_roster_collisions(&diff, |name| Ok(existing_seats.contains_key(name)))?;
    let retired: BTreeSet<&str> = seats
        .iter()
        .filter(|seat| seat.retired_at.is_some())
        .map(|seat| seat.name.as_str())
        .collect();
    guard_active_reports(
        &current.expanded.seats,
        &checked.expanded.seats,
        &diff,
        &existing_seats,
        |name| retired.contains(name),
    )?;
    if !diff.is_empty() {
        let seat_names: BTreeSet<&str> = seats.iter().map(|seat| seat.name.as_str()).collect();
        super::unit::guard_retained_commanders(
            &current.expanded,
            &checked.expanded,
            &group.units()?,
            &group.unit_privates(None)?,
            |name| seat_names.contains(name),
        )?;
    }

    if !request.confirm {
        let mut starts = start_map(group.seat_starts()?);
        refresh_preview_starts(&id, &checked.expanded.seats, &diff, &mut starts);
        let staffing = staffing(&group, &checked, &seat_map(seats), &starts)?;
        return Ok(diff.into_application(false, request.revision, staffing));
    }
    drop(group);
    drop(snapshot);

    let now = (ctx.clock)().unix_timestamp();
    let evidence = [checked.digest.clone()];
    let applied = store.write(|tx| {
        let actor = authorize(
            session.as_ref(),
            |session| tx.session_route(session),
            &id,
            &colonel,
        )?;
        let record = tx
            .groups()
            .get(&id)?
            .ok_or_else(|| Failure::NotFound(id.to_string()))?;
        check_revision(request.revision, record.revision)?;
        check_assignable(&record, AssignableKind::Staffing)?;
        let group = tx.group(&id)?;
        let current = decode_staffed_plan(group.group_id(), group.plan()?)?;
        keep_command(&current, &checked)?;
        let diff = Diff::of(&current.expanded, &checked.expanded);
        guard_membership(&diff, |name| group.seats().get(name))?;
        guard_handoff(&current, &checked)?;
        let existing_seats = roster_seat_map(group.roster().seats()?);
        guard_roster_collisions(&diff, |name| Ok(existing_seats.contains_key(name)))?;
        let all_names: BTreeSet<String> = group.seats().all_names()?.into_iter().collect();
        let retired = retired_among_tx(&group, &all_names)?;
        guard_active_reports(
            &current.expanded.seats,
            &checked.expanded.seats,
            &diff,
            &existing_seats,
            |name| retired.contains(name),
        )?;
        if diff.is_empty() {
            return Ok(diff);
        }
        super::unit::guard_retained_commanders(
            &current.expanded,
            &checked.expanded,
            &group.units()?,
            &group.unit_privates(None)?,
            |name| all_names.contains(name),
        )?;
        let affected = diff.affected();
        let updated = tx.groups().update(
            &id,
            &GroupUpdate {
                expected_revision: request.revision,
                kind: GroupChangeKind::Apply,
                title: None,
                actor: Some(&actor),
                reason: "group apply",
                at: now,
                affected_ids: &affected,
                evidence_refs: &evidence,
            },
        )?;
        let group = tx.group(&id)?;
        let roster = group.roster();
        let existing_units = roster.units()?;
        let existing_crews = roster.crews()?;
        apply_plan_roster(
            &roster,
            &current.expanded.seats,
            &checked.expanded.seats,
            &diff.removed,
            &existing_seats,
            &existing_units,
            &existing_crews,
            now,
            &actor,
        )?;
        checked.replace_plan(&group, updated.revision)?;
        group.drop_planned_starts(&diff.removed)?;
        group.invalidate_start_assignments(&diff.invalidated)?;
        let starts_to_plan: Vec<&ExpandedSeat> = checked
            .expanded
            .seats
            .iter()
            .filter(|seat| {
                diff.added.contains(&seat.name) || diff.refresh_starts.contains(&seat.name)
            })
            .collect();
        let actions: Vec<String> = starts_to_plan
            .iter()
            .map(|seat| start_action(&id, &seat.name, seat.rank, seat.provider.as_deref()))
            .collect();
        let starts: Vec<NewSeatStart<'_>> = starts_to_plan
            .iter()
            .zip(&actions)
            .map(|(seat, action)| NewSeatStart {
                seat: &seat.name,
                action,
            })
            .collect();
        group.plan_starts(&starts, updated.revision, now)?;
        super::unit::sync_units_from_expanded(
            &group,
            &current.expanded,
            &checked.expanded,
            now,
            Some(&actor),
        )?;
        Ok(diff)
    })?;
    let snapshot = store.read()?;
    let group = snapshot.group(&id)?;
    let committed = staffed_plan(&group)?;
    let staffing = staffing(
        &group,
        &committed,
        &seat_map(group.seats().list()?),
        &start_map(group.seat_starts()?),
    )?;
    Ok(applied.into_application(true, request.revision, staffing))
}

/// Change a group's title, or suspend or resume it.
pub(super) fn update(ctx: &Ctx<'_>, request: UpdateRequest) -> Result<GroupChangeReport, Error> {
    update_with(ctx, request, || {}, super::close::verify_closing_duties)
}

#[cfg(test)]
pub(super) fn update_with_hooks(
    ctx: &Ctx<'_>,
    request: UpdateRequest,
    committed: impl FnOnce(),
    before_verify: &mut dyn FnMut(&formation_store::contract::ArtifactRecord),
) -> Result<GroupChangeReport, Error> {
    update_with(ctx, request, committed, |store, id, session, duties| {
        super::close::verify_closing_duties_with_hooks(store, id, session, duties, before_verify)
    })
}

fn update_with(
    ctx: &Ctx<'_>,
    request: UpdateRequest,
    committed: impl FnOnce(),
    verify_closing: impl FnOnce(
        &HomeStore,
        &GroupId,
        Option<&SessionId>,
        super::close::ClosingDuties,
    ) -> Vec<String>,
) -> Result<GroupChangeReport, Error> {
    let id = group_id(&request.group)?;
    let title = match &request.change {
        UpdateChange::Title(Some(title)) => Some(check_title(title)?),
        UpdateChange::Title(None) | UpdateChange::Suspend(_) | UpdateChange::Resume(_) => None,
    };
    let store = existing_group(ctx.env, &id)?;
    let session = composition::known_session(ctx.env)?;
    let colonel = {
        let snapshot = store.read()?;
        let group = snapshot.group(&id)?;
        let colonel = match group.plan()? {
            Some(_) => staffed_plan(&group)?.colonel().to_owned(),
            None => String::new(),
        };
        authorize(
            session.as_ref(),
            |session| snapshot.session_route(session),
            &id,
            &colonel,
        )?;
        colonel
    };
    let now = (ctx.clock)().unix_timestamp();
    let change = match &request.change {
        UpdateChange::Title(_) => "title",
        UpdateChange::Suspend(_) => "suspend",
        UpdateChange::Resume(_) => "resume",
    };
    // The report is read by the transaction that commits the change, so a later writer cannot
    // alter which transition it describes.
    let (mut report, closing_duties) = store.write(|tx| {
        let actor = authorize(
            session.as_ref(),
            |session| tx.session_route(session),
            &id,
            &colonel,
        )?;
        let actor = Some(actor.as_str());
        match &request.change {
            UpdateChange::Title(_) => tx.groups().update(
                &id,
                &GroupUpdate {
                    expected_revision: request.revision,
                    kind: GroupChangeKind::Update,
                    title: Some(title),
                    actor,
                    reason: "group update",
                    at: now,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            ),
            UpdateChange::Suspend(reason) => tx.groups().suspend(
                &id,
                &GroupTransition {
                    expected_revision: request.revision,
                    actor,
                    reason: reason.as_deref().unwrap_or(""),
                    at: now,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            ),
            UpdateChange::Resume(reason) => tx.groups().resume(
                &id,
                &GroupTransition {
                    expected_revision: request.revision,
                    actor,
                    reason: reason.as_deref().unwrap_or(""),
                    at: now,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            ),
        }?;
        change_report(tx, &id, change, session.as_ref())
    })?;
    committed();
    if let Some(closing_duties) = closing_duties {
        report.closing_duty_gaps = match closing_duties {
            Ok(duties) => verify_closing(&store, &id, session.as_ref(), duties),
            Err(_) => vec!["closing duty gaps unavailable".into()],
        };
    }
    Ok(report)
}

/// The report of the change `tx` has made but not yet committed, with the closing duty records a
/// suspension still has to verify. A failure to select those records does not undo the change.
fn change_report(
    tx: &HomeTx<'_>,
    id: &GroupId,
    change: &'static str,
    session: Option<&SessionId>,
) -> Result<
    (
        GroupChangeReport,
        Option<Result<super::close::ClosingDuties, Error>>,
    ),
    Error,
> {
    let scoped = tx.group(id)?;
    let group = scoped.snapshot()?;
    let record = group.record();
    let (suspended_at, suspended_reason) = match &record.lifecycle {
        GroupLifecycle::Suspended(suspension) => {
            (rfc3339(suspension.at), suspension.reason.clone())
        }
        GroupLifecycle::Active | GroupLifecycle::Closed(_) => (None, None),
    };
    let seats = group.seats().list()?;
    let closing_duties = (change == "suspend").then(|| {
        let bound = session
            .map(|caller| tx.session_route(caller))
            .transpose()?
            .flatten();
        super::close::select_closing_duties(&group, &seats, bound)
    });
    let report = GroupChangeReport {
        group: record.id.to_string(),
        change,
        revision: record.revision,
        status: GroupStatus::from_lifecycle(&record.lifecycle),
        title: record.title.clone(),
        suspended_at,
        suspended_reason,
        agent_seats: group.roster().seats()?.len(),
        joined_seats: seats.iter().filter(|seat| holds_session(seat)).count(),
        closing_duty_gaps: Vec::new(),
        grants_authority: false,
        grants_routes: false,
    };
    Ok((report, closing_duties))
}

/// Resume a recorded opening attempt when the request names the same identity and plan.
fn resume(
    tx: &HomeTx<'_>,
    attempt: &OpeningAttempt,
    identity: GroupIdentityRequest<'_>,
    title: Option<&str>,
    checked: &Checked,
    from: Option<&GroupId>,
) -> Result<GroupId, Error> {
    let recorded = tx
        .groups()
        .opening_attempt(attempt)?
        .ok_or_else(|| Failure::NotFound(attempt.to_string()))?;
    let same_identity = match identity {
        GroupIdentityRequest::Scribe(id) => {
            recorded.id_origin == GroupIdOrigin::Scribe && recorded.group_id == *id
        }
        GroupIdentityRequest::Local(Some(id)) => {
            recorded.id_origin == GroupIdOrigin::Local && recorded.group_id == *id
        }
        GroupIdentityRequest::Local(None) => recorded.id_origin == GroupIdOrigin::Local,
    };
    if !same_identity {
        return Err(Failure::Refused(
            "group_identity_conflict",
            format!(
                "opening attempt {attempt} already opened group {} with a different identity",
                recorded.group_id
            ),
        )
        .into());
    }
    let staged = tx
        .group(&recorded.group_id)
        .ok()
        .map(|group| group.plan())
        .transpose()?
        .flatten();
    let same_plan = match staged {
        Some(staged) => staged.opening_digest == checked.digest,
        // A closed group cannot be scoped for writing; compare the recorded evidence instead.
        None => recorded.evidence_refs.first() == Some(&checked.digest),
    };
    if !same_plan || recorded.title.as_deref() != title {
        return Err(Failure::Refused(
            "group_plan_conflict",
            format!(
                "opening attempt {attempt} already opened group {} from a different plan",
                recorded.group_id
            ),
        )
        .into());
    }
    if let Some(from) = from
        && tx
            .predecessor(&recorded.group_id)?
            .is_none_or(|source| &source.group != from)
    {
        return Err(Failure::Refused(
            "group_predecessor_conflict",
            "opening already pinned a different predecessor".to_owned(),
        )
        .into());
    }
    Ok(recorded.group_id)
}

fn opening(
    store: &HomeStore,
    id: &GroupId,
    outcome: OpeningOutcome,
) -> Result<GroupOpening, Error> {
    let snapshot = store.read()?;
    let group = snapshot.group(id)?;
    let checked = staffed_plan(&group)?;
    let staffing = staffing(
        &group,
        &checked,
        &seat_map(group.seats().list()?),
        &start_map(group.seat_starts()?),
    )?;
    Ok(GroupOpening {
        outcome,
        predecessor: predecessor::brief(&snapshot, id)?,
        staffing,
    })
}

fn staffing(
    group: &GroupSnapshot<'_>,
    checked: &Checked,
    seats: &BTreeMap<String, GroupSeatState>,
    starts: &BTreeMap<String, SeatStart>,
) -> Result<Staffing, Error> {
    let record = group.record();
    let duty = group.pinned_duty()?.map(|pin: PinnedDuty| DutyPin {
        digest: pin.digest,
        source: pin.source,
        pinned_at: rfc3339(pin.pinned_at),
    });
    let staffed: Vec<StaffedSeat> = checked
        .expanded
        .seats
        .iter()
        .map(|seat| {
            let (start, action) = start_view(starts.get(&seat.name), seats.get(&seat.name), || {
                start_action(&record.id, &seat.name, seat.rank, seat.provider.as_deref())
            });
            StaffedSeat {
                name: seat.name.clone(),
                rank: seat.rank.as_str(),
                unit: seat.unit.clone(),
                subject: seat.subject.clone(),
                reports_to: seat.reports_to.clone(),
                repo: seat.repo.clone(),
                provider: seat.provider.clone(),
                model: seat.model.clone(),
                effort: seat.effort.clone(),
                start: start.to_owned(),
                action,
            }
        })
        .collect();
    Ok(Staffing {
        group: record.id.to_string(),
        id_origin: record.id_origin.as_str(),
        opening_attempt: record.opening_attempt.to_string(),
        revision: record.revision,
        status: GroupStatus::from_lifecycle(&record.lifecycle),
        title: record.title.clone(),
        battalion: checked.battalion().to_owned(),
        colonel: checked.colonel().to_owned(),
        plan_digest: checked.digest.clone(),
        duty,
        agent_seats: staffed.len(),
        pending_starts: staffed.iter().filter(|seat| seat.action.is_some()).count(),
        seats: staffed,
        grants_authority: false,
        grants_routes: false,
    })
}

/// The group's current plan, re-validated from its canonical stored text.
pub(super) fn staffed_plan(group: &GroupSnapshot<'_>) -> Result<Checked, Error> {
    decode_staffed_plan(group.group_id(), group.plan()?)
}

pub(super) fn decode_staffed_plan(
    id: &GroupId,
    stored: Option<GroupPlanRecord>,
) -> Result<Checked, Error> {
    let checked = decode_stored_plan(stored)
        .and_then(|decoded| decoded.as_ref().map(Checked::from_plan).transpose())
        .map_err(|error| Failure::CorruptPlan(id.to_string(), error.to_string()))?;
    checked.ok_or_else(|| {
        Failure::Refused(
            "group_unstaffed",
            format!(
                "group {id} has no staffing plan; only a group opened with `formation group add` \
                 takes a plan"
            ),
        )
        .into()
    })
}

/// A plan cannot replace the battalion or the opening colonel.
fn keep_command(current: &Checked, proposed: &Checked) -> Result<(), Error> {
    if current.battalion() != proposed.battalion() || current.colonel() != proposed.colonel() {
        return Err(Failure::Refused(
            "membership_lifecycle",
            format!(
                "the plan must keep battalion {} under colonel {}; a group has one battalion and \
                 one opening colonel",
                current.battalion(),
                current.colonel()
            ),
        )
        .into());
    }
    Ok(())
}

fn guard_handoff(current: &Checked, proposed: &Checked) -> Result<(), Error> {
    for member in current
        .expanded
        .units
        .iter()
        .filter(|unit| unit.kind == UnitKind::Platoon)
    {
        let Some(next) = proposed
            .expanded
            .units
            .iter()
            .find(|unit| unit.id == member.id)
        else {
            continue;
        };
        if member.mode != next.mode || member.parent != next.parent {
            return Err(Failure::Refused(
                "handoff_required",
                format!(
                    "platoon {} requires unit update --mode for a mode change or unit move \
                     for a parent change",
                    member.id
                ),
            )
            .into());
        }
    }
    Ok(())
}

fn check_revision(expected: u64, actual: u64) -> Result<(), Error> {
    if expected != actual {
        return Err(Failure::Refused(
            "stale_group_revision",
            format!(
                "stale group revision: expected {expected}, found {actual}; read the group again \
                 and retry"
            ),
        )
        .into());
    }
    Ok(())
}

/// Refuse a plan that removes or reassigns a seat a session has held.
fn guard_membership(
    diff: &Diff,
    state: impl Fn(&str) -> Result<Option<GroupSeatState>, Error>,
) -> Result<(), Error> {
    for name in diff.removed.iter().chain(&diff.reassigned) {
        if state(name)?.is_some() {
            return Err(Failure::Refused(
                "membership_lifecycle",
                format!(
                    "seat {name} has had an occupant; replace or retire it through the roster \
                     lifecycle instead of a plan"
                ),
            )
            .into());
        }
    }
    Ok(())
}

/// Refuse a plan that adds a seat name already present on the roster outside the current plan.
fn guard_roster_collisions(
    diff: &Diff,
    on_roster: impl Fn(&str) -> Result<bool, Error>,
) -> Result<(), Error> {
    for name in &diff.added {
        if on_roster(name)? {
            return Err(Failure::Refused(
                "membership_lifecycle",
                format!(
                    "seat {name} already exists on the roster outside the current plan; \
                     choose a different seat name or keep it managed outside the plan"
                ),
            )
            .into());
        }
    }
    Ok(())
}

/// Refuse a plan whose merged roster would strand an active direct report by removing its
/// reporting parent, or that would point an active seat at a retired parent.
fn guard_active_reports(
    current: &[ExpandedSeat],
    proposed: &[ExpandedSeat],
    diff: &Diff,
    existing_seats: &BTreeMap<String, RosterSeat>,
    is_retired: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    if diff.is_empty() {
        return Ok(());
    }
    let removed: BTreeSet<&str> = diff.removed.iter().map(String::as_str).collect();
    let previous: BTreeMap<&str, &ExpandedSeat> = current
        .iter()
        .map(|seat| (seat.name.as_str(), seat))
        .collect();
    let proposed_names: BTreeSet<&str> = proposed.iter().map(|seat| seat.name.as_str()).collect();
    let mut stranded: BTreeMap<&str, Vec<&str>> = BTreeMap::new();

    for seat in proposed {
        if is_retired(&seat.name) {
            continue;
        }
        let old = previous.get(seat.name.as_str()).copied();
        let stored = existing_seats.get(&seat.name);
        let (merged, _, _) = merge_plan_seat(old, seat, stored, None, None);
        if let Some(parent) = merged.reports_to.as_deref() {
            if let Some(&removed_parent) = removed.get(parent) {
                stranded
                    .entry(removed_parent)
                    .or_default()
                    .push(seat.name.as_str());
                continue;
            }
            let reparented = stored.is_none_or(|cur| cur.reports_to != merged.reports_to);
            if reparented && parent != GENERAL && is_retired(parent) {
                return Err(Failure::Refused(
                    "membership_lifecycle",
                    format!(
                        "cannot assign seat {} to report to retired seat {parent}; choose an \
                         active parent",
                        seat.name
                    ),
                )
                .into());
            }
        }
    }
    if !removed.is_empty() {
        for (name, stored) in existing_seats {
            if proposed_names.contains(name.as_str())
                || removed.contains(name.as_str())
                || is_retired(name)
            {
                continue;
            }
            if let Some(parent) = stored.reports_to.as_deref()
                && removed.contains(parent)
            {
                stranded.entry(parent).or_default().push(name.as_str());
            }
        }
    }
    if !stranded.is_empty() {
        let details: Vec<String> = stranded
            .into_iter()
            .map(|(parent, mut reports)| {
                reports.sort_unstable();
                format!("{parent} ({})", reports.join(", "))
            })
            .collect();
        return Err(Failure::Refused(
            "membership_lifecycle",
            format!(
                "cannot remove seat(s) with active direct reports: {}; reassign or retire them \
                 through the roster lifecycle or supply a valid reporting change in the plan",
                details.join("; ")
            ),
        )
        .into());
    }
    Ok(())
}

fn roster_seat_map(seats: Vec<RosterSeat>) -> BTreeMap<String, RosterSeat> {
    seats
        .into_iter()
        .map(|seat| (seat.name.clone(), seat))
        .collect()
}

/// Apply a validated plan delta to the group roster without wiping out-of-plan seats or
/// per-seat fields the plan itself did not change.
#[expect(
    clippy::too_many_arguments,
    reason = "reconciles transaction roster handle with before/after plans and stored rows"
)]
fn apply_plan_roster(
    roster: &GroupRosterSeats<'_>,
    current: &[ExpandedSeat],
    proposed: &[ExpandedSeat],
    removed: &[String],
    existing_seats: &BTreeMap<String, RosterSeat>,
    existing_units: &BTreeMap<String, String>,
    existing_crews: &BTreeMap<String, String>,
    now: i64,
    actor: &str,
) -> Result<(), Error> {
    let previous: BTreeMap<&str, &ExpandedSeat> = current
        .iter()
        .map(|seat| (seat.name.as_str(), seat))
        .collect();
    for seat in proposed {
        let old = previous.get(seat.name.as_str()).copied();
        let stored = existing_seats.get(&seat.name);
        let stored_unit = existing_units.get(&seat.name).map(String::as_str);
        let stored_crew = existing_crews.get(&seat.name).map(String::as_str);
        let (merged, unit, crew) = merge_plan_seat(old, seat, stored, stored_unit, stored_crew);
        if stored.is_none_or(|cur| merged != *cur || unit != stored_unit || crew != stored_crew) {
            roster.upsert_seat(&merged, unit, crew)?;
        }
    }
    for name in removed {
        roster.remove_seat(name)?;
    }
    roster.stamp(now, Some(actor))?;
    Ok(())
}

/// Merge one proposed plan seat against the previous plan and stored roster row, preserving
/// roster-owned `crew` and any per-seat fields the plan itself did not change.
fn merge_plan_seat<'a>(
    previous: Option<&ExpandedSeat>,
    proposed: &'a ExpandedSeat,
    existing: Option<&RosterSeat>,
    existing_unit: Option<&'a str>,
    existing_crew: Option<&'a str>,
) -> (RosterSeat, Option<&'a str>, Option<&'a str>) {
    let (Some(old), Some(stored)) = (previous, existing) else {
        return (roster_seat(proposed), proposed.unit.as_deref(), None);
    };
    let role = if old.rank != proposed.rank {
        proposed.rank.as_str().to_owned()
    } else {
        stored.role.clone()
    };
    let (workspace, workspaces) = if old.repo != proposed.repo {
        (proposed.repo.clone(), Vec::new())
    } else {
        (stored.workspace.clone(), stored.assigned_workspaces())
    };
    let old_reports_to = (old.rank != Rank::Colonel).then_some(old.reports_to.as_str());
    let new_reports_to = (proposed.rank != Rank::Colonel).then_some(proposed.reports_to.as_str());
    let reports_to = if old_reports_to != new_reports_to {
        new_reports_to.map(str::to_owned)
    } else {
        stored.reports_to.clone()
    };
    let model = if old.model != proposed.model {
        proposed.model.clone()
    } else {
        stored.model.clone()
    };
    let effort = if old.effort != proposed.effort {
        proposed.effort.clone()
    } else {
        stored.effort.clone()
    };
    let old_record = old.subject.as_deref().or(old.unit.as_deref());
    let new_record = proposed.subject.as_deref().or(proposed.unit.as_deref());
    let record = if old_record != new_record {
        new_record.map(str::to_owned)
    } else {
        stored.record.clone()
    };
    let unit = if old.unit != proposed.unit {
        proposed.unit.as_deref()
    } else {
        existing_unit
    };
    let seat = RosterSeat {
        name: proposed.name.clone(),
        role,
        workspace,
        workspaces,
        model,
        effort,
        record,
        reports_to,
    };
    (seat, unit, existing_crew)
}

fn same_assignment(left: &ExpandedSeat, right: &ExpandedSeat) -> bool {
    left == right
}

/// Whether two plan entries describe the same host launch assignment.
///
/// Compares only the fields that affect a host launch or identity verification, so unrelated
/// edits (such as reparenting or advisory labels) do not invalidate an in-flight request.
pub(super) fn same_launch_assignment(left: &ExpandedSeat, right: &ExpandedSeat) -> bool {
    left.rank == right.rank
        && left.provider == right.provider
        && left.model == right.model
        && left.effort == right.effort
        && left.repo == right.repo
}

/// Only the colonel's session or a caller with no agent session (the general) may change a group.
/// A session that holds no active seat (unbound, retired or superseded by a newer join) refuses
/// with `unauthorized_session`. `route` resolves the session's current seat, so the check runs
/// against a snapshot before the write and again against the write transaction.
/// Returns the actor credited with the change.
pub(super) fn authorize(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, Error>,
    id: &GroupId,
    colonel: &str,
) -> Result<String, Error> {
    let Some(session) = session else {
        return Ok(GENERAL.to_owned());
    };
    let Some(bound) = route(session)? else {
        return Err(Failure::Refused(
            "unauthorized_session",
            "session is not bound to an active seat".to_owned(),
        )
        .into());
    };
    if bound.group_id == *id && !colonel.is_empty() && bound.name == colonel {
        return Ok(bound.name);
    }
    Err(Failure::Refused(
        "colonel_required",
        format!(
            "this session holds seat {} in group {}; only the colonel or the general changes \
             group {id}",
            bound.name, bound.group_id
        ),
    )
    .into())
}

/// Open the home store holding `id`, refusing a legacy room.
pub(super) fn existing_group(env: &crate::Env, id: &GroupId) -> Result<HomeStore, Error> {
    if let Some(store) = composition::open_existing_home_store(env)?
        && store.read()?.groups().get(id)?.is_some()
    {
        return Ok(store);
    }
    if composition::legacy_room_exists(env, id.as_str())? {
        return Err(Failure::Refused(
            "legacy_read_only",
            format!("`{id}` is a legacy group and read-only"),
        )
        .into());
    }
    Err(Failure::NotFound(id.to_string()).into())
}

pub(super) fn group_id(raw: &str) -> Result<GroupId, Error> {
    GroupId::try_new(raw).map_err(|error| Failure::Usage("invalid_group", error.to_string()).into())
}

fn check_title(title: &str) -> Result<&str, Error> {
    if title.trim().is_empty() || title.len() > MAX_TITLE_LEN || title.chars().any(char::is_control)
    {
        return Err(Failure::Usage(
            "invalid_title",
            format!("a group title is 1-{MAX_TITLE_LEN} bytes of single-line text"),
        )
        .into());
    }
    Ok(title)
}

/// Whether the session verified for `start` still holds the seat at the bound generation.
///
/// The start's state is left to the caller: a failed replacement keeps that session bound.
pub(in crate::app) fn start_holds_seat(start: &SeatStart, state: Option<&GroupSeatState>) -> bool {
    state.is_some_and(|state| {
        holds_session(state)
            && state.session_id == start.session_id
            && start.generation == Some(state.generation)
    })
}

/// The start label a seat shows and the action it still owes, which is none once it has joined.
pub(super) fn start_view(
    start: Option<&SeatStart>,
    state: Option<&GroupSeatState>,
    fresh_action: impl FnOnce() -> String,
) -> (&'static str, Option<String>) {
    let joined = state.is_some_and(holds_session);
    let online = start.is_some_and(|start| {
        start.state == SeatStartState::Online && start_holds_seat(start, state)
    });
    let label = if online {
        "online"
    } else if joined {
        "joined"
    } else {
        start.map_or("planned", |start| start.state.as_str())
    };
    let action = (!joined).then(|| start.map_or_else(fresh_action, |start| start.action.clone()));
    (label, action)
}

fn seat_map(seats: Vec<GroupSeatState>) -> BTreeMap<String, GroupSeatState> {
    seats
        .into_iter()
        .map(|seat| (seat.name.clone(), seat))
        .collect()
}

fn start_map(starts: Vec<SeatStart>) -> BTreeMap<String, SeatStart> {
    starts
        .into_iter()
        .map(|start| (start.seat.clone(), start))
        .collect()
}

fn refresh_preview_starts(
    group: &GroupId,
    seats: &[ExpandedSeat],
    diff: &Diff,
    starts: &mut BTreeMap<String, SeatStart>,
) {
    for seat in seats {
        if !diff.refresh_starts.contains(&seat.name) {
            continue;
        }
        if let Some(start) = starts.get_mut(&seat.name)
            && start.state == SeatStartState::Planned
        {
            start.action = start_action(group, &seat.name, seat.rank, seat.provider.as_deref());
        }
    }
}

/// How a seat that has no session yet is told to join.
pub(super) fn start_action(
    group: &GroupId,
    seat: &str,
    rank: Rank,
    provider: Option<&str>,
) -> String {
    let opener = if rank == Rank::Colonel {
        "from the opening chat".to_owned()
    } else {
        let host =
            provider.map_or_else(|| "an agent".to_owned(), |provider| format!("a {provider}"));
        format!("in {host} session")
    };
    format!("join {opener}: formation mail join {seat} --group {group}")
}

/// The applied roster record for one planned seat.
fn roster_seat(seat: &ExpandedSeat) -> RosterSeat {
    RosterSeat {
        name: seat.name.clone(),
        role: seat.rank.as_str().to_owned(),
        workspace: seat.repo.clone(),
        workspaces: Vec::new(),
        model: seat.model.clone(),
        effort: seat.effort.clone(),
        record: seat.subject.clone().or_else(|| seat.unit.clone()),
        reports_to: (seat.rank != Rank::Colonel).then(|| seat.reports_to.clone()),
    }
}
