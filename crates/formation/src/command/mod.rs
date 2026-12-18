//! Owns translation of CLI arguments into Formation app commands and may import
//! formation-core, output, clap, serde_json, tempfile and (on Unix) libc.

pub(crate) mod card;
pub(crate) mod common;
pub(crate) mod grant;
pub(crate) mod hook;
pub(crate) mod house;
pub(crate) mod init;
pub(crate) mod mail;
pub(crate) mod procedure;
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

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show a read-only overview of the room.
    Status(status::Status),
    /// Inspect a shift roster.
    Roster(roster::Roster),
    /// File and read seat cards.
    Card(card::Card),
    /// Inspect and record seats' startup and closing procedure duties.
    Procedure(procedure::Procedure),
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

/// Route a parsed command to its handler. The composition root resolves the
/// environment snapshot, the wake queue, the update child environment and the
/// current executable, and passes them in.
pub(crate) fn dispatch(
    command: Command,
    env: Env,
    queue: &dyn Fn(&str) -> bool,
    update_env: &[(&'static str, OsString)],
    current_exe: Option<PathBuf>,
) -> ExitCode {
    match command {
        Command::Init(args) => init::run(&env, args),
        Command::Update(args) => update::run(&env, args, current_exe, update_env),
        Command::Status(args) => status::run(env, args),
        Command::Roster(args) => roster::run(&env, args),
        Command::Card(args) => card::run(env, args),
        Command::Mail(args) => mail::run(env, args, queue),
        Command::Hook(args) => hook::run(&env, args),
        Command::Watch(args) => watch::run(env, args, queue),
        Command::Grant(args) => grant::run(env, args, queue),
        Command::House(args) => house::run(env, args, queue),
        Command::Rule(args) => rule::run(env, args),
        Command::Procedure(args) => procedure::run(env, args),
        Command::Request(args) => request::run(env, args, queue),
    }
}

/// Refuse selectors split across a parent global flag and its subcommand.
fn duplicate_room(flag: &Option<String>, positional: &Option<String>) -> bool {
    if flag.is_some() && positional.is_some() {
        let _ = clap::Error::raw(
            clap::error::ErrorKind::ArgumentConflict,
            "ROOM cannot be used with --room\n",
        )
        .print();
        true
    } else {
        false
    }
}
