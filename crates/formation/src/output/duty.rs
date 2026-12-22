//! Duty command output: wire shape and human view of `duty.toml` checks, lists and scopes.

use cw_cli::{Cell, Column, Sink, Table};
use formation_core::app::duty::{Check, Instruction, Listing, Outcome, View};
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;
use super::common::text::display_line;
use super::common::{json, stdout_result, terminal};

/// The authority line every human view ends with.
const INERT: &str = "text only; grants no authority, waiver or route";

pub(crate) fn result(result: Result<Outcome, formation_core::Error>, mode: Mode) -> ExitCode {
    match result {
        Ok(Outcome::Assigned(seats)) => {
            if mode == Mode::Json {
                return json::write_json(&serde_json::json!(seats));
            }
            let mut out = io::stdout().lock();
            stdout_result((|| {
                for seat in seats {
                    writeln!(
                        out,
                        "{} {} ({}) generation {} {}",
                        seat.group,
                        seat.seat,
                        seat.rank,
                        seat.generation.map_or_else(
                            || "unbound".to_owned(),
                            |generation| generation.to_string()
                        ),
                        seat.digest
                    )?;
                    for phase in seat.phases {
                        for item in phase.instructions {
                            writeln!(
                                out,
                                "  {} [{}] {}",
                                phase.phase.name(),
                                item.scope.name(),
                                display_line(&item.text)
                            )?;
                        }
                    }
                    writeln!(out, "  verified phases: {}", seat.verified.join(", "))?;
                    for event in seat.history {
                        writeln!(
                            out,
                            "  generation {} {} {:?} by {}: {} {} {}",
                            event.generation,
                            event.phase,
                            event.action,
                            event.actor.seat,
                            display_line(&event.reason),
                            event.artifact.as_deref().unwrap_or_default(),
                            event.recipient.map(|to| to.seat).unwrap_or_default()
                        )?;
                    }
                }
                Ok(())
            })())
        }
        Ok(Outcome::Recorded(event)) => {
            if mode == Mode::Json {
                return json::write_json(&serde_json::json!(event));
            }
            stdout_result(writeln!(
                io::stdout().lock(),
                "recorded {:?} for {} generation {}",
                event.action,
                event.phase,
                event.generation
            ))
        }
        Ok(Outcome::Checked(check)) => check_output(&check, mode),
        Ok(Outcome::Listed(listing)) => list_output(&listing, mode),
        Ok(Outcome::Shown(view)) => show_output(&view, mode),
        Err(error) if mode == Mode::Human => super::common::error::plain_error(&error),
        Err(error) => super::common::error::error(&error),
    }
}

fn check_output(check: &Check, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(check));
    }
    let scopes = check
        .scopes
        .iter()
        .map(|scope| scope.name())
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = io::stdout().lock();
    stdout_result((|| {
        writeln!(
            out,
            "valid         {}",
            display_line(&check.path.to_string_lossy())
        )?;
        writeln!(out, "digest        {}", check.digest)?;
        writeln!(out, "scopes        {scopes}")?;
        writeln!(out, "instructions  {}", check.instructions)?;
        writeln!(out, "authority     {INERT}")
    })())
}

fn list_output(listing: &Listing, mode: Mode) -> ExitCode {
    if listing.instructions.is_empty() {
        let _ = writeln!(
            io::stderr().lock(),
            "No duty instructions in {}: every phase is blank.",
            display_line(&listing.path.to_string_lossy())
        );
    }
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(listing));
    }
    let mut sink = Sink::stdio(terminal::decide(mode));
    let written = sink.emit(&(), |_| list_table(&listing.instructions));
    terminal::finish(sink, written)
}

fn list_table(instructions: &[Instruction]) -> Table {
    let mut table = Table::new([
        Column::new("SCOPE"),
        Column::new("PHASE"),
        Column::new("TEXT").truncatable(),
    ]);
    for instruction in instructions {
        table.push([
            Cell::new(instruction.scope.name()),
            Cell::new(instruction.phase.name()),
            Cell::new(display_line(&instruction.text).into_owned()),
        ]);
    }
    table
}

fn show_output(view: &View, mode: Mode) -> ExitCode {
    if mode == Mode::Json {
        return json::write_json(&serde_json::json!(view));
    }
    let mut out = io::stdout().lock();
    stdout_result((|| {
        writeln!(out, "scope         {}", view.scope.name())?;
        writeln!(
            out,
            "file          {}",
            display_line(&view.path.to_string_lossy())
        )?;
        writeln!(out, "digest        {}", view.digest)?;
        writeln!(out, "authority     {INERT}")?;
        for phase in &view.phases {
            writeln!(out, "{}:", phase.phase.name())?;
            if phase.instructions.is_empty() {
                writeln!(out, "  (none)")?;
            }
            for instruction in &phase.instructions {
                writeln!(
                    out,
                    "  [{}] {}",
                    instruction.scope.name(),
                    display_line(&instruction.text)
                )?;
            }
        }
        Ok(())
    })())
}
