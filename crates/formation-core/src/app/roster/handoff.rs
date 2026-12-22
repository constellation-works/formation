//! File versioned handoff reports and project the review required at group close.

use cw_base::{Error, Kind};
use formation_store::contract::handoff::{
    HandoffDraft, HandoffEvidence, HandoffTarget, ReviewedPlatoon, WriteHandoff,
};
use formation_store::contract::redaction::RedactedText;
use formation_store::contract::roster::{Rank, UnitKind};
use formation_store::contract::{
    ArtifactAccess, ArtifactId, ArtifactRecord, ArtifactSource, GroupClosure, GroupLifecycle,
    GroupSeatState, GroupUnitRecord, SeatHistoryEntry, bounded_identifier,
};
use formation_store::{GroupId, GroupSnapshot, HomeSnapshot, HomeStore, RosterSeat, SessionId};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::app::artifact::evidence;
use crate::composition;
use crate::runtime::Ctx;

/// Read or file the selected part of one group's handoff.
pub struct HandoffRequest {
    /// Group identifier.
    pub group: String,
    /// Scope to this platoon, or omit for a group read or summary write.
    pub unit: Option<String>,
    /// Render this same view as portable Markdown.
    pub markdown: bool,
    /// Report submission, when present.
    pub submission: Option<HandoffSubmission>,
}

/// Data read from the report command's input.
pub struct HandoffSubmission {
    /// Current draft revision expected by the author, or zero for creation.
    pub revision: u64,
    /// Report Markdown supplied on standard input.
    pub body: String,
    /// Required evidence in GROUP/ARTIFACT form.
    pub evidence: Vec<String>,
    /// Local files to save as handoff evidence.
    pub evidence_files: Vec<PathBuf>,
    /// Exact platoon revisions the colonel reviewed.
    pub reviewed: Vec<String>,
}

/// One visible issue with current handoff coverage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HandoffGap {
    /// Stable close gap ID.
    pub id: String,
    /// Short description that excludes private artifact locations and bytes.
    pub message: &'static str,
    /// Accepting successor after an incomplete close.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub successor: Option<String>,
}

/// A scope-checked view of one live or archived handoff revision.
#[derive(Serialize)]
pub struct HandoffView {
    /// Group identifier.
    pub group: GroupId,
    /// Group revision from the same snapshot as the document.
    pub revision: u64,
    /// Whether the requested view has any filed reports.
    pub available: bool,
    /// Closure record when the document is frozen.
    pub closure: Option<GroupClosure>,
    /// Latest report revisions within the caller's scope.
    pub drafts: Vec<HandoffDraft>,
    /// Deployed platoons within the caller's scope.
    pub units: Vec<GroupUnitRecord>,
    /// Historical occupants within the caller's scope.
    pub occupants: Vec<SeatHistoryEntry>,
    /// Missing or stale reports in the caller's scope.
    pub gaps: Vec<HandoffGap>,
    /// Render this scope-checked view as Markdown.
    #[serde(skip)]
    pub markdown: bool,
}

struct PreparedReport {
    expected_group_revision: u64,
    revision: u64,
    body: RedactedText,
    evidence: Vec<HandoffEvidence>,
    reviewed: Vec<ReviewedPlatoon>,
    artifacts: Vec<ArtifactRecord>,
    /// Stored but not yet ready; the report write publishes them.
    staged: Vec<ArtifactRecord>,
}

impl PreparedReport {
    fn attach(&mut self, record: ArtifactRecord) {
        let citation = HandoffEvidence {
            group: record.group_id.clone(),
            artifact: record.artifact_id.clone(),
        };
        if !self.evidence.contains(&citation) {
            self.evidence.push(citation);
            self.staged.push(record);
        }
    }
}

enum Reader {
    Operator,
    Seat(GroupSeatState),
    Successor(GroupSeatState),
}

impl Reader {
    fn seat(&self) -> Option<&GroupSeatState> {
        match self {
            Self::Operator => None,
            Self::Seat(seat) | Self::Successor(seat) => Some(seat),
        }
    }
}

pub(super) fn run(ctx: &Ctx<'_>, request: HandoffRequest) -> Result<HandoffView, Error> {
    let id = GroupId::try_new(request.group).map_err(|_| refusal("invalid group ID"))?;
    let session = composition::known_session(ctx.env)?;
    let Some(store) = composition::open_existing_home_store(ctx.env)? else {
        if request.submission.is_none()
            && session.is_none()
            && composition::legacy_room_closed(ctx.env, &id)? == Some(true)
        {
            return Ok(unavailable(id, request.markdown));
        }
        return Err(refusal("the selected group has no handoff store"));
    };
    let snapshot = store.read_compat()?;
    if request.submission.is_none()
        && session.is_none()
        && snapshot.groups().get(&id)?.is_none()
        && composition::legacy_room_closed(ctx.env, &id)? == Some(true)
    {
        return Ok(unavailable(id, request.markdown));
    }
    let reader = reader(ctx, &snapshot, &id, session.as_ref())?;
    if request.submission.is_none()
        && let Reader::Successor(seat) = &reader
        && snapshot
            .predecessor(&seat.group_id)?
            .is_some_and(|source| source.group == id && source.revision.is_none())
    {
        return Ok(unavailable(id, request.markdown));
    }
    let group = snapshot.group(&id)?;
    if let Some(mut submission) = request.submission {
        let (Reader::Seat(seat), Some(session)) = (&reader, session.as_ref()) else {
            return Err(refusal(
                "file handoff reports from the assigned seat's joined session",
            ));
        };
        let target = request
            .unit
            .as_ref()
            .map_or(HandoffTarget::Summary, |unit| HandoffTarget::Platoon {
                unit: unit.clone(),
            });
        authorize_writer(&group, seat, &target)?;
        let group_revision = group.record().revision;
        if !submission.evidence_files.is_empty() {
            let current = group
                .handoff_drafts()?
                .into_iter()
                .find(|draft| draft.target == target)
                .map_or(0, |draft| draft.revision);
            if submission.revision != current {
                return Err(refusal("the handoff draft revision changed"));
            }
        }
        // Check everything cited before storing any attachment.
        let files = std::mem::take(&mut submission.evidence_files);
        let mut report = prepare(ctx, &store, &group, seat, submission)?;
        drop(snapshot);
        for path in &files {
            let path = evidence::local_path(ctx, path)?;
            let attachment = evidence::stage(
                ctx,
                &store,
                seat,
                group_revision,
                ArtifactSource::File {
                    path: &path,
                    file_name: None,
                    max_bytes: None,
                },
            )?;
            report.attach(attachment);
        }
        write(ctx, &store, seat, session, &target, report)?;
        let snapshot = store.read_compat()?;
        let reader = self::reader(ctx, &snapshot, &id, Some(session))?;
        return view(
            &store,
            &snapshot,
            &id,
            &reader,
            request.unit.as_deref(),
            request.markdown,
        );
    }
    view(
        &store,
        &snapshot,
        &id,
        &reader,
        request.unit.as_deref(),
        request.markdown,
    )
}

fn reader(
    ctx: &Ctx<'_>,
    snapshot: &HomeSnapshot,
    group: &GroupId,
    session: Option<&SessionId>,
) -> Result<Reader, Error> {
    if let Some(session) = session {
        let seat = snapshot
            .session_route(session)?
            .ok_or_else(|| refusal("session must hold an active seat"))?;
        if &seat.group_id == group {
            return Ok(Reader::Seat(seat));
        }
        if let Some(source) = snapshot.predecessor(&seat.group_id)?
            && &source.group == group
            && (source.revision.is_none()
                || snapshot.groups().get(group)?.is_some_and(|record| {
                    Some(record.revision) == source.revision
                        && matches!(record.lifecycle, GroupLifecycle::Closed(_))
                }))
        {
            return Ok(Reader::Successor(seat));
        }
        return Err(refusal(
            "session has no scope to the selected group handoff",
        ));
    }
    if !ctx.env.is_terminal() {
        return Err(refusal(
            "read from a joined seat or the local operator terminal",
        ));
    }
    Ok(Reader::Operator)
}

fn unavailable(group: GroupId, markdown: bool) -> HandoffView {
    HandoffView {
        group,
        revision: 0,
        available: false,
        closure: None,
        drafts: Vec::new(),
        units: Vec::new(),
        occupants: Vec::new(),
        gaps: vec![HandoffGap {
            id: "handoff-unavailable".to_owned(),
            message: "historical handoff is unavailable",
            successor: None,
        }],
        markdown,
    }
}

fn prepare(
    ctx: &Ctx<'_>,
    store: &HomeStore,
    group: &GroupSnapshot<'_>,
    seat: &GroupSeatState,
    input: HandoffSubmission,
) -> Result<PreparedReport, Error> {
    let evidence = input
        .evidence
        .iter()
        .map(|value| citation(value))
        .collect::<Result<Vec<_>, _>>()?;
    let reviewed = input
        .reviewed
        .iter()
        .map(|value| reviewed_revision(value))
        .collect::<Result<Vec<_>, _>>()?;
    let drafts = group.handoff_drafts()?;
    let mut checked = BTreeSet::new();
    let mut artifacts = Vec::new();
    let reviewed_evidence = drafts
        .iter()
        .filter(|draft| {
            let HandoffTarget::Platoon { unit } = &draft.target else {
                return false;
            };
            reviewed
                .iter()
                .any(|item| &item.unit == unit && item.revision == draft.revision)
        })
        .flat_map(|draft| &draft.evidence);
    for reference in evidence.iter().chain(reviewed_evidence) {
        if checked.insert((&reference.group, &reference.artifact)) {
            artifacts.push(verify_citation(store, seat_access(seat), reference)?);
        }
    }
    let body = RedactedText::new(&input.body, &ctx.env.redactions);
    Ok(PreparedReport {
        expected_group_revision: group.record().revision,
        revision: input.revision,
        body,
        evidence,
        reviewed,
        artifacts,
        staged: Vec::new(),
    })
}

fn write(
    ctx: &Ctx<'_>,
    store: &HomeStore,
    seat: &GroupSeatState,
    session: &SessionId,
    target: &HandoffTarget,
    report: PreparedReport,
) -> Result<(), Error> {
    store.write(|tx| {
        for record in &report.artifacts {
            if tx
                .artifact_record(&record.group_id, &record.artifact_id)?
                .as_ref()
                != Some(record)
            {
                return Err(refusal("report evidence changed during verification"));
            }
        }
        let at = (ctx.clock)().unix_timestamp();
        // A refusal below rolls these back to unpublished.
        for record in &report.staged {
            tx.publish_staged_artifact(record, evidence::author(seat), at)?;
        }
        tx.group(&seat.group_id)?.write_handoff(&WriteHandoff {
            target,
            expected_revision: report.revision,
            expected_group_revision: report.expected_group_revision,
            session,
            generation: seat.generation,
            at,
            body: &report.body,
            evidence: &report.evidence,
            reviewed: &report.reviewed,
        })?;
        Ok(())
    })
}

fn authorize_writer(
    group: &GroupSnapshot<'_>,
    seat: &GroupSeatState,
    target: &HandoffTarget,
) -> Result<(), Error> {
    let allowed = match target {
        HandoffTarget::Summary => group
            .roster()
            .seats()?
            .iter()
            .any(|member| member.name == seat.name && member.role == Rank::Colonel.as_str()),
        HandoffTarget::Platoon { unit } => group.unit(unit)?.is_some_and(|unit| {
            unit.kind == UnitKind::Platoon
                && unit.retired_at.is_none()
                && unit.commander_seat.as_deref() == Some(&seat.name)
        }),
    };
    if !allowed {
        return Err(refusal(
            "this seat does not hold the report's command assignment",
        ));
    }
    Ok(())
}

fn view(
    store: &HomeStore,
    snapshot: &HomeSnapshot,
    id: &GroupId,
    reader: &Reader,
    selected: Option<&str>,
    markdown: bool,
) -> Result<HandoffView, Error> {
    let group = snapshot.group(id)?;
    let roster = group.roster().seats()?;
    let (all_reports, repositories) = read_scope(snapshot, &roster, reader)?;
    let archived = group.handoff_archive()?;
    let has_archive = archived.is_some();
    let closure_record = match &group.record().lifecycle {
        GroupLifecycle::Closed(closure) => Some(closure.clone()),
        GroupLifecycle::Active | GroupLifecycle::Suspended(_) => None,
    };
    let closed = closure_record.is_some();
    let (mut closure, mut drafts, units, mut occupants, archived_gaps) =
        if let Some(archive) = archived {
            (
                Some(archive.closure),
                archive.drafts,
                archive.units,
                archive.occupants,
                archive.gaps,
            )
        } else if closed {
            (
                closure_record,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        } else {
            (
                None,
                group.handoff_drafts()?,
                group.units()?,
                group.seats().all_history()?,
                Vec::new(),
            )
        };
    let units = units
        .into_iter()
        .filter(|unit| {
            let scoped = match reader {
                Reader::Operator => true,
                Reader::Seat(seat) => has_scope(&roster, &seat.name, unit),
                Reader::Successor(_) => unit
                    .repo
                    .as_ref()
                    .is_some_and(|repo| repositories.contains(repo)),
            };
            unit.kind == UnitKind::Platoon
                && selected.is_none_or(|id| id == unit.unit_id)
                && (all_reports || scoped)
        })
        .collect::<Vec<_>>();
    if selected.is_some() && units.is_empty() && (!closed || has_archive) {
        return Err(refusal("requested platoon is unavailable to this reader"));
    }
    let include_summary = selected.is_none() && all_reports;
    drafts.retain(|draft| match &draft.target {
        HandoffTarget::Summary => include_summary,
        HandoffTarget::Platoon { unit } => units.iter().any(|entry| &entry.unit_id == unit),
    });
    if !all_reports || selected.is_some() {
        occupants.retain(|event| {
            units.iter().any(|unit| {
                unit.commander_seat
                    .as_ref()
                    .is_some_and(|commander| reports_through(&roster, &event.seat, commander))
            })
        });
    }
    let mut gaps = if closed {
        archived_gaps
            .into_iter()
            .filter(|gap| include_summary || gap_in_scope(&gap.id, &units, &roster))
            .map(|gap| HandoffGap {
                id: gap.id,
                message: "accepted at incomplete close",
                successor: Some(gap.successor),
            })
            .collect()
    } else {
        coverage(&group, &units, &drafts, include_summary)?
    };
    if !include_summary && let Some(closure) = &mut closure {
        closure.reason = None;
        closure
            .successors
            .retain(|seat| gaps.iter().any(|gap| gap.successor.as_ref() == Some(seat)));
    }
    if closed && !has_archive {
        gaps.push(HandoffGap {
            id: "handoff-unavailable".to_owned(),
            message: "historical handoff is unavailable",
            successor: None,
        });
    }
    let access = reader.seat().map_or(ArtifactAccess::Operator, seat_access);
    for draft in &mut drafts {
        let citations = draft.evidence.len();
        draft.evidence.retain(|reference| {
            if closed {
                verify_citation(store, access, reference).is_ok()
            } else {
                snapshot
                    .artifacts()
                    .get(
                        &reference.group,
                        &reference.artifact,
                        citation_access(access, &reference.group),
                    )
                    .is_ok_and(|record| record.is_some())
            }
        });
        if closed && citations != draft.evidence.len() {
            let report = match &draft.target {
                HandoffTarget::Summary => "summary",
                HandoffTarget::Platoon { unit } => unit,
            };
            gaps.push(HandoffGap {
                id: format!("handoff-evidence/{report}"),
                message: "required evidence is unverified, missing or outside your scope",
                successor: None,
            });
        }
    }
    Ok(HandoffView {
        group: id.clone(),
        revision: group.record().revision,
        available: !drafts.is_empty(),
        closure,
        drafts,
        units,
        occupants,
        gaps,
        markdown,
    })
}

fn gap_in_scope(id: &str, units: &[GroupUnitRecord], roster: &[RosterSeat]) -> bool {
    match id.split_once('/') {
        Some(("handoff" | "handoff-review" | "mode", unit_id)) => {
            units.iter().any(|unit| unit.unit_id == unit_id)
        }
        Some(("duty", target)) => target.split_once('/').is_some_and(|(seat, _)| {
            units.iter().any(|unit| {
                unit.commander_seat
                    .as_deref()
                    .is_some_and(|commander| reports_through(roster, seat, commander))
            })
        }),
        _ => false,
    }
}

fn read_scope(
    snapshot: &HomeSnapshot,
    roster: &[RosterSeat],
    reader: &Reader,
) -> Result<(bool, BTreeSet<String>), Error> {
    let Reader::Successor(seat) = reader else {
        return Ok((
            reader.seat().is_none_or(|seat| is_colonel(roster, seat)),
            BTreeSet::new(),
        ));
    };
    let successor = snapshot.group(&seat.group_id)?;
    let roster = successor.roster().seats()?;
    let repositories = successor
        .units()?
        .into_iter()
        .filter(|unit| {
            unit.kind == UnitKind::Platoon
                && unit.retired_at.is_none()
                && has_scope(&roster, &seat.name, unit)
        })
        .filter_map(|unit| unit.repo)
        .collect();
    Ok((is_colonel(&roster, seat), repositories))
}

fn is_colonel(roster: &[RosterSeat], seat: &GroupSeatState) -> bool {
    roster
        .iter()
        .any(|member| member.name == seat.name && member.role == Rank::Colonel.as_str())
}

pub(super) fn coverage(
    group: &GroupSnapshot<'_>,
    units: &[GroupUnitRecord],
    drafts: &[HandoffDraft],
    include_summary: bool,
) -> Result<Vec<HandoffGap>, Error> {
    let duty = group.pinned_duty()?.map(|pin| pin.digest);
    let roster_revision = group.plan()?.map(|plan| plan.revision);
    let mut gaps = Vec::new();
    let summary = drafts
        .iter()
        .find(|draft| draft.target == HandoffTarget::Summary);
    for unit in units.iter().filter(|unit| unit.kind == UnitKind::Platoon) {
        let report = drafts.iter().find(|draft| {
            matches!(&draft.target, HandoffTarget::Platoon { unit: name } if *name == unit.unit_id)
        });
        let current = report.is_some_and(|draft| {
            draft.duty_digest == duty
                && (unit.retired_at.is_some() || draft.roster_revision == roster_revision)
        });
        if !current {
            gaps.push(HandoffGap {
                id: format!("handoff/{}", unit.unit_id),
                message: "platoon has no current handoff report",
                successor: None,
            });
        } else if include_summary
            && !summary.is_some_and(|summary| {
                summary.reviewed.iter().any(|entry| {
                    entry.unit == unit.unit_id
                        && report.is_some_and(|draft| entry.revision == draft.revision)
                })
            })
        {
            gaps.push(HandoffGap {
                id: format!("handoff-review/{}", unit.unit_id),
                message: "colonel summary has not reviewed the current platoon report",
                successor: None,
            });
        }
    }
    if include_summary {
        let current = match summary {
            Some(draft) => {
                draft.duty_digest == duty
                    && draft.roster_revision == roster_revision
                    && group.seats().get(&draft.author.seat)?.is_some_and(|seat| {
                        seat.session_id.as_ref() == Some(&draft.author.session)
                            && seat.generation == draft.author.generation
                            && seat.retired_at.is_none()
                    })
            }
            None => false,
        };
        if !current {
            gaps.push(HandoffGap {
                id: "handoff-summary".to_owned(),
                message: "the current colonel has not filed a current summary",
                successor: None,
            });
        }
    }
    Ok(gaps)
}

pub(super) fn verify_citation(
    store: &HomeStore,
    access: ArtifactAccess<'_>,
    reference: &HandoffEvidence,
) -> Result<ArtifactRecord, Error> {
    let result = store
        .verify_artifact(
            &reference.group,
            &reference.artifact,
            citation_access(access, &reference.group),
        )
        .map_err(|_| refusal("required report evidence is missing or inaccessible"))?;
    if result.verified_sha256.is_none() {
        return Err(refusal("required report evidence has no verified bytes"));
    }
    Ok(result.record)
}

fn citation_access<'a>(access: ArtifactAccess<'a>, origin: &GroupId) -> ArtifactAccess<'a> {
    match access {
        ArtifactAccess::VerifiedSeat {
            group_id,
            seat_id,
            occupant_generation,
            session_id,
        } if group_id != origin => ArtifactAccess::SuccessorGroup {
            successor_group_id: group_id,
            seat_id,
            occupant_generation,
            session_id,
        },
        ArtifactAccess::VerifiedSeat { .. }
        | ArtifactAccess::SuccessorGroup { .. }
        | ArtifactAccess::Operator => access,
    }
}

fn seat_access(seat: &GroupSeatState) -> ArtifactAccess<'_> {
    ArtifactAccess::VerifiedSeat {
        group_id: &seat.group_id,
        seat_id: &seat.name,
        occupant_generation: seat.generation,
        session_id: seat.session_id.as_ref(),
    }
}

fn has_scope(roster: &[RosterSeat], seat: &str, unit: &GroupUnitRecord) -> bool {
    unit.commander_seat.as_deref().is_some_and(|commander| {
        reports_through(roster, seat, commander) || reports_through(roster, commander, seat)
    })
}

fn reports_through<'a>(roster: &'a [RosterSeat], mut seat: &'a str, command: &str) -> bool {
    let mut seen = BTreeSet::new();
    loop {
        if seat == command {
            return true;
        }
        if !seen.insert(seat) {
            return false;
        }
        let Some(parent) = roster
            .iter()
            .find(|entry| entry.name == seat)
            .and_then(|entry| entry.reports_to.as_deref())
        else {
            return false;
        };
        seat = parent;
    }
}

fn citation(value: &str) -> Result<HandoffEvidence, Error> {
    let (group, artifact) = value
        .split_once('/')
        .ok_or_else(|| refusal("cite evidence as GROUP/ARTIFACT"))?;
    Ok(HandoffEvidence {
        group: GroupId::try_new(group).map_err(|_| refusal("invalid evidence group"))?,
        artifact: ArtifactId::try_new(artifact)
            .map_err(|_| refusal("invalid evidence artifact"))?,
    })
}

fn reviewed_revision(value: &str) -> Result<ReviewedPlatoon, Error> {
    let (unit, revision) = value
        .split_once('=')
        .ok_or_else(|| refusal("review uses UNIT=REVISION"))?;
    let revision = revision
        .parse()
        .ok()
        .filter(|revision| *revision > 0)
        .filter(|_| bounded_identifier(unit))
        .ok_or_else(|| refusal("invalid reviewed unit or revision"))?;
    Ok(ReviewedPlatoon {
        unit: unit.to_owned(),
        revision,
    })
}

fn refusal(message: &'static str) -> Error {
    Error::new(
        Kind::Refused,
        "group_handoff_refused",
        std::io::Error::other(message),
    )
}
