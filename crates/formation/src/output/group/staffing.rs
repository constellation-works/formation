//! Output rendering for group openings, plan applications and group updates.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::group::{
    GroupChangeReport, GroupOpening, PickupOutcome, PlanApplication, SeatPickup, StaffedSeat,
    Staffing, StartReport,
};
use std::io::Write;
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::text::display_line;
use crate::output::common::{json, terminal};

pub(super) fn opening_output(opening: &GroupOpening, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(opening));
    }
    let staffing = &opening.staffing;
    let mut header = format!(
        "group {} {} from attempt {} (rev {}, {})",
        display_line(&staffing.group),
        opening.outcome.as_str(),
        display_line(&staffing.opening_attempt),
        staffing.revision,
        staffing.status.as_str()
    );
    if let Some(prior) = &opening.predecessor {
        let revision = prior
            .source
            .revision
            .map_or_else(String::new, |rev| format!(" at revision {rev}"));
        let handoff = if prior.handoff_available {
            "available"
        } else {
            "unavailable"
        };
        header.push_str(&format!(
            "\npredecessor {}{revision}  handoff {handoff}",
            prior.source.group
        ));
    }
    emit(mode, &header, staffing)
}

pub(super) fn application_output(application: &PlanApplication, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(application));
    }
    let staffing = &application.staffing;
    let counts = format!(
        "{} added, {} changed, {} removed, {} unchanged",
        application.added.len(),
        application.changed.len(),
        application.removed.len(),
        application.unchanged
    );
    let header = if application.applied {
        format!(
            "group {} applied at rev {}: {counts}",
            display_line(&staffing.group),
            staffing.revision
        )
    } else if application.confirm_required {
        format!(
            "group {} preview at rev {}: {counts}; pass --confirm to apply",
            display_line(&staffing.group),
            application.expected_revision
        )
    } else {
        format!(
            "group {} unchanged at rev {}: {counts}",
            display_line(&staffing.group),
            staffing.revision
        )
    };
    emit(mode, &header, staffing)
}

pub(super) fn change_output(report: &GroupChangeReport, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(report));
    }
    let mut line = format!(
        "group {} {} at rev {}",
        display_line(&report.group),
        report.status.as_str(),
        report.revision
    );
    if let Some(title) = report.title.as_deref() {
        line.push_str(&format!(", title \"{}\"", display_line(title)));
    }
    if let Some(reason) = report.suspended_reason.as_deref() {
        line.push_str(&format!(" ({})", display_line(reason)));
    }
    line.push_str(&format!(
        "; {} planned seats and {} joined seats kept",
        report.agent_seats, report.joined_seats
    ));
    let mut out = std::io::stdout().lock();
    crate::output::common::stdout_result((|| {
        writeln!(out, "{line}")?;
        for gap in &report.closing_duty_gaps {
            writeln!(out, "closing gap  {}", display_line(gap))?;
        }
        Ok(())
    })())
}

pub(super) fn start_output(report: &StartReport, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(report));
    }
    let joined = report
        .seats
        .iter()
        .filter(|seat| seat.outcome == PickupOutcome::Joined)
        .count();
    let manual = report
        .seats
        .iter()
        .filter(|seat| seat.outcome == PickupOutcome::Manual)
        .count();
    let header = if joined > 0 {
        format!(
            "group {}: {} online, {} joined (unverified), {} awaiting manual start, {} failed, \
             {} uncertain of {} agent seats",
            display_line(&report.group),
            report.online,
            joined,
            manual,
            report.failed,
            report.uncertain,
            report.agent_seats
        )
    } else {
        format!(
            "group {}: {} online, {} pending manual, {} failed, {} uncertain of {} agent seats",
            display_line(&report.group),
            report.online,
            report.pending_manual,
            report.failed,
            report.uncertain,
            report.agent_seats
        )
    };
    let mut notes: Vec<String> = report
        .seats
        .iter()
        .filter_map(|seat| {
            seat.action
                .as_deref()
                .map(|action| format!("{}: {}", display_line(&seat.seat), display_line(action)))
        })
        .collect();
    notes.extend(
        report
            .notices
            .iter()
            .map(|notice| format!("notice: {}", display_line(notice))),
    );
    notes.push(format!("routes granted: {}", report.grants_routes));
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink
        .emit_text(&(), |_| header.clone())
        .and_then(|()| sink.emit(&(), |_| pickup_table(&report.seats)))
        .and_then(|()| sink.emit_text(&(), |_| notes.join("\n")));
    terminal::finish(sink, written)
}

fn emit(mode: Mode, header: &str, staffing: &Staffing) -> ExitCode {
    let mut summary = format!(
        "battalion {} under {}; plan {}",
        display_line(&staffing.battalion),
        display_line(&staffing.colonel),
        staffing.plan_digest
    );
    if let Some(duty) = &staffing.duty {
        summary.push_str(&format!("; duty.toml pinned {}", duty.digest));
    }
    let footer = format!(
        "{} agent seats, {} starts pending; routes granted: {}",
        staffing.agent_seats, staffing.pending_starts, staffing.grants_routes
    );
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink
        .emit_text(&(), |_| format!("{header}\n{summary}"))
        .and_then(|()| sink.emit(&(), |_| seats_table(&staffing.seats)))
        .and_then(|()| sink.emit_text(&(), |_| footer.clone()));
    terminal::finish(sink, written)
}

fn seats_table(seats: &[StaffedSeat]) -> Table {
    let mut table = Table::new([
        Column::new("SEAT"),
        Column::new("RANK"),
        Column::new("UNIT"),
        Column::new("REPORTS TO"),
        Column::new("PROVIDER").optional(1),
        Column::new("START"),
    ]);
    for seat in seats {
        table.push([
            Cell::new(display_line(&seat.name)),
            Cell::new(seat.rank),
            Cell::from(
                seat.unit
                    .as_deref()
                    .or(seat.subject.as_deref())
                    .map(|unit| display_line(unit).into_owned()),
            ),
            Cell::new(display_line(&seat.reports_to)),
            Cell::from(
                seat.provider
                    .as_deref()
                    .map(|value| display_line(value).into_owned()),
            ),
            Cell::new(display_line(&seat.start)),
        ]);
    }
    table
}

fn pickup_table(seats: &[SeatPickup]) -> Table {
    let mut table = Table::new([
        Column::new("SEAT"),
        Column::new("OUTCOME"),
        Column::new("START"),
        Column::new("SESSION").optional(1),
        Column::new("MODEL").optional(2),
        Column::new("GEN").optional(3),
    ]);
    for seat in seats {
        table.push([
            Cell::new(display_line(&seat.seat)),
            Cell::new(seat.outcome.as_str()),
            Cell::new(seat.start),
            Cell::from(
                seat.session_id
                    .as_deref()
                    .map(|id| display_line(id).into_owned()),
            ),
            Cell::from(
                seat.host_model
                    .as_deref()
                    .map(|model| display_line(model).into_owned()),
            ),
            Cell::from(seat.generation.map(|generation| generation.to_string())),
        ]);
    }
    table
}
