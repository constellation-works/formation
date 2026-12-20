//! `formation group` read-only subcommands (`list`, `show`).

use clap::{Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::roster::{self, Command, GroupStatus};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::output;

/// Inspect groups and historical shifts.
#[derive(Args)]
pub(crate) struct Group {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List groups in the Formation home and unimported legacy rooms, newest first.
    List(List),
    /// Show a group or historical room without joining or writing events.
    Show(Show),
}

#[derive(Args)]
#[command(after_help = "\
Reads the shared Formation home index (formation.sqlite3) and unimported legacy rooms
read-only without scanning new group folders or converting legacy shifts.

Example:
  formation --cli-version 2 group list --json")]
struct List {
    /// Keep groups of this status. Defaults to all statuses.
    #[arg(long, value_enum)]
    status: Option<StatusArg>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum StatusArg {
    Active,
    Suspended,
    Closed,
}

impl From<StatusArg> for GroupStatus {
    fn from(status: StatusArg) -> Self {
        match status {
            StatusArg::Active => Self::Active,
            StatusArg::Suspended => Self::Suspended,
            StatusArg::Closed => Self::Closed,
        }
    }
}

#[derive(Args)]
#[command(after_help = "\
Reads a group or historical room without joining, changing presence or writing events.
Original legacy ranks, IDs and closure state are retained verbatim.

Example:
  formation --cli-version 2 group show g-23 --json")]
struct Show {
    /// Group ID, legacy room name or directory path.
    #[arg(value_name = "GROUP", conflicts_with = "room_flag")]
    group_pos: Option<String>,
    /// Legacy alias for --group.
    #[arg(long = "room", value_name = "NAME|PATH")]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Group) -> ExitCode {
    match args.action {
        Action::List(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("group list", mode);
            }
            roster::exec(
                env,
                Command::ListGroups(args.status.map(Into::into)),
                |result| output::roster_result(result, mode),
            )
        }
        Action::Show(args) => {
            let mode = output::resolve_mode(args.json);
            let target = if let Some(group_pos) = args.group_pos {
                if global.group.is_some() {
                    return output::contract_usage_error(
                        "group_selector_conflict",
                        "GROUP cannot be used with --group; choose one group selector",
                        mode,
                    );
                }
                if args.room_flag.is_some() {
                    return output::contract_usage_error(
                        "group_selector_conflict",
                        "GROUP cannot be used with --room; choose one group selector",
                        mode,
                    );
                }
                Some(group_pos)
            } else {
                match contract::resolve_target(
                    env,
                    global,
                    TargetInput {
                        room_flag: args.room_flag,
                        room_pos: None,
                        require_explicit: false,
                        command_name: "group show",
                        legacy_mail_conflict: false,
                        uses_env_default: true,
                        mode,
                    },
                ) {
                    Ok(target) => target,
                    Err(code) => return code,
                }
            };
            let env = env.clone().with_mail_options(target, None);
            roster::exec(&env, Command::ShowGroup, |result| {
                output::roster_result(result, mode)
            })
        }
    }
}
