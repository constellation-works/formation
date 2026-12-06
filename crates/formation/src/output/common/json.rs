//! Shared JSON stdout serialization for Formation commands.

use serde_json::Value;
use std::io::{self, Write};
use std::process::ExitCode;

use super::stdout_result;

pub(crate) fn write_json(value: &Value) -> ExitCode {
    let mut out = io::stdout().lock();
    stdout_result(
        serde_json::to_writer(&mut out, value)
            .map_err(io::Error::from)
            .and_then(|()| writeln!(out)),
    )
}
