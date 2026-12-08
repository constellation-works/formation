//! Pure rule binding evaluation, filtering, one-line formatting and seat size checks.

use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord, rfc3339};
use formation_store::{Role, RosterSeat};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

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

struct ResolvedGroup<'a> {
    workspace: &'a str,
    rules: Vec<&'a RuleRecord>,
    suppressed: Vec<&'a str>,
}

struct ResolvedSeat<'a> {
    rules: Vec<&'a RuleRecord>,
    by_workspace: Vec<ResolvedGroup<'a>>,
}

/// Format one rule as a single line for `formation rule list`.
///
/// The stored sentence may hold terminal control characters (line separators are refused at
/// load, other controls are not); the human list escapes them so one rule stays one safe line
/// with no raw control bytes. JSON payloads keep the exact stored sentence.
pub fn format_rule_line(rule: &RuleView) -> String {
    let about = rule.about.join(", ");
    let text = escape_control(&rule.rule);
    let is_all = rule.workspaces.len() == 1 && rule.workspaces[0] == ALL_WORKSPACES;
    if is_all {
        format!("{}  {}  [{about}]  {}", rule.id, text, rule.origin.as_str())
    } else {
        let workspaces = rule.workspaces.join(", ");
        format!(
            "{}  {}  [{about}]  ({workspaces})  {}",
            rule.id,
            text,
            rule.origin.as_str()
        )
    }
}

/// Render stored text with every control character as a visible escape, matching the surface
/// display helper: `\n`, `\t`, `\r`, else `\u{hex}`. Borrows when nothing needs escaping.
fn escape_control(value: &str) -> Cow<'_, str> {
    if !value.chars().any(|ch| ch.is_control()) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        if !ch.is_control() {
            out.push(ch);
            continue;
        }
        match ch {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(other));
            }
        }
    }
    Cow::Owned(out)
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
    let resolved = resolve_seat(seat, records, workspace, about, retired);
    SeatRuleList {
        seat: seat.name.clone(),
        role: seat.role.clone(),
        workspace: seat.workspace.clone(),
        filter_workspace: workspace.map(str::to_owned),
        about: about.map(str::to_owned),
        retired,
        rules: to_views(&resolved.rules),
        by_workspace: resolved
            .by_workspace
            .into_iter()
            .map(|group| SeatRuleGroup {
                workspace: group.workspace.to_owned(),
                rules: to_views(&group.rules),
                suppressed: group.suppressed.into_iter().map(str::to_owned).collect(),
            })
            .collect(),
    }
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
        let resolved = resolve_seat(seat, active_rules, None, None, false);
        let (rules, bytes) = measure_resolved_seat(&resolved);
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

fn resolve_seat<'a>(
    seat: &RosterSeat,
    records: &'a [RuleRecord],
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> ResolvedSeat<'a> {
    if let Some(seat_ws) = seat.workspace.as_deref() {
        let candidates = unit_seat_candidates(seat, seat_ws, records, workspace);
        let resolved = resolve(candidates, retired);
        return ResolvedSeat {
            rules: filter_about(&resolved, about),
            by_workspace: Vec::new(),
        };
    }

    if let Some(ws) = workspace {
        let candidates: Vec<&RuleRecord> = match ws {
            ALL_WORKSPACES => records
                .iter()
                .filter(|record| {
                    target_matches(&record.to, seat)
                        && record.workspaces.iter().any(|item| item == ALL_WORKSPACES)
                })
                .collect(),
            _ => records
                .iter()
                .filter(|record| {
                    target_matches(&record.to, seat) && workspace_matches(&record.workspaces, ws)
                })
                .collect(),
        };
        let resolved = resolve(candidates, retired);
        return ResolvedSeat {
            rules: filter_about(&resolved, about),
            by_workspace: Vec::new(),
        };
    }

    resolve_cross_room_unfiltered(seat, records, about, retired)
}

fn unit_seat_candidates<'a>(
    seat: &RosterSeat,
    seat_ws: &str,
    records: &'a [RuleRecord],
    workspace: Option<&str>,
) -> Vec<&'a RuleRecord> {
    match workspace {
        None => records
            .iter()
            .filter(|record| {
                target_matches(&record.to, seat) && workspace_matches(&record.workspaces, seat_ws)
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
                target_matches(&record.to, seat) && workspace_matches(&record.workspaces, seat_ws)
            })
            .collect(),
        Some(ws) => records
            .iter()
            .filter(|record| {
                explicit_seat_target(&record.to, seat) && workspace_matches(&record.workspaces, ws)
            })
            .collect(),
    }
}

fn resolve_cross_room_unfiltered<'a>(
    seat: &RosterSeat,
    records: &'a [RuleRecord],
    about: Option<&str>,
    retired: bool,
) -> ResolvedSeat<'a> {
    let mut global_candidates = Vec::new();
    let mut grouped: BTreeMap<&str, Vec<&RuleRecord>> = BTreeMap::new();
    for record in records {
        if !target_matches(&record.to, seat) {
            continue;
        }
        if record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES) {
            global_candidates.push(record);
        }
        for ws in &record.workspaces {
            if ws == ALL_WORKSPACES {
                continue;
            }
            let bucket = grouped.entry(ws.as_str()).or_default();
            if bucket
                .last()
                .is_none_or(|prev| !std::ptr::eq(*prev, record))
            {
                bucket.push(record);
            }
        }
    }

    let global = resolve(global_candidates.clone(), retired);
    let rules = filter_about(&global, about);
    let listed: HashSet<&str> = rules.iter().map(|rule| rule.id.as_str()).collect();

    let mut by_workspace = Vec::new();
    for (ws, ws_own) in grouped {
        // Resolve the workspace against the wider rules too, so a scoped
        // `instead_of` exception replaces what it names in this workspace only.
        let mut ws_candidates = Vec::with_capacity(global_candidates.len() + ws_own.len());
        ws_candidates.extend(global_candidates.iter().copied());
        for record in ws_own {
            if !record.workspaces.iter().any(|item| item == ALL_WORKSPACES) {
                ws_candidates.push(record);
            }
        }
        let effective = resolve(ws_candidates, retired);
        let effective_ids: HashSet<&str> =
            effective.iter().map(|record| record.id.as_str()).collect();
        let suppressed: Vec<&str> = rules
            .iter()
            .filter(|rule| !effective_ids.contains(rule.id.as_str()))
            .map(|rule| rule.id.as_str())
            .collect();
        let own: Vec<&RuleRecord> = effective
            .into_iter()
            .filter(|record| !listed.contains(record.id.as_str()))
            .collect();
        let group_rules = filter_about(&own, about);
        if !group_rules.is_empty() || !suppressed.is_empty() {
            by_workspace.push(ResolvedGroup {
                workspace: ws,
                rules: group_rules,
                suppressed,
            });
        }
    }

    ResolvedSeat {
        rules,
        by_workspace,
    }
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

fn filter_about<'a>(records: &[&'a RuleRecord], about: Option<&str>) -> Vec<&'a RuleRecord> {
    records
        .iter()
        .copied()
        .filter(|record| {
            about.is_none_or(|subject| record.about.iter().any(|item| item == subject))
        })
        .collect()
}

fn to_views(records: &[&RuleRecord]) -> Vec<RuleView> {
    records
        .iter()
        .map(|record| rule_view((*record).clone()))
        .collect()
}

fn measure_resolved_seat(resolved: &ResolvedSeat<'_>) -> (usize, usize) {
    let mut seen = HashSet::new();
    let mut bytes = 0usize;
    for rule in &resolved.rules {
        seen.insert(rule.id.as_str());
        bytes += rule_line_len(rule) + 1;
    }
    for group in &resolved.by_workspace {
        if bytes > 0 {
            bytes += 1;
        }
        bytes += group.workspace.len() + 2;
        for rule in &group.rules {
            seen.insert(rule.id.as_str());
            bytes += rule_line_len(rule) + 1;
        }
        if !group.suppressed.is_empty() {
            bytes += "  not here: ".len() + joined_len(group.suppressed.iter().copied(), 2) + 1;
        }
    }
    (seen.len(), bytes)
}

fn rule_line_len(rule: &RuleRecord) -> usize {
    let about_len = joined_len(rule.about.iter().map(String::as_str), 2);
    let is_all = rule.workspaces.len() == 1 && rule.workspaces[0] == ALL_WORKSPACES;
    let ws_len = if is_all {
        0
    } else {
        4 + joined_len(rule.workspaces.iter().map(String::as_str), 2)
    };
    rule.id.len()
        + 2
        + escape_control(&rule.rule).len()
        + 2
        + 1
        + about_len
        + 1
        + ws_len
        + 2
        + rule.origin.as_str().len()
}

fn joined_len<'a>(items: impl IntoIterator<Item = &'a str>, sep_len: usize) -> usize {
    let mut total = 0usize;
    let mut count = 0usize;
    for item in items {
        total += item.len();
        count += 1;
    }
    if count > 1 {
        total += (count - 1) * sep_len;
    }
    total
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
