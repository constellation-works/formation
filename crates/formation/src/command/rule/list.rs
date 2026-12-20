//! `formation rule list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::output;

/// List standing rules in the room, or the rules in force for one seat.
#[derive(Args)]
#[command(after_help = "\
Without `--seat`, lists every active rule in the room (or retired rules with `--retired`).
With `--seat`, lists only the rules that bind that seat in the applied roster, one line each:
the id, the sentence, the subject, the workspaces when not `all`, and `day` or `house`.
For a seat without a workspace (such as the chief or advisor), workspace-specific rules appear
under each workspace's name, and `--workspace` narrows the list to one.

Examples:
  formation rule list
  formation rule list --seat 0-chief
  formation rule list --seat site-capt --about drain --json")]
pub(super) struct List {
    /// Show rules binding one seat in the applied roster.
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    /// Narrow to rules binding one workspace.
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Filter to rules about one declared subject.
    #[arg(long, value_name = "SUBJECT")]
    about: Option<String>,
    /// Show retired rules instead of active rules.
    #[arg(long)]
    retired: bool,
    /// Print a JSON document.
    #[arg(long)]
    pub(super) json: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    pub(super) room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: List) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    grant::exec(
        env,
        grant::Command::ListRule {
            seat: args.seat,
            workspace: args.workspace,
            about: args.about,
            retired: args.retired,
        },
        |result| match result {
            Ok(grant::Outcome::RuleRoomList { rules, retired }) => {
                output::rule_room_list(&rules, retired, mode)
            }
            Ok(grant::Outcome::RuleSeatList(list)) => output::rule_seat_list(&list, mode),
            Ok(out) => output::grant_write(&out, mode),
            Err(error) => output::grant_refusal(&error, mode),
        },
    )
}
