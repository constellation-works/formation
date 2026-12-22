//! Rules for the lines filed on a seat's brief, and the brief a legacy room holds for a seat.

pub(super) mod rule;
mod show;

use cw_base::{Error, Kind};
use formation_store::RosterSeat;

pub(super) use show::{Source, compose};

/// Maximum size of a brief read from stdin.
pub const MAX_INPUT_BYTES: u64 = rule::MAX_INPUT_BYTES as u64;

#[derive(Debug, thiserror::Error)]
pub(super) enum Failure {
    #[error("seat `{0}` is not in the applied roster; the roster names {1}")]
    UnknownSeat(String, String),
    #[error("malformed card line {0}; expected a lowercase label and colon")]
    Malformed(usize),
    #[error("card label `{0}` is reserved; its value comes from the roster or group lists")]
    Reserved(String),
    #[error("card label `{0}` occurs more than once")]
    Repeated(String),
    #[error("card would have {0} bytes of filed text; the limit is 8192 bytes")]
    TooLarge(usize),
    #[error("card input exceeds 64 KiB")]
    InputTooLarge,
}

impl From<Failure> for Error {
    fn from(error: Failure) -> Self {
        let code = match error {
            Failure::UnknownSeat(..) => "seat_not_on_roster",
            Failure::Malformed(_) => "card_line_malformed",
            Failure::Reserved(_) => "card_label_reserved",
            Failure::Repeated(_) => "card_label_repeated",
            Failure::TooLarge(_) => "card_too_large",
            Failure::InputTooLarge => "card_input",
        };
        Self::new(Kind::Refused, code, error)
    }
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
