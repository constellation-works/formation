//! Shared error formatting and stderr output for Formation commands.

use serde_json::Value;
use std::error::Error as StdError;
use std::fmt::Display;
use std::io::{self, Write};
use std::process::ExitCode;

use super::Mode;

pub(crate) fn error(error: &formation_core::Error) -> ExitCode {
    write_json_error(&error_payload(error))
}

/// Render a command refusal on stderr: one plain line for a person, one JSON object otherwise.
pub(crate) fn refusal(refused: &formation_core::Error, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        plain_error(refused)
    } else {
        error(refused)
    }
}

/// Render a command input failure on stderr: one plain line for a person, one JSON object
/// otherwise.
pub(crate) fn input_failure(code: &str, error: &dyn Display, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        plain_error(error)
    } else {
        write_json_error(&serde_json::json!({
            "code": code,
            "error": error.to_string(),
        }))
    }
}

pub(in crate::output) fn usage_error(error: &formation_core::Error) -> ExitCode {
    write_usage_error(&error_payload(error))
}

pub(in crate::output) fn failure(error: &dyn Display) -> ExitCode {
    let _ = writeln!(io::stderr().lock(), "formation: {error}");
    ExitCode::FAILURE
}

pub(in crate::output) fn write_json_error(value: &Value) -> ExitCode {
    let mut err = io::stderr().lock();
    let _ = super::json::to_writer(&mut err, value).and_then(|()| writeln!(err));
    ExitCode::FAILURE
}

fn write_usage_error(value: &Value) -> ExitCode {
    let mut err = io::stderr().lock();
    let _ = super::json::to_writer(&mut err, value).and_then(|()| writeln!(err));
    ExitCode::from(2)
}

/// Render an error's sentence followed by each distinct cause in its source chain.
pub(in crate::output) fn message(error: &formation_core::Error) -> String {
    let mut text = error.to_string();
    let mut source = StdError::source(error);
    while let Some(cause) = source {
        let part = cause.to_string();
        if !part.is_empty() && !text.contains(&part) {
            text.push_str(": ");
            text.push_str(&part);
        }
        source = cause.source();
    }
    text
}

fn error_payload(error: &formation_core::Error) -> Value {
    serde_json::json!({
        "code": error.code(),
        "error": message(error),
    })
}

/// Print `error: <message>` for a person reading the terminal on one line (STD-08 §R10).
/// A room path can carry line separators; the human form collapses them to spaces
/// so the diagnostic never spans lines. Other controls are visibly escaped. The JSON form keeps
/// the complete message.
pub(in crate::output) fn plain_error(error: &dyn Display) -> ExitCode {
    let single = single_line(&error.to_string());
    let _ = writeln!(io::stderr().lock(), "error: {}", cw_cli::escape(&single));
    ExitCode::FAILURE
}

pub(in crate::output) fn plain_usage_error(error: &dyn Display) -> ExitCode {
    let single = single_line(&error.to_string());
    let _ = writeln!(io::stderr().lock(), "error: {}", cw_cli::escape(&single));
    ExitCode::from(2)
}

/// Print a contract or selector usage error on stderr and exit 2.
pub(crate) fn contract_usage_error(code: &str, message: &str, mode: Mode) -> ExitCode {
    if mode == Mode::Human {
        plain_usage_error(&message)
    } else {
        write_usage_error(&serde_json::json!({
            "code": code,
            "error": message,
        }))
    }
}

/// Finish a clap parse outcome that is not a hook invocation. Help and version
/// keep clap's own stdout exit; a usage error reaches stderr through the sink,
/// one escaped line per line of clap's text, with clap's exit code. Clap repeats
/// an unknown argument as typed, so its controls must not reach a terminal raw.
pub(crate) fn clap_usage_error(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() {
        error.exit()
    }
    let rendered = error.render().to_string();
    let mut sink = cw_cli::Sink::stdio(super::terminal::decide(Mode::Human));
    sink.notice_lines(rendered.lines());
    ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2))
}

/// Collapse line separators to spaces so a human diagnostic stays on one stderr line.
fn single_line(message: &str) -> String {
    message.replace(
        [
            '\n', '\r', '\u{000B}', '\u{000C}', '\u{0085}', '\u{2028}', '\u{2029}',
        ],
        " ",
    )
}
