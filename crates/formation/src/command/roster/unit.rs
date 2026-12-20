//! `formation unit` definitions, deployed-instance views, creation and retirement.

use clap::{Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::roster::{
    self, AddUnitRequest, Command, PlatoonMode, PrivateHelperSpec, RetireUnitRequest,
    UnitManageKind, catalog,
};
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
    /// Add a repository platoon or reinforce a platoon with a feature squad (--cli-version 2).
    Add(Add),
    /// Request, inspect or accept a platoon mode handoff (--cli-version 2).
    Update(Update),
    /// List unit kind definitions, or deployed unit instances with --deployed.
    List(List),
    /// Explain a unit kind definition, or show a deployed unit instance under --cli-version 2.
    Show(Show),
    /// Permanently retire a platoon or squad with confirmed pickup (--cli-version 2).
    Retire(Retire),
}

#[derive(Clone, Copy, ValueEnum)]
enum UnitKindArg {
    Platoon,
    Squad,
}

impl From<UnitKindArg> for UnitManageKind {
    fn from(kind: UnitKindArg) -> Self {
        match kind {
            UnitKindArg::Platoon => Self::Platoon,
            UnitKindArg::Squad => Self::Squad,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ModeArg {
    Attack,
    Defend,
}

impl From<ModeArg> for PlatoonMode {
    fn from(mode: ModeArg) -> Self {
        match mode {
            ModeArg::Attack => Self::Attack,
            ModeArg::Defend => Self::Defend,
        }
    }
}

#[derive(Args)]
#[command(after_help = "\
Requires --cli-version 2 and runs as the colonel or the general. Adding a platoon in attack mode
creates its lieutenant and one initial sergeant; defend mode starts with the lieutenant alone and
permits temporary squad help. Adding a squad requires --parent, --reason, disjoint --scope and
--exit-condition (and --via <captain> when the platoon reports to a company). Up to two same-family
--private helpers may be modeled under the sergeant without creating Formation seats. Replaying an
identical active assignment returns its existing seat without adding another.

Examples:
  formation --cli-version 2 unit add platoon orbit --provider codex --mode attack --group g-23
  formation --cli-version 2 unit add squad dashboard --parent orbit --reason \"UI backlog\" \\
    --scope crates/ui --exit-condition \"dashboard PR merged\" --group g-23")]
struct Add {
    /// Unit kind to add.
    #[arg(value_name = "KIND", value_enum)]
    kind: UnitKindArg,
    /// Unique non-reserved unit identifier (never reuses a retired ID).
    #[arg(value_name = "ID")]
    id: String,
    /// Parent unit ID (battalion or company for platoon; parent platoon for squad).
    #[arg(long, value_name = "UNIT")]
    parent: Option<String>,
    /// Repository owned by a platoon (defaults to ID; platoon only).
    #[arg(long, value_name = "REPO")]
    repo: Option<String>,
    /// Provider family (required for platoon; optional and must match parent platoon for squad).
    #[arg(long, value_name = "PROVIDER")]
    provider: Option<String>,
    /// Execution mode for a platoon (platoon only).
    #[arg(long, value_name = "MODE", value_enum)]
    mode: Option<ModeArg>,
    /// Explicit commander seat ID override (defaults to <id>-lt or <platoon>-sgt-<n>).
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    /// Optional external model policy name for the commander seat.
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,
    /// Optional external effort policy string for the commander seat.
    #[arg(long, value_name = "EFFORT")]
    effort: Option<String>,
    /// Disjoint write scope owned by a squad (repeatable; required for squad).
    #[arg(long = "scope", value_name = "SCOPE")]
    scopes: Vec<String>,
    /// Optional distinct worktree identifier owned by a squad.
    #[arg(long, value_name = "WORKTREE")]
    worktree: Option<String>,
    /// Reason for adding or reinforcing the unit (required for squad).
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// Condition under which a squad completes and retires (required for squad).
    #[arg(long, value_name = "TEXT")]
    exit_condition: Option<String>,
    /// Current superior seat consolidating the request (required when under a company).
    #[arg(long, value_name = "SEAT")]
    via: Option<String>,
    /// Optional idempotency key for replaying a reinforcement request.
    #[arg(long, value_name = "KEY")]
    request_id: Option<String>,
    /// Temporary same-family private helper as ID or ID:PROVIDER (max 2; squad only).
    #[arg(long = "private", value_name = "ID[:PROVIDER]")]
    privates: Vec<String>,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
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

#[derive(Args)]
#[command(after_help = "\
Requires --cli-version 2, --confirm and the colonel or general. Permanently retires a platoon or
squad without touching seat folders or altering any artifact author. Requires pickup details for
remaining claims, verified evidence, worktree and private helper results, and refuses abandonment
or removal of the last required attack squad. Retired IDs cannot be reactivated.

Examples:
  formation --cli-version 2 unit retire squad dashboard --confirm \\
    --claims \"all claims closed\" --evidence \"PR #42 green\" \\
    --worktree \"removed after verify\" --helper-results \"none\" --group g-23")]
struct Retire {
    /// Unit kind to retire.
    #[arg(value_name = "KIND", value_enum)]
    kind: UnitKindArg,
    /// Deployed unit identifier to retire permanently.
    #[arg(value_name = "ID")]
    id: String,
    /// Confirm permanent retirement and reserve the unit and seat ID(s) against reuse.
    #[arg(long)]
    confirm: bool,
    /// Pickup disposition of remaining task claims (required with --confirm).
    #[arg(long, value_name = "TEXT")]
    claims: Option<String>,
    /// Evidence reference or ready artifact ID picked up before retirement (repeatable; required).
    #[arg(long = "evidence", value_name = "REF")]
    evidence: Vec<String>,
    /// Pickup disposition of the unit's worktree (required with --confirm).
    #[arg(long, value_name = "TEXT")]
    worktree: Option<String>,
    /// Pickup disposition of private helper results (required with --confirm).
    #[arg(long, value_name = "TEXT")]
    helper_results: Option<String>,
    /// Active seat accepting handoff pickup (defaults to the unit's direct superior).
    #[arg(long, value_name = "SEAT")]
    pickup_by: Option<String>,
    /// Optional reason recorded in group history.
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(
    after_help = "The colonel or general records external task and drain receipts. \
    The bound receiving seat accepts the inspected revision. \
    See docs/usage.md for the JSON format."
)]
struct Update {
    /// Deployed platoon.
    id: String,
    /// Requested mode.
    #[arg(long)]
    mode: ModeArg,
    /// Read an owner-verified inventory from stdin for this group revision.
    #[arg(long, value_name = "REVISION", conflicts_with = "accept")]
    receipt: Option<u64>,
    /// Accept the recorded inventory as its receiving seat.
    #[arg(long, value_name = "REVISION")]
    accept: Option<u64>,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Unit) -> ExitCode {
    match args.action {
        Action::Update(args) => run_update(env, global, args),
        Action::Add(args) => run_add(env, global, args),
        Action::List(args) => run_list(env, global, args),
        Action::Show(args) => run_show(env, global, args),
        Action::Retire(args) => run_retire(env, global, args),
    }
}

fn run_add(env: &Env, global: &GlobalOptions, args: Add) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version != CliVersion::V2 {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "unit add requires --cli-version 2",
            mode,
        );
    }
    let privates = match parse_privates(&args.privates) {
        Ok(list) => list,
        Err(message) => {
            return output::contract_usage_error("invalid_private", &message, mode);
        }
    };
    let target = match contract::resolve_target(
        env,
        global,
        TargetInput {
            room_flag: None,
            room_pos: None,
            require_explicit: false,
            command_name: "unit add",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    let request = AddUnitRequest {
        kind: args.kind.into(),
        id: args.id,
        parent: args.parent,
        repo: args.repo,
        provider: args.provider,
        mode: args.mode.map(Into::into),
        seat: args.seat,
        model: args.model,
        effort: args.effort,
        scopes: args.scopes,
        worktree: args.worktree,
        reason: args.reason,
        exit_condition: args.exit_condition,
        via: args.via,
        request_id: args.request_id,
        privates,
    };
    roster::exec(&env, Command::AddUnit(request), |result| {
        output::roster_result(result, mode)
    })
}

fn run_retire(env: &Env, global: &GlobalOptions, args: Retire) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version != CliVersion::V2 {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "unit retire requires --cli-version 2",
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
            command_name: "unit retire",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);
    let request = RetireUnitRequest {
        kind: args.kind.into(),
        id: args.id,
        confirm: args.confirm,
        claims: args.claims,
        evidence: args.evidence,
        worktree: args.worktree,
        helper_results: args.helper_results,
        pickup_by: args.pickup_by,
        reason: args.reason,
    };
    roster::exec(&env, Command::RetireUnit(request), |result| {
        output::roster_result(result, mode)
    })
}

fn run_list(env: &Env, global: &GlobalOptions, args: List) -> ExitCode {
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

fn run_show(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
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

fn parse_privates(raw: &[String]) -> Result<Vec<PrivateHelperSpec>, String> {
    let mut specs = Vec::with_capacity(raw.len());
    for entry in raw {
        let mut parts = entry.split(':');
        let id = parts.next().unwrap_or_default();
        let provider = parts.next();
        if parts.next().is_some() {
            return Err(format!(
                "invalid --private value {entry:?}; expected ID or ID:PROVIDER"
            ));
        }
        if id.is_empty() || provider.is_some_and(str::is_empty) {
            return Err(format!(
                "invalid --private value {entry:?}; expected ID or ID:PROVIDER"
            ));
        }
        specs.push(PrivateHelperSpec {
            id: id.to_owned(),
            provider: provider.map(str::to_owned),
            model: None,
            effort: None,
        });
    }
    Ok(specs)
}

fn run_update(env: &Env, global: &GlobalOptions, args: Update) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if global.cli_version != CliVersion::V2 {
        return output::contract_usage_error(
            "unsupported_cli_version_action",
            "unit update requires --cli-version 2",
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
            command_name: "unit update",
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    let env = env.clone().with_mail_options(target, None);

    let command = |receipt| {
        Command::UpdateUnit(roster::ModeRequest {
            id: args.id,
            mode: args.mode.into(),
            receipt_revision: args.receipt,
            accept: args.accept,
            receipt,
        })
    };
    if args.receipt.is_some() {
        return super::input::run(&env, command, mode);
    }
    roster::exec(&env, command(Vec::new()), |result| {
        output::roster_result(result, mode)
    })
}
