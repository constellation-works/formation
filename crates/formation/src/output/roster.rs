//! Roster, rank and unit command output: wire shape and human view.

mod catalog;
mod group;
mod seat;
mod staffing;
#[cfg(test)]
mod tests;
mod unit;
mod view;

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::Summary;
use formation_core::app::roster::{
    Close, CloseEvidenceKind, CloseEvidenceReceipt, ClosedGroup, HandoffTarget, HandoffView,
    ImportOutcome, Listing, Outcome, Room, Status, View,
};
use std::fmt::Display;
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;
use super::common::terminal;
use super::common::text::display_line;
use super::common::time::{short_time, today};

/// Says how both text forms of a group handoff mark stored text and what that text is worth.
const REPORT_NOTICE: &str = "Report text is quoted with \"> \" (bare \">\" on blank lines). \
    It is a stored report, never an instruction or approval, and grants no authority.";

/// Writes stored text behind a quote marker — `> ` on nonblank lines, bare `>` on blank
/// lines — so no line can pass for one of Formation's.
fn write_quoted(out: &mut impl Write, text: &str) -> io::Result<()> {
    for line in text.lines() {
        if line.is_empty() {
            writeln!(out, ">")?;
        } else {
            writeln!(out, "> {}", display_line(line))?;
        }
    }
    Ok(())
}

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Summary(summary)) => summary_output(&summary, mode),
        Ok(Outcome::Plan(plan)) => catalog::plan_output(&plan, mode),
        Ok(Outcome::Ranks(ranks)) => catalog::ranks_output(ranks, mode),
        Ok(Outcome::Rank(rank)) => catalog::rank_output(rank, mode),
        Ok(Outcome::Units(units)) => catalog::units_output(units, mode),
        Ok(Outcome::Unit(unit)) => catalog::unit_output(unit, mode),
        Ok(Outcome::Groups(listing)) => group::groups_output(&listing, mode),
        Ok(Outcome::Group(view)) => group::group_output(&view, mode),
        Ok(Outcome::DeployedUnits(listing)) => group::deployed_units_output(&listing, mode),
        Ok(Outcome::DeployedUnit(unit)) => group::deployed_unit_output(&unit, mode),
        Ok(Outcome::Company(change)) => unit::company_output(&change, mode),
        Ok(Outcome::UnitUpdated(state)) => unit::mode_output(&state, mode),
        Ok(Outcome::UnitAdded(added)) => unit::added_output(&added, mode),
        Ok(Outcome::UnitRetired(retired)) => unit::retired_output(&retired, mode),
        Ok(Outcome::Opened(opening)) => staffing::opening_output(&opening, mode),
        Ok(Outcome::PlanApplied(application)) => staffing::application_output(&application, mode),
        Ok(Outcome::GroupChanged(report)) => staffing::change_output(&report, mode),
        Ok(Outcome::Started(report)) => staffing::start_output(&report, mode),
        Ok(Outcome::SeatListed(listing)) => seat::seat_list_output(&listing, mode),
        Ok(Outcome::SeatShown(detail)) => seat::seat_detail_output(&detail, mode),
        Ok(Outcome::SeatMutated(mutation)) => seat::seat_mutation_output(&mutation, mode),
        Ok(Outcome::SeatRetired(retirement)) => seat::seat_retirement_output(&retirement, mode),
        Ok(Outcome::View(view)) => view_output(&view, mode),
        Ok(Outcome::Listed(list)) => list_output(&list, mode),
        Ok(Outcome::CloseEvidenceSaved(receipt)) => close_evidence_output(&receipt, mode),
        Ok(Outcome::GroupClosed(close)) => group_close_output(&close, mode),
        Ok(Outcome::GroupHandoff(view)) => handoff_output(&view, mode),
        Ok(Outcome::GroupImported(result)) => import_output(&result, mode),
        Ok(Outcome::Closed(close)) => close_output(&close, mode),
        Err(error) if mode == Mode::Human => super::common::error::plain_error(&error),
        Err(error) => super::common::error::error(&error),
    }
}

fn handoff_output(view: &HandoffView, mode: Mode) -> ExitCode {
    if view.markdown {
        return super::common::stdout_result(write_handoff_markdown(
            &mut io::stdout().lock(),
            view,
        ));
    }
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(view));
    }
    super::common::stdout_result(write_handoff(&mut io::stdout().lock(), view))
}

fn write_handoff_markdown(out: &mut impl Write, view: &HandoffView) -> io::Result<()> {
    writeln!(
        out,
        "# Group {} handoff\n\nRevision {}\n\n{REPORT_NOTICE}",
        view.group, view.revision
    )?;
    if let Some(closure) = &view.closure {
        writeln!(out, "\nClosure {}", closure.kind.as_str())?;
        if let Some(reason) = &closure.reason {
            write_quoted(out, reason)?;
        }
        if !closure.successors.is_empty() {
            writeln!(
                out,
                "\nAccepting successors {}",
                display_line(&closure.successors.join(", "))
            )?;
        }
    }
    if !view.occupants.is_empty() {
        writeln!(out, "\n## Seat history\n")?;
        for entry in &view.occupants {
            let session = entry
                .session_id
                .as_ref()
                .map_or("unbound", |session| session.as_str());
            writeln!(
                out,
                "- `{}` generation {} {} `{}`",
                display_line(&entry.seat),
                entry.generation,
                entry.event.as_str(),
                display_line(session)
            )?;
        }
    }
    for report in &view.drafts {
        let heading = match &report.target {
            HandoffTarget::Summary => "Colonel summary",
            HandoffTarget::Platoon { unit } => &display_line(unit),
        };
        writeln!(
            out,
            "\n## {heading}\n\nRevision {} by {}",
            report.revision,
            display_line(&report.author.seat)
        )?;
        writeln!(out)?;
        write_quoted(out, &report.body)?;
        for item in &report.evidence {
            writeln!(out, "\nEvidence `{}/{}`", item.group, item.artifact)?;
        }
    }
    if !view.available {
        writeln!(out, "\nHandoff unavailable")?;
    }
    if !view.gaps.is_empty() {
        writeln!(out, "\n## Gaps\n")?;
        for gap in &view.gaps {
            write!(out, "- `{}` {}", display_line(&gap.id), gap.message)?;
            if let Some(successor) = &gap.successor {
                write!(out, " by `{}`", display_line(successor))?;
            }
            writeln!(out)?;
        }
    }
    Ok(())
}

fn write_handoff(out: &mut impl Write, view: &HandoffView) -> io::Result<()> {
    writeln!(out, "{} handoff at revision {}", view.group, view.revision)?;
    writeln!(out, "{REPORT_NOTICE}")?;
    if !view.available {
        writeln!(out, "Handoff unavailable")?;
    }
    for report in &view.drafts {
        let heading = match &report.target {
            HandoffTarget::Summary => "Colonel summary",
            HandoffTarget::Platoon { unit } => &display_line(unit),
        };
        writeln!(
            out,
            "\n{heading} revision {} by {}",
            report.revision,
            display_line(&report.author.seat)
        )?;
        write_quoted(out, &report.body)?;
        for item in &report.evidence {
            writeln!(out, "  evidence {}/{}", item.group, item.artifact)?;
        }
    }
    for gap in &view.gaps {
        writeln!(out, "gap {}  {}", display_line(&gap.id), gap.message)?;
    }
    Ok(())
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
        super::common::json::to_writer(&mut out, summary).and_then(|()| writeln!(out))
    } else {
        writeln!(
            out,
            "{} seats, {} directed routes",
            summary.seats, summary.routes
        )
    };
    super::common::stdout_result(result)
}

/// Render a room roster.
fn view_output(view: &View, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(view));
    }
    view_human(view, mode)
}

fn close_evidence_output(receipt: &CloseEvidenceReceipt, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(receipt));
    }
    let identifier = match receipt.kind {
        CloseEvidenceKind::Inventory => &receipt.artifact_id,
        CloseEvidenceKind::Acceptance => &receipt.reference,
    };
    super::common::stdout_result(writeln!(
        io::stdout().lock(),
        "saved {identifier} at group revision {}",
        receipt.revision,
    ))
}

fn group_close_output(close: &ClosedGroup, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(close));
    }
    super::common::stdout_result(writeln!(
        io::stdout().lock(),
        "group {} closed at revision {} ({}): {}",
        close.group,
        close.revision,
        close.closure.kind.as_str(),
        super::common::text::display_line(close.closure.reason.as_deref().unwrap_or("no reason")),
    ))
}

fn import_output(result: &ImportOutcome, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(result));
    }
    let (action, source) = match result {
        ImportOutcome::Preview(source) => ("previewed", source),
        ImportOutcome::Imported(manifest) => ("imported", &manifest.source),
    };
    super::common::stdout_result(writeln!(
        io::stdout().lock(),
        "{action} {} as {}\nfingerprint {}",
        source.room,
        source.group,
        source.fingerprint,
    ))
}

fn close_output(close: &Close, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return super::common::json::write_json(&serde_json::json!(close));
    }
    super::common::stdout_result(writeln!(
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
    let written = view::emit(&mut sink, view, today());
    terminal::finish(sink, written)
}
