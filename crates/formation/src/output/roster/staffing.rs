//! Output rendering for group openings, plan applications and group updates.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::roster::{
    GroupChangeReport, GroupOpening, PlanApplication, SeatPickup, StaffedSeat, Staffing,
    StartReport,
};
use std::io::Write;
use std::process::ExitCode;

use crate::output::Mode;
use crate::output::common::{json, terminal};

pub(super) fn opening_output(opening: &GroupOpening, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(opening));
    }
    let staffing = &opening.staffing;
    let mut header = format!(
        "group {} {} from attempt {} (rev {}, {})",
        staffing.group.escape_debug(),
        opening.outcome.as_str(),
        staffing.opening_attempt.escape_debug(),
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
            staffing.group.escape_debug(),
            staffing.revision
        )
    } else if application.confirm_required {
        format!(
            "group {} preview at rev {}: {counts}; pass --confirm to apply",
            staffing.group.escape_debug(),
            application.expected_revision
        )
    } else {
        format!(
            "group {} unchanged at rev {}: {counts}",
            staffing.group.escape_debug(),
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
        report.group.escape_debug(),
        report.status.as_str(),
        report.revision
    );
    if let Some(title) = report.title.as_deref() {
        line.push_str(&format!(", title {:?}", title));
    }
    if let Some(reason) = report.suspended_reason.as_deref() {
        line.push_str(&format!(" ({})", reason.escape_debug()));
    }
    line.push_str(&format!(
        "; {} planned seats and {} joined seats kept",
        report.agent_seats, report.joined_seats
    ));
    let mut out = std::io::stdout().lock();
    crate::output::common::stdout_result(writeln!(out, "{line}"))
}

pub(super) fn start_output(report: &StartReport, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(report));
    }
    let header = format!(
        "group {}: {} online, {} pending manual, {} failed, {} uncertain of {} agent seats",
        report.group.escape_debug(),
        report.online,
        report.pending_manual,
        report.failed,
        report.uncertain,
        report.agent_seats
    );
    let mut notes: Vec<String> = report
        .seats
        .iter()
        .filter_map(|seat| {
            seat.action
                .as_deref()
                .map(|action| format!("{}: {}", seat.seat.escape_debug(), action.escape_debug()))
        })
        .collect();
    notes.extend(
        report
            .notices
            .iter()
            .map(|notice| format!("notice: {}", notice.escape_debug())),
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
        staffing.battalion.escape_debug(),
        staffing.colonel.escape_debug(),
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
            Cell::new(seat.name.escape_debug().to_string()),
            Cell::new(seat.rank),
            Cell::from(
                seat.unit
                    .as_deref()
                    .or(seat.subject.as_deref())
                    .map(|unit| unit.escape_debug().to_string()),
            ),
            Cell::new(seat.reports_to.escape_debug().to_string()),
            Cell::from(seat.provider.clone()),
            Cell::new(seat.start.clone()),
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
            Cell::new(seat.seat.escape_debug().to_string()),
            Cell::new(seat.outcome.as_str()),
            Cell::new(seat.start),
            Cell::from(
                seat.session_id
                    .as_deref()
                    .map(|id| id.escape_debug().to_string()),
            ),
            Cell::from(
                seat.host_model
                    .as_deref()
                    .map(|model| model.escape_debug().to_string()),
            ),
            Cell::from(seat.generation.map(|generation| generation.to_string())),
        ]);
    }
    table
}
