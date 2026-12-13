//! formation owns CLI composition, dispatch and output and may import formation-core,
//! cw-app, cw-cli, clap, serde, serde_json, tempfile, time, tracing-subscriber, unicode-width
//! and (on Unix) libc.

mod cli;
mod command;
mod output;

use clap::Parser;
use std::ffi::OsString;
use std::process::ExitCode;

use command::Command;
use command::common::codex_wake;

/// Run Formation using one snapshot of its environment.
#[expect(
    clippy::disallowed_methods,
    reason = "the composition root reads the arguments and the wake children's variables once"
)]
pub fn run(env: formation_core::Env) -> ExitCode {
    let args = match cli::Cli::try_parse() {
        Ok(args) => args,
        Err(error)
            if error.use_stderr()
                && std::env::args_os().nth(1).is_some_and(|arg| arg == "hook") =>
        {
            return output::hook_usage(&error);
        }
        Err(error) => error.exit(),
    };
    if !matches!(args.command, Command::Hook(_)) {
        output::init_logging();
    }
    let env = env.with_terminal(output::attached_to_terminal());
    let snapshot = |names: &[&'static str]| -> Vec<(&'static str, OsString)> {
        names
            .iter()
            .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
            .collect()
    };
    let codex_env = snapshot(codex_wake::CHILD_ENV);
    let queue = |session: &str| codex_wake::queue(session, &codex_env);
    let update_env = snapshot(command::update::CHILD_ENV);
    command::dispatch(
        args.command,
        env,
        &queue,
        &update_env,
        std::env::current_exe().ok(),
    )
}
