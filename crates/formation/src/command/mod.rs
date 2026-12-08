//! Owns translation of CLI arguments into Formation app commands and may import
//! formation-core, output, clap, serde_json and (on Unix) libc.

pub(crate) mod common;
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

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Install the Formation skill and provider hooks from this binary.
    Init(init::Init),
    /// Install a Formation release, then refresh the skill and hooks.
    Update(update::Update),
    /// Show a read-only overview of the room.
    Status(status::Status),
    /// Inspect a shift roster.
    Roster(roster::Roster),
    /// Exchange messages in a private local room.
    Mail(mail::Mail),
    /// Hand unread mail to a Claude Code, Codex or Antigravity session.
    Hook(hook::Hook),
    /// Manage the room's watches and wait for probe results.
    Watch(watch::Watch),
    /// Manage delegated authority grants and check what a seat settles.
    Grant(grant::Grant),
    /// Validate and load the house catalog of grants, classes, subjects and rules.
    House(house::House),
    /// List and inspect standing rules in the room.
    Rule(rule::Rule),
    /// File, route and decide requests under delegated authority.
    Request(request::Request),
}
