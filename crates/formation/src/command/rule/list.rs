//! `formation rule list` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::grant;
use std::process::ExitCode;

use crate::output;

/// List standing rules in the group, or the rules in force for one seat.
#[derive(Args)]
#[command(after_help = "\
Without `--seat`, lists every active rule in the group (or retired rules with `--retired`).
With `--seat`, lists only the rules that bind that seat in the applied roster. `--workspace`
narrows the list of a seat without one, such as the colonel or a major.

`--relayed` lists active rules a seat recorded for the general. Pass `--relayed --retired` to
list retired rules a seat recorded or retired for the general.

A terminal shows each rule in full under its first subject, wrapped to the width. A pipe gets one
line per rule: the id, the sentence, the subjects, the workspaces when not `all`, and `day` or
`house`; the workspace-specific rules of a seat without one follow under each workspace's name.

Examples:
  formation rule list
  formation rule list --relayed
  formation rule list --relayed --retired
  formation rule list --seat 0-colonel
  formation rule list --seat site-lt --about drain --json")]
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
    /// Relayed active rules; with --retired, recorded or retired ones.
    #[arg(long, conflicts_with = "seat")]
    relayed: bool,
    /// Print a JSON document.
    #[arg(long)]
    pub(super) json: bool,
}

pub(super) fn run(env: &Env, args: List, mode: output::Mode) -> ExitCode {
    let (workspace, about) = (args.workspace.clone(), args.about.clone());
    let filter = output::RuleFilter {
        workspace: workspace.as_deref(),
        about: about.as_deref(),
    };
    grant::exec(
        env,
        grant::Command::ListRule {
            seat: args.seat,
            workspace: args.workspace,
            about: args.about,
            retired: args.retired,
            relayed: args.relayed,
        },
        |result| match result {
            Ok(grant::Outcome::RuleRoomList {
                group,
                rules,
                retired,
            }) => output::rule_group_list(&group, &rules, retired, filter, mode),
            Ok(grant::Outcome::RuleSeatList { group, list }) => {
                output::rule_seat_list(&group, &list, mode)
            }
            Ok(out) => output::grant_write(&out, mode),
            Err(error) => output::refusal(&error, mode),
        },
    )
}
