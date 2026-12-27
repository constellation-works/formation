//! Shared output primitives used by two or more Formation commands.

pub(in crate::output) mod error;
pub(crate) mod json;
pub(crate) mod logging;
pub(crate) mod mode;
mod stream;
pub(in crate::output) mod terminal;
#[cfg(test)]
mod tests;
pub(in crate::output) mod text;
pub(in crate::output) mod time;

use std::io::{self, IsTerminal, Stdout};

pub(crate) use error::clap_usage_error;
pub(crate) use error::contract_usage_error;
pub(crate) use error::error;
pub(in crate::output) use error::failure;
pub(crate) use error::input_failure;
pub(crate) use error::refusal;
pub(crate) use logging::init_logging;
pub(crate) use mode::Mode;
pub(in crate::output) use stream::stdout_result;

/// Whether the call is attached to a terminal: stdin, stdout or stderr is one.
///
/// Any of the three counts, so `formation mail inbox | less` and `echo hi | formation mail send`
/// from the operator's shell qualify. A script with every stream redirected, such as one run by
/// cron, has none.
pub(crate) fn attached_to_terminal() -> bool {
    io::stdin().is_terminal() || io::stdout().is_terminal() || io::stderr().is_terminal()
}

pub(in crate::output) fn stdout() -> (Stdout, bool) {
    let stdout = io::stdout();
    let terminal = stdout.is_terminal();
    (stdout, terminal)
}
