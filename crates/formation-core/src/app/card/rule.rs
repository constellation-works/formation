//! Card input and partial-update rules.

use formation_store::RosterSeat;
use formation_store::contract::CardLine;
use std::collections::{HashMap, HashSet};

use super::Failure;

const MAX_CARD_BYTES: usize = 8 * 1024;

pub(super) const MAX_INPUT_BYTES: usize = 64 * 1024;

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

pub(super) struct Edit<'a> {
    label: &'a str,
    text: &'a str,
}

pub(super) struct Patch {
    pub(super) set: Vec<CardLine>,
    pub(super) removed: Vec<String>,
    pub(super) unchanged: Vec<String>,
    pub(super) lines: usize,
}

pub(super) fn parse(input: &[u8]) -> Result<Vec<Edit<'_>>, Failure> {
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
        let (label, text) = line.split_once(':').ok_or(Failure::Malformed(index + 1))?;
        if RESERVED.contains(&label) {
            return Err(Failure::Reserved(label.to_owned()));
        }
        if label.len() > 24
            || !label
                .split(' ')
                .all(|word| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase()))
        {
            return Err(Failure::Malformed(index + 1));
        }
        if !labels.insert(label) {
            return Err(Failure::Repeated(label.to_owned()));
        }
        let text = text.strip_prefix(' ').unwrap_or(text);
        let text = if text.trim().is_empty() { "" } else { text };
        edits.push(Edit { label, text });
    }
    Ok(edits)
}

pub(super) fn prepare(lines: &[CardLine], edits: &[Edit<'_>]) -> Result<Patch, Failure> {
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
    };
    for &Edit { label, text } in edits {
        let previous = existing.get(label);
        let old_text = previous.map_or("", |line| line.text.as_str());
        if old_text == text {
            patch.unchanged.push(label.to_owned());
            continue;
        }
        bytes = bytes - old_text.len() + text.len();
        if text.is_empty() {
            patch.removed.push(label.to_owned());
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
                label: label.to_owned(),
                text: text.to_owned(),
            });
        }
    }
    if bytes > MAX_CARD_BYTES {
        return Err(Failure::TooLarge(bytes));
    }
    Ok(patch)
}

pub(super) fn above(roster: &[RosterSeat], caller: &str, seat: &RosterSeat) -> bool {
    if caller == seat.name {
        return false;
    }
    let mut parent = seat.reports_to.as_deref();
    for _ in roster {
        let Some(name) = parent else {
            return false;
        };
        if name == caller {
            return true;
        }
        parent = roster
            .iter()
            .find(|entry| entry.name == name)
            .and_then(|entry| entry.reports_to.as_deref());
    }
    false
}
