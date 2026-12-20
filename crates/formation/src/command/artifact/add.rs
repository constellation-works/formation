//! `formation artifact add` arguments and dispatch.

use clap::{ArgGroup, Args};
use formation_core::Env;
use formation_core::app::artifact::{self, AddRequest, AddSource, Command};
use std::path::PathBuf;
use std::process::ExitCode;

use super::{VisibilityArg, scoped_env};
use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

/// Save a regular file or restricted external reference into a group's artifact ledger.
#[derive(Args)]
#[command(
    group(
        ArgGroup::new("source")
            .required(true)
            .args(["path", "restricted_ref"])
    ),
    after_help = "\
Copies a regular local file into the originating group's private groups/<id>/artifacts/ tree with
owner-only permissions, verifies byte count and SHA-256 on read-back, and records immutable
originating seat metadata in formation.sqlite3. Refuses traversal, symlinks, special files,
conflicting overwrites and unauthorized callers without deleting or modifying the original file.

Pass --restricted-ref with --name to record an opaque external store reference without storing
local bytes; the external reference is always redacted in summaries and exports. Pass
--operation-id to make retries idempotent.

Artifact commands require a version 2 group ID from formation.sqlite3; --group directory paths are
refused. A bound session may omit --as; when supplied, --as must match its recorded seat. Without a
bound session, --as selects a joined seat that is not session-bound, and artifact add requires it.

Examples:
  formation --cli-version 2 artifact add ./verification.log --group g-23 --visibility handoff
  formation --cli-version 2 artifact add --restricted-ref vault://case-42 --name audit.ref \\
    --group g-23 --json"
)]
pub(super) struct Add {
    /// Regular local file to copy into groups/<group>/artifacts/.
    #[arg(value_name = "PATH")]
    path: Option<PathBuf>,
    /// Opaque external reference for restricted material (stores no local bytes; requires --name).
    #[arg(long, value_name = "REF")]
    restricted_ref: Option<String>,
    /// Safe single-component filename stored in metadata (required with --restricted-ref).
    #[arg(long, value_name = "FILENAME")]
    name: Option<String>,
    /// Original source label recorded for --restricted-ref (defaults to --name).
    #[arg(long, value_name = "NAME", requires = "restricted_ref")]
    original_name: Option<String>,
    /// Known byte size recorded for --restricted-ref.
    #[arg(long, value_name = "BYTES", requires = "restricted_ref")]
    byte_size: Option<u64>,
    /// Known 64-character lowercase hex SHA-256 recorded for --restricted-ref.
    #[arg(long, value_name = "HEX", requires = "restricted_ref")]
    sha256: Option<String>,
    /// Visibility policy (defaults to group-private for files, restricted-reference for refs).
    #[arg(long, value_enum)]
    visibility: Option<VisibilityArg>,
    /// Caller idempotency key; reuse on retry to reconcile an interrupted or failed save.
    #[arg(long, value_name = "KEY")]
    operation_id: Option<String>,
    /// Optional task or work reference linked to this artifact.
    #[arg(long, value_name = "REF")]
    task: Option<String>,
    /// Optional group revision linked to this artifact.
    #[arg(long, value_name = "N")]
    revision: Option<u64>,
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

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Add) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: None,
            require_explicit: false,
            command_name: "artifact add",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };

    let source = if let Some(opaque_ref) = args.restricted_ref {
        let Some(file_name) = args.name else {
            return output::contract_usage_error(
                "invalid_artifact_input",
                "--name is required when using --restricted-ref",
                mode,
            );
        };
        AddSource::RestrictedReference {
            opaque_ref,
            file_name,
            original_name: args.original_name,
            byte_size: args.byte_size,
            sha256: args.sha256,
        }
    } else if let Some(path) = args.path {
        AddSource::File {
            path,
            file_name: args.name,
        }
    } else {
        return output::contract_usage_error(
            "invalid_artifact_input",
            "supply a file PATH or --restricted-ref",
            mode,
        );
    };

    let env = scoped_env(env, target, args.as_seat.as_deref());
    let request = AddRequest {
        source,
        visibility: args.visibility.map(Into::into),
        operation_id: args.operation_id,
        task_ref: args.task,
        group_revision: args.revision,
        as_seat: args.as_seat,
    };
    artifact::exec(&env, Command::Add(request), |result| {
        output::artifact_result(result, mode)
    })
}
