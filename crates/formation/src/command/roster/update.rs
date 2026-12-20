//! V2 `formation --cli-version 2 roster update` arguments and dispatch.

use clap::{ArgGroup, Args};
use formation_core::Env;
use formation_core::app::card::MAX_INPUT_BYTES;
use formation_core::app::roster::{self, Command, FieldChange, UpdateSeatRequest};
use std::process::ExitCode;

use crate::command::common::contract::{self, CliVersion, GlobalOptions, TargetInput};
use crate::command::common::stdin;
use crate::output;

/// Partially update one active seat's assignment metadata or brief (requires --cli-version 2).
#[derive(Args)]
#[command(
    group(
        ArgGroup::new("change")
            .required(true)
            .multiple(true)
            .args([
                "unit",
                "clear_unit",
                "workspaces",
                "clear_workspace",
                "reports_to",
                "clear_reports_to",
                "model",
                "clear_model",
                "effort",
                "clear_effort",
                "record",
                "clear_record",
                "crew",
                "clear_crew",
                "title",
                "brief_lines",
                "brief_stdin",
            ])
    ),
    after_help = "\
Applies a partial update to one active seat in formation.sqlite3: omitted fields and brief lines
remain unchanged. Brief text is bounded to 8 KiB after applying the patch, and titles are
normalized to carry exactly one [<group>] prefix. Retired seats cannot be updated.

Examples:
  formation --cli-version 2 roster update orbit-sgt-1 --title 'scheduler' \\
    --brief-line 'order: stabilize queue' --group g-23
  printf 'handoff:\\n' | formation --cli-version 2 roster update orbit-sgt-1 \\
    --brief-stdin --group g-23 --json"
)]
pub(super) struct Update {
    /// Exact seat ID to update.
    #[arg(value_name = "SEAT")]
    seat: String,
    /// Replace the seat's deployed unit ID.
    #[arg(long, value_name = "UNIT", conflicts_with = "clear_unit")]
    unit: Option<String>,
    /// Clear the seat's deployed unit ID.
    #[arg(long)]
    clear_unit: bool,
    /// Replace the seat's assigned workspaces (repeat for multiple workspaces).
    #[arg(
        long = "workspace",
        value_name = "WORKSPACE",
        conflicts_with = "clear_workspace"
    )]
    workspaces: Vec<String>,
    /// Clear all assigned workspaces.
    #[arg(long)]
    clear_workspace: bool,
    /// Replace the seat's reporting parent seat ID.
    #[arg(long, value_name = "SEAT", conflicts_with = "clear_reports_to")]
    reports_to: Option<String>,
    /// Clear the reporting parent (colonel only).
    #[arg(long)]
    clear_reports_to: bool,
    /// Replace the requested model preference.
    #[arg(long, value_name = "MODEL", conflicts_with = "clear_model")]
    model: Option<String>,
    /// Clear the requested model preference.
    #[arg(long)]
    clear_model: bool,
    /// Replace the requested effort preference.
    #[arg(long, value_name = "EFFORT", conflicts_with = "clear_effort")]
    effort: Option<String>,
    /// Clear the requested effort preference.
    #[arg(long)]
    clear_effort: bool,
    /// Replace the assignment record.
    #[arg(long, value_name = "RECORD", conflicts_with = "clear_record")]
    record: Option<String>,
    /// Clear the assignment record.
    #[arg(long)]
    clear_record: bool,
    /// Replace the task crew label.
    #[arg(long, value_name = "CREW", conflicts_with = "clear_crew")]
    crew: Option<String>,
    /// Clear the task crew label.
    #[arg(long)]
    clear_crew: bool,
    /// Replace the brief title (normalized to one `[<group>]` prefix).
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// Set or remove one brief line in `<label>: <text>` form (empty value removes; repeatable).
    #[arg(long = "brief-line", value_name = "LABEL: TEXT")]
    brief_lines: Vec<String>,
    /// Read `<label>: <text>` brief edits from stdin (maximum 64 KiB input, 8 KiB filed).
    #[arg(long)]
    brief_stdin: bool,
    /// Legacy alias for --group.
    #[arg(long = "room", value_name = "NAME|PATH", hide = true)]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Update) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version != CliVersion::V2 {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "roster update requires --cli-version 2",
            mode,
        );
    }
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: args.room_flag,
            room_pos: None,
            require_explicit: false,
            command_name: "roster update",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let brief_stdin = if args.brief_stdin {
        match stdin::read_bounded(MAX_INPUT_BYTES) {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                return output::roster_input_failure(
                    &error.into_io(MAX_INPUT_BYTES, "brief input"),
                    mode,
                );
            }
        }
    } else {
        None
    };
    let env = env.clone().with_mail_options(target, None);
    let request = UpdateSeatRequest {
        seat: args.seat,
        unit: field_change(args.unit, args.clear_unit),
        workspaces: if args.clear_workspace {
            FieldChange::Clear
        } else if !args.workspaces.is_empty() {
            FieldChange::Set(args.workspaces)
        } else {
            FieldChange::Keep
        },
        reports_to: field_change(args.reports_to, args.clear_reports_to),
        model: field_change(args.model, args.clear_model),
        effort: field_change(args.effort, args.clear_effort),
        record: field_change(args.record, args.clear_record),
        crew: field_change(args.crew, args.clear_crew),
        title: args.title,
        brief_lines: args.brief_lines,
        brief_stdin,
    };
    roster::exec(&env, Command::UpdateSeat(request), |result| {
        output::roster_result(result, mode)
    })
}

fn field_change(value: Option<String>, clear: bool) -> FieldChange<String> {
    if clear {
        FieldChange::Clear
    } else if let Some(value) = value {
        FieldChange::Set(value)
    } else {
        FieldChange::Keep
    }
}
