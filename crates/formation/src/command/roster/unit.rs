//! `formation unit` definitions and deployed-instance subcommands (`list`, `show`).

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::roster::{self, Command, catalog};
use std::process::ExitCode;

use crate::command::common::contract::{self, CliVersion, GlobalOptions, TargetInput};
use crate::output;

#[derive(Args)]
pub(crate) struct Unit {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// List unit kind definitions, or deployed unit instances with --deployed.
    List(List),
    /// Explain a unit kind definition, or show a deployed unit instance under --cli-version 2.
    Show(Show),
}

#[derive(Args)]
#[command(after_help = "\
Unit kind names (army-group, battalion, company, platoon, squad) are reserved for definitions.
Pass --deployed under --cli-version 2 to list deployed unit instances in the selected group.

Example:
  formation unit list --json")]
struct List {
    /// List deployed unit instances in the selected group (requires --cli-version 2).
    #[arg(long)]
    deployed: bool,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use a reserved unit kind name (army-group, battalion, company, platoon, squad) to explain a
definition, or a deployed unit ID (under --cli-version 2) to inspect an instance in a group.

Example:
  formation unit show platoon --json")]
struct Show {
    /// Reserved unit kind name, or deployed unit instance ID under --cli-version 2.
    #[arg(value_name = "UNIT")]
    unit: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Unit) -> ExitCode {
    match args.action {
        Action::List(args) => {
            let mode = output::resolve_mode(args.json);
            if !args.deployed {
                if global.group.is_some() {
                    return contract::reject_group_for_command("unit list", mode);
                }
                return roster::exec(env, Command::ListUnits, |result| {
                    output::roster_result(result, mode)
                });
            }
            if global.cli_version != CliVersion::V2 {
                return output::contract_usage_error(
                    "unsupported_cli_version_action",
                    "unit list --deployed requires --cli-version 2",
                    mode,
                );
            }
            let target = match contract::resolve_target(
                env,
                global,
                TargetInput {
                    room_flag: None,
                    room_pos: None,
                    require_explicit: false,
                    command_name: "unit list --deployed",
                    legacy_mail_conflict: false,
                    uses_env_default: true,
                    mode,
                },
            ) {
                Ok(target) => target,
                Err(code) => return code,
            };
            let env = env.clone().with_mail_options(target, None);
            roster::exec(&env, Command::ListDeployedUnits, |result| {
                output::roster_result(result, mode)
            })
        }
        Action::Show(args) => {
            let mode = output::resolve_mode(args.json);
            if global.cli_version != CliVersion::V2 || catalog::unit(&args.unit).is_some() {
                if global.group.is_some() {
                    return contract::reject_group_for_command("unit show", mode);
                }
                return roster::exec(env, Command::ShowUnit(args.unit), |result| {
                    output::roster_result(result, mode)
                });
            }
            let target = match contract::resolve_target(
                env,
                global,
                TargetInput {
                    room_flag: None,
                    room_pos: None,
                    require_explicit: false,
                    command_name: "unit show",
                    legacy_mail_conflict: false,
                    uses_env_default: true,
                    mode,
                },
            ) {
                Ok(target) => target,
                Err(code) => return code,
            };
            let env = env.clone().with_mail_options(target, None);
            roster::exec(&env, Command::ShowDeployedUnit(args.unit), |result| {
                output::roster_result(result, mode)
            })
        }
    }
}
