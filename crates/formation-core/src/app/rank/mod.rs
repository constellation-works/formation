//! Offline rank commands over the shared platoon catalog.

use cw_base::{Error, Kind};

use super::platoon::catalog;
use crate::Env;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use super::platoon::catalog::RankDefinition;

/// A request for all ranks or one exact full name.
pub enum Command {
    /// List definitions in catalog order.
    List,
    /// Look up one rank by its full name.
    Show(String),
}

/// Rank definitions returned by the offline catalog.
pub enum Outcome {
    /// All definitions in catalog order.
    Ranks(&'static [RankDefinition]),
    /// The requested definition.
    Rank(&'static RankDefinition),
}

struct Rank;

impl App for Rank {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::None
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        None
    }

    fn run(_: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match cmd {
            Command::List => Ok(Outcome::Ranks(list())),
            Command::Show(name) => show(&name).map(Outcome::Rank),
        }
    }
}

/// Run a rank command through the shared execution boundary.
pub fn exec<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<Rank, R>(env, cmd, finish)
}

// The original roster commands use these same lookups inside their own dispatch.
pub(super) fn list() -> &'static [RankDefinition] {
    catalog::ranks()
}

pub(super) fn show(name: &str) -> Result<&'static RankDefinition, Error> {
    catalog::rank(name).ok_or_else(|| {
        Error::new(
            Kind::Usage,
            "unknown_rank",
            std::io::Error::other(format!(
                "unknown rank {name:?}; expected one of: {}",
                catalog::rank_names_list()
            )),
        )
    })
}
