use std::io;
use std::process::ExitCode;

use crate::output::common::stdout_result;

#[test]
fn ordinary_stdout_results_map_to_exit_codes() {
    assert_eq!(stdout_result(Ok(())), ExitCode::SUCCESS);
    assert_eq!(
        stdout_result(Err(io::Error::from(io::ErrorKind::BrokenPipe))),
        ExitCode::SUCCESS
    );
    assert_eq!(
        stdout_result(Err(io::Error::other("synthetic write failure"))),
        ExitCode::FAILURE
    );
}
