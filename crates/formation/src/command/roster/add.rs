//! `formation roster add` arguments and dispatch.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::MAX_INPUT_BYTES;
use formation_core::app::roster::{self, AddSeatRequest, Command};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::command::common::stdin;
use crate::output;

/// Add one individual seat with a stable seat ID to a group.
#[derive(Args)]
#[command(after_help = "\
Adds one seat to a group in formation.sqlite3 without creating a directory or file
for it. Seat IDs are stable within a group; retired seat IDs cannot be reused. Titles are
normalized to carry exactly one [<group>] prefix.

Examples:
  formation roster add orbit-sgt-2 --rank sergeant --unit dashboard \\
    --workspace orbit --reports-to orbit-lt --group g-23
  printf 'order: implement dashboard\\n' | formation roster add orbit-sgt-2 \\
    --rank sergeant --unit dashboard --workspace orbit --reports-to orbit-lt \\
    --title 'dashboard' --brief-stdin --group g-23 --json")]
pub(super) struct Add {
    /// Stable seat ID unique within the group (for example `orbit-sgt-2`).
    #[arg(value_name = "SEAT")]
    seat: String,
    /// Full platoon-command rank name (`colonel`, `major`, `captain`, `lieutenant`, `sergeant`).
    #[arg(long, value_name = "RANK")]
    rank: String,
    /// Deployed unit instance ID (reserved unit kinds such as `platoon` are refused).
    #[arg(long, value_name = "UNIT")]
    unit: Option<String>,
    /// Assigned workspace or repository name (repeat for multiple workspaces).
    #[arg(long = "workspace", value_name = "WORKSPACE")]
    workspaces: Vec<String>,
    /// Reporting parent seat ID (or `general` for a colonel).
    #[arg(long, value_name = "SEAT")]
    reports_to: Option<String>,
    /// Requested model preference.
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,
    /// Requested effort preference.
    #[arg(long, value_name = "EFFORT")]
    effort: Option<String>,
    /// Assignment record.
    #[arg(long, value_name = "RECORD")]
    record: Option<String>,
    /// Optional task crew label.
    #[arg(long, value_name = "CREW")]
    crew: Option<String>,
    /// Initial brief title (normalized to one `[<group>]` prefix).
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// Initial brief line in `<label>: <text>` form (repeatable).
    #[arg(long = "brief-line", value_name = "LABEL: TEXT")]
    brief_lines: Vec<String>,
    /// Read initial `<label>: <text>` brief lines from stdin (maximum 64 KiB input, 8 KiB filed).
    #[arg(long)]
    brief_stdin: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: Add) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(env, global, mode) {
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
    let request = AddSeatRequest {
        seat: args.seat,
        rank: args.rank,
        unit: args.unit,
        workspaces: args.workspaces,
        reports_to: args.reports_to,
        model: args.model,
        effort: args.effort,
        record: args.record,
        crew: args.crew,
        title: args.title,
        brief_lines: args.brief_lines,
        brief_stdin,
    };
    roster::exec(&env, Command::AddSeat(request), |result| {
        output::roster_result(result, mode)
    })
}
