//! House catalog and rule command output: wire shapes, one-line lists and detail views.

mod page;

use formation_core::app::grant::{
    ALL_WORKSPACES, CheckedHouse, Loaded, MAX_SEAT_BYTES, MAX_SEAT_RULES, RuleView, SeatRuleList,
    format_rule_line, format_seat_list,
};
use serde_json::{Map, Value, json};
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::Mode;
use super::common::text::display_line;
use super::common::time::{short_time, today};
use page::Page;

pub(crate) use page::Filter;

/// Render an offline `formation house check` summary.
pub(crate) fn house_check(checked: &CheckedHouse, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&checked_house_payload(checked));
    }
    super::common::stdout_result(writeln!(
        io::stdout().lock(),
        "version {}: {} classes, {} subjects, {} grants, {} rules",
        checked.version,
        checked.classes,
        checked.subjects,
        checked.grants,
        checked.rules
    ))
}

/// Render `formation house load` output (human summary on a terminal or `FORMATION_FORMAT=human`,
/// JSON with `--json`, `FORMATION_FORMAT=json`, or piped stdout) and any seat-list size warnings.
pub(crate) fn house_load(loaded: &Loaded, mode: Mode) -> ExitCode {
    if !loaded.warnings.is_empty() {
        let mut err = io::stderr().lock();
        for warning in &loaded.warnings {
            let _ = writeln!(
                err,
                "warning: seat {} rule list has {} rules ({} bytes); \
                 limit is {MAX_SEAT_RULES} rules or {MAX_SEAT_BYTES} bytes",
                cw_cli::escape(&warning.seat),
                warning.rules,
                warning.bytes
            );
        }
    }
    if mode == Mode::Human {
        return super::common::stdout_result(write_loaded(&mut io::stdout().lock(), loaded));
    }
    super::common::json::write_json(&loaded_payload(loaded))
}

/// Render `formation rule list` without `--seat`.
pub(crate) fn group_list(
    group: &str,
    rules: &[RuleView],
    retired: bool,
    filter: Filter<'_>,
    mode: Mode,
) -> ExitCode {
    if rules.is_empty() {
        let state = if retired { "retired" } else { "active" };
        let _ = writeln!(io::stderr().lock(), "No {state} rules in this group.");
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&room_list_payload(rules, retired));
    }
    if rules.is_empty() {
        return ExitCode::SUCCESS;
    }
    if is_page(mode) {
        return Page::of_group(group, rules, retired, filter).print();
    }
    let mut out = io::stdout().lock();
    let result = rules
        .iter()
        .try_for_each(|rule| writeln!(out, "{}", format_room_line(rule)));
    super::common::stdout_result(result)
}

/// Render `formation rule list --seat <seat>`.
pub(crate) fn seat_list(group: &str, list: &SeatRuleList, mode: Mode) -> ExitCode {
    if list.is_empty() {
        let state = if list.retired { "retired" } else { "active" };
        let _ = writeln!(io::stderr().lock(), "No {state} rules for {}.", list.seat);
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&seat_list_payload(list));
    }
    if list.is_empty() {
        return ExitCode::SUCCESS;
    }
    if is_page(mode) {
        return Page::of_seat(group, list).print();
    }
    let text = format_seat_list(list);
    super::common::stdout_result(io::stdout().lock().write_all(text.as_bytes()))
}

/// Render `formation rule show <id>`.
pub(crate) fn show(rule: &RuleView, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&rule_payload(rule));
    }
    super::common::stdout_result(write_detail(&mut io::stdout().lock(), rule))
}

/// Whether a person reads this list on a terminal. A pipe gets one line per rule in every human
/// mode.
fn is_page(mode: Mode) -> bool {
    mode == Mode::Human && super::common::stdout().1
}

pub(super) fn checked_house_payload(checked: &CheckedHouse) -> Value {
    let mut map = Map::new();
    map.insert("version".to_owned(), json!(checked.version));
    map.insert("classes".to_owned(), json!(checked.classes));
    map.insert("subjects".to_owned(), json!(checked.subjects));
    map.insert("grants".to_owned(), json!(checked.grants));
    map.insert("rules".to_owned(), json!(checked.rules));
    Value::Object(map)
}

pub(super) fn loaded_payload(loaded: &Loaded) -> Value {
    let warnings: Vec<Value> = loaded
        .warnings
        .iter()
        .map(|warning| {
            json!({
                "seat": warning.seat,
                "rules": warning.rules,
                "bytes": warning.bytes,
            })
        })
        .collect();
    let mut map = Map::new();
    map.insert("loaded".to_owned(), json!(true));
    map.insert("version".to_owned(), json!(loaded.version));
    map.insert("classes".to_owned(), json!(loaded.classes));
    map.insert("subjects".to_owned(), json!(loaded.subjects));
    map.insert("grants".to_owned(), json!(loaded.grants));
    map.insert("rules".to_owned(), json!(loaded.rules));
    map.insert("replaced".to_owned(), json!(loaded.replaced));
    map.insert("rules_replaced".to_owned(), json!(loaded.rules_replaced));
    map.insert("unchanged".to_owned(), json!(loaded.unchanged));
    map.insert("notified".to_owned(), json!(loaded.notified));
    map.insert(
        "unstaffed_workspaces".to_owned(),
        json!(loaded.unstaffed_workspaces),
    );
    map.insert("warnings".to_owned(), Value::Array(warnings));
    Value::Object(map)
}

pub(super) fn room_list_payload(rules: &[RuleView], retired: bool) -> Value {
    json!({
        "retired": retired,
        "rules": rules.iter().map(rule_payload).collect::<Vec<_>>(),
    })
}

pub(super) fn seat_list_payload(list: &SeatRuleList) -> Value {
    let all: Vec<Value> = list.all_rules().into_iter().map(rule_payload).collect();
    let mut map = Map::new();
    map.insert("seat".to_owned(), json!(list.seat));
    map.insert("role".to_owned(), json!(list.role));
    map.insert("workspace".to_owned(), json!(list.workspace));
    map.insert("retired".to_owned(), json!(list.retired));
    map.insert("rules".to_owned(), Value::Array(all));
    if !list.by_workspace.is_empty() {
        let mut groups = Map::new();
        for group in &list.by_workspace {
            let items: Vec<Value> = group.rules.iter().map(rule_payload).collect();
            groups.insert(group.workspace.clone(), Value::Array(items));
        }
        map.insert("by_workspace".to_owned(), Value::Object(groups));
        let suppressed: Map<String, Value> = list
            .by_workspace
            .iter()
            .filter(|group| !group.suppressed.is_empty())
            .map(|group| (group.workspace.clone(), json!(group.suppressed)))
            .collect();
        if !suppressed.is_empty() {
            map.insert(
                "suppressed_by_workspace".to_owned(),
                Value::Object(suppressed),
            );
        }
    }
    Value::Object(map)
}

pub(super) fn rule_payload(rule: &RuleView) -> Value {
    json!({
        "id": rule.id,
        "rule": rule.rule,
        "to": rule.to,
        "workspace": rule.workspaces,
        "about": rule.about,
        "source": rule.source,
        "supersedes": rule.supersedes,
        "instead_of": rule.instead_of,
        "beside": rule.beside,
        "enforced_by": rule.enforced_by,
        "for": rule.lifetime.as_str(),
        "origin": rule.origin.as_str(),
        "entered_by": rule.entered_by,
        "relayed_by": rule.relayed_by(),
        "entered_at": rule.entered_at,
        "retired_by": rule.retired_by,
        "retirement_relayed_by": rule.retirement_relayed_by(),
        "retired_at": rule.retired_at,
    })
}

/// Name a recorder, saying so when a seat recorded for the general.
fn recorder(name: Option<&str>, relayed_by: Option<&str>) -> String {
    match relayed_by {
        Some(seat) => format!("general, relayed by {}", display_line(seat)),
        None => name.unwrap_or("none").to_owned(),
    }
}

fn format_room_line(rule: &RuleView) -> String {
    let to = rule.to.join(", ");
    let base = format_rule_line(rule);
    match base.split_once("  ") {
        Some((id, rest)) => format!("{id}  to: {to}  {rest}"),
        None => base,
    }
}

fn write_loaded(out: &mut impl Write, loaded: &Loaded) -> io::Result<()> {
    let state = if loaded.unchanged {
        "unchanged"
    } else {
        "loaded"
    };
    writeln!(
        out,
        "house catalog version {} {state}: {} classes, {} subjects, {} grants, {} rules",
        loaded.version, loaded.classes, loaded.subjects, loaded.grants, loaded.rules
    )?;
    if !loaded.unchanged && (loaded.replaced > 0 || loaded.rules_replaced > 0) {
        writeln!(
            out,
            "replaced {} grants, {} rules",
            loaded.replaced, loaded.rules_replaced
        )?;
    }
    if !loaded.notified.is_empty() {
        writeln!(out, "notified: {}", loaded.notified.join(", "))?;
    }
    if !loaded.unstaffed_workspaces.is_empty() {
        let escaped: Vec<String> = loaded
            .unstaffed_workspaces
            .iter()
            .map(|workspace| display_line(workspace).into_owned())
            .collect();
        writeln!(out, "unstaffed workspaces: {}", escaped.join(", "))?;
    }
    Ok(())
}

fn write_detail(out: &mut impl Write, rule: &RuleView) -> io::Result<()> {
    let day = today();
    let status = if rule.retired_at.is_some() {
        ", retired"
    } else {
        ""
    };
    writeln!(
        out,
        "rule         {}, {} ({}){status}",
        rule.id,
        rule.origin.as_str(),
        rule.lifetime.as_str()
    )?;
    writeln!(out, "to           {}", rule.to.join(", "))?;
    let ws = if rule.workspaces.len() == 1 && rule.workspaces[0] == ALL_WORKSPACES {
        ALL_WORKSPACES.to_owned()
    } else {
        rule.workspaces.join(", ")
    };
    writeln!(out, "workspace    {ws}")?;
    writeln!(out, "about        {}", rule.about.join(", "))?;
    writeln!(out, "text         {}", display_line(&rule.rule))?;
    writeln!(out, "source       {}", display_line(&rule.source))?;
    if !rule.supersedes.is_empty() {
        writeln!(out, "supersedes   {}", rule.supersedes.join(", "))?;
    }
    if !rule.instead_of.is_empty() {
        writeln!(out, "instead_of   {}", rule.instead_of.join(", "))?;
    }
    if !rule.beside.is_empty() {
        writeln!(out, "beside       {}", rule.beside.join(", "))?;
    }
    if let Some(enforced_by) = &rule.enforced_by {
        writeln!(out, "enforced_by  {}", display_line(enforced_by))?;
    }
    let entered_by = recorder(rule.entered_by.as_deref(), rule.relayed_by());
    let entered_at = short_time(rule.entered_at.as_deref(), day)
        .or_else(|| rule.entered_at.clone())
        .unwrap_or_else(|| "-".to_owned());
    writeln!(out, "entered      {entered_by} at {entered_at}")?;
    if rule.retired_at.is_some() {
        let retired_by = recorder(rule.retired_by.as_deref(), rule.retirement_relayed_by());
        let retired_at = short_time(rule.retired_at.as_deref(), day)
            .or_else(|| rule.retired_at.clone())
            .unwrap_or_else(|| "-".to_owned());
        writeln!(out, "retired      {retired_by} at {retired_at}")?;
    }
    Ok(())
}
