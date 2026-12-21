//! File a seat's written lines and read its current card.

pub(super) mod rule;
mod set;
mod show;

use cw_base::{Error, Kind};
use formation_store::RosterSeat;

use super::grant;
use crate::Env;
use crate::runtime::{self, App, AuditAction, Ctx, RoomAccess};

pub use set::Set;
pub(in crate::app) use show::compose;
pub use show::{Line, Shown, Source, Warning};

/// Maximum size of stdin accepted by card set.
pub const MAX_INPUT_BYTES: u64 = rule::MAX_INPUT_BYTES as u64;

/// Seat card operations.
pub enum Command {
    /// Apply a partial update to one card.
    Set(String, Vec<u8>),
    /// Read one card without joining or modifying the room.
    Show(String),
}

/// Successful card results.
pub enum Outcome {
    /// Summary of a filing operation.
    Set(Set),
    /// The current card and any read diagnostics.
    Shown(Shown),
}

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("seat `{0}` is not in the applied roster; the roster names {1}")]
    UnknownSeat(String, String),
    #[error(
        "only a seat above `{0}` on the reporting line or the terminal admiral can file its card"
    )]
    Writer(String),
    #[error("malformed card line {0}; expected a lowercase label and colon")]
    Malformed(usize),
    #[error("card label `{0}` is reserved; its value comes from the roster or room lists")]
    Reserved(String),
    #[error("card label `{0}` occurs more than once")]
    Repeated(String),
    #[error("card would have {0} bytes of filed text; the limit is 8192 bytes")]
    TooLarge(usize),
    #[error("card input exceeds 64 KiB")]
    InputTooLarge,
    #[error("room {0} is closed")]
    Closed(String),
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let code = match error {
            Failure::UnknownSeat(..) => "seat_not_on_roster",
            Failure::Writer(_) => "card_writer_not_on_line",
            Failure::Malformed(_) => "card_line_malformed",
            Failure::Reserved(_) => "card_label_reserved",
            Failure::Repeated(_) => "card_label_repeated",
            Failure::TooLarge(_) => "card_too_large",
            Failure::InputTooLarge => "card_input",
            Failure::Closed(_) => "room_closed",
        };
        Self::new(Kind::Refused, code, error)
    }
}

struct Card;

impl App for Card {
    type Command = Command;

    type Outcome = Outcome;

    fn room_access(_: &Command) -> RoomAccess<'_> {
        RoomAccess::OptionalMember
    }

    fn audit(_: &Command) -> Option<AuditAction> {
        // Card edits record their resolved caller and actual changes in the write transaction.
        None
    }

    fn run(ctx: &Ctx<'_>, cmd: Command) -> Result<Outcome, Error> {
        match cmd {
            Command::Set(seat, bytes) => set::set(ctx, &seat, &bytes).map(Outcome::Set),
            Command::Show(seat) => show::show(ctx, &seat).map(Outcome::Shown),
        }
    }
}

/// Run a card command through the shared execution boundary.
pub fn exec<R>(env: &Env, cmd: Command, finish: impl FnOnce(Result<Outcome, Error>) -> R) -> R {
    runtime::exec::<Card, R>(env, cmd, finish)
}

fn find<'a>(roster: &'a [RosterSeat], seat: &str) -> Result<&'a RosterSeat, Failure> {
    roster
        .iter()
        .find(|entry| entry.name == seat)
        .ok_or_else(|| {
            let names = roster
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Failure::UnknownSeat(seat.to_owned(), names)
        })
}
