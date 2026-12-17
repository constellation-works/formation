//! Authenticate the actor, collect independent observations outside the writer,
//! then recheck the exact obligation before appending evidence.

use cw_base::Error;
use formation_store::contract::{
    AuditInput, NewProcedureAttempt, ProcedureAttemptRecord, ProcedureAttemptStatus as Status,
    ProcedureEvidenceMode as Mode, ProcedurePhase as Phase,
};
use formation_store::{ProcedureRead, RosterSeat, SessionId, Store};
use time::OffsetDateTime;

use super::{Obligation, refused, resolve};
use crate::composition::Caller;
use crate::runtime::{App, AuditAction, Ctx, RoomAccess};

/// Note recorded on a review that observed an empty scope.
pub const EMPTY_SCOPE: &str = "empty scope observed";

/// Identity supplied from the plan. The room comes from the authenticated context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Claimant seat.
    pub seat: String,
    /// Current occupant.
    pub incarnation: i64,
    /// Open phase.
    pub phase: Phase,
    /// Exact workspace or seat scope.
    pub workspace: Option<String>,
    /// Stable step name.
    pub step_id: String,
    /// Expected definition.
    pub step_revision: String,
}

/// Result from the trusted runtime reader, never decoded from a catalog or submission.
pub struct Observation {
    /// Scope actually read.
    pub scope: Target,
    /// Observed source.
    pub target: String,
    /// Source version when available. Required for a successful read.
    pub revision: Option<String>,
    /// Durable receipt, including for successful empty reads.
    pub evidence_ref: String,
    /// Result of reading the entire requested scope.
    pub result: ReadResult,
}

/// Only a complete read may verify a check, including an empty board.
pub enum ReadResult {
    /// A fresh, successful observation satisfying the check.
    Complete,
    /// Access failed.
    Unreadable,
    /// The source was out of date.
    Stale,
    /// Only some of the scope was observed.
    Partial,
    /// The observed check failed.
    Failed,
    /// A prerequisite prevented a read.
    Blocked,
}

/// Runtime port. Implementations own registration and authorization for the exact scope.
pub trait ReaderRegistry {
    /// Return None for unknown or unauthorized readers. Read failures carry a negative status.
    fn observe(&self, room: &str, kind: &str, scope: &Target) -> Option<Observation>;
}

/// Requests cannot directly assert verification.
pub enum Evidence {
    /// Claimant report with a reference.
    Report(String),
    /// Authenticated peer's review of a named source revision.
    Review {
        /// Observed source.
        target: String,
        /// Observed version.
        revision: String,
        /// Review receipt.
        evidence_ref: String,
        /// The complete scoped review observed an empty set.
        empty: bool,
    },
    /// Invoke the configured reader.
    Read,
    /// Unsatisfied attempt and reason.
    Exception(Status, String),
}

/// A request for one attempt.
pub struct Submission {
    /// Exact obligation.
    pub target: Target,
    /// Evidence operation.
    pub evidence: Evidence,
}

/// The registry this build supplies: no independent reader is registered, so a read is refused.
pub(super) struct Unregistered;

impl ReaderRegistry for Unregistered {
    fn observe(&self, _: &str, _: &str, _: &Target) -> Option<Observation> {
        None
    }
}

pub(super) struct Record<'a>(std::marker::PhantomData<&'a ()>);

impl<'a> App for Record<'a> {
    type Command = (Submission, &'a dyn ReaderRegistry);

    type Outcome = ProcedureAttemptRecord;

    fn room_access(_: &Self::Command) -> RoomAccess<'_> {
        RoomAccess::ExistingSession
    }

    fn audit(_: &Self::Command) -> Option<AuditAction> {
        Some(AuditAction::new(
            "procedure record",
            [("evidence", AuditInput::Redacted)],
        ))
    }

    fn run(ctx: &Ctx<'_>, (submission, registry): Self::Command) -> Result<Self::Outcome, Error> {
        let mail = ctx.mail()?;
        let Caller::Session(session) = &mail.caller else {
            return Err(refused("procedure evidence requires a bound session"));
        };
        record(
            &mail.store,
            &mail.room,
            session,
            submission,
            registry,
            ctx.clock,
        )
    }
}

fn lookup(
    read: &ProcedureRead<'_>,
    roster: &[RosterSeat],
    target: &Target,
) -> Result<Obligation, Error> {
    let seat = roster
        .iter()
        .find(|seat| seat.name == target.seat)
        .ok_or_else(|| refused("claimant is not rostered"))?;
    let plan = resolve(read, seat)?;
    let phase = match target.phase {
        Phase::Start => plan.start,
        Phase::Close => plan.close,
    };
    if plan.incarnation != Some(target.incarnation) || !phase.started || phase.pinned {
        return Err(refused("procedure phase is not open for that occupant"));
    }
    phase
        .obligations
        .into_iter()
        .find(|item| {
            !item.missing_assignment
                && item.workspace == target.workspace
                && item.step_id == target.step_id
                && item.step_revision == target.step_revision
        })
        .ok_or_else(|| refused("no such current obligation"))
}

fn latest_attempt(read: &ProcedureRead<'_>, target: &Target) -> Result<Option<i64>, Error> {
    Ok(read
        .attempts(&target.seat, target.incarnation, target.phase)?
        .iter()
        .rev()
        .find(|row| {
            row.workspace == target.workspace
                && row.step_id == target.step_id
                && row.step_revision == target.step_revision
        })
        .map(|row| row.seq))
}

pub(super) fn record(
    store: &Store,
    room: &str,
    session: &SessionId,
    submission: Submission,
    registry: &dyn ReaderRegistry,
    clock: fn() -> OffsetDateTime,
) -> Result<ProcedureAttemptRecord, Error> {
    let Submission { target, evidence } = submission;
    let (actor, item, attempt) = {
        let snapshot = store.read_strict()?;
        let actor = snapshot
            .seats()
            .by_session(session)?
            .ok_or_else(|| refused("join first"))?;
        let item = lookup(&snapshot.procedures(), &snapshot.roster().seats()?, &target)?;
        let attempt = latest_attempt(&snapshot.procedures(), &target)?;
        (actor, item, attempt)
    };
    let peer = matches!(evidence, Evidence::Review { .. });
    if peer == (actor == target.seat) {
        return Err(refused(
            "only a different joined seat may verify by review; only the claimant may \
             report, block, waive or ask a reader for its own duty",
        ));
    }
    let mut entry = NewProcedureAttempt {
        seat: &target.seat,
        incarnation: target.incarnation,
        phase: target.phase,
        workspace: target.workspace.as_deref(),
        step_id: &target.step_id,
        step_revision: &target.step_revision,
        status: Status::Reported,
        actor: &actor,
        reader: None,
        reviewer: None,
        observed_target: None,
        observed_revision: None,
        evidence_ref: None,
        reason: None,
        recorded_at: 0,
        recorded_at_ns: 0,
    };
    let observed;
    match &evidence {
        Evidence::Report(reference) => {
            entry.evidence_ref = Some(required(reference)?);
        }
        Evidence::Review {
            target: source,
            revision,
            evidence_ref,
            empty,
        } => {
            if item.evidence != Mode::PeerReview {
                return Err(refused("step does not accept peer review"));
            }
            entry.reviewer = Some(&actor);
            entry.status = Status::Verified;
            entry.observed_target = Some(required(source)?);
            entry.observed_revision = Some(required(revision)?);
            entry.evidence_ref = Some(required(evidence_ref)?);
            // A complete scoped review of an empty set may verify emptiness (design §3).
            entry.reason = empty.then_some(EMPTY_SCOPE);
        }
        Evidence::Read => {
            let reader = item
                .reader
                .as_deref()
                .filter(|_| item.evidence == Mode::IndependentReader)
                .ok_or_else(|| refused("step requires no reader"))?;
            observed = registry.observe(room, reader, &target).ok_or_else(|| {
                refused("no registered reader may observe this step; the duty stays unsatisfied")
            })?;
            if observed.scope != target {
                return Err(refused("invalid reader scope or result"));
            }
            entry.reader = Some(reader);
            entry.status = match observed.result {
                ReadResult::Complete => Status::Verified,
                ReadResult::Unreadable => Status::Unreadable,
                ReadResult::Stale => Status::Stale,
                ReadResult::Partial => Status::Partial,
                ReadResult::Failed => Status::Failed,
                ReadResult::Blocked => Status::Blocked,
            };
            entry.observed_target = Some(required(&observed.target)?);
            entry.observed_revision = observed.revision.as_deref().map(required).transpose()?;
            if entry.status == Status::Verified && entry.observed_revision.is_none() {
                return Err(refused("successful reader result needs a source revision"));
            }
            entry.evidence_ref = Some(required(&observed.evidence_ref)?);
        }
        Evidence::Exception(status, reason) => {
            if matches!(status, Status::Verified | Status::Reported) {
                return Err(refused("an exception cannot satisfy a step"));
            }
            entry.status = *status;
            entry.reason = Some(required(reason)?);
        }
    }
    store.write(|tx| {
        if tx.closure()?.is_some()
            || tx.seats().by_session(session)?.as_ref() != Some(&actor)
            || lookup(&tx.procedures().read(), &tx.roster().seats()?, &target)? != item
            || latest_attempt(&tx.procedures().read(), &target)? != attempt
        {
            return Err(refused(
                "room, actor or obligation changed during observation",
            ));
        }
        let now = clock();
        entry.recorded_at = now.unix_timestamp();
        entry.recorded_at_ns = i64::from(now.nanosecond());
        tx.procedures().append_attempt(&entry)
    })
}

fn required(value: &str) -> Result<&str, Error> {
    if value.trim().is_empty() {
        Err(refused("missing procedure evidence or reason"))
    } else {
        Ok(value)
    }
}
