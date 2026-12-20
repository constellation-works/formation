//! Owns translation of CLI arguments into Formation app commands and may import
//! formation-core, output, clap, serde_json, tempfile and (on Unix) libc.

pub(crate) mod artifact;
pub(crate) mod card;
pub(crate) mod common;
pub(crate) mod duty;
pub(crate) mod grant;
pub(crate) mod hook;
pub(crate) mod house;
pub(crate) mod init;
pub(crate) mod mail;
pub(crate) mod request;
pub(crate) mod roster;
pub(crate) mod rule;
pub(crate) mod status;
pub(crate) mod update;
pub(crate) mod watch;

use clap::Subcommand;
use formation_core::Env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use common::contract::{self, CliVersion, GlobalOptions};

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Open, inspect and staff groups and read historical shifts.
    Group(roster::Group),
    /// Show a read-only overview of the room.
    Status(status::Status),
    /// Inspect a shift roster.
    Roster(roster::Roster),
    /// Inspect unit definitions and deployed instances.
    Unit(roster::Unit),
    /// Inspect rank definitions.
    Rank(roster::Rank),
    /// Validate and read duties by rank and phase from duty.toml.
    Duty(duty::Duty),
    /// Preserve, list and verify shift evidence artifacts.
    Artifact(artifact::Artifact),
    /// File and read seat cards.
    Card(card::Card),
    /// Exchange messages in a private local room.
    Mail(mail::Mail),
    /// Manage the room's watches and wait for probe results.
    Watch(watch::Watch),
    /// Hand unread mail to a Claude Code, Codex or Antigravity session.
    Hook(hook::Hook),
    /// Manage delegated authority grants and check what a seat settles.
    Grant(grant::Grant),
    /// Validate and load the house catalog of grants, classes, subjects and rules.
    House(house::House),
    /// List and inspect standing rules in the room.
    Rule(rule::Rule),
    /// File, route and decide requests under delegated authority.
    Request(request::Request),
    /// Install the Formation skill and provider hooks from this binary.
    Init(init::Init),
    /// Install a Formation release, then refresh the skill and hooks.
    Update(update::Update),
}

/// Allowlisted variables snapshotted once for the children Formation starts.
#[derive(Clone, Copy)]
pub(crate) struct ChildEnv<'a> {
    /// Variables for `formation update`'s children.
    pub(crate) update: &'a [(&'static str, OsString)],
    /// Variables for host adapter requests.
    pub(crate) host: &'a [(&'static str, OsString)],
}

/// Route a parsed command to its handler. The composition root resolves the
/// environment snapshot, the wake queue, the update child environment and the
/// current executable, and passes them in.
pub(crate) fn dispatch(
    command: Command,
    global: GlobalOptions,
    env: Env,
    queue: &dyn Fn(&str) -> bool,
    children: ChildEnv<'_>,
    current_exe: Option<PathBuf>,
) -> ExitCode {
    if global.cli_version == CliVersion::V2 {
        match &command {
            Command::Roster(args) if args.is_v1_only() => {
                return contract::reject_unsupported_v2(
                    args.verb_name(),
                    "room",
                    crate::output::resolve_mode(args.json()),
                );
            }
            Command::Card(args) => {
                return contract::reject_unsupported_v2(
                    args.verb_name(),
                    "seat-card",
                    crate::output::resolve_mode(args.json()),
                );
            }
            Command::Roster(_)
            | Command::Group(_)
            | Command::Init(_)
            | Command::Update(_)
            | Command::Status(_)
            | Command::Unit(_)
            | Command::Rank(_)
            | Command::Duty(_)
            | Command::Artifact(_)
            | Command::Mail(_)
            | Command::Hook(_)
            | Command::Watch(_)
            | Command::Grant(_)
            | Command::House(_)
            | Command::Rule(_)
            | Command::Request(_) => {}
        }
    }
    match command {
        Command::Init(args) => {
            if global.group.is_some() {
                return contract::reject_group_for_command(
                    "init",
                    crate::output::resolve_mode(args.json()),
                );
            }
            init::run(&env, args)
        }
        Command::Update(args) => {
            if global.group.is_some() {
                return contract::reject_group_for_command(
                    "update",
                    crate::output::resolve_mode(args.json()),
                );
            }
            update::run(&env, args, current_exe, children.update)
        }
        Command::Group(args) => roster::run_group(&env, &global, args, children.host, current_exe),
        Command::Status(args) => status::run(env, &global, args),
        Command::Roster(args) => roster::run(&env, &global, args),
        Command::Unit(args) => roster::run_unit(&env, &global, args),
        Command::Rank(args) => roster::run_rank(&env, &global, args),
        Command::Duty(args) => duty::run(&env, &global, args),
        Command::Artifact(args) => artifact::run(&env, &global, args),
        Command::Card(args) => card::run(env, &global, args),
        Command::Mail(args) => mail::run(env, &global, args, queue),
        Command::Hook(args) => {
            if global.group.is_some() {
                return crate::output::hook_error("hook_usage", "--group cannot be used with hook");
            }
            hook::run(&env, args)
        }
        Command::Watch(args) => watch::run(env, &global, args, queue),
        Command::Grant(args) => grant::run(env, &global, args, queue),
        Command::House(args) => house::run(env, &global, args, queue),
        Command::Rule(args) => rule::run(env, &global, args),
        Command::Request(args) => request::run(env, &global, args, queue),
    }
}
