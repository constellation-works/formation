//! Rules for the lines filed on a seat's brief, the line text legacy and group briefs share, and
//! the brief a legacy room holds for a seat.

pub(super) mod rule;
mod show;

use cw_base::{Error, Kind};
use formation_store::RosterSeat;
use formation_store::contract::roster::Workspace;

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

/// The text of a seat's model line: its model and effort, or `None` when both are blank.
pub(super) fn model_text(seat: &RosterSeat) -> Option<String> {
    joined([seat.model.clone(), seat.effort.clone()])
}

/// The text of a seat's repo line from its workspace, or `None` when every part is blank.
pub(super) fn repo_text(workspace: &Workspace) -> Option<String> {
    let base = filled(workspace.base.clone()).map(|value| format!("base {value}"));
    let selector = filled(workspace.selector.clone()).map(|value| format!("selector {value}"));
    joined([workspace.repo.clone(), base, selector])
}

/// The text of a seat's rules line: the command that lists its rules, and their count.
pub(super) fn rules_text(seat: &str, rule_count: usize) -> String {
    let noun = if rule_count == 1 { "rule" } else { "rules" };
    format!("`formation rule list --seat {seat}` ({rule_count} {noun})")
}

fn filled(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

/// The non-blank parts joined with `, `.
fn joined<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let text = parts
        .into_iter()
        .filter_map(filled)
        .collect::<Vec<_>>()
        .join(", ");
    (!text.is_empty()).then_some(text)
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
