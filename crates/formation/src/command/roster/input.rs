//! Bounded roster standard-input reads that refuse with `roster_input`.

use std::process::ExitCode;

use crate::command::common::stdin;
use crate::output;

/// Read bounded standard input, refusing oversize or unreadable input as `roster_input`.
pub(crate) fn read_input(limit: u64, label: &str, mode: output::Mode) -> Result<Vec<u8>, ExitCode> {
    match stdin::read_bounded(limit) {
        Ok(bytes) => Ok(bytes),
        Err(error) => Err(output::input_failure(
            "roster_input",
            &error.into_io(limit, label),
            mode,
        )),
    }
}
