//! Pure rule binding evaluation, filtering, one-line formatting and seat size checks.

use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord, rfc3339};
use formation_store::{Role, RosterSeat};
use std::collections::{BTreeSet, HashSet};

use super::house::RuleEntry;
use super::rule::ALL_WORKSPACES;

/// Maximum rules per seat before `house load` warns (design §4, STD-08 §R1).
pub const MAX_SEAT_RULES: usize = 32;

/// Maximum rendered rule list size in bytes per seat before `house load` warns (design §4).
pub const MAX_SEAT_BYTES: usize = 8 * 1024;

/// One rule record as listed or shown by `formation rule`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleView {
    /// Short rule slug.
    pub id: String,
    /// One-sentence imperative rule text.
    pub rule: String,
    /// Target ranks, seat names, or `["all"]`.
    pub to: Vec<String>,
    /// Workspace names, or `["all"]`.
    pub workspaces: Vec<String>,
    /// One to three declared subject names.
    pub about: Vec<String>,
    /// Operator direction source text.
    pub source: String,
    /// Ids of rules this rule replaces.
    pub supersedes: Vec<String>,
    /// Ids of wider rules this rule replaces in its own scope only.
    pub instead_of: Vec<String>,
    /// Ids of same-subject rules that stay in force alongside this one.
    pub beside: Vec<String>,
    /// Optional gate description that enforces this rule.
    pub enforced_by: Option<String>,
    /// Lifetime (`day` or `standing`).
    pub lifetime: RuleLifetime,
    /// Origin (`house` or `day`).
    pub origin: RuleOrigin,
    /// Seat that entered the record, if any.
    pub entered_by: Option<String>,
    /// When entered, as RFC 3339 UTC.
    pub entered_at: Option<String>,
    /// Seat that retired the record, if retired.
    pub retired_by: Option<String>,
    /// When retired, as RFC 3339 UTC, if retired.
    pub retired_at: Option<String>,
}

/// Workspace-scoped rules grouped under one workspace name for a cross-room seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatRuleGroup {
    /// Workspace identifier.
    pub workspace: String,
    /// Rules binding the seat in this workspace that the seat-wide `all` rules do not already
    /// supply.
    pub rules: Vec<RuleView>,
    /// Ids of listed `all`-workspace rules that an `instead_of` exception replaces in this
    /// workspace only.
    pub suppressed: Vec<String>,
}

/// Resolved rule list for one seat in the applied roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatRuleList {
    /// Seat name.
    pub seat: String,
    /// Seat role wire name.
    pub role: String,
    /// Seat workspace from the roster, or `None` for a cross-room seat.
    pub workspace: Option<String>,
    /// Workspace filter passed to `rule list`, if any.
    pub filter_workspace: Option<String>,
    /// Subject filter passed to `rule list`, if any.
    pub about: Option<String>,
    /// Whether this list shows retired rules rather than active ones.
    pub retired: bool,
    /// Rules in force for the seat (or `all`-workspace rules when `by_workspace` is populated).
    pub rules: Vec<RuleView>,
    /// Workspace-specific rules for an unfiltered cross-room seat, grouped by workspace name.
    pub by_workspace: Vec<SeatRuleGroup>,
}

impl SeatRuleList {
    /// Whether no rules matched this seat and filter.
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.by_workspace.is_empty()
    }

    /// Unique rules binding this seat, in display order.
    pub fn all_rules(&self) -> Vec<&RuleView> {
        let mut seen = HashSet::new();
        let mut ordered = Vec::new();
        for rule in &self.rules {
            if seen.insert(rule.id.as_str()) {
                ordered.push(rule);
            }
        }
        for group in &self.by_workspace {
            for rule in &group.rules {
                if seen.insert(rule.id.as_str()) {
                    ordered.push(rule);
                }
            }
        }
        ordered
    }
}

/// Size warning emitted by `house load` when a seat's rule list exceeds the budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleListWarning {
    /// Seat name whose rule list exceeded the budget.
    pub seat: String,
    /// Count of unique rules binding the seat.
    pub rules: usize,
    /// Rendered byte size of `formation rule list --seat <seat>`.
    pub bytes: usize,
}

/// Format one rule as a single line for `formation rule list`.
pub fn format_rule_line(rule: &RuleView) -> String {
    let about = rule.about.join(", ");
    let is_all = rule.workspaces.len() == 1 && rule.workspaces[0] == ALL_WORKSPACES;
    if is_all {
        format!(
            "{}  {}  [{about}]  {}",
            rule.id,
            rule.rule,
            rule.origin.as_str()
        )
    } else {
        let workspaces = rule.workspaces.join(", ");
        format!(
            "{}  {}  [{about}]  ({workspaces})  {}",
            rule.id,
            rule.rule,
            rule.origin.as_str()
        )
    }
}

/// Format a seat's resolved rule list into the exact text printed by `rule list --seat`.
pub fn format_seat_list(list: &SeatRuleList) -> String {
    let mut out = String::new();
    for rule in &list.rules {
        out.push_str(&format_rule_line(rule));
        out.push('\n');
    }
    for group in &list.by_workspace {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&group.workspace);
        out.push_str(":\n");
        for rule in &group.rules {
            out.push_str(&format_rule_line(rule));
            out.push('\n');
        }
        if !group.suppressed.is_empty() {
            out.push_str("  not here: ");
            out.push_str(&group.suppressed.join(", "));
            out.push('\n');
        }
    }
    out
}

pub(super) fn rule_view(record: RuleRecord) -> RuleView {
    RuleView {
        id: record.id,
        rule: record.rule,
        to: record.to,
        workspaces: record.workspaces,
        about: record.about,
        source: record.source,
        supersedes: record.supersedes,
        instead_of: record.instead_of,
        beside: record.beside,
        enforced_by: record.enforced_by,
        lifetime: record.lifetime,
        origin: record.origin,
        entered_by: record.entered_by,
        entered_at: rfc3339(record.entered_at),
        retired_by: record.retired_by,
        retired_at: record.retired_at.and_then(rfc3339),
    }
}

pub(super) fn filter_room_rules(
    records: Vec<RuleRecord>,
    workspace: Option<&str>,
    about: Option<&str>,
) -> Vec<RuleView> {
    records
        .into_iter()
        .filter(|record| match workspace {
            None => true,
            Some(ALL_WORKSPACES) => record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES),
            Some(ws) => workspace_matches(&record.workspaces, ws),
        })
        .filter(|record| {
            about.is_none_or(|subject| record.about.iter().any(|item| item == subject))
        })
        .map(rule_view)
        .collect()
}

pub(super) fn seat_rules(
    seat: &RosterSeat,
    records: &[RuleRecord],
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> SeatRuleList {
    let mut list = SeatRuleList {
        seat: seat.name.clone(),
        role: seat.role.clone(),
        workspace: seat.workspace.clone(),
        filter_workspace: workspace.map(str::to_owned),
        about: about.map(str::to_owned),
        retired,
        rules: Vec::new(),
        by_workspace: Vec::new(),
    };

    match seat.workspace.as_deref() {
        Some(seat_ws) => {
            let candidates: Vec<&RuleRecord> = match workspace {
                None => records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && workspace_matches(&record.workspaces, seat_ws)
                    })
                    .collect(),
                Some(ALL_WORKSPACES) => records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES)
                    })
                    .collect(),
                Some(ws) if ws == seat_ws => records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && workspace_matches(&record.workspaces, seat_ws)
                    })
                    .collect(),
                Some(ws) => records
                    .iter()
                    .filter(|record| {
                        explicit_seat_target(&record.to, seat)
                            && workspace_matches(&record.workspaces, ws)
                    })
                    .collect(),
            };
            list.rules = finalize(candidates, about, retired);
        }
        None => match workspace {
            Some(ALL_WORKSPACES) => {
                let candidates: Vec<&RuleRecord> = records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES)
                    })
                    .collect();
                list.rules = finalize(candidates, about, retired);
            }
            Some(ws) => {
                let candidates: Vec<&RuleRecord> = records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && workspace_matches(&record.workspaces, ws)
                    })
                    .collect();
                list.rules = finalize(candidates, about, retired);
            }
            None => {
                let global_candidates: Vec<&RuleRecord> = records
                    .iter()
                    .filter(|record| {
                        target_matches(&record.to, seat)
                            && record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES)
                    })
                    .collect();
                let global = resolve(global_candidates, retired);
                list.rules = visible(&global, about);
                let listed: HashSet<&str> =
                    list.rules.iter().map(|rule| rule.id.as_str()).collect();

                let mut named_workspaces = BTreeSet::new();
                for record in records {
                    if !target_matches(&record.to, seat) {
                        continue;
                    }
                    for ws in &record.workspaces {
                        if ws != ALL_WORKSPACES {
                            named_workspaces.insert(ws.as_str());
                        }
                    }
                }
                for ws in named_workspaces {
                    // Resolve the workspace against the wider rules too, so a scoped
                    // `instead_of` exception replaces what it names in this workspace only.
                    let ws_candidates: Vec<&RuleRecord> = records
                        .iter()
                        .filter(|record| {
                            target_matches(&record.to, seat)
                                && workspace_matches(&record.workspaces, ws)
                        })
                        .collect();
                    let effective = resolve(ws_candidates, retired);
                    let effective_ids: HashSet<&str> =
                        effective.iter().map(|record| record.id.as_str()).collect();
                    let suppressed: Vec<String> = list
                        .rules
                        .iter()
                        .filter(|rule| !effective_ids.contains(rule.id.as_str()))
                        .map(|rule| rule.id.clone())
                        .collect();
                    let own: Vec<&RuleRecord> = effective
                        .into_iter()
                        .filter(|record| !listed.contains(record.id.as_str()))
                        .collect();
                    let rules = visible(&own, about);
                    if !rules.is_empty() || !suppressed.is_empty() {
                        list.by_workspace.push(SeatRuleGroup {
                            workspace: ws.to_owned(),
                            rules,
                            suppressed,
                        });
                    }
                }
            }
        },
    }

    list
}

pub(super) fn unstaffed_workspaces(roster: &[RosterSeat], rules: &[RuleEntry]) -> Vec<String> {
    let staffed: HashSet<&str> = roster
        .iter()
        .filter_map(|seat| seat.workspace.as_deref())
        .collect();
    let mut missing = BTreeSet::new();
    for rule in rules {
        for ws in &rule.workspaces {
            if ws != ALL_WORKSPACES && !staffed.contains(ws.as_str()) {
                missing.insert(ws.clone());
            }
        }
    }
    missing.into_iter().collect()
}

pub(super) fn seat_size_warnings(
    roster: &[RosterSeat],
    active_rules: &[RuleRecord],
) -> Vec<RuleListWarning> {
    let mut warnings = Vec::new();
    for seat in roster {
        let list = seat_rules(seat, active_rules, None, None, false);
        let rules = list.all_rules().len();
        let bytes = format_seat_list(&list).len();
        if rules > MAX_SEAT_RULES || bytes > MAX_SEAT_BYTES {
            warnings.push(RuleListWarning {
                seat: seat.name.clone(),
                rules,
                bytes,
            });
        }
    }
    warnings
}

fn finalize(candidates: Vec<&RuleRecord>, about: Option<&str>, retired: bool) -> Vec<RuleView> {
    visible(&resolve(candidates, retired), about)
}

/// Drop the candidates an `instead_of` in the same set replaces; retired lists keep them all.
fn resolve(candidates: Vec<&RuleRecord>, retired: bool) -> Vec<&RuleRecord> {
    if retired {
        return candidates;
    }
    let suppressed: HashSet<&str> = candidates
        .iter()
        .flat_map(|record| record.instead_of.iter().map(String::as_str))
        .collect();
    candidates
        .into_iter()
        .filter(|record| !suppressed.contains(record.id.as_str()))
        .collect()
}

fn visible(records: &[&RuleRecord], about: Option<&str>) -> Vec<RuleView> {
    records
        .iter()
        .filter(|record| {
            about.is_none_or(|subject| record.about.iter().any(|item| item == subject))
        })
        .map(|record| rule_view((*record).clone()))
        .collect()
}

fn target_matches(targets: &[String], seat: &RosterSeat) -> bool {
    targets.iter().any(|target| {
        target == ALL_WORKSPACES
            || (Role::from_wire(target).is_some() && target == &seat.role)
            || (Role::from_wire(target).is_none() && target == &seat.name)
    })
}

fn explicit_seat_target(targets: &[String], seat: &RosterSeat) -> bool {
    targets.iter().any(|target| {
        target != ALL_WORKSPACES && Role::from_wire(target).is_none() && target == &seat.name
    })
}

fn workspace_matches(workspaces: &[String], query_ws: &str) -> bool {
    workspaces
        .iter()
        .any(|ws| ws == ALL_WORKSPACES || ws == query_ws)
}
