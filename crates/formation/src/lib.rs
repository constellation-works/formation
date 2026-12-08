//! formation owns CLI composition, dispatch and output and may import formation-core,
//! cw-app, cw-cli, clap, serde, serde_json, time, tracing-subscriber, unicode-width and
//! (on Unix) libc.

mod cli;
mod command;
mod output;

use clap::Parser;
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
    let child_env: Vec<_> = codex_wake::CHILD_ENV
        .iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
        .collect();
    let queue = |session: &str| codex_wake::queue(session, &child_env);
    match args.command {
        Command::Init(args) => command::init::run(&env, args),
        Command::Update(args) => {
            let child_env: Vec<_> = command::update::CHILD_ENV
                .iter()
                .filter_map(|name| std::env::var_os(name).map(|value| (*name, value)))
                .collect();
            command::update::run(&env, args, std::env::current_exe().ok(), &child_env)
        }
        Command::Status(args) => command::status::run(env, args),
        Command::Roster(args) => command::roster::run(&env, args),
        Command::Mail(args) => command::mail::run(env, args, &queue),
        Command::Hook(args) => command::hook::run(&env, args),
        Command::Watch(args) => command::watch::run(env, args, &queue),
        Command::Grant(args) => command::grant::run(env, args, &queue),
        Command::House(args) => command::house::run(env, args, &queue),
        Command::Rule(args) => command::rule::run(env, args),
        Command::Request(args) => command::request::run(env, args, &queue),
    }
}
