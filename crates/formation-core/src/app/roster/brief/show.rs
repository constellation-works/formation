//! Compose a card from one read-only room snapshot.

use cw_base::Error;
use formation_store::contract::{ADMIRAL, rfc3339};
use formation_store::{RosterSeat, Snapshot};
use std::collections::BTreeSet;

use super::{find, rule};
use crate::app::grant;

// Stable line order, including the optional labels of the existing seat-card template.
// Lines outside this list keep their first filing order.
const TEMPLATE: &[&str] = &[
    "skill",
    "house rules",
    "title",
    "unit",
    "group / room",
    "record",
    "crew",
    "model",
    "workspace",
    "repo",
    "reports to",
    "may message",
    "commands",
    "repair mode",
    "attention",
    "settles",
    "rules",
    "handoff",
    "open items",
];

/// Origin of a printed card line.
pub(crate) enum Source {
    /// Resolved from the room's current roster, grants or rules.
    Room,
    /// Written on the seat's card.
    Filed,
}

/// One printable card line.
pub(crate) struct Line {
    /// The label printed on the card.
    pub label: String,
    /// Where this line's value comes from.
    pub source: Source,
    /// The line's value.
    pub text: String,
}

#[derive(Default)]
struct Lines(Vec<Line>);

impl Lines {
    fn room(&mut self, label: &str, text: Option<String>) {
        if let Some(text) = text.filter(|value| !value.trim().is_empty()) {
            self.0.push(Line {
                label: label.to_owned(),
                source: Source::Room,
                text,
            });
        }
    }

    fn ordered(mut self) -> Vec<Line> {
        self.0.sort_by_key(|line| {
            TEMPLATE
                .iter()
                .position(|&label| label == line.label)
                .unwrap_or(TEMPLATE.len())
        });
        self.0
    }
}

/// The card a legacy room holds for a seat.
pub(crate) struct Shown {
    /// Time of the last filing, when any lines are filed.
    pub filed_at: Option<String>,
    /// Caller who last filed the card, when any lines are filed.
    pub filed_by: Option<String>,
    /// Room and filed lines in print order.
    pub lines: Vec<Line>,
}

/// The card of `name` in `room`, from one snapshot.
pub(in crate::app) fn compose(snapshot: &Snapshot, room: &str, name: &str) -> Result<Shown, Error> {
    let roster = grant::require_roster_snapshot(snapshot)?;
    let seat = find(&roster, name)?;
    let details = snapshot.roster().card_context(seat)?;
    let mut lines = Lines::default();
    lines.room("skill", details.skill);
    lines.room("house rules", details.house_rules);
    lines.room("group / room", Some(room.to_owned()));
    lines.room("record", seat.record.clone());
    lines.room("crew", details.crew);
    let model = [seat.model.as_deref(), seat.effort.as_deref()]
        .into_iter()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    lines.room("model", Some(model));
    let assigned = seat.assigned_workspaces();
    lines.room("workspace", Some(assigned.join(", ")));
    if let Some(workspace) = details.workspace {
        let repo = workspace.repo.filter(|value| !value.trim().is_empty());
        let base = workspace.base.filter(|value| !value.trim().is_empty());
        let selector = workspace.selector.filter(|value| !value.trim().is_empty());
        let repo = [
            repo,
            base.map(|value| format!("base {value}")),
            selector.map(|value| format!("selector {value}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
        lines.room("repo", Some(repo));
    }
    lines.room(
        "reports to",
        Some(seat.reports_to.as_deref().unwrap_or(ADMIRAL).to_owned()),
    );
    if details.version.is_some() {
        let recipients = if details.recipients.is_empty() {
            "none".to_owned()
        } else {
            details.recipients.join(", ")
        };
        lines.room("may message", Some(recipients));
    }
    lines.room("commands", commands(&roster, seat));
    let effective = grant::effective_seat(snapshot, seat, &roster)?;
    lines.room("settles", Some(settles(&effective)));
    let rule_count = grant::active_rule_count(snapshot, seat)?;
    let noun = if rule_count == 1 { "rule" } else { "rules" };
    lines.room(
        "rules",
        Some(format!(
            "`formation rule list --seat {name}` ({rule_count} {noun})"
        )),
    );

    let card = snapshot
        .cards()
        .get(name)?
        .filter(|card| !card.lines.is_empty());
    let (filed_at, filed_by) = if let Some(card) = card {
        lines.0.extend(card.lines.into_iter().map(|line| Line {
            label: line.label,
            source: Source::Filed,
            text: line.text,
        }));
        (rfc3339(card.filed_at), Some(card.filed_by))
    } else {
        (None, None)
    };
    Ok(Shown {
        filed_at,
        filed_by,
        lines: lines.ordered(),
    })
}

/// The workspaces staffed beneath a chief on the roster's reporting line, each once, in name order.
fn commands(roster: &[RosterSeat], seat: &RosterSeat) -> Option<String> {
    if seat.role != "chief" {
        return None;
    }
    let workspaces = roster
        .iter()
        .filter(|entry| rule::above(roster, &seat.name, entry))
        .filter_map(|entry| entry.workspace.as_deref())
        .filter(|name| !name.trim().is_empty())
        .collect::<BTreeSet<_>>();
    (!workspaces.is_empty()).then(|| workspaces.into_iter().collect::<Vec<_>>().join(", "))
}

fn settles(effective: &grant::EffectiveSeat) -> String {
    if effective.settles.is_empty() {
        return "nothing".to_owned();
    }
    effective
        .settles
        .iter()
        .map(|entry| {
            let mut clause = format!("{} ({})", entry.class, entry.workspace);
            if let Some(limit) = &entry.limit {
                clause.push_str(": ");
                clause.push_str(limit);
            }
            clause
        })
        .collect::<Vec<_>>()
        .join("; ")
}
