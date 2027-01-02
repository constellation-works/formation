//! `formation duty` subcommands (`check`, `list`, `show`) over the home's `duty.toml`.

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::duty::{self, Command};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::output;

#[derive(Args)]
pub(crate) struct Duty {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Validate duty.toml in the Formation home offline.
    Check(Check),
    /// List every duty instruction by source scope and phase.
    List(List),
    /// Show the duty text one scope receives in each phase.
    Show(Show),
    /// File evidence for your assigned phase.
    Report(Evidence),
    /// Independently check the latest report and its stored artifact.
    Verify(Target),
    /// Record a blocker on your phase.
    Block(Target),
    /// Waive a direct report's phase with an explicit reason.
    Waive(Target),
    /// Name a different joined recipient and preserve handoff evidence.
    Handoff(Handoff),
}

#[derive(Args)]
struct Target {
    /// Seat holding the duty.
    seat: String,
    /// Phase of the duty.
    #[arg(long,value_parser=["starting","during","closing"])]
    phase: String,
    /// Expected occupant generation from duty show --assigned.
    #[arg(long)]
    generation: u64,
    /// Explanation saved in the duty history.
    #[arg(long)]
    reason: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct Evidence {
    #[command(flatten)]
    target: Target,
    /// Immutable evidence ID stored in this group.
    #[arg(
        long,
        required_unless_present = "evidence_file",
        conflicts_with = "evidence_file"
    )]
    artifact: Option<String>,
    /// Save a local file as evidence for this duty.
    #[arg(long, value_name = "PATH")]
    evidence_file: Option<PathBuf>,
}

#[derive(Args)]
struct Handoff {
    #[command(flatten)]
    evidence: Evidence,
    /// Active recipient seat.
    #[arg(long)]
    to: String,
}

#[derive(Args)]
#[command(after_help = "\
Reads duty.toml from the Formation home ($FORMATION_HOME or ~/.formation) and needs no group or \
database. [duty.global] is required; other tables use full rank names. Each table may set \
starting, during and closing text. Prints the exact text and its SHA-256 digest with --json. \
Instructions are inert text and grant no authority. Edit the file directly; `formation init` \
creates an example only when none exists.

Example:
  formation duty check --json")]
struct Check {
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Without --assigned, shows each non-blank instruction from duty.toml with the table it came from. \
That offline read needs no group or database, and it refuses --group.

With --assigned, reads the pinned duties and occupant history of a group from its database. \
--group takes a stored group name, never a path. Without it, FORMATION_GROUP names the group, \
then a joined session's group applies. An operator terminal with no session reads the sole \
group that is not closed, suspended groups included, and refuses when there are zero or several.

Example:
  formation duty list --json")]
struct List {
    /// Read pinned group assignments and occupant history from the group database.
    #[arg(long)]
    assigned: bool,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Use global for shared text only, or a full rank name (general, colonel, major, captain, \
lieutenant, sergeant, private) for the global text followed by that rank's addition. A blank \
rank field never cancels a global instruction.

With --assigned, the scope is a seat, and its duties come from the pinned duties in the group \
database. --group takes a stored group name, never a path. Without it, FORMATION_GROUP names \
the group, then a joined session's group applies. An operator terminal with no session reads \
the sole group that is not closed, suspended groups included, and refuses when there are zero \
or several. Without --assigned, the text comes from duty.toml offline, needs no group or \
database, and refuses --group.

Example:
  formation duty show lieutenant --json")]
struct Show {
    /// Read pinned group assignments and occupant history from the group database.
    #[arg(long)]
    assigned: bool,
    /// global or a full rank name, or a seat with --assigned.
    #[arg(value_name = "SCOPE")]
    scope: String,
    /// Print a JSON document.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(env: &Env, global: &GlobalOptions, args: Duty) -> ExitCode {
    let (verb, json, command) = match args.action {
        Action::Check(args) => ("duty check", args.json, Command::Check),
        Action::List(args) if args.assigned => ("duty list", args.json, Command::Assigned(None)),
        Action::Show(args) if args.assigned => {
            ("duty show", args.json, Command::Assigned(Some(args.scope)))
        }
        Action::Report(args) => record(
            "duty report",
            args.target,
            duty::Action::Report,
            (args.artifact, args.evidence_file),
            None,
        ),
        Action::Verify(args) => record(
            "duty verify",
            args,
            duty::Action::Verify,
            (None, None),
            None,
        ),
        Action::Block(args) => record("duty block", args, duty::Action::Block, (None, None), None),
        Action::Waive(args) => record("duty waive", args, duty::Action::Waive, (None, None), None),
        Action::Handoff(args) => record(
            "duty handoff",
            args.evidence.target,
            duty::Action::Handoff,
            (args.evidence.artifact, args.evidence.evidence_file),
            Some(args.to),
        ),
        Action::List(args) => ("duty list", args.json, Command::List),
        Action::Show(args) => ("duty show", args.json, Command::Show(args.scope)),
    };
    let mode = output::resolve_mode(json);
    if matches!(command, Command::Assigned(_) | Command::Record(_)) {
        let scoped = match contract::scope_env(env.clone(), global, None, mode) {
            Ok(scoped) => scoped,
            Err(code) => return code,
        };
        return duty::exec(&scoped, command, |result| output::duty_result(result, mode));
    }
    if global.group.is_some() {
        return contract::reject_group_for_command(verb, mode);
    }
    duty::exec(env, command, |result| output::duty_result(result, mode))
}

fn record(
    verb: &'static str,
    target: Target,
    action: duty::Action,
    (artifact, evidence_file): (Option<String>, Option<PathBuf>),
    recipient: Option<String>,
) -> (&'static str, bool, Command) {
    (
        verb,
        target.json,
        Command::Record(duty::Change {
            seat: target.seat,
            phase: target.phase,
            generation: target.generation,
            reason: target.reason,
            action,
            artifact,
            evidence_file,
            recipient,
        }),
    )
}
