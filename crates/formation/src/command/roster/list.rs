//! Room listing (v1) and individual seat listing (v2) arguments.

use clap::{Args, ValueEnum};
use formation_core::Env;
use formation_core::app::roster::{self, Command, SeatListFilter, Status};
use std::process::ExitCode;

use crate::command::common::contract::{self, CliVersion, GlobalOptions, TargetInput};
use crate::output;

/// List rooms in the Formation home, newest first.
#[derive(Args)]
pub(super) struct List {
    /// Keep rooms of this status. Defaults to both statuses.
    #[arg(long, value_enum)]
    status: Option<StatusArg>,
    /// Filter seats by exact full rank name (requires --cli-version 2).
    #[arg(long, value_name = "RANK", hide = true)]
    rank: Option<String>,
    /// Filter seats by deployed unit or workspace ID (requires --cli-version 2).
    #[arg(long, value_name = "UNIT", hide = true)]
    unit: Option<String>,
    /// Filter by active state (`true` active including offline, `false` retired only; default all).
    #[arg(long, value_name = "BOOL", action = clap::ArgAction::Set, hide = true)]
    active: Option<bool>,
    /// List seats across every versioned group from a terminal (requires --cli-version 2).
    #[arg(long, hide = true)]
    all_groups: bool,
    /// Legacy alias for --group.
    #[arg(long = "room", value_name = "NAME|PATH", hide = true)]
    room_flag: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    pub(super) json: bool,
}

#[derive(Clone, Copy, ValueEnum)]
enum StatusArg {
    Active,
    Closed,
}

impl From<StatusArg> for Status {
    fn from(status: StatusArg) -> Self {
        match status {
            StatusArg::Active => Self::Active,
            StatusArg::Closed => Self::Closed,
        }
    }
}

pub(super) fn run(env: &Env, global: &GlobalOptions, args: List) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version == CliVersion::V1 {
        if args.rank.is_some()
            || args.unit.is_some()
            || args.active.is_some()
            || args.all_groups
            || args.room_flag.is_some()
        {
            return output::contract_usage_error(
                "unsupported_cli_version_action",
                "roster list seat filters (--rank, --unit, --active, --all-groups) require \
                 --cli-version 2",
                mode,
            );
        }
        if global.group.is_some() {
            return contract::reject_group_for_command("roster list", mode);
        }
        return roster::exec(env, Command::List(args.status.map(Into::into)), |result| {
            output::roster_result(result, mode)
        });
    }

    if args.status.is_some() {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "--status is for v1 room listing; under --cli-version 2 use --active true|false",
            mode,
        );
    }
    if args.all_groups && (global.group.is_some() || args.room_flag.is_some()) {
        return output::contract_usage_error(
            "group_selector_conflict",
            "--all-groups cannot be used with --group or --room; choose one selector",
            mode,
        );
    }

    let env = if args.all_groups {
        env.clone()
    } else {
        let target = match contract::resolve_target(
            env,
            global,
            TargetInput {
                room_flag: args.room_flag,
                room_pos: None,
                require_explicit: false,
                command_name: "roster list",
                legacy_mail_conflict: false,
                uses_env_default: true,
                mode,
            },
        ) {
            Ok(target) => target,
            Err(code) => return code,
        };
        env.clone().with_mail_options(target, None)
    };
    let filter = SeatListFilter {
        rank: args.rank,
        unit: args.unit,
        active: args.active,
        all_groups: args.all_groups,
    };
    roster::exec(&env, Command::ListSeats(filter), |result| {
        output::roster_result(result, mode)
    })
}
