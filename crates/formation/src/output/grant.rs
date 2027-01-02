//! Grant command output: wire shapes and human tables.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::grant::{
    Attribution, AuthorityGroup, AuthorityLine, AuthorityList, EffectiveEntry, EffectiveSeat,
    GrantEffect, GrantOrigin, GrantView, GroupBy, HistoryEntry, Outcome,
};
use serde_json::{Value, json};
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::text::display;
use super::common::{Mode, terminal};

/// A column of the authority table; the grouping axis leads and the rest keep this order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Class,
    Seat,
    Rank,
    Workspace,
    From,
    Origin,
    RelayedBy,
    Flags,
    Limit,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Class,
        Self::Seat,
        Self::Rank,
        Self::Workspace,
        Self::From,
        Self::Origin,
        Self::RelayedBy,
        Self::Flags,
        Self::Limit,
    ];

    fn axis(by: GroupBy) -> Self {
        match by {
            GroupBy::Class => Self::Class,
            GroupBy::Workspace => Self::Workspace,
            GroupBy::Seat => Self::Seat,
            GroupBy::Rank => Self::Rank,
            GroupBy::Origin => Self::Origin,
        }
    }

    /// The axis column is fixed; the others drop `FLAGS`, then `ORIGIN`, then `RANK` first.
    fn column(self, axis: Self) -> Column {
        let (name, order) = match self {
            Self::Class => ("CLASS", 0),
            Self::Seat => ("SEAT", 0),
            Self::Rank => ("RANK", 3),
            Self::Workspace => ("WORKSPACE", 0),
            Self::From => ("FROM", 0),
            Self::Origin => ("ORIGIN", 2),
            Self::RelayedBy => ("RELAYED BY", 0),
            Self::Flags => ("FLAGS", 1),
            Self::Limit => return Column::new("LIMIT").truncatable(),
        };
        if order == 0 || self == axis {
            Column::new(name)
        } else {
            Column::new(name).optional(order)
        }
    }

    fn cell(self, line: &AuthorityLine) -> Cell {
        let entry = &line.entry;
        match self {
            Self::Class => Cell::new(entry.class.as_str()),
            Self::Seat => Cell::new(line.seat.as_str()),
            Self::Rank => Cell::new(line.rank.as_str()),
            Self::Workspace => Cell::new(entry.scope.as_str()),
            Self::From => Cell::new(match (entry.effect, entry.grant_id) {
                (GrantEffect::Withhold, Some(id)) => format!("withhold {id}"),
                (_, Some(id)) => format!("grant {id}"),
                (_, None) => entry.from_kind().to_owned(),
            }),
            Self::Origin => Cell::new(origin_cell(entry.origin)),
            Self::RelayedBy => Cell::from(entry.relayed_by.as_deref()),
            Self::Flags => Cell::from(flags_cell(entry.self_entered)),
            Self::Limit => Cell::from(
                entry
                    .limit
                    .as_deref()
                    .map(|limit| display(limit).into_owned()),
            ),
        }
    }

    /// A class nobody settles still shows, with the holder its catalog names.
    fn empty_cell(self, group: &AuthorityGroup) -> Cell {
        match self {
            Self::Class => Cell::new(group.key.as_str()),
            Self::From => Cell::from(
                group
                    .default_holder
                    .map(|holder| format!("default {holder}")),
            ),
            Self::Seat
            | Self::Rank
            | Self::Workspace
            | Self::Origin
            | Self::RelayedBy
            | Self::Flags
            | Self::Limit => Cell::from(None::<String>),
        }
    }
}

pub(crate) fn write(out: &Outcome, mode: Mode) -> ExitCode {
    if let Outcome::Loaded(loaded) = out {
        return super::rule::house_load(loaded, mode);
    }
    if let Outcome::History(rows) = out {
        if rows.is_empty() {
            let _ = writeln!(io::stderr().lock(), "No grant history in this group.");
        }
        if mode == Mode::Json {
            return super::common::json::write_json(&payload(out));
        }
        if rows.is_empty() {
            return ExitCode::SUCCESS;
        }
        let mut sink = Sink::stdio(terminal::decide(Mode::Human));
        let written = sink.emit(&(), |_| history_table(rows));
        return terminal::finish(sink, written);
    }
    if mode == Mode::Human {
        let text = match out {
            Outcome::Recorded { grant, .. } => Some(format!(
                "{} {}: {} to {} in {}{}{}",
                grant.effect.as_str(),
                grant.id,
                grant.class,
                grant.to,
                grant.workspace,
                grant.limit.as_ref().map_or(String::new(), |limit| {
                    format!("; limit: {}", super::common::text::display_line(limit))
                }),
                grant.relayed_by().map_or(String::new(), |seat| {
                    format!("; for the general, relayed by {seat}")
                })
            )),
            Outcome::Revoked { id, .. } => Some(format!("Revoked grant {id}.")),
            Outcome::Checked { seat, entry, .. } => Some(format!(
                "{seat} may settle {} in {} ({}{}{}){}",
                entry.class,
                entry.workspace,
                entry.from_kind(),
                entry.grant_id.map_or(String::new(), |id| format!(" {id}")),
                entry
                    .relayed_by
                    .as_ref()
                    .map_or(String::new(), |by| format!(", relayed by {by}")),
                entry.limit.as_ref().map_or(String::new(), |limit| {
                    format!("; limit: {}", super::common::text::display_line(limit))
                })
            )),
            Outcome::Loaded(_)
            | Outcome::CheckedHouse(_)
            | Outcome::RoomList(_)
            | Outcome::History(_)
            | Outcome::SeatList(_)
            | Outcome::AuthorityList(_)
            | Outcome::RuleRoomList { .. }
            | Outcome::RuleSeatList { .. }
            | Outcome::RuleShown(_) => None,
        };
        if let Some(text) = text {
            let mut sink = Sink::stdio(terminal::decide(Mode::Human));
            let written = sink.emit_text(&text, |text| {
                super::common::text::display(text).into_owned()
            });
            return terminal::finish(sink, written);
        }
    }
    super::common::json::write_json(&payload(out))
}

pub(crate) fn group_list(grants: &[GrantView], mode: Mode) -> ExitCode {
    if grants.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No active grants in this group.");
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&room_list_payload(grants));
    }
    if grants.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let written = sink.emit(&(), |_| room_table(grants));
    terminal::finish(sink, written)
}

pub(crate) fn seat_list(effective: &EffectiveSeat, mode: Mode) -> ExitCode {
    if effective.settles.is_empty() && effective.withheld.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No authority entries for {}.",
            effective.seat
        );
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&seat_list_payload(effective));
    }
    if effective.settles.is_empty() && effective.withheld.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let mut written = Ok(());
    if !effective.settles.is_empty() {
        written = sink.emit(&(), |_| effective_table(&effective.settles));
    }
    if written.is_ok() && !effective.withheld.is_empty() {
        written = sink.emit_text(&(), |_| {
            if effective.settles.is_empty() {
                "Withheld:".into()
            } else {
                "\nWithheld:".into()
            }
        });
        if written.is_ok() {
            written = sink.emit(&(), |_| effective_table(&effective.withheld));
        }
    }
    terminal::finish(sink, written)
}

/// Who settles which class, as a table in the grouping axis's order or as a JSON document.
pub(crate) fn authority_list(list: &AuthorityList, mode: Mode) -> ExitCode {
    if list.groups.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No authority entries match.");
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&authority_list_payload(list));
    }
    if list.groups.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let written = sink.emit(&(), |_| authority_table(list));
    terminal::finish(sink, written)
}

fn payload(out: &Outcome) -> Value {
    match out {
        Outcome::Recorded { grant, notified } => {
            let mut value = grant_payload(grant);
            if let Some(map) = value.as_object_mut() {
                map.insert("notified".to_owned(), json!(notified));
            }
            value
        }
        Outcome::Revoked {
            id,
            revoked_by,
            revoked_at,
            notified,
        } => json!({
            "id": id,
            "revoked": true,
            "revoked_by": revoked_by,
            "revoked_at": revoked_at,
            "notified": notified,
        }),
        Outcome::Loaded(loaded) => super::rule::loaded_payload(loaded),
        Outcome::CheckedHouse(checked) => super::rule::checked_house_payload(checked),
        Outcome::RoomList(grants) => room_list_payload(grants),
        Outcome::History(rows) => json!({
            "grants": rows.iter().map(history_payload).collect::<Vec<_>>()
        }),
        Outcome::SeatList(effective) => seat_list_payload(effective),
        Outcome::AuthorityList(list) => authority_list_payload(list),
        Outcome::Checked { seat, role, entry } => json!({
            "allowed": true,
            "seat": seat,
            "role": role,
            "class": entry.class,
            "workspace": entry.workspace,
            "from": entry.from_kind(),
            "origin": entry.origin.as_str(),
            "grant_id": entry.grant_id,
            "limit": entry.limit,
            "self_entered": entry.self_entered,
            "relayed_by": entry.relayed_by,
        }),
        Outcome::RuleRoomList { rules, retired, .. } => {
            super::rule::room_list_payload(rules, *retired)
        }
        Outcome::RuleSeatList { list, .. } => super::rule::seat_list_payload(list),
        Outcome::RuleShown(rule) => super::rule::rule_payload(rule),
    }
}

fn room_list_payload(grants: &[GrantView]) -> Value {
    json!({
        "grants": grants.iter().map(grant_payload).collect::<Vec<_>>(),
    })
}

fn grant_payload(grant: &GrantView) -> Value {
    json!({
        "id": grant.id,
        "effect": grant.effect.as_str(),
        "to": grant.to,
        "target_kind": grant.target_kind.as_str(),
        "class": grant.class,
        "workspace": grant.workspace,
        "limit": grant.limit,
        "for": grant.lifetime.as_str(),
        "source": grant.source,
        "origin": grant.origin.as_str(),
        "entered_by": grant.entered_by,
        "entered_at": grant.entered_at,
        "self_entered": grant.self_entered,
        "relayed_by": grant.relayed_by(),
    })
}

fn history_payload(row: &HistoryEntry) -> Value {
    let mut entry = grant_payload(&row.grant);
    entry["entered_via"] = json!(row.entered_via);
    entry["revoked"] = json!(row.revoked_via.is_some());
    entry["revoked_at"] = json!(row.revoked_at);
    entry["revoked_by"] = json!(row.revoked_by);
    entry["revoked_via"] = json!(row.revoked_via);
    entry
}

fn history_table(rows: &[HistoryEntry]) -> Table {
    let mut table = Table::new([
        Column::new("ID").right(),
        Column::new("EFFECT"),
        Column::new("TO"),
        Column::new("CLASS"),
        Column::new("WORKSPACE"),
        Column::new("FROM").optional(1),
        Column::new("ENTERED BY"),
        Column::new("REVOKED BY"),
    ]);
    for row in rows {
        let entry = &row.grant;
        table.push([
            Cell::new(entry.id.to_string()),
            Cell::new(entry.effect.as_str()),
            Cell::new(entry.to.as_str()),
            Cell::new(entry.class.as_str()),
            Cell::new(entry.workspace.as_str()),
            Cell::new(origin_cell(entry.origin)),
            Cell::new(writer_cell(entry.entered_by.as_deref(), row.entered_via)),
            Cell::from(
                row.revoked_via
                    .map(|via| writer_cell(row.revoked_by.as_deref(), via)),
            ),
        ]);
    }
    table
}

fn writer_cell(name: Option<&str>, via: Attribution) -> String {
    match (via, name) {
        (Attribution::Terminal, Some(name)) => format!("{name} (terminal)"),
        (Attribution::Relay, Some(name)) => format!("{name} (relay)"),
        (Attribution::Migration, _) => "migration".to_owned(),
        _ => "unknown".to_owned(),
    }
}

fn seat_list_payload(effective: &EffectiveSeat) -> Value {
    json!({
        "seat": effective.seat,
        "role": effective.role,
        "workspace": effective.workspace,
        "settles": effective.settles.iter().map(effective_payload).collect::<Vec<_>>(),
        "withheld": effective.withheld.iter().map(effective_payload).collect::<Vec<_>>(),
    })
}

fn authority_list_payload(list: &AuthorityList) -> Value {
    let query = &list.query;
    json!({
        "by": list.by.as_str(),
        "filters": {
            "seat": query.seat,
            "class": query.class,
            "workspace": query.workspace,
            "rank": query.rank,
            "origin": query.origin.map(|origin| origin.as_str()),
        },
        "groups": list.groups.iter().map(authority_group_payload).collect::<Vec<_>>(),
    })
}

fn authority_group_payload(group: &AuthorityGroup) -> Value {
    json!({
        "key": group.key,
        "default_holder": group.default_holder,
        "entries": group.lines.iter().map(authority_line_payload).collect::<Vec<_>>(),
    })
}

fn authority_line_payload(line: &AuthorityLine) -> Value {
    let entry = &line.entry;
    json!({
        "class": entry.class,
        "seat": line.seat,
        "rank": line.rank,
        "seat_workspace": line.seat_workspace,
        "workspace": entry.scope,
        "applies_in": entry.workspace,
        "effect": entry.effect.as_str(),
        "from": entry.from_kind(),
        "origin": entry.origin.as_str(),
        "grant_id": entry.grant_id,
        "limit": entry.limit,
        "self_entered": entry.self_entered,
        "relayed_by": entry.relayed_by,
    })
}

fn effective_payload(entry: &EffectiveEntry) -> Value {
    json!({
        "class": entry.class,
        "workspace": entry.workspace,
        "from": entry.from_kind(),
        "origin": entry.origin.as_str(),
        "grant_id": entry.grant_id,
        "limit": entry.limit,
        "self_entered": entry.self_entered,
        "relayed_by": entry.relayed_by,
    })
}

/// Every grant in the room. On a narrow terminal the kit leaves out `FLAGS`, then `FROM`; `--json`
/// carries both. `ENTERED BY` stays: a seat there relayed the general's words.
fn room_table(grants: &[GrantView]) -> Table {
    let mut table = Table::new([
        Column::new("ID").right(),
        Column::new("EFFECT"),
        Column::new("TO"),
        Column::new("CLASS"),
        Column::new("WORKSPACE"),
        Column::new("FOR"),
        Column::new("FROM").optional(3),
        Column::new("ENTERED BY"),
        Column::new("FLAGS").optional(1),
        Column::new("LIMIT").truncatable(),
    ]);
    for grant in grants {
        table.push([
            Cell::new(grant.id.to_string()),
            Cell::new(grant.effect.as_str()),
            Cell::new(grant.to.as_str()),
            Cell::new(grant.class.as_str()),
            Cell::new(grant.workspace.as_str()),
            Cell::new(grant.lifetime.as_str()),
            Cell::new(origin_cell(grant.origin)),
            Cell::from(grant.entered_by.clone()),
            Cell::from(flags_cell(grant.self_entered)),
            Cell::from(
                grant
                    .limit
                    .as_deref()
                    .map(|limit| display(limit).into_owned()),
            ),
        ]);
    }
    table
}

/// Every line of the view, one row each, with the grouping axis as the first column.
fn authority_table(list: &AuthorityList) -> Table {
    let axis = Field::axis(list.by);
    let mut fields = vec![axis];
    fields.extend(Field::ALL.into_iter().filter(|field| *field != axis));
    let mut table = Table::new(fields.iter().map(|field| field.column(axis)));
    for group in &list.groups {
        if group.lines.is_empty() {
            table.push(fields.iter().map(|field| field.empty_cell(group)));
        }
        for line in &group.lines {
            table.push(fields.iter().map(|field| field.cell(line)));
        }
    }
    table
}

/// One seat's authority, losing `FLAGS` before `FROM` on a narrow terminal, as the room list does.
fn effective_table(entries: &[EffectiveEntry]) -> Table {
    let mut table = Table::new([
        Column::new("CLASS"),
        Column::new("WORKSPACE"),
        Column::new("FROM").optional(3),
        Column::new("RELAYED BY"),
        Column::new("FLAGS").optional(1),
        Column::new("LIMIT").truncatable(),
    ]);
    for entry in entries {
        let kind = match entry.origin {
            GrantOrigin::HouseFile => format!("house {}", entry.from_kind()),
            GrantOrigin::Catalog | GrantOrigin::Room => entry.from_kind().to_owned(),
        };
        let from = match entry.grant_id {
            Some(id) => format!("{kind} {id}"),
            None => kind,
        };
        table.push([
            Cell::new(entry.class.as_str()),
            Cell::new(entry.workspace.as_str()),
            Cell::new(from),
            Cell::from(entry.relayed_by.as_deref()),
            Cell::from(flags_cell(entry.self_entered)),
            Cell::from(
                entry
                    .limit
                    .as_deref()
                    .map(|limit| display(limit).into_owned()),
            ),
        ]);
    }
    table
}

fn origin_cell(origin: GrantOrigin) -> &'static str {
    match origin {
        GrantOrigin::HouseFile => "house file",
        GrantOrigin::Catalog => "catalog",
        GrantOrigin::Room => "room",
    }
}

fn flags_cell(self_entered: bool) -> Option<&'static str> {
    self_entered.then_some("self-entered")
}
