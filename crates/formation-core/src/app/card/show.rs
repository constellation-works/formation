//! Compose a card from one read-only room snapshot.

use cw_base::Error;
use formation_store::RosterSeat;
use formation_store::contract::{ADMIRAL, rfc3339};
use serde::Serialize;
use std::collections::BTreeSet;

use super::{find, grant, rule};
use crate::runtime::Ctx;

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
    "procedures",
    "handoff",
    "open items",
];

/// Origin of a printed card line.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Resolved from the room's current roster, grants or rules.
    Room,
    /// Written on the seat's card.
    Filed,
}

/// One printable card line.
#[derive(Serialize)]
pub struct Line {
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

/// A diagnostic that accompanies a successful read.
pub enum Warning {
    /// This roster cannot supply the version 3 fields, and may lack stored routes.
    OlderRoster {
        /// Whether the last roster apply stored its routes.
        routes_stored: bool,
    },
    /// Only room lines are available for this seat.
    NoFiledLines,
}

/// The current card for a seat and its display context.
pub struct Shown {
    /// Room name or path.
    pub room: String,
    /// Seat name.
    pub seat: String,
    /// Role on the roster.
    pub role: String,
    /// Workspace in the opening sentence, if any.
    pub workspace: Option<String>,
    /// Time of the last filing, when any lines are filed.
    pub filed_at: Option<String>,
    /// Caller who last filed the card, when any lines are filed.
    pub filed_by: Option<String>,
    /// Room and filed lines in print order.
    pub lines: Vec<Line>,
    /// Diagnostics to print to stderr.
    pub warnings: Vec<Warning>,
}

pub(super) fn show(ctx: &Ctx<'_>, name: &str) -> Result<Shown, Error> {
    let mail = ctx.mail()?;
    let snapshot = mail.store.read()?;
    let roster = grant::require_roster_snapshot(&snapshot)?;
    let seat = find(&roster, name)?;
    let details = snapshot.roster().card_context(seat)?;
    let mut warnings = Vec::new();
    if details.version != Some(3) {
        warnings.push(Warning::OlderRoster {
            routes_stored: details.version.is_some(),
        });
    }

    let mut lines = Lines::default();
    lines.room("skill", details.skill);
    lines.room("house rules", details.house_rules);
    lines.room("group / room", Some(mail.room.clone()));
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
    let workspace_text = (!assigned.is_empty()).then(|| assigned.join(", "));
    lines.room("workspace", workspace_text.clone());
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
    let effective = grant::effective_seat(&snapshot, seat, &roster)?;
    lines.room("settles", Some(settles(&effective)));
    let rule_count = grant::active_rule_count(&snapshot, seat)?;
    let noun = if rule_count == 1 { "rule" } else { "rules" };
    lines.room(
        "rules",
        Some(format!(
            "`formation rule list --seat {name}` ({rule_count} {noun})"
        )),
    );

    let plan = crate::app::procedure::resolve(&snapshot.procedures(), seat)?;
    if plan.start.revision.is_some() || plan.close.revision.is_some() {
        let mut text = plan.description();
        if let Some(handoff) = snapshot.procedures().latest_handoff()? {
            for item in handoff
                .unresolved_items
                .iter()
                .filter(|item| item.seat == name)
            {
                let scope = if item.missing_assignment {
                    "@missing-workspace"
                } else {
                    item.workspace.as_deref().unwrap_or("seat")
                };
                text.push_str(&format!(
                    ", {} ({}) to {} ({}), next {}",
                    item.step_id, scope, handoff.owner, handoff.reason, item.next_action
                ));
            }
        }
        lines.room("procedures", Some(text));
    }
    let card = snapshot
        .cards()
        .get(name)?
        .filter(|card| !card.lines.is_empty());
    let (filed_at, filed_by) = if let Some(card) = card {
        lines.0.extend(card.lines.into_iter().map(|line| Line {
            label: if line.label == "procedures" {
                "procedures (legacy filed)".to_owned()
            } else {
                line.label
            },
            source: Source::Filed,
            text: line.text,
        }));
        (rfc3339(card.filed_at), Some(card.filed_by))
    } else {
        warnings.push(Warning::NoFiledLines);
        (None, None)
    };
    Ok(Shown {
        room: mail.room.clone(),
        seat: name.to_owned(),
        role: seat.role.clone(),
        workspace: workspace_text,
        filed_at,
        filed_by,
        lines: lines.ordered(),
        warnings,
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
