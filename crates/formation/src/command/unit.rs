//! `formation unit` definitions, deployed-instance views, creation and retirement.

use clap::{Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::roster::catalog;
use formation_core::app::unit::{
    self, AddUnitRequest, Command, CommandHandoffRequest, CompanyAction, CompanyRequest,
    ModeRequest, PlatoonMode, PrivateHelperSpec, RetireUnitRequest, UnitManageKind,
};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Unit {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Add a company, platoon or feature squad.
    Add(Box<Add>),
    /// Move a platoon or retry notices for a committed revision as colonel.
    Move(Move),
    /// Hand command of a deployed platoon to another joined lieutenant as colonel.
    Handoff(Handoff),
    /// Request, inspect or accept a platoon mode handoff.
    Update(Update),
    /// List unit kind definitions offline.
    Kinds(Kinds),
    /// List definitions with a warning, or deployed units with --deployed.
    List(List),
    /// Explain a unit kind definition, or show a deployed unit instance.
    Show(Show),
    /// Dissolve a company or retire a platoon or squad.
    Retire(Retire),
}

#[derive(Clone, Copy, ValueEnum)]
enum UnitKindArg {
    Company,
    Platoon,
    Squad,
}

#[derive(Args)]
struct Handoff {
    /// Deployed platoon whose command is moving.
    unit: String,
    /// Joined replacement lieutenant in the same workspace.
    #[arg(long)]
    to: String,
    /// Expected current group revision.
    #[arg(long)]
    revision: u64,
    /// Expected occupant generation of the replacement seat.
    #[arg(long)]
    generation: Option<u64>,
    /// Explanation recorded in group history.
    #[arg(long)]
    reason: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Move {
    /// Existing platoon. Omit for notice retries.
    #[arg(required_unless_present = "retry", conflicts_with = "retry")]
    platoon: Option<String>,
    /// Receiving battalion or company.
    #[arg(long, required_unless_present = "retry", conflicts_with = "retry")]
    parent: Option<String>,
    /// Retry notice pickup for the specified committed revision.
    #[arg(long)]
    retry: bool,
    /// Current group revision or committed notice revision.
    #[arg(long)]
    revision: u64,
    /// Verified receiving captain generation.
    #[arg(long)]
    generation: Option<u64>,
    /// Authorize captain reach into the incoming repository.
    #[arg(long)]
    authorize_expansion: bool,
    /// Record why the platoon is moving.
    #[arg(long, required_unless_present = "retry")]
    reason: Option<String>,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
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
Runs as the colonel or the general. Adding a platoon in attack mode
creates its lieutenant and one initial sergeant; defend mode starts with the lieutenant alone and
permits temporary squad help. Adding a squad requires --parent, --reason, disjoint --scope and
--exit-condition (and --via <captain> when the platoon reports to a company). Up to two same-family
--private helpers may be modeled under the sergeant without creating Formation seats. Replaying an
identical active assignment returns its existing seat without adding another.

Examples:
  formation unit add platoon orbit --provider codex --mode attack --group g-23
  formation unit add squad dashboard --parent orbit --reason \"UI backlog\" \\
    --scope crates/ui --exit-condition \"dashboard PR merged\" --group g-23")]
struct Add {
    /// Initial member of a new company.
    #[arg(long, requires = "revision")]
    platoon: Option<String>,
    /// Expected group revision for company creation.
    #[arg(long)]
    revision: Option<u64>,
    /// Bound generation of the prepared captain.
    #[arg(long)]
    generation: Option<u64>,
    /// Authorize captain reach into the incoming repository.
    #[arg(long)]
    authorize_expansion: bool,
    /// Unit kind to add.
    #[arg(value_name = "KIND", value_enum)]
    kind: UnitKindArg,
    /// Unique non-reserved unit identifier (never reuses a retired ID).
    #[arg(value_name = "ID")]
    id: String,
    /// Parent unit: a squad's platoon, or a platoon's battalion or company.
    #[arg(long, value_name = "UNIT")]
    parent: Option<String>,
    /// Repository a platoon owns [default: its ID].
    #[arg(long, value_name = "REPO")]
    repo: Option<String>,
    /// Provider family; a platoon needs one, a squad keeps its platoon's.
    #[arg(long, value_name = "PROVIDER")]
    provider: Option<String>,
    /// A platoon's mode.
    #[arg(long, value_name = "MODE", value_enum)]
    mode: Option<ModeArg>,
    /// Commander seat [default: <id>-capt, <id>-lt or <platoon>-sgt-<n>].
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    /// Optional external model policy name for the commander seat.
    #[arg(long, value_name = "MODEL")]
    model: Option<String>,
    /// Optional external effort policy string for the commander seat.
    #[arg(long, value_name = "EFFORT")]
    effort: Option<String>,
    /// Write scope only this squad owns, repeatable; a squad needs one.
    #[arg(long = "scope", value_name = "SCOPE")]
    scopes: Vec<String>,
    /// Optional distinct worktree identifier owned by a squad.
    #[arg(long, value_name = "WORKTREE")]
    worktree: Option<String>,
    /// Reason for adding or reinforcing the unit (required for squad).
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// When a squad is done and retires; a squad needs one.
    #[arg(long, value_name = "TEXT")]
    exit_condition: Option<String>,
    /// Named consolidation seat; required for a squad under a company.
    #[arg(long, value_name = "SEAT")]
    via: Option<String>,
    /// Optional idempotency key for replaying a reinforcement request.
    #[arg(long, value_name = "KEY")]
    request_id: Option<String>,
    /// Temporary helper of a squad, of its provider family; at most 2.
    #[arg(long = "private", value_name = "ID[:PROVIDER]")]
    privates: Vec<String>,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Unit kind names (army-group, battalion, company, platoon, squad) are reserved. Omit --group.

Example:
  formation unit kinds --json")]
struct Kinds {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use unit kinds for offline definitions. Bare unit list still prints definitions but warns
on stderr. Only after this warning ships in a published release can the general separately
approve a default cutover. --group applies only to unit list --deployed; bare unit list
rejects it.

Example:
  formation unit list --deployed --group g-23 --json")]
struct List {
    /// List deployed unit instances in the selected group.
    #[arg(long)]
    deployed: bool,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use a reserved unit kind name (army-group, battalion, company, platoon, squad) to explain a
definition, or a deployed unit ID to inspect an instance in a group.

Example:
  formation unit show platoon --json")]
struct Show {
    /// Reserved unit kind name, or deployed unit instance ID.
    #[arg(value_name = "UNIT")]
    unit: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Requires --confirm and the colonel or general. Permanently retires a platoon or
squad without touching seat folders or altering any artifact author. Requires pickup details for
remaining claims, verified evidence, worktree and private helper results, and refuses abandonment
or removal of the last required attack squad. Retired IDs cannot be reactivated.

Examples:
  formation unit retire squad dashboard --confirm \\
    --claims \"all claims closed\" --evidence \"PR #42 green\" \\
    --worktree \"removed after verify\" --helper-results \"none\" --group g-23")]
struct Retire {
    /// Expected group revision for dissolution.
    #[arg(long)]
    revision: Option<u64>,
    /// Unit kind to retire.
    #[arg(value_name = "KIND", value_enum)]
    kind: UnitKindArg,
    /// Deployed unit identifier to retire permanently.
    #[arg(value_name = "ID")]
    id: String,
    /// Retire for good; the unit and seat IDs are never reused.
    #[arg(long)]
    confirm: bool,
    /// What became of the remaining task claims; needed with --confirm.
    #[arg(long, value_name = "TEXT")]
    claims: Option<String>,
    /// Evidence or ready artifact picked up first, repeatable; required.
    #[arg(long = "evidence", value_name = "REF")]
    evidence: Vec<String>,
    /// What became of the worktree; needed with --confirm.
    #[arg(long, value_name = "TEXT")]
    worktree: Option<String>,
    /// What became of the helpers' results; needed with --confirm.
    #[arg(long, value_name = "TEXT")]
    helper_results: Option<String>,
    /// Active seat that picks up the work [default: the unit's superior].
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
        Action::Move(args) => run_move(env, global, args),
        Action::Handoff(args) => run_handoff(env, global, args),
        Action::Add(args) => run_add(env, global, *args),
        Action::Kinds(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("unit kinds", mode);
            }
            unit::exec(env, Command::ListUnits, |result| {
                output::unit_result(result, mode)
            })
        }
        Action::List(args) => run_list(env, global, args),
        Action::Show(args) => run_show(env, global, args),
        Action::Retire(args) => run_retire(env, global, args),
    }
}

fn run_add(env: &Env, global: &GlobalOptions, args: Add) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let privates = match parse_privates(&args.privates) {
        Ok(list) => list,
        Err(message) => {
            return output::contract_usage_error("invalid_private", &message, mode);
        }
    };
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    let kind = match args.kind {
        UnitKindArg::Squad => UnitManageKind::Squad,
        UnitKindArg::Platoon => UnitManageKind::Platoon,
        UnitKindArg::Company => {
            let Some(revision) = args.revision else {
                return output::contract_usage_error(
                    "missing_revision",
                    "company changes require --revision",
                    mode,
                );
            };
            if args.parent.is_some()
                || args.repo.is_some()
                || args.provider.is_some()
                || args.mode.is_some()
                || args.model.is_some()
                || args.effort.is_some()
                || !args.scopes.is_empty()
                || args.worktree.is_some()
                || args.exit_condition.is_some()
                || args.via.is_some()
                || args.request_id.is_some()
                || !privates.is_empty()
            {
                return output::contract_usage_error(
                    "unexpected_field",
                    "company creation accepts only captain and cutover options",
                    mode,
                );
            }
            let Some(platoon) = args.platoon else {
                return output::contract_usage_error("missing_platoon", "provide --platoon", mode);
            };
            let captain = args.seat.unwrap_or_else(|| format!("{}-capt", args.id));
            let request = CompanyRequest {
                revision,
                reason: args.reason,
                generation: args.generation,
                authorize_expansion: args.authorize_expansion,
                action: CompanyAction::Create {
                    company: args.id,
                    platoon,
                    captain,
                },
            };
            return unit::exec(&env, Command::Company(request), |result| {
                output::unit_result(result, mode)
            });
        }
    };
    if args.revision.is_some()
        || args.generation.is_some()
        || args.authorize_expansion
        || args.platoon.is_some()
    {
        return output::contract_usage_error(
            "unexpected_field",
            "company options require company kind",
            mode,
        );
    }
    let request = AddUnitRequest {
        kind,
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
    unit::exec(&env, Command::AddUnit(request), |result| {
        output::unit_result(result, mode)
    })
}

fn run_retire(env: &Env, global: &GlobalOptions, args: Retire) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    let kind = match args.kind {
        UnitKindArg::Squad => UnitManageKind::Squad,
        UnitKindArg::Platoon => UnitManageKind::Platoon,
        UnitKindArg::Company => {
            let Some(revision) = args.revision else {
                return output::contract_usage_error(
                    "missing_revision",
                    "company changes require --revision",
                    mode,
                );
            };
            if !args.confirm {
                return output::contract_usage_error(
                    "confirmation_required",
                    "confirm dissolution with --confirm",
                    mode,
                );
            }
            if args.claims.is_some()
                || !args.evidence.is_empty()
                || args.worktree.is_some()
                || args.helper_results.is_some()
                || args.pickup_by.is_some()
            {
                return output::contract_usage_error(
                    "unexpected_field",
                    "company dissolution returns all members to the colonel",
                    mode,
                );
            }
            let request = CompanyRequest {
                revision,
                reason: args.reason,
                generation: None,
                authorize_expansion: false,
                action: CompanyAction::Dissolve(args.id),
            };
            return unit::exec(&env, Command::Company(request), |result| {
                output::unit_result(result, mode)
            });
        }
    };
    if args.revision.is_some() {
        return output::contract_usage_error(
            "unexpected_field",
            "company options require company kind",
            mode,
        );
    }
    let request = RetireUnitRequest {
        kind,
        id: args.id,
        confirm: args.confirm,
        claims: args.claims,
        evidence: args.evidence,
        worktree: args.worktree,
        helper_results: args.helper_results,
        pickup_by: args.pickup_by,
        reason: args.reason,
    };
    unit::exec(&env, Command::RetireUnit(request), |result| {
        output::unit_result(result, mode)
    })
}

fn run_list(env: &Env, global: &GlobalOptions, args: List) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if !args.deployed {
        if global.group.is_some() {
            return contract::reject_group_for_command("unit list", mode);
        }
        return unit::exec(env, Command::ListUnits, |result| {
            output::legacy_unit_list(result, mode)
        });
    }
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    unit::exec(&env, Command::ListDeployedUnits, |result| {
        output::unit_result(result, mode)
    })
}

fn run_show(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    if catalog::unit(&args.unit).is_some() {
        if global.group.is_some() {
            return contract::reject_group_for_command("unit show", mode);
        }
        return unit::exec(env, Command::ShowUnit(args.unit), |result| {
            output::unit_result(result, mode)
        });
    }
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    unit::exec(&env, Command::ShowDeployedUnit(args.unit), |result| {
        output::unit_result(result, mode)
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

fn run_handoff(env: &Env, global: &GlobalOptions, args: Handoff) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };
    let request = CommandHandoffRequest {
        unit: args.unit,
        to: args.to,
        revision: args.revision,
        generation: args.generation,
        reason: Some(args.reason),
    };
    unit::exec(&env, Command::HandoffUnit(request), |result| {
        output::unit_result(result, mode)
    })
}

fn run_move(env: &Env, global: &GlobalOptions, args: Move) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };

    let action = match (args.platoon, args.parent) {
        (Some(platoon), Some(parent)) => CompanyAction::Move { platoon, parent },
        _ => CompanyAction::Retry,
    };
    let request = CompanyRequest {
        action,
        revision: args.revision,
        reason: args.reason,
        generation: args.generation,
        authorize_expansion: args.authorize_expansion,
    };
    unit::exec(&env, Command::Company(request), |result| {
        output::unit_result(result, mode)
    })
}

fn run_update(env: &Env, global: &GlobalOptions, args: Update) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = match contract::scope_env(env.clone(), global, None, mode) {
        Ok(env) => env,
        Err(code) => return code,
    };

    let receipt = if args.receipt.is_some() {
        match crate::command::roster::input::read_input(256 * 1024, "roster", mode) {
            Ok(bytes) => bytes,
            Err(code) => return code,
        }
    } else {
        Vec::new()
    };
    let command = Command::UpdateUnit(ModeRequest {
        id: args.id,
        mode: args.mode.into(),
        receipt_revision: args.receipt,
        receipt,
        accept: args.accept,
    });
    unit::exec(&env, command, |result| output::unit_result(result, mode))
}
