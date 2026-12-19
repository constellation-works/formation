//! Roster show title and table rendering for a fixed UTC date.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::mail::SeatStatus;
use formation_core::app::roster::{Status, View, ViewSeat};
use std::io::Write;
use time::Date;

use crate::output::common::time::short_time;

/// Emit a room roster's title and table for one UTC `today` date.
pub(super) fn emit<O: Write, E: Write>(
    sink: &mut Sink<O, E>,
    view: &View,
    today: Date,
) -> cw_cli::Result<()> {
    sink.emit_text(&(), |_| title(view, today))?;
    sink.emit(&(), |_| table(view, today))
}

fn title(view: &View, today: Date) -> String {
    let mut title = format!("room {}, {}", view.room, view.status.as_str());
    if view.status == Status::Closed {
        title.push_str(&format!(
            " {} by {}",
            short_time(view.closed_at.as_deref(), today).unwrap_or_else(|| "unknown".into()),
            view.closed_by.as_deref().unwrap_or("unknown")
        ));
    }
    if view.roster_applied {
        title.push_str(&format!(
            ", roster applied {} by {}",
            short_time(view.applied_at.as_deref(), today).unwrap_or_else(|| "unknown".into()),
            view.applied_by.as_deref().unwrap_or("unknown")
        ));
    } else {
        title.push_str(", no roster applied");
    }
    title
}

fn table(view: &View, today: Date) -> Table {
    if !view.roster_applied {
        let mut table = Table::new([
            Column::new("SEAT"),
            Column::new("PRESENCE"),
            Column::new("UNREAD").right(),
        ]);
        for seat in &view.not_on_roster {
            table.push([
                Cell::new(&seat.name),
                Cell::new(presence(seat, today)),
                Cell::new(seat.undelivered.to_string()),
            ]);
        }
        return table;
    }
    // A narrow terminal loses `RECORD`, then `EFFORT`, `MODEL` and `WORKSPACE`; `--json` carries
    // the complete seat data.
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
    children(&mut table, &view.seats, None, "", today);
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
            Cell::new(presence(seat, today)),
            Cell::new(seat.undelivered.to_string()),
        ]);
    }
    table
}

fn children(
    table: &mut Table,
    seats: &[ViewSeat],
    parent: Option<&str>,
    indent: &str,
    today: Date,
) {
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
            Cell::from((!seat.workspaces.is_empty()).then(|| seat.workspaces.join(", "))),
            Cell::from(seat.model.clone()),
            Cell::from(seat.effort.clone()),
            Cell::from(seat.record.clone()),
            Cell::new(
                seat.live
                    .as_ref()
                    .map_or_else(|| "not joined".into(), |live| presence(live, today)),
            ),
            Cell::from(seat.live.as_ref().map(|live| live.undelivered.to_string())),
        ]);
        children(
            table,
            seats,
            Some(&seat.name),
            &format!("{}{}", indent, if last { "   " } else { "│  " }),
            today,
        );
    }
}

fn presence(seat: &SeatStatus, today: Date) -> String {
    if seat.held == Some(true) {
        "held".into()
    } else {
        short_time(seat.seen.as_deref(), today)
            .map_or_else(|| "never seen".into(), |time| format!("seen {time}"))
    }
}
