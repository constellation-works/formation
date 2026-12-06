//! Exit policy for ordinary stdout writes.

use std::io;
use std::process::ExitCode;

/// Map an ordinary stdout write result to the command exit code.
pub(in crate::output) fn stdout_result(result: io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => super::failure(&error),
    }
}
