//! Grant command output: wire shapes and human tables.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::grant::{EffectiveEntry, EffectiveSeat, GrantOrigin, GrantView, Outcome};
use serde_json::{Value, json};
use std::fmt::Display;
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::{Mode, terminal};

pub(crate) fn write(out: &Outcome) -> ExitCode {
    if let Outcome::Loaded(loaded) = out {
        return super::rule::house_load(loaded);
    }
    super::common::json::write_json(&payload(out))
}

/// Render a grant refusal in the resolved output mode.
pub(crate) fn refusal(refused: &formation_core::Error, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        return super::common::error::plain_error(refused);
    }
    super::common::error::error(refused)
}

/// Render a grants file that could not be read, in the resolved output mode.
pub(crate) fn input_failure(error: &dyn Display, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        return super::common::error::plain_error(error);
    }
    super::common::error::write_json_error(&json!({
        "code": "grant_input",
        "error": error.to_string(),
    }))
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
        Outcome::Loaded(loaded) => super::rule::loaded_payload(loaded),
        Outcome::CheckedHouse(checked) => super::rule::checked_house_payload(checked),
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
        Outcome::RuleRoomList { rules, retired } => super::rule::room_list_payload(rules, *retired),
        Outcome::RuleSeatList(list) => super::rule::seat_list_payload(list),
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

/// Every grant in the room. On a narrow terminal the kit leaves out `FLAGS`, then `ENTERED BY`,
/// then `FROM`; `--json` carries all three.
fn room_table(grants: &[GrantView]) -> Table {
    let mut table = Table::new([
        Column::new("ID").right(),
        Column::new("EFFECT"),
        Column::new("TO"),
        Column::new("CLASS"),
        Column::new("WORKSPACE"),
        Column::new("FOR"),
        Column::new("FROM").optional(3),
        Column::new("ENTERED BY").optional(2),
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
            Cell::from(grant.limit.clone()),
        ]);
    }
    table
}

/// One seat's authority, losing `FLAGS` before `FROM` on a narrow terminal, as the room list does.
fn effective_table(entries: &[EffectiveEntry]) -> Table {
    let mut table = Table::new([
        Column::new("CLASS"),
        Column::new("WORKSPACE"),
        Column::new("FROM").optional(3),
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
            Cell::from(flags_cell(entry.self_entered)),
            Cell::from(entry.limit.clone()),
        ]);
    }
    table
}

fn origin_cell(origin: GrantOrigin) -> &'static str {
    match origin {
        GrantOrigin::HouseFile => "house file",
        GrantOrigin::Catalog | GrantOrigin::Room => "room",
    }
}

fn flags_cell(self_entered: bool) -> Option<&'static str> {
    self_entered.then_some("self-entered")
}
