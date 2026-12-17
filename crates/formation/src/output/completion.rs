//! `formation completions` output: the kit's shell script, written verbatim to stdout.

use clap::ArgMatches;
use cw_cli::{Sink, completion};
use std::process::ExitCode;

use super::Mode;
use super::common::terminal;

/// Write the completion script for the shell `matches` names, generated from `command`.
pub(crate) fn write(matches: &ArgMatches, command: &clap::Command) -> ExitCode {
    let mut sink = Sink::stdio(terminal::decide(Mode::Human));
    if !completion::handle(matches, command, &mut sink) {
        return super::failure(&"no completion script for this invocation");
    }
    terminal::finish(sink, Ok(()))
}
