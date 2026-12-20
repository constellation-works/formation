//! Card input and partial-update rules.

use formation_store::RosterSeat;
use formation_store::contract::CardLine;
use std::collections::{HashMap, HashSet};

use super::Failure;
use crate::app::roster::chain;

pub(crate) const MAX_CARD_BYTES: usize = 8 * 1024;

pub(crate) const MAX_INPUT_BYTES: usize = 64 * 1024;

const RESERVED: &[&str] = &[
    "skill",
    "house rules",
    "group / room",
    "record",
    "crew",
    "model",
    "workspace",
    "repo",
    "reports to",
    "may message",
    "commands",
    "settles",
    "rules",
    "home",
];

pub(crate) struct Edit<'a> {
    label: &'a str,
    text: &'a str,
}

/// Owned card or brief line edit ready for partial-update preparation.
pub(crate) struct OwnedEdit {
    pub(crate) label: String,
    pub(crate) text: String,
}

pub(crate) struct Patch {
    pub(crate) set: Vec<CardLine>,
    pub(crate) removed: Vec<String>,
    pub(crate) unchanged: Vec<String>,
    pub(crate) lines: usize,
    pub(crate) bytes: usize,
}

pub(super) fn parse(input: &[u8]) -> Result<Vec<Edit<'_>>, Failure> {
    parse_with_reserved(input, &[])
}

pub(crate) fn parse_with_reserved<'a>(
    input: &'a [u8],
    extra_reserved: &[&str],
) -> Result<Vec<Edit<'a>>, Failure> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(Failure::InputTooLarge);
    }
    let input = std::str::from_utf8(input).map_err(|error| {
        let line = input[..error.valid_up_to()]
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count();
        Failure::Malformed(line + 1)
    })?;
    let mut labels = HashSet::new();
    let mut edits = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let (label, text) = parse_line(line, index + 1, extra_reserved)?;
        if !labels.insert(label) {
            return Err(Failure::Repeated(label.to_owned()));
        }
        edits.push(Edit { label, text });
    }
    Ok(edits)
}

pub(crate) fn parse_line<'a>(
    line: &'a str,
    line_no: usize,
    extra_reserved: &[&str],
) -> Result<(&'a str, &'a str), Failure> {
    let (label, text) = line.split_once(':').ok_or(Failure::Malformed(line_no))?;
    let text = text.strip_prefix(' ').unwrap_or(text);
    let text = if text.trim().is_empty() { "" } else { text };
    if RESERVED.contains(&label) || extra_reserved.contains(&label) {
        return Err(Failure::Reserved(label.to_owned()));
    }
    if label.len() > 24
        || !label
            .split(' ')
            .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase()))
    {
        return Err(Failure::Malformed(line_no));
    }
    Ok((label, text))
}

pub(crate) fn into_owned(edits: Vec<Edit<'_>>) -> Vec<OwnedEdit> {
    edits
        .into_iter()
        .map(|edit| OwnedEdit {
            label: edit.label.to_owned(),
            text: edit.text.to_owned(),
        })
        .collect()
}

pub(super) fn prepare(lines: &[CardLine], edits: &[Edit<'_>]) -> Result<Patch, Failure> {
    let owned: Vec<OwnedEdit> = edits
        .iter()
        .map(|edit| OwnedEdit {
            label: edit.label.to_owned(),
            text: edit.text.to_owned(),
        })
        .collect();
    prepare_owned(lines, &owned)
}

pub(crate) fn prepare_owned(lines: &[CardLine], edits: &[OwnedEdit]) -> Result<Patch, Failure> {
    let existing: HashMap<_, _> = lines
        .iter()
        .map(|line| (line.label.as_str(), line))
        .collect();
    let mut bytes = lines.iter().map(|line| line.text.len()).sum::<usize>();
    let mut last_position = lines.last().map_or(0, |line| line.position);
    let mut patch = Patch {
        set: Vec::new(),
        removed: Vec::new(),
        unchanged: Vec::new(),
        lines: lines.len(),
        bytes,
    };
    for OwnedEdit { label, text } in edits {
        let previous = existing.get(label.as_str());
        let old_text = previous.map_or("", |line| line.text.as_str());
        if old_text == text {
            patch.unchanged.push(label.clone());
            continue;
        }
        bytes = bytes - old_text.len() + text.len();
        if text.is_empty() {
            patch.removed.push(label.clone());
            patch.lines -= 1;
        } else {
            let position = previous.map_or_else(
                || {
                    patch.lines += 1;
                    last_position += 1;
                    last_position
                },
                |line| line.position,
            );
            patch.set.push(CardLine {
                position,
                label: label.clone(),
                text: text.clone(),
            });
        }
    }
    if bytes > MAX_CARD_BYTES {
        return Err(Failure::TooLarge(bytes));
    }
    patch.bytes = bytes;
    Ok(patch)
}

pub(crate) fn above(roster: &[RosterSeat], caller: &str, seat: &RosterSeat) -> bool {
    caller != seat.name && chain(roster, seat).any(|name| name == caller)
}
