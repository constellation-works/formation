//! List, show and record procedure duties by name. Reads never write; a write resolves the
//! named duty against the current plan, then records through the exact-target checks.

use cw_base::{Error, Kind};
use formation_store::contract::{
    AuditInput, ProcedureAttemptRecord, ProcedureAttemptStatus as Status, ProcedurePhase as Phase,
    ProcedurePhaseState as State, rfc3339,
};
use formation_store::{ProcedureRead, RosterSeat};
use serde::Serialize;

use super::record::{Unregistered, record};
use super::{Evidence, Obligation, ReaderRegistry, Submission, Summary, Target, item, resolve};
use crate::Env;
use crate::composition::Caller;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

/// Filters for `list`. Each one narrows; none is applied unless given.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// Only this rostered seat.
    pub seat: Option<String>,
    /// Only this phase.
    pub phase: Option<Phase>,
    /// Only duties scoped to this workspace.
    pub workspace: Option<String>,
    /// Include each duty's attempts.
    pub history: bool,
}

/// The duty a write names. The occupant and step revision come from the current plan.
#[derive(Clone, Debug)]
pub struct Selector {
    /// Claimant seat. Defaults to the caller's own seat.
    pub seat: Option<String>,
    /// Phase, needed only when both open phases list the step.
    pub phase: Option<Phase>,
    /// Workspace, needed only when the step is listed for several.
    pub workspace: Option<String>,
    /// Stable step name.
    pub step_id: String,
}

/// What the caller asserts. None of these asserts verification directly.
#[derive(Clone, Debug)]
pub enum Request {
    /// The claimant's own report with an evidence reference.
    Report(String),
    /// A different joined seat's review of a named source revision.
    Review {
        /// Reviewed source.
        target: String,
        /// Reviewed version.
        revision: String,
        /// Review receipt.
        evidence_ref: String,
        /// The complete scoped read observed an empty set.
        empty: bool,
    },
    /// Ask the runtime's registered reader for the step.
    Read,
    /// The claimant cannot proceed.
    Block(String),
    /// The claimant's explicit exception. Never satisfies the duty.
    Waive(String),
}

/// Procedure commands.
pub enum Command {
    /// Duties across the roster.
    List(Query),
    /// One seat's phases, optionally with every attempt the seat has recorded.
    Show {
        /// Rostered seat.
        seat: String,
        /// Include history across occupants.
        history: bool,
    },
    /// Record one attempt.
    Submit(Selector, Request),
}

/// One stored attempt as commands print it, with an RFC 3339 time.
#[derive(Clone, Debug, Serialize)]
pub struct Attempt {
    /// Room-wide sequence.
    pub seq: i64,
    /// Claimant seat.
    pub seat: String,
    /// Occupant the attempt belongs to.
    pub incarnation: i64,
    /// Phase.
    pub phase: Phase,
    /// Assigned workspace, or null for seat scope.
    pub workspace: Option<String>,
    /// Stable step name.
    pub step_id: String,
    /// Step definition the attempt was bound to.
    pub step_revision: String,
    /// One-based retry number for this duty.
    pub attempt: i64,
    /// Recorded outcome.
    pub status: Status,
    /// Seat that recorded it.
    pub actor: String,
    /// Registered reader, for a reader observation.
    pub reader: Option<String>,
    /// Reviewing seat, for a peer review.
    pub reviewer: Option<String>,
    /// Observed or reviewed source.
    pub observed_target: Option<String>,
    /// Observed or reviewed version.
    pub observed_revision: Option<String>,
    /// Evidence receipt.
    pub evidence_ref: Option<String>,
    /// Reason or note.
    pub reason: Option<String>,
    /// When it was recorded.
    pub recorded_at: Option<String>,
}

impl From<ProcedureAttemptRecord> for Attempt {
    fn from(row: ProcedureAttemptRecord) -> Self {
        Self {
            seq: row.seq,
            seat: row.seat,
            incarnation: row.incarnation,
            phase: row.phase,
            workspace: row.workspace,
            step_id: row.step_id,
            step_revision: row.step_revision,
            attempt: row.attempt,
            status: row.status,
            actor: row.actor,
            reader: row.reader,
            reviewer: row.reviewer,
            observed_target: row.observed_target,
            observed_revision: row.observed_revision,
            evidence_ref: row.evidence_ref,
            reason: row.reason,
            recorded_at: rfc3339(row.recorded_at),
        }
    }
}

/// One duty in `list`.
#[derive(Clone, Debug, Serialize)]
pub struct Row {
    /// Roster name.
    pub seat: String,
    /// Current occupant, absent when the seat never joined.
    pub incarnation: Option<i64>,
    /// Startup gate.
    pub readiness: &'static str,
    /// Phase.
    pub phase: Phase,
    /// Phase state.
    pub phase_state: State,
    /// `SEAT/STEP`, `SEAT/WORKSPACE/STEP` or `SEAT/@missing-workspace/STEP`.
    pub item: String,
    /// Requirement and latest result.
    #[serde(flatten)]
    pub obligation: Obligation,
    /// Whether the latest result meets this duty's requirement.
    pub satisfied: bool,
    /// Attempts for this duty, or null without `--history`.
    pub attempts: Option<Vec<Attempt>>,
}

/// One seat's procedures.
#[derive(Clone, Debug, Serialize)]
pub struct Detail {
    /// Room name or path.
    pub room: String,
    /// Phases and readiness.
    #[serde(flatten)]
    pub summary: Summary,
    /// Every attempt across occupants, or null without `--history`.
    pub attempts: Option<Vec<Attempt>>,
}

/// One recorded attempt and the duty it names.
#[derive(Clone, Debug, Serialize)]
pub struct Recorded {
    /// Room name or path.
    pub room: String,
    /// `SEAT/STEP` or `SEAT/WORKSPACE/STEP`.
    pub item: String,
    /// Whether this attempt meets the duty's requirement.
    pub satisfied: bool,
    /// Stored attempt.
    #[serde(flatten)]
    pub attempt: Attempt,
}

/// A successful procedure command.
pub enum Outcome {
    /// Matching duties.
    Listed(Vec<Row>),
    /// One seat.
    Shown(Box<Detail>),
    /// One attempt.
    Recorded(Box<Recorded>),
}

struct Procedure<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Procedure<'a> {
    type Command = (Command, &'a dyn ReaderRegistry);

    type Outcome = Outcome;

    fn room_access((cmd, _): &Self::Command) -> RoomAccess<'_> {
        match cmd {
            Command::List(_) | Command::Show { .. } => RoomAccess::OptionalMember,
            Command::Submit(..) => RoomAccess::ExistingSession,
        }
    }

    fn audit((cmd, _): &Self::Command) -> Option<AuditAction> {
        match cmd {
            Command::List(_) | Command::Show { .. } => None,
            Command::Submit(..) => Some(AuditAction::new(
                "procedure record",
                [("evidence", AuditInput::Redacted)],
            )),
        }
    }

    fn run(ctx: &Ctx<'_>, (cmd, registry): Self::Command) -> Result<Outcome, Error> {
        let mail = ctx.mail()?;
        match cmd {
            Command::List(query) => {
                let snapshot = mail.store.read_strict()?;
                list(&snapshot.procedures(), &snapshot.roster().seats()?, &query)
                    .map(Outcome::Listed)
            }
            Command::Show { seat, history } => {
                let snapshot = mail.store.read_strict()?;
                let read = snapshot.procedures();
                let roster = snapshot.roster().seats()?;
                let summary = resolve(&read, rostered(&roster, &seat)?)?;
                let attempts = history
                    .then(|| read.all_attempts_for_seat(&seat))
                    .transpose()?
                    .map(|rows| rows.into_iter().map(Attempt::from).collect());
                Ok(Outcome::Shown(Box::new(Detail {
                    room: mail.room.clone(),
                    summary,
                    attempts,
                })))
            }
            Command::Submit(selector, request) => {
                let Caller::Session(session) = &mail.caller else {
                    return Err(refused(
                        "procedure evidence requires a bound session: run it from the \
                         joined seat's chat",
                    ));
                };
                let (target, evidence) = {
                    let snapshot = mail.store.read_strict()?;
                    if snapshot.closure()?.is_some() {
                        return Err(Error::new(
                            Kind::Refused,
                            "room_closed",
                            std::io::Error::other(format!(
                                "room {} is closed; its procedures are pinned",
                                mail.room
                            )),
                        ));
                    }
                    let caller = snapshot.seats().by_session(session)?.ok_or_else(|| {
                        refused("join the room from this session first (formation mail join)")
                    })?;
                    let roster = snapshot.roster().seats()?;
                    let target = select(&snapshot.procedures(), &roster, &caller, &selector)?;
                    (target, evidence(request))
                };
                let name = item(&target.seat, target.workspace.as_deref(), &target.step_id);
                let attempt = record(
                    &mail.store,
                    &mail.room,
                    session,
                    Submission { target, evidence },
                    registry,
                    ctx.clock,
                )?;
                let snapshot = mail.store.read_strict()?;
                let roster = snapshot.roster().seats()?;
                let satisfied = resolve(&snapshot.procedures(), rostered(&roster, &attempt.seat)?)
                    .map(|plan| {
                        phase(&plan, attempt.phase).obligations.iter().any(|row| {
                            row.workspace == attempt.workspace
                                && row.step_id == attempt.step_id
                                && row.step_revision == attempt.step_revision
                                && row.satisfied()
                        })
                    })?;
                Ok(Outcome::Recorded(Box::new(Recorded {
                    room: mail.room.clone(),
                    item: name,
                    satisfied,
                    attempt: attempt.into(),
                })))
            }
        }
    }
}

/// Run a procedure command. This build registers no independent readers, so a read is
/// refused until the runtime supplies one.
pub fn run<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    run_with(env, cmd, &Unregistered, finish)
}

/// Run with an explicit reader registry.
pub fn run_with<R>(
    env: &Env,
    cmd: Command,
    registry: &dyn ReaderRegistry,
    finish: impl FnOnce(Result<Outcome, Error>) -> R,
) -> R {
    runtime::exec::<Procedure<'_>, R>(env, (cmd, registry), finish)
}

fn refused(message: &str) -> Error {
    Error::new(
        Kind::Refused,
        "procedure_refused",
        std::io::Error::other(message.to_owned()),
    )
}

fn unknown(seat: &str) -> Error {
    Error::new(
        Kind::Usage,
        "unknown_seat",
        std::io::Error::other(format!(
            "seat `{seat}` is not on the roster; see `formation roster show`"
        )),
    )
}

fn rostered<'r>(roster: &'r [RosterSeat], seat: &str) -> Result<&'r RosterSeat, Error> {
    roster
        .iter()
        .find(|row| row.name == seat)
        .ok_or_else(|| unknown(seat))
}

fn phase(plan: &Summary, phase: Phase) -> &super::Progress {
    match phase {
        Phase::Start => &plan.start,
        Phase::Close => &plan.close,
    }
}

fn list(read: &ProcedureRead<'_>, roster: &[RosterSeat], query: &Query) -> Result<Vec<Row>, Error> {
    if let Some(seat) = &query.seat {
        rostered(roster, seat)?;
    }
    let mut rows = Vec::new();
    for seat in roster
        .iter()
        .filter(|seat| query.seat.as_ref().is_none_or(|name| *name == seat.name))
    {
        let plan = resolve(read, seat)?;
        for kind in [Phase::Start, Phase::Close] {
            if query.phase.is_some_and(|wanted| wanted != kind) {
                continue;
            }
            let progress = phase(&plan, kind);
            let attempts = match (query.history, plan.incarnation) {
                (true, Some(id)) => read.attempts(&seat.name, id, kind)?,
                _ => Vec::new(),
            };
            for obligation in &progress.obligations {
                if query
                    .workspace
                    .as_ref()
                    .is_some_and(|name| obligation.workspace.as_ref() != Some(name))
                {
                    continue;
                }
                let history = query.history.then(|| {
                    attempts
                        .iter()
                        .filter(|row| {
                            !obligation.missing_assignment
                                && row.workspace == obligation.workspace
                                && row.step_id == obligation.step_id
                                && row.step_revision == obligation.step_revision
                        })
                        .cloned()
                        .map(Attempt::from)
                        .collect()
                });
                rows.push(Row {
                    seat: plan.seat.clone(),
                    incarnation: plan.incarnation,
                    readiness: plan.readiness,
                    phase: kind,
                    phase_state: progress.state,
                    item: super::obligation_item(
                        &plan.seat,
                        obligation.workspace.as_deref(),
                        &obligation.step_id,
                        obligation.missing_assignment,
                    ),
                    obligation: obligation.clone(),
                    satisfied: obligation.satisfied(),
                    attempts: history,
                });
            }
        }
    }
    Ok(rows)
}

fn select(
    read: &ProcedureRead<'_>,
    roster: &[RosterSeat],
    caller: &str,
    selector: &Selector,
) -> Result<Target, Error> {
    let seat = selector.seat.as_deref().unwrap_or(caller);
    let plan = resolve(read, rostered(roster, seat)?)?;
    let Some(incarnation) = plan.incarnation else {
        return Err(refused(&format!(
            "seat `{seat}` has not joined, so it has no open procedure"
        )));
    };
    let mut found = Vec::new();
    for kind in [Phase::Start, Phase::Close] {
        let progress = phase(&plan, kind);
        if selector.phase.is_some_and(|wanted| wanted != kind)
            || !progress.started
            || progress.pinned
        {
            continue;
        }
        for row in &progress.obligations {
            if row.step_id == selector.step_id
                && !row.missing_assignment
                && selector
                    .workspace
                    .as_ref()
                    .is_none_or(|name| row.workspace.as_ref() == Some(name))
            {
                found.push((kind, row));
            }
        }
    }
    match found.as_slice() {
        [(kind, row)] => Ok(Target {
            seat: seat.to_owned(),
            incarnation,
            phase: *kind,
            workspace: row.workspace.clone(),
            step_id: row.step_id.clone(),
            step_revision: row.step_revision.clone(),
        }),
        [] => Err(refused(&format!(
            "no open duty `{}` for seat `{seat}`; see `formation procedure list --seat {seat}`",
            selector.step_id
        ))),
        many => Err(Error::new(
            Kind::Usage,
            "ambiguous_duty",
            std::io::Error::other(format!(
                "`{}` names several open duties ({}); pass --phase or --workspace",
                selector.step_id,
                many.iter()
                    .map(|(kind, row)| format!(
                        "{} {}",
                        kind.as_str(),
                        item(seat, row.workspace.as_deref(), &row.step_id)
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        )),
    }
}

fn evidence(request: Request) -> Evidence {
    match request {
        Request::Report(reference) => Evidence::Report(reference),
        Request::Review {
            target,
            revision,
            evidence_ref,
            empty,
        } => Evidence::Review {
            target,
            revision,
            evidence_ref,
            empty,
        },
        Request::Read => Evidence::Read,
        Request::Block(reason) => Evidence::Exception(Status::Blocked, reason),
        Request::Waive(reason) => Evidence::Exception(Status::Waived, reason),
    }
}
