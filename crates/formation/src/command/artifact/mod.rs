//! `formation artifact` subcommands (`add`, `list`, `show`) for durable shift evidence.

mod add;
mod list;
mod show;

use clap::{Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::artifact::{ArtifactStatus, ArtifactVisibility};
use std::process::ExitCode;

use crate::command::common::contract::GlobalOptions;

/// Preserve, list and verify shift evidence artifacts.
#[derive(Args)]
pub(crate) struct Artifact {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Save a regular file or restricted external reference into a group's artifact ledger.
    Add(add::Add),
    /// List artifacts or export portable references for a group.
    List(list::List),
    /// Show metadata, originating seat attribution and optional integrity verification by ID.
    Show(show::Show),
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum VisibilityArg {
    /// Private to the originating group's verified seats and local operator inspection.
    #[value(name = "group-private", alias = "group_private")]
    GroupPrivate,
    /// Readable by the originating group and authorized successor groups via `--successor`.
    #[value(name = "handoff")]
    Handoff,
    /// Opaque external reference storing no local bytes; always redacted in summaries and exports.
    #[value(name = "restricted-reference", alias = "restricted_reference")]
    RestrictedReference,
}

impl From<VisibilityArg> for ArtifactVisibility {
    fn from(value: VisibilityArg) -> Self {
        match value {
            VisibilityArg::GroupPrivate => Self::GroupPrivate,
            VisibilityArg::Handoff => Self::Handoff,
            VisibilityArg::RestrictedReference => Self::RestrictedReference,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum StatusArg {
    Ready,
    Pending,
    Failed,
}

impl From<StatusArg> for ArtifactStatus {
    fn from(value: StatusArg) -> Self {
        match value {
            StatusArg::Ready => Self::Ready,
            StatusArg::Pending => Self::Pending,
            StatusArg::Failed => Self::Failed,
        }
    }
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Artifact) -> ExitCode {
    match args.action {
        Action::Add(args) => add::run(env, global, args),
        Action::List(args) => list::run(env, global, args),
        Action::Show(args) => show::run(env, global, args),
    }
}

pub(super) fn scoped_env(env: &Env, target: Option<String>, as_seat: Option<&str>) -> Env {
    let seat_hint = as_seat
        .filter(|seat| !matches!(*seat, "admiral" | "general"))
        .map(str::to_owned);
    env.clone().with_mail_options(target, seat_hint)
}
