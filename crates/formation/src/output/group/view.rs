//! Output rendering for group views and historical shifts.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::group::{
    GroupListing, GroupSource, GroupStatus, GroupSummary, GroupView, GroupViewSeat,
};
use std::io::{self, Write};
use std::process::ExitCode;
use time::Date;

use crate::output::Mode;
use crate::output::common::text::display_line;
use crate::output::common::time::{short_time, today};
use crate::output::common::{json, terminal};

pub(super) fn groups_output(listing: &GroupListing, mode: Mode) -> ExitCode {
    {
        let mut stderr = io::stderr().lock();
        for failure in &listing.unreadable {
            let room = display_line(&failure.room);
            let message = failure.error.to_string();
            let message = display_line(&message);
            let _ = writeln!(
                stderr,
                "formation: could not read legacy group {room}: {message}"
            );
        }
        if listing.groups.is_empty() {
            let status = listing.filter.map_or("", |status| match status {
                GroupStatus::Active => " active",
                GroupStatus::Suspended => " suspended",
                GroupStatus::Closed => " closed",
            });
            let _ = writeln!(stderr, "No{status} groups found in the Formation home.");
        }
    }
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!({ "groups": listing.groups }));
    }
    if listing.groups.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| groups_table(&listing.groups));
    terminal::finish(sink, written)
}

pub(super) fn group_output(view: &GroupView, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(view));
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = emit_group_view(&mut sink, view, today());
    terminal::finish(sink, written)
}

fn groups_table(groups: &[GroupSummary]) -> Table {
    let mut table = Table::new([
        Column::new("GROUP"),
        Column::new("SOURCE").optional(2),
        Column::new("STATUS"),
        Column::new("OPENED"),
        Column::new("CLOSED"),
        Column::new("CLOSE KIND").optional(1),
        Column::new("SEATS"),
        Column::new("WORKSPACES").optional(3),
        Column::new("LAST SEEN"),
    ]);
    let date = today();
    for group in groups {
        let seats = match group.seats.planned {
            Some(planned) => format!("{}/{planned} held", group.seats.held),
            None => format!("{} joined (no roster)", group.seats.joined),
        };
        let workspaces = (!group.workspaces.is_empty())
            .then(|| display_line(&group.workspaces.join(", ")).into_owned());
        let stamp = |value: Option<&str>| Cell::from(short_time(value, date));
        table.push([
            Cell::new(display_line(&group.id)),
            Cell::new(group.source.label()),
            Cell::new(group.status.as_str()),
            stamp(group.opened_at.as_deref()),
            stamp(group.closed_at.as_deref()),
            Cell::from(
                group
                    .close_kind
                    .as_deref()
                    .map(|value| display_line(value).into_owned()),
            ),
            Cell::new(seats),
            Cell::from(workspaces),
            stamp(group.last_seen.as_deref()),
        ]);
    }
    table
}

fn emit_group_view<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    view: &GroupView,
    date: Date,
) -> cw_cli::Result<()> {
    sink.emit_text(&(), |_| group_title(view, date))?;
    sink.emit(&(), |_| group_table(view, date))
}

fn group_title(view: &GroupView, date: Date) -> String {
    let mut header = format!("group {} ({}", display_line(&view.id), view.source.label());
    if let Some(revision) = view.revision {
        header.push_str(&format!(", rev {revision}"));
    }
    header.push_str(&format!("), {}", view.status.as_str()));
    if view.status == GroupStatus::Suspended {
        header.push_str(&format!(
            " {} by {}",
            short_time(view.suspended_at.as_deref(), date).unwrap_or_else(|| "unknown".into()),
            display_line(view.suspended_by.as_deref().unwrap_or("unknown"))
        ));
        if let Some(reason) = view.suspended_reason.as_deref() {
            header.push_str(&format!(" ({})", display_line(reason)));
        }
    }
    if view.status == GroupStatus::Closed {
        header.push_str(&format!(
            " {} by {}",
            short_time(view.closed_at.as_deref(), date).unwrap_or_else(|| "unknown".into()),
            display_line(view.closed_by.as_deref().unwrap_or("unknown"))
        ));
        if let Some(kind) = view.close_kind.as_deref() {
            header.push_str(&format!(" ({})", display_line(kind)));
        }
        if !view.close_successors.is_empty() {
            header.push_str(&format!(
                " successors: {}",
                display_line(&view.close_successors.join(", "))
            ));
        }
        if let Some(reason) = view.close_reason.as_deref() {
            header.push_str(&format!(": {}", display_line(reason)));
        }
    }
    if view.roster_applied {
        header.push_str(&format!(
            ", roster applied {} by {}",
            short_time(view.applied_at.as_deref(), date).unwrap_or_else(|| "unknown".into()),
            display_line(view.applied_by.as_deref().unwrap_or("unknown"))
        ));
    } else {
        header.push_str(", no roster applied");
    }
    header
}

fn group_table(view: &GroupView, date: Date) -> Table {
    if !view.roster_applied {
        let mut table = Table::new([
            Column::new("SEAT"),
            Column::new("PRESENCE"),
            Column::new("UNREAD").right(),
        ]);
        for seat in &view.not_on_roster {
            table.push([
                Cell::new(display_line(&seat.name)),
                Cell::new(format_presence(
                    seat.held,
                    seat.seen.as_deref(),
                    seat.retired_at.as_deref(),
                    date,
                )),
                Cell::new(seat.undelivered.to_string()),
            ]);
        }
        return table;
    }
    let mut table = Table::new([
        Column::new("SEAT"),
        Column::new("RANK"),
        Column::new("WORKSPACE").optional(4),
        Column::new("MODEL").optional(3),
        Column::new("EFFORT").optional(2),
        Column::new("RECORD").optional(1),
        Column::new("PRESENCE"),
        Column::new("UNREAD").right(),
    ]);
    if view.source == GroupSource::LegacyRoom {
        table.push([
            Cell::new("admiral"),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
        ]);
    }
    let mut visited = vec![false; view.seats.len()];
    let roots: Vec<usize> = view
        .seats
        .iter()
        .enumerate()
        .filter(|(_, seat)| {
            seat.reports_to
                .as_deref()
                .is_none_or(|parent| !view.seats.iter().any(|other| other.name == parent))
        })
        .map(|(index, _)| index)
        .collect();
    for (pos, index) in roots.iter().enumerate() {
        let last = pos + 1 == roots.len();
        push_group_seat(
            &mut table,
            &view.seats,
            &mut visited,
            *index,
            "",
            last,
            date,
        );
    }
    if !view.not_on_roster.is_empty() {
        table.push([
            Cell::new("not on the roster"),
            Cell::new(""),
            Cell::new(""),
            Cell::new(""),
            Cell::new(""),
            Cell::new(""),
            Cell::new(""),
            Cell::new(""),
        ]);
    }
    for seat in &view.not_on_roster {
        table.push([
            Cell::new(display_line(&seat.name)),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::new(format_presence(
                seat.held,
                seat.seen.as_deref(),
                seat.retired_at.as_deref(),
                date,
            )),
            Cell::new(seat.undelivered.to_string()),
        ]);
    }
    table
}

fn push_group_seat(
    table: &mut Table,
    seats: &[GroupViewSeat],
    visited: &mut [bool],
    index: usize,
    indent: &str,
    last: bool,
    date: Date,
) {
    if visited[index] {
        return;
    }
    visited[index] = true;
    let seat = &seats[index];
    let presence = match &seat.live {
        Some(live) => format_presence(
            live.held,
            live.seen.as_deref(),
            seat.retired_at.as_deref(),
            date,
        ),
        None if seat.retired_at.is_some() => {
            format_presence(Some(false), None, seat.retired_at.as_deref(), date)
        }
        None => "not joined".into(),
    };
    table.push([
        Cell::new(format!(
            "{}{} {}",
            indent,
            if last { "└─" } else { "├─" },
            display_line(&seat.name)
        )),
        Cell::new(display_line(&seat.role)),
        Cell::from(
            (!seat.workspaces.is_empty())
                .then(|| display_line(&seat.workspaces.join(", ")).into_owned()),
        ),
        Cell::from(
            seat.model
                .as_deref()
                .map(|value| display_line(value).into_owned()),
        ),
        Cell::from(
            seat.effort
                .as_deref()
                .map(|value| display_line(value).into_owned()),
        ),
        Cell::from(
            seat.record
                .as_deref()
                .map(|value| display_line(value).into_owned()),
        ),
        Cell::new(presence),
        Cell::from(seat.live.as_ref().map(|live| live.undelivered.to_string())),
    ]);
    let child_indices: Vec<usize> = seats
        .iter()
        .enumerate()
        .filter(|(idx, candidate)| {
            !visited[*idx] && candidate.reports_to.as_deref() == Some(seat.name.as_str())
        })
        .map(|(idx, _)| idx)
        .collect();
    let next_indent = format!("{}{}", indent, if last { "   " } else { "│  " });
    for (pos, child) in child_indices.iter().enumerate() {
        push_group_seat(
            table,
            seats,
            visited,
            *child,
            &next_indent,
            pos + 1 == child_indices.len(),
            date,
        );
    }
}

fn format_presence(
    held: Option<bool>,
    seen: Option<&str>,
    retired_at: Option<&str>,
    date: Date,
) -> String {
    if retired_at.is_some() {
        return short_time(retired_at, date)
            .map_or_else(|| "retired".into(), |time| format!("retired {time}"));
    }
    if held == Some(true) {
        "held".into()
    } else {
        short_time(seen, date).map_or_else(|| "never seen".into(), |time| format!("seen {time}"))
    }
}
