//! Owns translation of CLI arguments into Formation app commands and may import
//! formation-core, output, clap, serde_json, tempfile and (on Unix) libc.

pub(crate) mod common;
pub(crate) mod duty;
pub(crate) mod grant;
pub(crate) mod group;
pub(crate) mod hook;
pub(crate) mod house;
pub(crate) mod init;
pub(crate) mod mail;
pub(crate) mod rank;
pub(crate) mod request;
pub(crate) mod roster;
pub(crate) mod rule;
pub(crate) mod status;
pub(crate) mod unit;
pub(crate) mod update;
pub(crate) mod watch;

use clap::Subcommand;
use formation_core::Env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use common::contract::{self, GlobalOptions};

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Open, inspect and staff groups and read historical shifts.
    Group(group::Group),
    /// Show a read-only overview of the group.
    Status(status::Status),
    /// Manage individual seats and their live briefs within a group.
    Roster(roster::Roster),
    /// Add, move, change and retire companies, platoons and squads.
    Unit(unit::Unit),
    /// Show each rank's duties, limits and commands.
    Rank(rank::Rank),
    /// Read duties, and report or verify them by phase.
    Duty(duty::Duty),
    /// Exchange messages in a private local group.
    Mail(mail::Mail),
    /// Manage the group's watches and wait for probe results.
    Watch(watch::Watch),
    /// Hand unread mail to a Claude Code, Codex or Antigravity session.
    Hook(hook::Hook),
    /// Manage delegated authority grants and check what a seat settles.
    Grant(grant::Grant),
    /// Validate and load the house catalog of grants, classes, subjects and rules.
    House(house::House),
    /// List and inspect standing rules in the group.
    Rule(rule::Rule),
    /// File, route and decide requests under delegated authority.
    Request(request::Request),
    /// Set up Formation: install its skill and provider hooks.
    Init(init::Init),
    /// Install a Formation release and bring its files up to date.
    Update(update::Update),
    /// Remove unchanged skills and hooks installed by formation init.
    Uninstall(init::Uninstall),
}

/// Allowlisted variables snapshotted once for the children Formation starts.
#[derive(Clone, Copy)]
pub(crate) struct ChildEnv<'a> {
    /// Host paths for the local Codex hook listing.
    pub(crate) codex: &'a [(&'static str, OsString)],
    /// Variables for `formation update`'s children.
    pub(crate) update: &'a [(&'static str, OsString)],
    /// Variables for host adapter requests.
    pub(crate) host: &'a [(&'static str, OsString)],
    /// Non-credential paths for the linked Scribe group.
    pub(crate) scribe: &'a [(&'static str, OsString)],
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
        Command::Uninstall(args) => {
            if global.group.is_some() {
                return contract::reject_group_for_command(
                    "uninstall",
                    crate::output::resolve_mode(args.json),
                );
            }
            init::uninstall(&env, args)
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
        Command::Group(args) => group::run(&env, &global, args, children.host),
        Command::Status(args) => status::run(env, &global, args, children.codex),
        Command::Roster(args) => roster::run(&env, &global, args),
        Command::Unit(args) => unit::run(&env, &global, args),
        Command::Rank(args) => rank::run(&env, &global, args),
        Command::Duty(args) => duty::run(&env, &global, args),
        Command::Mail(args) => mail::run(env, &global, args, queue, children),
        Command::Hook(args) => {
            if global.group.is_some() {
                return crate::output::hook_error("hook_usage", "--group cannot be used with hook");
            }
            hook::run(&env, args, queue)
        }
        Command::Watch(args) => watch::run(env, &global, args, queue),
        Command::Grant(args) => grant::run(env, &global, args, queue),
        Command::House(args) => house::run(env, &global, args, queue),
        Command::Rule(args) => rule::run(env, &global, args),
        Command::Request(args) => request::run(env, &global, args, queue),
    }
}
