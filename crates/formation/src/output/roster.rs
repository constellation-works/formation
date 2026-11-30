//! Roster command output: wire shape and human view.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::Summary;
use formation_core::app::roster::{Close, Listing, Outcome, Room, Status, View, ViewSeat};
use std::fmt::Display;
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;
use super::common::terminal;
use super::common::time::{short_time, today};

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Summary(summary)) => summary_output(&summary, mode),
        Ok(Outcome::View(view)) => view_output(&view, mode),
        Ok(Outcome::Listed(list)) => list_output(&list, mode),
        Ok(Outcome::Closed(close)) => close_output(&close, mode),
        Err(error) if mode == Mode::Human => super::common::error::plain_error(&error),
        Err(error) => super::common::error::error(&error),
    }
}

/// Render a roster input failure in the resolved output mode.
pub(crate) fn input_failure(error: &dyn Display, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        return super::common::error::plain_error(error);
    }
    super::common::error::write_json_error(&serde_json::json!({
        "code": "roster_input",
        "error": error.to_string(),
    }))
}

fn summary_output(summary: &Summary, mode: Mode) -> ExitCode {
    let mut out = io::stdout().lock();
    let result = if mode == Mode::Json {
        serde_json::to_writer(&mut out, summary)
            .map_err(io::Error::from)
            .and_then(|()| writeln!(out))
    } else {
        writeln!(
            out,
            "{} seats, {} directed routes",
            summary.seats, summary.routes
        )
    };
    finished(result)
}

/// Render a room roster.
fn view_output(view: &View, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(view));
    }
    view_human(view, mode)
}

fn close_output(close: &Close, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(close));
    }
    finished(writeln!(
        io::stdout().lock(),
        "room {} closed {} by {}",
        close.room,
        close.closed_at,
        close.closed_by
    ))
}

fn list_output(list: &Listing, mode: Mode) -> ExitCode {
    {
        let mut stderr = io::stderr().lock();
        for failure in &list.unreadable {
            let room = failure.room.escape_debug();
            let message = failure.error.to_string();
            let message = message.lines().collect::<Vec<_>>().join(" ");
            let _ = writeln!(stderr, "formation: could not read room {room}: {message}");
        }
        if list.rooms.is_empty() {
            let status = list.filter.map_or("", |status| match status {
                Status::Active => " active",
                Status::Closed => " closed",
            });
            let _ = writeln!(stderr, "No{status} rooms found in the Formation home.");
        }
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(list.rooms));
    }
    if list.rooms.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| list_table(&list.rooms));
    terminal::finish(sink, written)
}

fn finished(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => super::common::error::failure(&error),
    }
}

/// One row per room. A narrow terminal loses `CLOSED BY`, then `WORKSPACES`; `--json` carries both.
fn list_table(rooms: &[Room]) -> Table {
    let mut table = Table::new([
        Column::new("ROOM"),
        Column::new("STATUS"),
        Column::new("OPENED"),
        Column::new("CLOSED"),
        Column::new("CLOSED BY").optional(1),
        Column::new("SEATS"),
        Column::new("WORKSPACES").optional(2),
        Column::new("LAST SEEN"),
    ]);
    for room in rooms {
        table.push(room_cells(room));
    }
    table
}

fn room_cells(room: &Room) -> [Cell; 8] {
    let seats = match room.seats.planned {
        Some(planned) => format!("{}/{planned} held", room.seats.held),
        None => format!("{} joined (no roster)", room.seats.joined),
    };
    let workspaces = (!room.workspaces.is_empty())
        .then(|| room.workspaces.join(", ").escape_debug().to_string());
    let stamp = |value: Option<&str>| Cell::from(short_time(value, today()));
    [
        Cell::new(room.room.escape_debug().to_string()),
        Cell::new(room.status.as_str()),
        stamp(room.opened_at.as_deref()),
        stamp(room.closed_at.as_deref()),
        Cell::from(room.closed_by.clone()),
        Cell::new(seats),
        Cell::from(workspaces),
        stamp(room.last_seen.as_deref()),
    ]
}

fn view_human(view: &View, mode: Mode) -> ExitCode {
    let mut sink = Sink::stdio(terminal::decide(mode));
    let mut title = format!("room {}, {}", view.room, view.status.as_str());
    if view.status == Status::Closed {
        title.push_str(&format!(
            " {} by {}",
            short_time(view.closed_at.as_deref(), today()).unwrap_or_else(|| "unknown".into()),
            view.closed_by.as_deref().unwrap_or("unknown")
        ));
    }
    if view.roster_applied {
        title.push_str(&format!(
            ", roster applied {} by {}",
            short_time(view.applied_at.as_deref(), today()).unwrap_or_else(|| "unknown".into()),
            view.applied_by.as_deref().unwrap_or("unknown")
        ));
    } else {
        title.push_str(", no roster applied");
    }
    let mut written = sink.emit_text(&(), |_| title);
    if written.is_ok() {
        written = sink.emit(&(), |_| view_table(view));
    }
    terminal::finish(sink, written)
}

fn view_table(view: &View) -> Table {
    if !view.roster_applied {
        let mut table = Table::new([
            Column::new("SEAT"),
            Column::new("PRESENCE"),
            Column::new("UNREAD").right(),
        ]);
        for seat in &view.not_on_roster {
            table.push([
                Cell::new(&seat.name),
                Cell::new(presence(seat)),
                Cell::new(seat.undelivered.to_string()),
            ]);
        }
        return table;
    }
    // A narrow terminal loses `RECORD`, then `EFFORT`, `MODEL` and `WORKSPACE`; `--json` carries
    // all four.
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
    children(&mut table, &view.seats, None, "");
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
            Cell::new(&seat.name),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::absent(),
            Cell::new(presence(seat)),
            Cell::new(seat.undelivered.to_string()),
        ]);
    }
    table
}

fn children(table: &mut Table, seats: &[ViewSeat], parent: Option<&str>, indent: &str) {
    let matches: Vec<_> = seats
        .iter()
        .filter(|seat| seat.reports_to.as_deref() == parent)
        .collect();
    for (index, seat) in matches.iter().enumerate() {
        let last = index + 1 == matches.len();
        table.push([
            Cell::new(format!(
                "{}{} {}",
                indent,
                if last { "└─" } else { "├─" },
                seat.name
            )),
            Cell::new(&seat.role),
            Cell::from(seat.workspace.clone()),
            Cell::from(seat.model.clone()),
            Cell::from(seat.effort.clone()),
            Cell::from(seat.record.clone()),
            Cell::new(
                seat.live
                    .as_ref()
                    .map_or_else(|| "not joined".into(), presence),
            ),
            Cell::from(seat.live.as_ref().map(|live| live.undelivered.to_string())),
        ]);
        children(
            table,
            seats,
            Some(&seat.name),
            &format!("{}{}", indent, if last { "   " } else { "│  " }),
        );
    }
}

fn presence(seat: &formation_core::app::mail::SeatStatus) -> String {
    if seat.held == Some(true) {
        "held".into()
    } else {
        short_time(seat.seen.as_deref(), today())
            .map_or_else(|| "never seen".into(), |time| format!("seen {time}"))
    }
}
