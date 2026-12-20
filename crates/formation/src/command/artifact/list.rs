//! `formation artifact list` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::artifact::{self, Command, ListRequest};
use std::process::ExitCode;

use super::{StatusArg, VisibilityArg, scoped_env};
use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

/// List artifacts or export portable references for a group.
#[derive(Args)]
#[command(after_help = "\
Reads artifact metadata and immutable originating seat attribution from formation.sqlite3 without
creating any directory or writing events. Raw file contents never appear in summaries or exports,
and restricted external references are always redacted.

Pass --successor from an active joined session in a distinct successor group to list only handoff
artifacts from the target group without copying or moving files.

Artifact commands require a version 2 group ID from formation.sqlite3; --group directory paths are
refused. A bound session may omit --as; when supplied, --as must match its recorded seat. Without a
bound session, --as selects a joined seat that is not session-bound.

Examples:
  formation --cli-version 2 artifact list --group g-23 --json
  formation --cli-version 2 artifact list --group g-23 --export-refs --json
  formation --cli-version 2 artifact list --group g-23 --successor --json")]
pub(super) struct List {
    /// Keep artifacts with this status.
    #[arg(long, value_enum)]
    status: Option<StatusArg>,
    /// Keep artifacts with this visibility policy.
    #[arg(long, value_enum)]
    visibility: Option<VisibilityArg>,
    /// Emit only portable machine-readable citations for ready visible artifacts.
    #[arg(long)]
    export_refs: bool,
    /// Cite handoff artifacts from a prior group as an active seat in a distinct successor group.
    #[arg(long)]
    successor: bool,
    /// Verified joined seat; sessionless or matching the bound session.
    #[arg(long = "as", value_name = "SEAT")]
    as_seat: Option<String>,
    /// Legacy alias for --group.
    #[arg(long = "room", value_name = "NAME|PATH", hide = true)]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: List) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: None,
            require_explicit: false,
            command_name: "artifact list",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };

    let env = scoped_env(env, target, args.as_seat.as_deref());
    let request = ListRequest {
        status: args.status.map(Into::into),
        visibility: args.visibility.map(Into::into),
        export_refs: args.export_refs,
        successor: args.successor,
        as_seat: args.as_seat,
    };
    artifact::exec(&env, Command::List(request), |result| {
        output::artifact_result(result, mode)
    })
}
