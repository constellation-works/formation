//! Output rendering for v2 individual seat management (`roster add/list/show/update/retire`).

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::roster::{
    BriefSource, SeatDetail, SeatListEntry, SeatListing, SeatMutation, SeatRetirement,
};
use std::io::{self, Write};
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::text::display_line;
use crate::output::common::{json, stdout_result, terminal};

pub(super) fn seat_list_output(listing: &SeatListing, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(listing));
    }
    if listing.seats.is_empty() {
        let mut stderr = io::stderr().lock();
        let scope = match listing.group.as_deref() {
            Some(group) => format!(" in group {}", cw_cli::escape(group)),
            None => " across all groups".to_owned(),
        };
        let _ = writeln!(stderr, "No matching seats found{scope}.");
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| seat_list_table(listing));
    terminal::finish(sink, written)
}

pub(super) fn seat_detail_output(detail: &SeatDetail, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(detail));
    }
    stdout_result(write_seat_detail(&mut io::stdout().lock(), detail))
}

pub(super) fn seat_mutation_output(mutation: &SeatMutation, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(mutation));
    }
    let mut out = io::stdout().lock();
    let result = (|| -> io::Result<()> {
        let mut notes = Vec::new();
        if !mutation.set.is_empty() {
            notes.push(format!("set {}", mutation.set.join(", ")));
        }
        if !mutation.removed.is_empty() {
            notes.push(format!("removed {}", mutation.removed.join(", ")));
        }
        if !mutation.unchanged.is_empty() {
            notes.push(format!("unchanged {}", mutation.unchanged.join(", ")));
        }
        let suffix = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join("; "))
        };
        writeln!(
            out,
            "{} {} {} at rev {}{suffix}",
            cw_cli::escape(&mutation.detail.group),
            cw_cli::escape(&mutation.detail.seat),
            mutation.action,
            mutation.revision,
        )?;
        write_seat_detail(&mut out, &mutation.detail)
    })();
    stdout_result(result)
}

pub(super) fn seat_retirement_output(retirement: &SeatRetirement, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(retirement));
    }
    let mut line = format!(
        "{} {} ({}) retired at rev {} gen {} by {} at {}",
        cw_cli::escape(&retirement.group),
        cw_cli::escape(&retirement.seat),
        cw_cli::escape(&retirement.rank),
        retirement.revision,
        retirement.generation,
        cw_cli::escape(&retirement.retired_by),
        retirement.retired_at,
    );
    if let Some(reason) = retirement.reason.as_deref() {
        line.push_str(&format!(" ({})", cw_cli::escape(reason)));
    }
    stdout_result(writeln!(io::stdout().lock(), "{line}"))
}

fn seat_list_table(listing: &SeatListing) -> Table {
    if listing.all_groups {
        let mut table = Table::new([
            Column::new("GROUP"),
            Column::new("SEAT"),
            Column::new("RANK"),
            Column::new("UNIT").optional(2),
            Column::new("REPORTS TO").optional(3),
            Column::new("STATE"),
            Column::new("TITLE").optional(1),
        ]);
        for seat in &listing.seats {
            table.push(all_group_cells(seat));
        }
        return table;
    }
    let mut table = Table::new([
        Column::new("SEAT"),
        Column::new("RANK"),
        Column::new("UNIT").optional(2),
        Column::new("REPORTS TO").optional(3),
        Column::new("STATE"),
        Column::new("TITLE").optional(1),
    ]);
    for seat in &listing.seats {
        table.push(single_group_cells(seat));
    }
    table
}

fn all_group_cells(seat: &SeatListEntry) -> [Cell; 7] {
    [
        Cell::new(cw_cli::escape(&seat.group)),
        Cell::new(cw_cli::escape(&seat.seat)),
        Cell::new(cw_cli::escape(&seat.rank)),
        Cell::from(
            seat.unit
                .as_deref()
                .map(|unit| cw_cli::escape(unit).into_owned()),
        ),
        Cell::new(cw_cli::escape(&seat.reports_to)),
        Cell::new(seat.state),
        Cell::new(cw_cli::escape(&seat.title)),
    ]
}

fn single_group_cells(seat: &SeatListEntry) -> [Cell; 6] {
    [
        Cell::new(cw_cli::escape(&seat.seat)),
        Cell::new(cw_cli::escape(&seat.rank)),
        Cell::from(
            seat.unit
                .as_deref()
                .map(|unit| cw_cli::escape(unit).into_owned()),
        ),
        Cell::new(cw_cli::escape(&seat.reports_to)),
        Cell::new(seat.state),
        Cell::new(cw_cli::escape(&seat.title)),
    ]
}

fn write_seat_detail(out: &mut impl Write, detail: &SeatDetail) -> io::Result<()> {
    let active_word = if detail.active { "active" } else { "retired" };
    writeln!(
        out,
        "seat          {} ({}, {}, {})",
        display_line(&detail.seat),
        display_line(&detail.rank),
        active_word,
        detail.state,
    )?;
    writeln!(
        out,
        "group         {} ({})",
        display_line(&detail.group),
        detail.group_status.as_str(),
    )?;
    for line in &detail.brief.lines {
        if matches!(line.label.as_str(), "group" | "seat" | "rank") {
            continue;
        }
        let label = format!("{}:", line.label);
        let value = display_line(&line.text);
        let tag = match line.source {
            BriefSource::Group => "",
            BriefSource::Filed => " [filed]",
        };
        writeln!(out, "{label:14}{value}{tag}")?;
    }
    match (
        detail.brief.filed_by.as_deref(),
        detail.brief.filed_at.as_deref(),
    ) {
        (Some(by), Some(at)) => writeln!(
            out,
            "brief         {}/{} bytes filed by {} at {}",
            detail.brief.filed_bytes,
            detail.brief.filed_limit_bytes,
            display_line(by),
            at,
        )?,
        _ => writeln!(
            out,
            "brief         0/{} bytes filed",
            detail.brief.filed_limit_bytes,
        )?,
    }
    if let Some(retired_at) = detail.retired_at.as_deref() {
        writeln!(out, "retired       {retired_at}")?;
    }
    writeln!(out, "authority     grants no authority or routes")?;
    Ok(())
}
