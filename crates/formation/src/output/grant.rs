//! Grant command output: wire shapes and human tables.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::grant::{EffectiveEntry, EffectiveSeat, GrantOrigin, GrantView, Outcome};
use serde_json::{Value, json};
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::{Mode, terminal};

const ROOM_HEADER: [&str; 10] = [
    "ID",
    "EFFECT",
    "TO",
    "CLASS",
    "WORKSPACE",
    "FOR",
    "FROM",
    "ENTERED BY",
    "FLAGS",
    "LIMIT",
];

const SEAT_HEADER: [&str; 5] = ["CLASS", "WORKSPACE", "FROM", "FLAGS", "LIMIT"];

pub(crate) fn write(out: &Outcome) -> ExitCode {
    super::common::json::write_json(&payload(out))
}

pub(crate) fn room_list(grants: &[GrantView], json: bool) -> ExitCode {
    if grants.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No active grants in this room.");
    }
    if json {
        return super::common::json::write_json(&room_list_payload(grants));
    }
    if grants.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    let written = sink.emit(&(), |_| room_table(grants));
    terminal::finish(sink, written)
}

pub(crate) fn seat_list(effective: &EffectiveSeat, json: bool) -> ExitCode {
    if effective.settles.is_empty() && effective.withheld.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No authority entries for {}.",
            effective.seat
        );
    }
    if json {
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
        Outcome::Loaded(loaded) => json!({
            "loaded": true,
            "version": loaded.version,
            "classes": loaded.classes,
            "grants": loaded.grants,
            "replaced": loaded.replaced,
            "unchanged": loaded.unchanged,
            "notified": loaded.notified,
        }),
        Outcome::RoomList(grants) => room_list_payload(grants),
        Outcome::SeatList(effective) => seat_list_payload(effective),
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
        }),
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
    })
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

fn effective_payload(entry: &EffectiveEntry) -> Value {
    json!({
        "class": entry.class,
        "workspace": entry.workspace,
        "from": entry.from_kind(),
        "origin": entry.origin.as_str(),
        "grant_id": entry.grant_id,
        "limit": entry.limit,
        "self_entered": entry.self_entered,
    })
}

fn room_table(grants: &[GrantView]) -> Table {
    let rows: Vec<[String; 10]> = grants
        .iter()
        .map(|grant| {
            [
                grant.id.to_string(),
                grant.effect.as_str().to_owned(),
                grant.to.clone(),
                grant.class.clone(),
                grant.workspace.clone(),
                grant.lifetime.as_str().to_owned(),
                origin_cell(grant.origin).to_owned(),
                grant.entered_by.clone().unwrap_or_else(|| "-".to_owned()),
                flags_cell(grant.self_entered).to_owned(),
                grant.limit.clone().unwrap_or_else(|| "-".to_owned()),
            ]
        })
        .collect();
    let mut table = Table::new(ROOM_HEADER.into_iter().enumerate().map(|(index, name)| {
        let column = Column::new(name);
        if index == 0 {
            column.right()
        } else if index == 9 {
            column.truncatable()
        } else {
            column
        }
    }));
    for row in rows {
        table.push(row.map(Cell::new));
    }
    table
}

fn effective_table(entries: &[EffectiveEntry]) -> Table {
    let mut table = Table::new(SEAT_HEADER.into_iter().enumerate().map(|(index, name)| {
        let column = Column::new(name);
        if index == 4 {
            column.truncatable()
        } else {
            column
        }
    }));
    for row in effective_rows(entries) {
        table.push(row.map(Cell::new));
    }
    table
}

fn effective_rows(entries: &[EffectiveEntry]) -> Vec<[String; 5]> {
    entries
        .iter()
        .map(|entry| {
            let kind = match entry.origin {
                GrantOrigin::HouseFile => format!("house {}", entry.from_kind()),
                GrantOrigin::Catalog | GrantOrigin::Room => entry.from_kind().to_owned(),
            };
            let from = match entry.grant_id {
                Some(id) => format!("{kind} {id}"),
                None => kind,
            };
            [
                entry.class.clone(),
                entry.workspace.clone(),
                from,
                flags_cell(entry.self_entered).to_owned(),
                entry.limit.clone().unwrap_or_else(|| "-".to_owned()),
            ]
        })
        .collect()
}

fn origin_cell(origin: GrantOrigin) -> &'static str {
    match origin {
        GrantOrigin::HouseFile => "house file",
        GrantOrigin::Catalog | GrantOrigin::Room => "room",
    }
}

fn flags_cell(self_entered: bool) -> &'static str {
    if self_entered { "self-entered" } else { "-" }
}
