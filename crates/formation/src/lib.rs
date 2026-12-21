//! formation owns CLI composition, dispatch and output and may import formation-core,
//! cw-app, cw-cli, clap, serde, serde_json, tempfile, time, tracing-subscriber, unicode-width
//! and (on Unix) libc.

mod cli;
mod command;
mod output;

use clap::FromArgMatches;
use std::ffi::OsString;
use std::process::ExitCode;

use command::Command;
use command::common::codex_wake;
use command::common::contract::{CliVersion, GlobalOptions};

/// Run Formation using one snapshot of its environment.
#[expect(
    clippy::disallowed_methods,
    reason = "the composition root reads the arguments and the children's variables once"
)]
pub fn run(env: formation_core::Env) -> ExitCode {
    let argv: Vec<_> = std::env::args_os().collect();
    let hook_invocation = is_hook_invocation(&argv);
    let selected_version = selected_cli_version(&argv);
    let matches = match cli::root_for(selected_version).try_get_matches_from(&argv) {
        Ok(matches) => matches,
        Err(error) if error.use_stderr() && hook_invocation => {
            return output::hook_usage(&error);
        }
        Err(error) => error.exit(),
    };
    // Clap propagates global options after validation, so one occurrence on each
    // side of a subcommand otherwise silently replaces the first value.
    for (flag, message) in [
        (
            b"--cli-version".as_slice(),
            "--cli-version cannot be used multiple times\n",
        ),
        (
            b"--group".as_slice(),
            "--group cannot be used multiple times\n",
        ),
        (
            b"--room".as_slice(),
            "--room cannot be used multiple times\n",
        ),
    ] {
        if count_option(&argv, flag) > 1 {
            let error = clap::Error::raw(clap::error::ErrorKind::ArgumentConflict, message);
            if hook_invocation {
                return output::hook_usage(&error);
            }
            error.exit();
        }
    }
    if matches.subcommand_name() == Some("completions") {
        if matches.get_one::<String>("group").is_some() {
            return output::contract_usage_error(
                "group_not_supported",
                "--group cannot be used with completions",
                output::resolve_mode(false),
            );
        }
        return output::completions(&matches, &cli::completion_root(selected_version));
    }
    let args = match cli::Cli::from_arg_matches(&matches) {
        Ok(args) => args,
        Err(error) => error.exit(),
    };
    if !matches!(args.command, Command::Hook(_)) {
        output::init_logging();
    }
    let global = GlobalOptions {
        cli_version: args.cli_version,
        group: args.group,
    };
    let env = env
        .with_terminal(output::attached_to_terminal())
        .with_cli_v2(global.cli_version == CliVersion::V2);
    let snapshot = |names: &[&'static str]| -> Vec<(&'static str, OsString)> {
        names
            .iter()
            .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
            .collect()
    };
    let codex_env = snapshot(codex_wake::CHILD_ENV);
    let queue = |session: &str| codex_wake::queue(session, &codex_env);
    let update_env = snapshot(command::update::CHILD_ENV);
    let host_env = snapshot(command::common::host::CHILD_ENV);
    command::dispatch(
        args.command,
        global,
        env,
        &queue,
        command::ChildEnv {
            update: &update_env,
            host: &host_env,
        },
        std::env::current_exe().ok(),
    )
}

fn count_option(argv: &[OsString], flag: &[u8]) -> usize {
    let mut prefix = Vec::with_capacity(flag.len() + 1);
    prefix.extend_from_slice(flag);
    prefix.push(b'=');
    argv.iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .filter(|arg| {
            let bytes = arg.as_encoded_bytes();
            bytes == flag || bytes.starts_with(&prefix)
        })
        .count()
}

/// Detect whether `argv` selects `--cli-version 2` before `--` so help and versioned subcommand
/// metadata render for the requested contract version.
fn selected_cli_version(argv: &[OsString]) -> CliVersion {
    let mut index = 1;
    while let Some(arg) = argv.get(index) {
        let bytes = arg.as_encoded_bytes();
        if bytes == b"--" {
            break;
        }
        if bytes == b"--cli-version" {
            if argv
                .get(index + 1)
                .is_some_and(|value| value.as_encoded_bytes() == b"2")
            {
                return CliVersion::V2;
            }
            index += 2;
            continue;
        }
        if bytes == b"--cli-version=2" {
            return CliVersion::V2;
        }
        index += 1;
    }
    CliVersion::V1
}

/// Whether `argv` invokes `formation hook`, ignoring leading root options.
fn is_hook_invocation(argv: &[OsString]) -> bool {
    let mut index = 1;
    while let Some(arg) = argv.get(index) {
        let bytes = arg.as_encoded_bytes();
        if bytes == b"--" {
            return false;
        }
        if bytes == b"--cli-version" || bytes == b"--group" {
            index += 2;
            continue;
        }
        if bytes.starts_with(b"--cli-version=") || bytes.starts_with(b"--group=") {
            index += 1;
            continue;
        }
        if bytes.starts_with(b"-") {
            return false;
        }
        return arg == "hook";
    }
    false
}
