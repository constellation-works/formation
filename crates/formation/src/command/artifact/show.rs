//! `formation artifact show` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::artifact::{self, Command, ShowRequest};
use std::process::ExitCode;

use super::scoped_env;
use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

/// Show metadata, originating seat attribution and optional integrity verification by ID.
#[derive(Args)]
#[command(after_help = "\
Reads one artifact by immutable ID from formation.sqlite3 without creating any directory or
writing events. Raw file contents stay out of summaries and restricted external references are
always redacted.

With --verify, confirms readiness for every artifact. For local files, also verifies private
owner-only directory and file permissions, regular-file status, byte count and SHA-256 digest on
disk, refusing missing, tampered or open-permission files. For restricted external references,
checks readiness and reports recorded metadata only (verified is false; external bytes are not
read or verified). Refuses pending or failed artifacts.

Pass --successor from an active joined session in a distinct successor group to read or verify a
handoff artifact from a prior group without copying or moving bytes.

Artifact commands require a version 2 group ID from formation.sqlite3; --group directory paths are
refused. A bound session may omit --as; when supplied, --as must match its recorded seat. Without a
bound session, --as selects a joined seat that is not session-bound.

Examples:
  formation --cli-version 2 artifact show art-1234 --group g-23 --verify --json
  formation --cli-version 2 artifact show art-1234 --group g-23 --successor --verify")]
pub(super) struct Show {
    /// Immutable artifact identifier.
    #[arg(value_name = "ARTIFACT_ID")]
    artifact_id: String,
    /// Verify readiness, and for local files private permissions, byte count and SHA-256 on disk.
    #[arg(long)]
    verify: bool,
    /// Cite a handoff artifact from a prior group as an active seat in a distinct successor group.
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

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: None,
            require_explicit: false,
            command_name: "artifact show",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };

    let env = scoped_env(env, target, args.as_seat.as_deref());
    let request = ShowRequest {
        artifact_id: args.artifact_id,
        verify: args.verify,
        successor: args.successor,
        as_seat: args.as_seat,
    };
    artifact::exec(&env, Command::Show(request), |result| {
        output::artifact_result(result, mode)
    })
}
