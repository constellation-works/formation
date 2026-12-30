//! Roster command dispatch, group and seat operations and legacy room views.

mod brief;
pub mod catalog;
mod close;
mod group;
mod handoff;
pub(crate) mod keeper;
pub(super) mod legacy;
mod lifecycle;
mod pickup;
pub mod plan;
mod predecessor;
mod rule;
pub(super) mod seat;
mod staffing;
#[cfg(test)]
mod tests;
mod unit;

use cw_base::Kind;
use formation_store::contract::roster::{GENERAL, PlatoonPlan, Rank};
use formation_store::contract::{
    GroupLifecycle, GroupPlanRecord, GroupRecord, GroupSeatState, MAX_IDENTIFIER_LEN, RequestState,
    bounded_identifier,
};
use formation_store::{GroupId, GroupTx, RosterSeat, SessionId};
use std::collections::{BTreeSet, HashSet};

use crate::Env;
use crate::app::rank;
use crate::runtime;
use crate::runtime::AuditAction;
use crate::runtime::Ctx;
use crate::runtime::RoomAccess;
use crate::runtime::presence::{SeatStatus, mailbox_statuses};

pub use brief::MAX_INPUT_BYTES;
pub use catalog::{RankDefinition, UnitDefinition};
pub use close::{
    CloseEvidenceInput, CloseEvidenceKind, CloseEvidenceReceipt, CloseEvidenceRequest,
    CloseRequest, ClosedGroup, FencePort, PlainCloseRequest, UnusedGroup, host_close_fence,
};
pub(in crate::app) use close::{DutyParticipants, duty_gaps};
pub use formation_store::contract::handoff::HandoffTarget;
pub use formation_store::contract::roster::PlatoonMode;
pub use group::{
    DeployedUnit, DeployedUnitListing, GroupListing, GroupSource, GroupStatus, GroupSummary,
    GroupUnlistedSeat, GroupView, GroupViewSeat, UnitMember,
};
pub use handoff::{HandoffRequest, HandoffSubmission, HandoffView};
pub use lifecycle::{SeatCounts, Status, Unreadable};
pub use pickup::{
    HOST_PROGRAM_PREFIX, HostOutput, HostPort, PickupOutcome, SeatPickup, StartReport, StartRequest,
};
pub use plan::{
    ExpandedPlan, ExpandedPrivate, ExpandedSeat, ExpandedUnit, PlanError, decode_plan,
    validate_plan,
};
pub(super) use rule::chain;
pub use seat::{
    AddSeatRequest, BriefSource, FieldChange, RetireSeatRequest, SeatBrief, SeatBriefLine,
    SeatDetail, SeatDutyRef, SeatHistoryView, SeatListEntry, SeatListFilter, SeatListing,
    SeatMutation, SeatRetirement, UpdateSeatRequest,
};
pub(in crate::app) use staffing::start_holds_seat;
pub use staffing::{
    ApplyRequest, DutyPin, GroupChangeReport, GroupOpening, OpenRequest, OpeningOutcome,
    PlanApplication, StaffedSeat, Staffing, UpdateChange, UpdateRequest,
};
pub use unit::company::{CompanyAction, CompanyChange, CompanyRequest};
pub(in crate::app) use unit::mode::requested_mode;
pub use unit::mode::{ModeRequest, ModeState};
pub use unit::{
    AddUnitRequest, PrivateHelperSpec, RetireUnitRequest, UnitAddOutcome, UnitAddition,
    UnitManageKind, UnitPickupRecord, UnitPrivateSummary, UnitRetirement, UnitSeatSummary,
};

/// Roster commands.
pub enum Command {
    /// Move platoons under a prepared commander.
    Company(CompanyRequest),
    /// Validate and expand a platoon plan offline without granting routes.
    CheckPlan(Vec<u8>),
    /// List platoon-command rank definitions from the shared catalog.
    ListRanks,
    /// Show one platoon-command rank definition by full rank name.
    ShowRank(String),
    /// List platoon-command unit definitions from the shared catalog.
    ListUnits,
    /// Show one platoon-command unit definition by reserved unit kind name.
    ShowUnit(String),
    /// List groups in the Formation home and legacy rooms, optionally filtered.
    ListGroups(Option<GroupStatus>),
    /// Show one group or historical room read-only without joining or writing events.
    ShowGroup,
    /// List deployed unit instances derived from the selected group's roster workspaces.
    ListDeployedUnits,
    /// Show one deployed unit instance derived from the selected group's roster workspaces.
    ShowDeployedUnit(String),
    /// Add a repository platoon or reinforce a platoon with a feature squad.
    AddUnit(AddUnitRequest),
    /// Prepare or accept a platoon handoff.
    UpdateUnit(ModeRequest),
    /// Permanently retire an active platoon or squad with confirmed pickup.
    RetireUnit(RetireUnitRequest),
    /// Open a group from a platoon plan, or resume the group its opening attempt created.
    OpenGroup(OpenRequest),
    /// Preview a full platoon plan against a group, or apply it when confirmed.
    ApplyGroupPlan(ApplyRequest),
    /// Change a group's title, or suspend or resume it.
    UpdateGroup(UpdateRequest),
    /// Save scoped evidence for closing a suspended group.
    SaveCloseEvidence(CloseEvidenceRequest),
    /// Verify and archive a suspended group.
    CloseGroup(CloseRequest),
    /// Close an unused group, or say what closing this one needs.
    CloseUnusedGroup(PlainCloseRequest),
    /// Read or file a group handoff report.
    GroupHandoff(HandoffRequest),
    /// Start, reconcile or replace planned seats through the host adapter.
    StartSeats(StartRequest),
    /// Add one individual seat with a stable seat ID to a versioned group.
    AddSeat(AddSeatRequest),
    /// List individual seats in one group or across all versioned groups.
    ListSeats(SeatListFilter),
    /// Show one seat and its live brief by exact seat ID.
    ShowSeat(String),
    /// Partially update one active seat's assignment metadata and/or filed brief.
    UpdateSeat(UpdateSeatRequest),
    /// Permanently retire one active seat.
    RetireSeat(RetireSeatRequest),
}

/// A successful roster command.
pub enum Outcome {
    /// Committed command tree revision.
    Company(CompanyChange),
    /// Expanded, validated platoon plan.
    Plan(ExpandedPlan),
    /// Every rank definition in hierarchy order.
    Ranks(&'static [RankDefinition]),
    /// One rank definition.
    Rank(&'static RankDefinition),
    /// Every unit kind definition from echelon 5 to echelon 1.
    Units(&'static [UnitDefinition]),
    /// One unit kind definition.
    Unit(&'static UnitDefinition),
    /// Groups across the Formation home and legacy rooms.
    Groups(GroupListing),
    /// Read-only view of one group or historical room.
    Group(Box<GroupView>),
    /// Deployed unit instances for one selected group.
    DeployedUnits(DeployedUnitListing),
    /// One deployed unit instance from a selected group.
    DeployedUnit(Box<DeployedUnit>),
    /// A repository platoon or feature squad added or replayed in a versioned group.
    UnitAdded(Box<UnitAddition>),
    /// Durable mode checkpoint.
    UnitUpdated(Box<ModeState>),
    /// A platoon or squad permanently retired with confirmed pickup.
    UnitRetired(Box<UnitRetirement>),
    /// A group opened or resumed from its opening attempt.
    Opened(Box<GroupOpening>),
    /// A previewed or applied platoon plan.
    PlanApplied(Box<PlanApplication>),
    /// A committed title or lifecycle change.
    GroupChanged(GroupChangeReport),
    /// Evidence saved for the specified suspended revision.
    CloseEvidenceSaved(CloseEvidenceReceipt),
    /// The single final archive of a versioned group.
    GroupClosed(ClosedGroup),
    /// An unused group that a confirmation closes.
    GroupUnused(UnusedGroup),
    /// Scope-checked live or archived handoff document.
    GroupHandoff(Box<HandoffView>),
    /// Seats started, reconciled or replaced through the host adapter.
    Started(Box<StartReport>),
    /// Individual seats matching a roster list query.
    SeatListed(SeatListing),
    /// One seat and its live brief.
    SeatShown(Box<SeatDetail>),
    /// One added or updated seat.
    SeatMutated(Box<SeatMutation>),
    /// One permanently retired seat.
    SeatRetired(SeatRetirement),
}

/// Applied seat with its current mailbox state.
#[derive(serde::Serialize)]
pub struct ViewSeat {
    /// Seat name.
    pub name: String,
    /// Rank.
    pub role: String,
    /// Primary workspace.
    pub workspace: Option<String>,
    /// Ordered, deduplicated workspaces assigned to the seat.
    pub workspaces: Vec<String>,
    /// Reporting parent.
    pub reports_to: Option<String>,
    /// Model.
    pub model: Option<String>,
    /// Effort.
    pub effort: Option<String>,
    /// Record.
    pub record: Option<String>,
    /// Joined state, if joined.
    pub live: Option<SeatStatus>,
}

/// A read-only roster and its joined seats.
#[derive(serde::Serialize)]
pub struct View {
    /// Room name or path.
    pub room: String,
    /// Lifecycle status.
    pub status: Status,
    /// Close timestamp, if closed.
    pub closed_at: Option<String>,
    /// Closing seat, if closed.
    pub closed_by: Option<String>,
    /// Application timestamp.
    pub applied_at: Option<String>,
    /// Applying seat, when known.
    pub applied_by: Option<String>,
    /// Whether a roster exists.
    pub roster_applied: bool,
    /// Planned seats.
    pub seats: Vec<ViewSeat>,
    /// Joined seats absent from the roster.
    pub not_on_roster: Vec<SeatStatus>,
}

/// The command surface refusing a new assignment; each keeps its own wording.
#[derive(Clone, Copy)]
enum AssignableKind {
    Seat,
    Unit,
    Staffing,
}

/// Refusals shared by roster commands.
#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{1}")]
    Usage(&'static str, String),
    #[error("{1}")]
    Refused(&'static str, String),
    #[error("group `{0}` not found")]
    GroupNotFound(String),
    #[error("group `{0}` has an unreadable staffing plan: {1}")]
    CorruptPlan(String, String),
}

impl From<Failure> for cw_base::Error {
    fn from(error: Failure) -> Self {
        let (kind, code) = match &error {
            Failure::Usage(code, _) => (Kind::Usage, *code),
            Failure::Refused(code, _) => (Kind::Refused, *code),
            Failure::GroupNotFound(_) => (Kind::NotFound, "group_not_found"),
            Failure::CorruptPlan(..) => (Kind::Corrupt, "group_corrupt"),
        };
        Self::new(kind, code, error)
    }
}

/// Values still needing the live authority lines are completed above both readers.
pub(super) enum Dispatch {
    Ready(Outcome),
    Show(String),
    Changed(Box<seat::Change>),
}

/// Live lines supplied by the caller from the same snapshot as the brief.
pub(super) struct Authority {
    pub settles: String,
    pub rule_count: usize,
}

pub(super) struct Roster;

impl Roster {
    pub(super) fn room_access(cmd: &Command) -> RoomAccess<'_> {
        match cmd {
            Command::CheckPlan(_)
            | Command::ListRanks
            | Command::ShowRank(_)
            | Command::ListUnits
            | Command::ShowUnit(_)
            | Command::ListGroups(_)
            | Command::ShowGroup
            | Command::ListDeployedUnits
            | Command::ShowDeployedUnit(_)
            | Command::Company(_)
            | Command::AddUnit(_)
            | Command::UpdateUnit(_)
            | Command::RetireUnit(_)
            | Command::OpenGroup(_)
            | Command::ApplyGroupPlan(_)
            | Command::SaveCloseEvidence(_)
            | Command::CloseGroup(_)
            | Command::CloseUnusedGroup(_)
            | Command::GroupHandoff(_)
            | Command::UpdateGroup(_)
            | Command::StartSeats(_)
            | Command::AddSeat(_)
            | Command::ListSeats(_)
            | Command::ShowSeat(_)
            | Command::UpdateSeat(_)
            | Command::RetireSeat(_) => RoomAccess::None,
        }
    }

    pub(super) fn audit(cmd: &Command) -> Option<AuditAction> {
        match cmd {
            Command::CheckPlan(_)
            | Command::ListRanks
            | Command::ShowRank(_)
            | Command::ListUnits
            | Command::ShowUnit(_)
            | Command::ListGroups(_)
            | Command::ShowGroup
            | Command::ListDeployedUnits
            | Command::ShowDeployedUnit(_)
            | Command::Company(_)
            | Command::AddUnit(_)
            | Command::UpdateUnit(_)
            | Command::RetireUnit(_)
            | Command::OpenGroup(_)
            | Command::ApplyGroupPlan(_)
            | Command::SaveCloseEvidence(_)
            | Command::CloseGroup(_)
            | Command::CloseUnusedGroup(_)
            | Command::GroupHandoff(_)
            | Command::UpdateGroup(_)
            | Command::StartSeats(_)
            | Command::AddSeat(_)
            | Command::ListSeats(_)
            | Command::ShowSeat(_)
            | Command::UpdateSeat(_)
            | Command::RetireSeat(_) => None,
        }
    }

    pub(super) fn dispatch(ctx: &Ctx<'_>, cmd: Command) -> Result<Dispatch, cw_base::Error> {
        match cmd {
            Command::CheckPlan(bytes) => check_plan(&bytes).map(Outcome::Plan),
            Command::ListRanks => Ok(Outcome::Ranks(rank::list())),
            Command::ShowRank(name) => rank::show(&name).map(Outcome::Rank),
            Command::ListUnits => Ok(Outcome::Units(catalog::units())),
            Command::ShowUnit(name) => show_unit(&name).map(Outcome::Unit),
            Command::ListGroups(status) => group::list(ctx, status).map(Outcome::Groups),
            Command::SaveCloseEvidence(request) => {
                close::save_evidence(ctx, request).map(Outcome::CloseEvidenceSaved)
            }
            Command::CloseGroup(request) => close::run(ctx, request).map(Outcome::GroupClosed),
            Command::CloseUnusedGroup(request) => close::unused::run(ctx, &request),
            Command::GroupHandoff(request) => handoff::run(ctx, request)
                .map(Box::new)
                .map(Outcome::GroupHandoff),
            Command::ShowGroup => group::show(ctx).map(|view| Outcome::Group(Box::new(view))),
            Command::ListDeployedUnits => {
                group::list_deployed_units(ctx).map(Outcome::DeployedUnits)
            }
            Command::ShowDeployedUnit(name) => group::show_deployed_unit(ctx, &name)
                .map(|unit| Outcome::DeployedUnit(Box::new(unit))),
            Command::Company(request) => unit::company::change(ctx, request).map(Outcome::Company),
            Command::UpdateUnit(request) => {
                unit::mode::update(ctx, request).map(|state| Outcome::UnitUpdated(Box::new(state)))
            }
            Command::AddUnit(request) => {
                unit::add(ctx, request).map(|added| Outcome::UnitAdded(Box::new(added)))
            }
            Command::RetireUnit(request) => {
                unit::retire(ctx, request).map(|retired| Outcome::UnitRetired(Box::new(retired)))
            }
            Command::OpenGroup(request) => {
                staffing::open(ctx, request).map(|opening| Outcome::Opened(Box::new(opening)))
            }
            Command::ApplyGroupPlan(request) => staffing::apply(ctx, request)
                .map(|application| Outcome::PlanApplied(Box::new(application))),
            Command::UpdateGroup(request) => {
                staffing::update(ctx, request).map(Outcome::GroupChanged)
            }
            Command::StartSeats(request) => {
                pickup::start(ctx, request).map(|report| Outcome::Started(Box::new(report)))
            }
            Command::AddSeat(request) => {
                return seat::add(ctx, request).map(Box::new).map(Dispatch::Changed);
            }
            Command::ListSeats(filter) => seat::list(ctx, filter).map(Outcome::SeatListed),
            Command::ShowSeat(id) => {
                return Ok(Dispatch::Show(id));
            }
            Command::UpdateSeat(request) => {
                return seat::update(ctx, request)
                    .map(Box::new)
                    .map(Dispatch::Changed);
            }
            Command::RetireSeat(request) => seat::retire(ctx, request).map(Outcome::SeatRetired),
        }
        .map(Dispatch::Ready)
    }
}

/// Run through the shared execution boundary.
pub fn exec<R>(
    env: &Env,
    cmd: Command,
    finish: impl FnOnce(Result<Outcome, cw_base::Error>) -> R,
) -> R {
    runtime::exec::<Roster, R>(env, cmd, finish)
}

fn check_plan(bytes: &[u8]) -> Result<ExpandedPlan, cw_base::Error> {
    let plan = plan::decode_plan(bytes).map_err(plan_error)?;
    plan::validate_plan(&plan).map_err(plan_error)
}

fn decode_stored_plan(stored: Option<GroupPlanRecord>) -> Result<Option<PlatoonPlan>, PlanError> {
    stored
        .map(|record| plan::decode_plan(record.plan.as_bytes()))
        .transpose()
}

fn expand_stored_plan(stored: Option<GroupPlanRecord>) -> Result<Option<ExpandedPlan>, PlanError> {
    decode_stored_plan(stored)?
        .as_ref()
        .map(plan::validate_plan)
        .transpose()
}

fn plan_error(error: PlanError) -> cw_base::Error {
    cw_base::Error::new(Kind::Usage, error.code(), error)
}

fn show_unit(name: &str) -> Result<&'static UnitDefinition, cw_base::Error> {
    catalog::unit(name).ok_or_else(|| {
        cw_base::Error::new(
            Kind::Usage,
            "unknown_unit",
            std::io::Error::other(format!(
                "unknown unit {name:?}; expected one of: {}",
                catalog::unit_names_list()
            )),
        )
    })
}

pub(crate) fn view_snapshot(
    snapshot: &formation_store::Snapshot,
    room: &str,
    now: i64,
) -> Result<View, cw_base::Error> {
    let roster = snapshot.roster().seats()?;
    let stamp = snapshot.roster().application()?;
    let closure = snapshot.closure()?;
    let status = Status::from_closed(closure.is_some());
    let mut live = mailbox_statuses(snapshot.seats().mailboxes()?, now);
    live.retain(|seat| seat.name != formation_store::contract::ADMIRAL);
    if status == Status::Closed {
        for seat in &mut live {
            seat.held = Some(false);
        }
    }
    let roster_applied = !roster.is_empty() || stamp.is_some();
    let seats = roster
        .into_iter()
        .map(|seat| {
            let workspaces = seat.assigned_workspaces();
            let state = live
                .iter()
                .position(|item| item.name == seat.name)
                .map(|index| live.remove(index));
            ViewSeat {
                name: seat.name,
                role: seat.role,
                workspace: seat.workspace,
                workspaces,
                reports_to: seat.reports_to,
                model: seat.model,
                effort: seat.effort,
                record: seat.record,
                live: state,
            }
        })
        .collect();
    let (applied_at, applied_by) = match stamp {
        Some((at, by)) => (formation_store::contract::rfc3339(at), by),
        None => (None, None),
    };
    let (closed_at, closed_by) = lifecycle::closure_fields(closure);
    Ok(View {
        room: room.to_owned(),
        status,
        closed_at,
        closed_by,
        applied_at,
        applied_by,
        roster_applied,
        seats,
        not_on_roster: live,
    })
}

fn check_not_closed(record: &GroupRecord) -> Result<(), cw_base::Error> {
    if matches!(record.lifecycle, GroupLifecycle::Closed(_)) {
        return Err(
            Failure::Refused("group_state", format!("group `{}` is closed", record.id)).into(),
        );
    }
    Ok(())
}

fn check_assignable(record: &GroupRecord, kind: AssignableKind) -> Result<(), cw_base::Error> {
    let id = &record.id;
    let message = match (&record.lifecycle, kind) {
        (GroupLifecycle::Active, _) => return Ok(()),
        (GroupLifecycle::Suspended(_), AssignableKind::Seat) => {
            format!("group `{id}` is suspended and takes no new assignments")
        }
        (GroupLifecycle::Suspended(_), AssignableKind::Unit) => {
            format!("group `{id}` is suspended and takes no new unit assignments")
        }
        (GroupLifecycle::Suspended(_), AssignableKind::Staffing) => format!(
            "group {id} is suspended and takes no new assignments; resume it with \
             `formation group update {id} --resume --revision {}`",
            record.revision
        ),
        (GroupLifecycle::Closed(_), AssignableKind::Seat | AssignableKind::Unit) => {
            return check_not_closed(record);
        }
        (GroupLifecycle::Closed(_), AssignableKind::Staffing) => format!("group {id} is closed"),
    };
    Err(Failure::Refused("group_state", message).into())
}

/// Authorize structural writes to a group's membership or units.
///
/// Only the general (no agent session) or a verified session holding a seat whose stored roster
/// rank is `colonel` may make them; authority is never inferred from a seat's name. `rule` states
/// that limit in the calling surface's words.
fn authorize_structural(
    session: Option<&SessionId>,
    route: impl FnOnce(&SessionId) -> Result<Option<GroupSeatState>, cw_base::Error>,
    group_id: &GroupId,
    roster: &[RosterSeat],
    rule: &str,
) -> Result<String, cw_base::Error> {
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
    let is_colonel = bound.group_id == *group_id
        && roster
            .iter()
            .any(|entry| entry.name == bound.name && entry.role == Rank::Colonel.as_str());
    if is_colonel {
        return Ok(bound.name);
    }
    Err(Failure::Refused(
        "colonel_required",
        format!(
            "this session holds seat `{}` in group `{}`; {rule} in group `{group_id}`",
            bound.name, bound.group_id
        ),
    )
    .into())
}

/// List what still ties a seat outside the roster to the group.
pub(super) fn seat_obligations(
    group: &GroupTx<'_>,
    seat: &str,
    now: i64,
) -> Result<Vec<String>, cw_base::Error> {
    occupied_obligations(
        group,
        &group.roster().seats()?,
        seat,
        &HashSet::new(),
        &retired_set_tx(group)?,
        now,
    )
}

/// List what still ties `seat` to the group. `retiring_seats` leave in the same change, so their
/// reporting lines do not count.
fn occupied_obligations(
    group: &GroupTx<'_>,
    roster: &[RosterSeat],
    seat: &str,
    retiring_seats: &HashSet<&str>,
    retired: &BTreeSet<String>,
    now: i64,
) -> Result<Vec<String>, cw_base::Error> {
    let mut blockers = Vec::new();

    let active_reports: Vec<&str> = roster
        .iter()
        .filter(|entry| {
            entry.name != seat
                && entry.reports_to.as_deref() == Some(seat)
                && !retired.contains(&entry.name)
                && !retiring_seats.contains(entry.name.as_str())
        })
        .map(|entry| entry.name.as_str())
        .collect();
    if !active_reports.is_empty() {
        blockers.push(format!(
            "active direct reports: {}",
            active_reports.join(", ")
        ));
    }

    let open_requests: Vec<String> = group
        .requests()
        .list()?
        .into_iter()
        .filter(|req| match &req.state {
            RequestState::Open { holder } => holder.as_deref() == Some(seat) || req.asker == seat,
            RequestState::Settled(_) => false,
        })
        .map(|req| req.id)
        .collect();
    if !open_requests.is_empty() {
        blockers.push(format!("open requests: {}", open_requests.join(", ")));
    }

    let watches: Vec<String> = group
        .watch()
        .list()?
        .into_iter()
        .filter(|watch| watch.recipient == seat)
        .map(|watch| watch.name)
        .collect();
    if !watches.is_empty() {
        blockers.push(format!("watches targeting seat: {}", watches.join(", ")));
    }

    let lease = group.watch().readers(now)?;
    // The seat's own waiting hook reads only while no other reader does. It ends when the seat
    // leaves, and nobody can stop it by hand in an idle chat, so it holds nothing up.
    if let Some(reader) = lease.reader.as_ref()
        && reader.seat == seat
        && reader.expires_at > now
        && !group.hook_waiter().is_waiter(seat, reader.pid, now)?
    {
        blockers.push("active watch reader lease".to_owned());
    }
    if lease
        .standbys
        .iter()
        .any(|standby| standby.seat == seat && standby.expires_at > now)
    {
        blockers.push("active watch standby lease".to_owned());
    }

    Ok(blockers)
}

fn retire_seat_tx(
    group: &GroupTx<'_>,
    seat: &str,
    state: Option<GroupSeatState>,
    at: i64,
) -> Result<(GroupSeatState, bool), cw_base::Error> {
    let (retired, session_released) = match state {
        Some(state) => (
            group.seats().retire(seat, state.generation, at)?,
            state.session_id.is_some(),
        ),
        None => (group.seats().retire_planned(seat, at)?, false),
    };
    clear_retired_start_tx(group, seat)?;
    Ok((retired, session_released))
}

fn clear_retired_start_tx(group: &GroupTx<'_>, seat: &str) -> Result<(), cw_base::Error> {
    let seats = [seat.to_owned()];
    group.drop_planned_starts(&seats)?;
    group.invalidate_start_assignments(&seats)
}

fn retired_set_tx(group: &GroupTx<'_>) -> Result<BTreeSet<String>, cw_base::Error> {
    retired_among_tx(group, &group.seats().all_names()?)
}

/// [`retired_set_tx`] for a caller that already holds every seat name of the group.
fn retired_among_tx<'a>(
    group: &GroupTx<'_>,
    all_names: impl IntoIterator<Item = &'a String>,
) -> Result<BTreeSet<String>, cw_base::Error> {
    let active: HashSet<String> = group.seats().all_active_names()?.into_iter().collect();
    Ok(all_names
        .into_iter()
        .filter(|name| !active.contains(*name))
        .cloned()
        .collect())
}

/// `reserved` completes the refusal of a unit kind name used as a unit ID.
fn validate_unit_id(unit: &str, reserved: &str) -> Result<(), cw_base::Error> {
    if catalog::is_reserved_id(unit) {
        return Err(Failure::Usage(
            "reserved_id",
            format!("unit ID `{unit}` is reserved {reserved}"),
        )
        .into());
    }
    validate_identifier(unit, "unit ID")
}

/// `example` is the stable instance ID suggested in place of a reserved one.
fn validate_seat_id(seat: &str, example: &str) -> Result<(), cw_base::Error> {
    if seat == Rank::Private.as_str() {
        return Err(private_no_seat().into());
    }
    if catalog::is_reserved_id(seat) || Rank::from_wire(seat).is_some() {
        return Err(Failure::Usage(
            "reserved_id",
            format!("seat ID `{seat}` is reserved; use a stable instance ID such as `{example}`"),
        )
        .into());
    }
    validate_identifier(seat, "seat ID")
}

fn validate_identifier(value: &str, subject: &str) -> Result<(), cw_base::Error> {
    if !bounded_identifier(value) {
        return Err(Failure::Usage(
            "invalid_identifier",
            format!(
                "invalid {subject} {value:?} (use 1-{MAX_IDENTIFIER_LEN} ASCII letters, digits, \
                 hyphens or underscores)"
            ),
        )
        .into());
    }
    Ok(())
}

fn private_no_seat() -> Failure {
    Failure::Refused(
        "private_no_seat",
        "private subagents hold no Formation seat, mailbox, grant or independent assignment"
            .to_owned(),
    )
}

fn validate_optional_text(value: Option<&str>, field: &str) -> Result<(), cw_base::Error> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(Failure::Usage(
            "invalid_text",
            format!("field `{field}` must be non-empty single-line text"),
        )
        .into());
    }
    Ok(())
}
