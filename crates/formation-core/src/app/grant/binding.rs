//! Pure rule binding evaluation, filtering, one-line formatting and seat size checks.

use formation_store::RosterSeat;
use formation_store::contract::{RuleLifetime, RuleOrigin, RuleRecord, rfc3339};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use super::house::RuleEntry;
use super::rule::ALL_WORKSPACES;
use crate::app::hook::hidden;
use crate::app::roster::catalog::GroupVersion;

/// Maximum rules per seat before `house load` warns (design §4, STD-08 §R1).
pub const MAX_SEAT_RULES: usize = 32;

/// Maximum rendered rule list size in bytes per seat before `house load` warns (design §4).
pub const MAX_SEAT_BYTES: usize = 8 * 1024;

/// One rule record as listed or shown by `formation rule`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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

impl RuleView {
    /// The seat that recorded the rule in the operator's name; none when the operator entered it.
    pub fn relayed_by(&self) -> Option<&str> {
        super::rule::relayed_by(self.entered_by.as_deref())
    }

    /// The seat that retired the rule in the operator's name; none when the operator retired it.
    pub fn retirement_relayed_by(&self) -> Option<&str> {
        super::rule::relayed_by(self.retired_by.as_deref())
    }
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

    /// Each record binding this seat once, in display order.
    ///
    /// A rule for several workspaces stands in several sections, and two retired records may share
    /// an ID and even every word. A section never repeats a record, so its second equal line is
    /// another record. Each distinct line therefore stands as many times as its largest count in
    /// any one section, and a line first seen in a section stands only for the copies beyond the
    /// ones already listed. Counting by hash keeps this linear in the rules listed.
    pub fn all_rules(&self) -> Vec<&RuleView> {
        let mut records: Vec<&RuleView> = Vec::new();
        let mut listed: HashMap<&RuleView, usize> = HashMap::new();
        let sections =
            std::iter::once(&self.rules).chain(self.by_workspace.iter().map(|group| &group.rules));
        for rules in sections {
            let mut in_section: HashMap<&RuleView, usize> = HashMap::new();
            for rule in rules {
                let seen = in_section.entry(rule).or_insert(0);
                *seen += 1;
                let count = listed.entry(rule).or_insert(0);
                if *seen > *count {
                    *count = *seen;
                    records.push(rule);
                }
            }
        }
        records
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

/// Borrowed fields of one rule that the human list prints.
struct RuleParts<'a> {
    id: &'a str,
    rule: &'a str,
    about: &'a [String],
    workspaces: &'a [String],
    origin: &'a str,
    relayed_by: Option<&'a str>,
    retirement_relayed_by: Option<&'a str>,
}

/// One workspace section of the human list, over borrowed rules and suppressed ids.
struct Group<'a, R, S> {
    workspace: &'a str,
    rules: &'a [R],
    suppressed: &'a [S],
}

/// Byte-counting sink: measures what a `String` sink would hold without storing it.
#[derive(Default)]
struct ByteCount(usize);

impl std::fmt::Write for ByteCount {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 += text.len();
        Ok(())
    }
}

/// Format one rule as a single line for `formation rule list`.
///
/// The stored sentence may hold terminal control characters (line separators are refused at
/// load, other controls are not); the human list escapes them so one rule stays one safe line
/// with no raw control bytes. JSON payloads keep the exact stored sentence.
pub fn format_rule_line(rule: &RuleView) -> String {
    let mut out = String::new();
    // Writing to a String cannot fail.
    let _ = write_rule_line(&mut out, view_parts(rule));
    out
}

/// Render stored text with every control character, line separator and bidirectional mark
/// ([`hidden`]) as a visible escape, matching the surface
/// display helper: `\n`, `\t`, `\r`, else `\u{hex}`. Borrows when nothing needs escaping.
pub(super) fn escape_control(value: &str) -> Cow<'_, str> {
    if !value.chars().any(hidden) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 8);
    for ch in value.chars() {
        if !hidden(ch) {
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
    let groups = list.by_workspace.iter().map(|group| Group {
        workspace: &group.workspace,
        rules: &group.rules,
        suppressed: &group.suppressed,
    });
    // Writing to a String cannot fail.
    let _ = write_seat_list(&mut out, &list.rules, groups, view_parts);
    out
}

fn view_parts(rule: &RuleView) -> RuleParts<'_> {
    RuleParts {
        id: &rule.id,
        rule: &rule.rule,
        about: &rule.about,
        workspaces: &rule.workspaces,
        origin: rule.origin.as_str(),
        relayed_by: rule.relayed_by(),
        retirement_relayed_by: rule.retirement_relayed_by(),
    }
}

fn record_parts<'a>(rule: &'a &RuleRecord) -> RuleParts<'a> {
    RuleParts {
        id: &rule.id,
        rule: &rule.rule,
        about: &rule.about,
        workspaces: &rule.workspaces,
        origin: rule.origin.as_str(),
        relayed_by: super::rule::relayed_by(rule.entered_by.as_deref()),
        retirement_relayed_by: super::rule::relayed_by(rule.retired_by.as_deref()),
    }
}

fn write_joined<W: std::fmt::Write, T: AsRef<str>>(out: &mut W, items: &[T]) -> std::fmt::Result {
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.write_str(", ")?;
        }
        out.write_str(item.as_ref())?;
    }
    Ok(())
}

/// The one grammar of a rule line, without its newline.
fn write_rule_line<W: std::fmt::Write>(out: &mut W, parts: RuleParts<'_>) -> std::fmt::Result {
    write!(out, "{}  {}  [", parts.id, escape_control(parts.rule))?;
    write_joined(out, parts.about)?;
    out.write_str("]  ")?;
    if !(parts.workspaces.len() == 1 && parts.workspaces[0] == ALL_WORKSPACES) {
        out.write_char('(')?;
        write_joined(out, parts.workspaces)?;
        out.write_str(")  ")?;
    }
    out.write_str(parts.origin)?;
    if let Some(seat) = parts.relayed_by {
        write!(out, ", relayed by {}", escape_control(seat))?;
    }
    if let Some(seat) = parts.retirement_relayed_by {
        write!(out, ", retirement relayed by {}", escape_control(seat))?;
    }
    Ok(())
}

/// The one grammar of a seat's rule list: seat-wide lines, then one section per workspace.
fn write_seat_list<'a, W, R, S>(
    out: &mut W,
    rules: &[R],
    groups: impl IntoIterator<Item = Group<'a, R, S>>,
    parts: fn(&R) -> RuleParts<'_>,
) -> std::fmt::Result
where
    W: std::fmt::Write,
    R: 'a,
    S: AsRef<str> + 'a,
{
    let mut wrote = false;
    for rule in rules {
        write_rule_line(out, parts(rule))?;
        out.write_char('\n')?;
        wrote = true;
    }
    for group in groups {
        if wrote {
            out.write_char('\n')?;
        }
        wrote = true;
        writeln!(out, "{}:", group.workspace)?;
        for rule in group.rules {
            write_rule_line(out, parts(rule))?;
            out.write_char('\n')?;
        }
        if !group.suppressed.is_empty() {
            out.write_str("  not here: ")?;
            write_joined(out, group.suppressed)?;
            out.write_char('\n')?;
        }
    }
    Ok(())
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

#[cfg(test)]
pub(super) fn seat_rules(
    seat: &RosterSeat,
    records: &[RuleRecord],
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> SeatRuleList {
    seat_rules_for(
        GroupVersion::Legacy,
        seat,
        records,
        workspace,
        about,
        retired,
    )
}

pub(super) fn seat_rules_for(
    version: GroupVersion,
    seat: &RosterSeat,
    records: &[RuleRecord],
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> SeatRuleList {
    let resolved = resolve_seat(version, seat, records, workspace, about, retired);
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
    let assigned: Vec<Vec<String>> = roster.iter().map(RosterSeat::assigned_workspaces).collect();
    let staffed: HashSet<&str> = assigned.iter().flatten().map(String::as_str).collect();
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

#[cfg(test)]
pub(super) fn seat_size_warnings(
    roster: &[RosterSeat],
    active_rules: &[RuleRecord],
) -> Vec<RuleListWarning> {
    seat_size_warnings_for(GroupVersion::Legacy, roster, active_rules)
}

pub(super) fn seat_size_warnings_for(
    version: GroupVersion,
    roster: &[RosterSeat],
    active_rules: &[RuleRecord],
) -> Vec<RuleListWarning> {
    let mut warnings = Vec::new();
    for seat in roster {
        let resolved = resolve_seat(version, seat, active_rules, None, None, false);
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
    version: GroupVersion,
    seat: &RosterSeat,
    records: &'a [RuleRecord],
    workspace: Option<&str>,
    about: Option<&str>,
    retired: bool,
) -> ResolvedSeat<'a> {
    let seat_workspaces = seat.assigned_workspaces();
    if !seat_workspaces.is_empty() {
        let candidates = unit_seat_candidates(version, seat, &seat_workspaces, records, workspace);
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
                    target_matches(version, &record.to, seat)
                        && record.workspaces.iter().any(|item| item == ALL_WORKSPACES)
                })
                .collect(),
            _ => records
                .iter()
                .filter(|record| {
                    target_matches(version, &record.to, seat)
                        && workspace_matches(&record.workspaces, ws)
                })
                .collect(),
        };
        let resolved = resolve(candidates, retired);
        return ResolvedSeat {
            rules: filter_about(&resolved, about),
            by_workspace: Vec::new(),
        };
    }

    resolve_cross_room_unfiltered(version, seat, records, about, retired)
}

fn unit_seat_candidates<'a>(
    version: GroupVersion,
    seat: &RosterSeat,
    seat_workspaces: &[String],
    records: &'a [RuleRecord],
    workspace: Option<&str>,
) -> Vec<&'a RuleRecord> {
    let covers_seat = |record: &RuleRecord| {
        seat_workspaces
            .iter()
            .any(|seat_ws| workspace_matches(&record.workspaces, seat_ws))
    };
    match workspace {
        None => records
            .iter()
            .filter(|record| target_matches(version, &record.to, seat) && covers_seat(record))
            .collect(),
        Some(ALL_WORKSPACES) => records
            .iter()
            .filter(|record| {
                target_matches(version, &record.to, seat)
                    && record.workspaces.iter().any(|ws| ws == ALL_WORKSPACES)
            })
            .collect(),
        Some(ws) if seat_workspaces.iter().any(|seat_ws| seat_ws == ws) => records
            .iter()
            .filter(|record| {
                target_matches(version, &record.to, seat)
                    && workspace_matches(&record.workspaces, ws)
            })
            .collect(),
        Some(ws) => records
            .iter()
            .filter(|record| {
                explicit_seat_target(version, &record.to, seat)
                    && workspace_matches(&record.workspaces, ws)
            })
            .collect(),
    }
}

fn resolve_cross_room_unfiltered<'a>(
    version: GroupVersion,
    seat: &RosterSeat,
    records: &'a [RuleRecord],
    about: Option<&str>,
    retired: bool,
) -> ResolvedSeat<'a> {
    let mut global_candidates = Vec::new();
    let mut grouped: BTreeMap<&str, Vec<&RuleRecord>> = BTreeMap::new();
    for record in records {
        if !target_matches(version, &record.to, seat) {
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
    // Records, not IDs: a retired record may share its ID with a wider rule it does not replace.
    let listed: HashSet<*const RuleRecord> =
        rules.iter().map(|rule| std::ptr::from_ref(*rule)).collect();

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
            .filter(|record| !listed.contains(&std::ptr::from_ref(*record)))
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
    let mut bytes = ByteCount::default();
    let groups = resolved.by_workspace.iter().map(|group| Group {
        workspace: group.workspace,
        rules: &group.rules,
        suppressed: &group.suppressed,
    });
    // Counting cannot fail.
    let _ = write_seat_list(&mut bytes, &resolved.rules, groups, record_parts);
    let unique: HashSet<&str> = resolved
        .rules
        .iter()
        .chain(resolved.by_workspace.iter().flat_map(|group| &group.rules))
        .map(|rule| rule.id.as_str())
        .collect();
    (unique.len(), bytes.0)
}

fn target_matches(version: GroupVersion, targets: &[String], seat: &RosterSeat) -> bool {
    targets.iter().any(|target| {
        target == ALL_WORKSPACES
            || (version.is_seated_rank(target) && target == &seat.role)
            || (!version.is_seated_rank(target) && target == &seat.name)
    })
}

fn explicit_seat_target(version: GroupVersion, targets: &[String], seat: &RosterSeat) -> bool {
    targets.iter().any(|target| {
        target != ALL_WORKSPACES && !version.is_seated_rank(target) && target == &seat.name
    })
}

fn workspace_matches(workspaces: &[String], query_ws: &str) -> bool {
    workspaces
        .iter()
        .any(|ws| ws == ALL_WORKSPACES || ws == query_ws)
}
