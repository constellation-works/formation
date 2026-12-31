//! Group lifecycle, staffing, host pickup, handoff, close and read-only views.

mod close;
mod handoff;
mod pickup;
mod predecessor;
mod read;
mod staffing;
#[cfg(test)]
mod tests;

use cw_base::Error;

use crate::Env;
use crate::app::platoon::plan;
use crate::app::roster::plan_error;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use crate::app::platoon::plan::ExpandedPlan;
pub use crate::app::roster::{
    DutyPin, GroupSource, GroupStatus, GroupUnlistedSeat, GroupView, GroupViewSeat, SeatCounts,
    Unreadable,
};
pub use close::{
    CloseEvidenceInput, CloseEvidenceKind, CloseEvidenceReceipt, CloseEvidenceRequest,
    CloseRequest, ClosedGroup, FencePort, PlainCloseRequest, UnusedGroup, host_close_fence,
};
pub(in crate::app) use close::{DutyParticipants, duty_gaps};
pub use formation_store::contract::handoff::HandoffTarget;
pub use handoff::{HandoffRequest, HandoffSubmission, HandoffView};
pub use pickup::{
    HOST_PROGRAM_PREFIX, HostOutput, HostPort, PickupOutcome, SeatPickup, StartReport, StartRequest,
};
pub use read::{GroupListing, GroupSummary};
pub use staffing::{
    ApplyRequest, GroupChangeReport, GroupOpening, OpenRequest, OpeningOutcome, PlanApplication,
    StaffedSeat, Staffing, UpdateChange, UpdateRequest,
};

/// Group commands.
pub enum Command {
    /// Validate and expand a platoon plan offline without granting routes.
    CheckPlan(Vec<u8>),
    /// List groups in the Formation home and legacy rooms, optionally filtered.
    ListGroups(Option<GroupStatus>),
    /// Show one group or historical room read-only without joining or writing events.
    ShowGroup,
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
}

/// A successful group command.
pub enum Outcome {
    /// Expanded, validated platoon plan.
    Plan(ExpandedPlan),
    /// Groups across the Formation home and legacy rooms.
    Groups(GroupListing),
    /// Read-only view of one group or historical room.
    Group(Box<GroupView>),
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
}

struct Group;

impl App for Group {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::None
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match cmd {
            Command::CheckPlan(bytes) => check_plan(&bytes).map(Outcome::Plan),
            Command::ListGroups(status) => read::list(ctx, status).map(Outcome::Groups),
            Command::ShowGroup => read::show(ctx).map(|view| Outcome::Group(Box::new(view))),
            Command::OpenGroup(request) => {
                staffing::open(ctx, request).map(|opening| Outcome::Opened(Box::new(opening)))
            }
            Command::ApplyGroupPlan(request) => staffing::apply(ctx, request)
                .map(|application| Outcome::PlanApplied(Box::new(application))),
            Command::UpdateGroup(request) => {
                staffing::update(ctx, request).map(Outcome::GroupChanged)
            }
            Command::SaveCloseEvidence(request) => {
                close::save_evidence(ctx, request).map(Outcome::CloseEvidenceSaved)
            }
            Command::CloseGroup(request) => close::run(ctx, request).map(Outcome::GroupClosed),
            Command::CloseUnusedGroup(request) => close::unused::run(ctx, &request),
            Command::GroupHandoff(request) => handoff::run(ctx, request)
                .map(Box::new)
                .map(Outcome::GroupHandoff),
            Command::StartSeats(request) => {
                pickup::start(ctx, request).map(|report| Outcome::Started(Box::new(report)))
            }
        }
    }
}

/// Run a group command through the shared execution boundary.
pub fn exec<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<Group, R>(env, cmd, finish)
}

fn check_plan(bytes: &[u8]) -> Result<ExpandedPlan, Error> {
    let plan = plan::decode_plan(bytes).map_err(plan_error)?;
    plan::validate_plan(&plan).map_err(plan_error)
}
