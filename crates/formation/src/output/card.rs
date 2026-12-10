//! Render card results and their diagnostics.

use formation_core::Error;
use formation_core::app::card::{Outcome, Set, Shown, Warning};
use serde_json::json;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::process::ExitCode;

use super::common::json::write_json;
use super::common::{Mode, error, stdout_result};

pub(crate) fn result(result: Result<Outcome, Error>, mode: Mode) -> ExitCode {
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(failure) => {
            return match mode {
                Mode::Json => error::error(&failure),
                Mode::Human | Mode::Piped => error::plain_error(&failure),
            };
        }
    };
    match outcome {
        Outcome::Set(set) if mode == Mode::Json => write_json(&json!(set)),
        Outcome::Set(set) => print_set(&set),
        Outcome::Shown(shown) => print_card(&shown, mode),
    }
}

fn print_set(set: &Set) -> ExitCode {
    let mut summary = Vec::new();
    for (verb, labels) in [
        ("set", &set.set),
        ("removed", &set.removed),
        ("unchanged", &set.unchanged),
    ] {
        if !labels.is_empty() {
            summary.push(format!("{verb} {}", labels.join(", ")));
        }
    }
    let lead = if summary.is_empty() {
        String::new()
    } else {
        format!("{}; ", summary.join("; "))
    };
    let noun = if set.lines == 1 { "line" } else { "lines" };
    stdout_result(writeln!(
        io::stdout().lock(),
        "{} {}: {lead}{} {noun} filed",
        cw_cli::escape(&set.room),
        cw_cli::escape(&set.seat),
        set.lines,
    ))
}

fn print_card(card: &Shown, mode: Mode) -> ExitCode {
    for warning in &card.warnings {
        let mut err = io::stderr().lock();
        let result = match warning {
            Warning::OlderRoster { routes_stored } => {
                let extra = if *routes_stored { "" } else { ", may message" };
                writeln!(
                    err,
                    "roster version 2 omits skill, house rules, crew, repo{extra}; apply a version 3 roster"
                )
            }
            Warning::NoFiledLines => {
                writeln!(err, "no lines filed for {}", cw_cli::escape(&card.seat))
            }
        };
        let _ = result;
    }

    let text = card_text(card);
    match mode {
        Mode::Json => write_json(&json!({
            "room": card.room,
            "seat": card.seat,
            "role": card.role,
            "filed_at": card.filed_at,
            "filed_by": card.filed_by,
            "lines": card.lines,
            "text": text,
        })),
        Mode::Human | Mode::Piped => stdout_result(io::stdout().lock().write_all(text.as_bytes())),
    }
}

fn card_text(card: &Shown) -> String {
    let seat = cw_cli::escape(&card.seat);
    let role = cw_cli::escape(&card.role);
    let room = cw_cli::escape(&card.room);
    let workspace = card
        .workspace
        .as_deref()
        .map(|value| format!(" of `{}`", cw_cli::escape(value)));
    let workspace = workspace.as_deref().unwrap_or("");
    let mut text = format!(
        "You are `{seat}`, {role}{workspace} in formation `{room}`.\n\
         Read the Formation skill, then `references/role-{role}.md`, and follow its First turn.\n\n"
    );
    for line in &card.lines {
        let label = format!("{}:", line.label);
        let value = cw_cli::escape(&line.text);
        if line.label == "crew" {
            let _ = writeln!(text, "{label:13} `{value}`");
        } else {
            let _ = writeln!(text, "{label:13} {value}");
        }
    }
    text
}
