//! Roster obligations, scoped evidence and room lifecycle checks.

mod command;
mod gate;
mod plan;
mod record;
pub(super) mod reload;
#[cfg(test)]
mod tests;

use cw_base::{Error, Kind};
use formation_store::contract::ProcedureAttemptRecord;

use crate::{Env, runtime};
use record::Record;

pub use command::{
    Attempt, Command, Detail, Outcome, Query, Recorded, Request, Row, Selector, run, run_with,
};
pub use formation_store::contract::ProcedurePhase as Phase;
pub use gate::{Handoff, HandoffItem, item, obligation_item};
pub(super) use gate::{close, join};
pub(super) use plan::resolve;
pub use plan::{Obligation, Progress, Summary};
pub use record::{
    EMPTY_SCOPE, Evidence, Observation, ReadResult, ReaderRegistry, Submission, Target,
};

fn refused(reason: &'static str) -> Error {
    Error::new(
        Kind::Refused,
        "procedure_refused",
        std::io::Error::other(reason),
    )
}

/// Record one scoped attempt through the shared application boundary.
pub fn exec<R>(
    env: &Env,
    submission: Submission,
    registry: &dyn ReaderRegistry,
    finish: impl FnOnce(Result<ProcedureAttemptRecord, Error>) -> R,
) -> R {
    runtime::exec::<Record<'_>, R>(env, (submission, registry), finish)
}
