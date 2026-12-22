//! The kit's terminal decision, asked with the mode Formation resolved.
//!
//! Width and colour come from the kit's `Terminal` alone (STD-01 §R17). Formation keeps its own
//! output mode, because mail's piped form is JSON and `FORMATION_FORMAT` has its own values, so it
//! always hands the kit an explicit format and the kit never reads `FORMATION_FORMAT`.

use cw_app::Env;
use cw_cli::{Error, Format, Sink, Terminal};
use std::process::ExitCode;

use super::Mode;

/// The program name the kit reads its per-program variables under.
const APP: &str = "formation";

/// Decide colour and width for this invocation, rendering in `mode`.
///
/// A human or piped view is a table: through a pipe the kit knows no width, so nothing is cut.
pub(in crate::output) fn decide(mode: Mode) -> Terminal {
    let format = match mode {
        Mode::Json => Format::Json,
        Mode::Human | Mode::Piped => Format::Table,
    };
    Terminal::detect(&Env::capture(), APP, Some(format))
}

/// The width help text wraps to: the terminal's, or none through a pipe.
pub(crate) fn help_width() -> Option<usize> {
    decide(Mode::Human).width()
}

/// Flush `sink` and map how its writes went to the exit code. A closed reader is success.
pub(in crate::output) fn finish(mut sink: Sink, written: cw_cli::Result<()>) -> ExitCode {
    match written.and_then(|()| sink.finish()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Error::Output(error)) => super::failure(&error),
        Err(Error::Encode(error)) => super::failure(&error),
        Err(error @ Error::Summaries { .. }) => super::failure(&error),
    }
}
