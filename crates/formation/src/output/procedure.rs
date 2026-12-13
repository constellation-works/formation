//! Procedure list, show and recorded-attempt output in text and JSON.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::procedure::{
    Attempt, Detail, Obligation, Outcome, Progress, Recorded, Row, item, obligation_item,
};
use formation_core::{Error, Kind};
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;
use super::common::json::write_json;
use super::common::terminal;
use super::common::time::{short_time, today};
use super::common::{error, stdout_result};

pub(crate) fn result(result: Result<Outcome, Error>, mode: Mode) -> ExitCode {
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(failure) => {
            return match (mode, failure.kind() == Kind::Usage) {
                (Mode::Json, true) => error::usage_error(&failure),
                (Mode::Json, false) => error::error(&failure),
                (_, true) => error::plain_usage_error(&failure),
                (_, false) => error::plain_error(&failure),
            };
        }
    };
    match outcome {
        Outcome::Listed(rows) => list(&rows, mode),
        Outcome::Shown(detail) if mode == Mode::Json => write_json(&serde_json::json!(detail)),
        Outcome::Shown(detail) => stdout_result(show(&mut io::stdout().lock(), &detail)),
        Outcome::Recorded(recorded) if mode == Mode::Json => {
            write_json(&serde_json::json!(recorded))
        }
        Outcome::Recorded(recorded) => stdout_result(writeln!(
            io::stdout().lock(),
            "{}",
            recorded_line(&recorded)
        )),
    }
}

/// The latest result, or why there is none.
fn status(obligation: &Obligation, joined: bool) -> &'static str {
    match obligation.status {
        Some(status) => status.as_str(),
        None if joined => "pending",
        None => "absent",
    }
}

fn list(rows: &[Row], mode: Mode) -> ExitCode {
    if rows.is_empty() {
        let _ = writeln!(io::stderr().lock(), "No procedure duties match.");
    }
    if mode == Mode::Json {
        return write_json(&serde_json::json!(rows));
    }
    if rows.is_empty() {
        return ExitCode::SUCCESS;
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| table(rows));
    terminal::finish(sink, written)
}

/// One row per duty. A narrow terminal cuts `NOTE`, then drops `ATTEMPTS`; `--json` keeps both.
fn table(rows: &[Row]) -> Table {
    let history = rows.iter().any(|row| row.attempts.is_some());
    let mut columns = vec![
        Column::new("SEAT"),
        Column::new("PHASE"),
        Column::new("WORKSPACE"),
        Column::new("STEP"),
        Column::new("EVIDENCE"),
        Column::new("STATUS"),
    ];
    if history {
        columns.push(Column::new("ATTEMPTS").right().optional(1));
    }
    columns.push(Column::new("NOTE").truncatable());
    let mut table = Table::new(columns);
    for row in rows {
        let duty = &row.obligation;
        let mut cells = vec![
            Cell::new(&row.seat),
            Cell::new(row.phase.as_str()),
            Cell::from(if duty.missing_assignment {
                Some("@missing-workspace".to_owned())
            } else {
                duty.workspace.clone()
            }),
            Cell::new(&duty.step_id),
            Cell::new(duty.evidence.as_str()),
            Cell::new(status(duty, row.incarnation.is_some())),
        ];
        if let Some(attempts) = &row.attempts {
            cells.push(Cell::new(attempts.len().to_string()));
        }
        cells.push(Cell::from(duty.reason.clone()));
        table.push(cells);
    }
    table
}

fn progress(
    out: &mut impl Write,
    label: &str,
    phase: &Progress,
    seat: &str,
    joined: bool,
) -> io::Result<()> {
    let pinned = if phase.pinned { ", closed" } else { "" };
    writeln!(
        out,
        "{label:<11} {}, {} of {} satisfied{pinned}",
        phase.state.as_str(),
        phase.satisfied,
        phase.total
    )?;
    let names = phase
        .obligations
        .iter()
        .map(|duty| {
            obligation_item(
                seat,
                duty.workspace.as_deref(),
                &duty.step_id,
                duty.missing_assignment,
            )
        })
        .collect::<Vec<_>>();
    let name_width = names.iter().map(String::len).max().unwrap_or(0);
    let evidence_width = phase
        .obligations
        .iter()
        .map(|duty| duty.evidence.as_str().len())
        .max()
        .unwrap_or(0);
    for (duty, name) in phase.obligations.iter().zip(names) {
        let mut line = format!(
            "            {name:<name_width$}  {:<evidence_width$}  {}",
            duty.evidence.as_str(),
            status(duty, joined),
        );
        if let Some(reason) = &duty.reason {
            line.push_str(&format!(" ({reason})"));
        }
        writeln!(out, "{}", cw_cli::escape(&line))?;
    }
    Ok(())
}

fn show(out: &mut impl Write, detail: &Detail) -> io::Result<()> {
    let plan = &detail.summary;
    let occupant = plan
        .incarnation
        .map_or_else(|| "never joined".to_owned(), |id| format!("occupant {id}"));
    writeln!(
        out,
        "seat        {}, {occupant}, {}",
        plan.seat, plan.readiness
    )?;
    let workspaces = if plan.workspaces.is_empty() {
        "-".to_owned()
    } else {
        plan.workspaces.join(", ")
    };
    writeln!(out, "workspaces  {workspaces}")?;
    let joined = plan.incarnation.is_some();
    progress(out, "start", &plan.start, &plan.seat, joined)?;
    progress(out, "close", &plan.close, &plan.seat, joined)?;
    if let Some(attempts) = &detail.attempts {
        let day = today();
        for (index, attempt) in attempts.iter().enumerate() {
            let label = if index == 0 { "history" } else { "" };
            writeln!(
                out,
                "{label:<11} {}",
                cw_cli::escape(&attempt_line(attempt, day))
            )?;
        }
        if attempts.is_empty() {
            writeln!(out, "history     none")?;
        }
    }
    Ok(())
}

fn attempt_line(attempt: &Attempt, day: time::Date) -> String {
    let when = short_time(attempt.recorded_at.as_deref(), day).unwrap_or_else(|| "-".into());
    let mut line = format!(
        "{when}  occupant {} {} {} attempt {} {} by {}",
        attempt.incarnation,
        attempt.phase.as_str(),
        item(
            &attempt.seat,
            attempt.workspace.as_deref(),
            &attempt.step_id
        ),
        attempt.attempt,
        attempt.status.as_str(),
        attempt.reviewer.as_deref().unwrap_or(&attempt.actor),
    );
    if let Some(reader) = &attempt.reader {
        line.push_str(&format!(" via reader {reader}"));
    }
    if let (Some(target), Some(revision)) = (&attempt.observed_target, &attempt.observed_revision) {
        line.push_str(&format!(", {target} at {revision}"));
    }
    if let Some(reference) = &attempt.evidence_ref {
        line.push_str(&format!(", ref {reference}"));
    }
    if let Some(reason) = &attempt.reason {
        line.push_str(&format!(" ({reason})"));
    }
    line
}

fn recorded_line(recorded: &Recorded) -> String {
    let attempt = &recorded.attempt;
    let outcome = if recorded.satisfied {
        "satisfied"
    } else {
        "not satisfied"
    };
    cw_cli::escape(&format!(
        "room {}: {} {} for {} ({}, attempt {}), {outcome}",
        recorded.room,
        attempt.actor,
        attempt.status.as_str(),
        recorded.item,
        attempt.phase.as_str(),
        attempt.attempt,
    ))
    .into_owned()
}
