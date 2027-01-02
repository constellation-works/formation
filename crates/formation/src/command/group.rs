//! `formation group` subcommands: open, read, change and staff groups.

use clap::{ArgGroup, Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::group::{
    self, ApplyRequest, CloseEvidenceInput, CloseEvidenceRequest, CloseRequest, Command,
    GroupStatus, HandoffRequest, HandoffSubmission, OpenRequest, PlainCloseRequest, StartRequest,
    UpdateChange, UpdateRequest,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions};
use crate::command::common::host::{Host, HostFence};
use crate::command::roster::input;
use crate::output;

/// Largest platoon plan read from stdin.
const MAX_PLAN_BYTES: u64 = 256 * 1024;

const MAX_HANDOFF_BYTES: u64 = 64 * 1024;

/// Open, inspect and staff groups and read historical shifts.
#[derive(Args)]
pub(crate) struct Group {
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Open a group from a platoon plan on stdin, or resume its opening attempt.
    Add(Add),
    /// List groups in the Formation home and closed legacy groups, newest first.
    List(List),
    /// Show a group or closed legacy group without joining or writing events.
    Show(Show),
    /// Change a group's title, or suspend or resume it, at an expected revision.
    Update(Update),
    /// Validate a platoon plan on stdin offline; grants no routes.
    Check(Check),
    /// Preview a full platoon plan against a group; --confirm applies it.
    Apply(Apply),
    /// Start planned seats through the host adapter, or hand one off to a replacement.
    Start(Start),
    /// Read or file a platoon report or colonel summary.
    Handoff(Handoff),
    /// Close an unused group, or verify and archive a suspended one.
    Close(Close),
}

#[derive(Args)]
#[command(after_help = "\
Reads one JSON platoon plan on stdin (maximum 256 KiB) and validates it and one complete read of
duty.toml before anything is written. One transaction then records the group, its opening attempt,
the exact duty.toml text and digest, the planned seats and their pending host starts. Formation
starts no host and binds no session: each pending start names the join that completes it. It creates
no group directory.

Repeating the same --attempt resumes the group it opened, from the pinned duty snapshot, without
reading duty.toml again. A different plan, title or group ID under that attempt is refused.

Example:
  formation group add --attempt opening-1 --json < examples/plan.json")]
struct Add {
    /// Opening-attempt key, unique within the Formation home; reuse it to retry.
    #[arg(long, value_name = "KEY")]
    attempt: String,
    /// Group ID returned by Scribe. Without it a unique local ID is allocated.
    #[arg(long, value_name = "ID")]
    scribe_id: Option<String>,
    /// Scope title.
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// Select the prior closed group explicitly.
    #[arg(long, value_name = "GROUP")]
    from: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Reads the shared Formation home index (formation.sqlite3) and closed legacy groups
read-only without scanning group folders.

Example:
  formation group list --json")]
struct List {
    /// Status filter [default: all].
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
Reads a group or closed legacy group without joining, changing presence or writing events.
Original legacy ranks, IDs and closure state are retained verbatim.

Example:
  formation group show g-23 --json")]
struct Show {
    /// Group ID, or the name or path of a closed legacy group.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(
    group(
        ArgGroup::new("change")
            .required(true)
            .args(["title", "clear_title", "suspend", "resume"])
    ),
    after_help = "\
Exactly one GROUP or --group is required. Each change commits one revision against --revision
and is refused when the group has moved on. Suspension blocks new assignments and keeps every
seat, session, claim and history entry; resume restores assignment. Membership comes from the
roster: a group update never adds, removes or reassigns a seat.

Examples:
  formation group update g-23 --revision 2 --suspend --reason \"host upgrade\"
  formation group update g-23 --revision 3 --resume"
)]
struct Update {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Revision the change was prepared against.
    #[arg(long, value_name = "N")]
    revision: u64,
    /// Replace the title.
    #[arg(long, value_name = "TEXT")]
    title: Option<String>,
    /// Remove the title.
    #[arg(long)]
    clear_title: bool,
    /// Suspend an active group.
    #[arg(long)]
    suspend: bool,
    /// Resume a suspended group.
    #[arg(long)]
    resume: bool,
    /// Reason recorded with --suspend or --resume.
    #[arg(long, value_name = "TEXT")]
    reason: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Reads one JSON platoon plan on stdin (maximum 256 KiB) and expands its seats without opening the
Formation home. A valid plan grants no routes or authority.

Example:
  formation group check --json < examples/plan.json")]
struct Check {
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Exactly one GROUP or --group is required. Reads one JSON platoon plan on stdin (maximum 256 KiB)
and previews the seats it adds, changes and removes at --revision; nothing is written until
--confirm. The plan keeps the group's battalion and opening colonel, and cannot remove or reassign
a seat a session has held. A suspended or closed group takes no new assignments. New seats use the
duty.toml snapshot pinned when the group opened.

Examples:
  formation group apply g-23 --revision 1 < plan.json
  formation group apply g-23 --revision 1 --confirm --json < plan.json")]
struct Apply {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Revision the plan was prepared against.
    #[arg(long, value_name = "N")]
    revision: u64,
    /// Apply the previewed change.
    #[arg(long)]
    confirm: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Exactly one GROUP or --group is required. For each selected planned seat, in hierarchy order,
Formation records a fresh start token and the expected occupant generation before launching it
(`start`) or checking a hand-joined seat (`status --session`) through `formation-host-<provider>`
from PATH, outside any database lock. A `status` retry for a seat left `starting` by an
interrupted run reuses its stored token and reconciles it before any new launch; `rename` sends
the session and title with no pre-call start record. Only a reply naming a valid session with the
planned provider, model and effort binds the seat; the binding, session route, occupant generation
and verified identity commit together, and Formation never substitutes a provider or model. With
no adapter on PATH, a seat that no session holds stays a pending `manual` start with its join
command. A seat a session already joined by hand is `joined`: no adapter verified it, so it needs
no join command. If a host request for that session already failed, the seat stays `failed` and its
action names the --replace handoff. A seat left `starting` is `uncertain` until its adapter is
restored and rerunning the start for that seat reconciles it. Online seats get one chat title with
a single [<group>] prefix; a host that cannot rename is reported once, and headless sessions need
no title.

--replace hands one seat to a new session at the occupant generation you read. Only the seat's
own session, the colonel or the general may hand it off. The seat, its history and its workspace
stay; the replaced session can no longer write, deliver hooks or join the seat again.

Examples:
  formation group start g-23 --json
  formation group start g-23 --seat scribe-lt
  formation group start g-23 --seat 0-colonel --replace --generation 1")]
struct Start {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Start only this seat, repeatable [default: every active planned seat].
    #[arg(long = "seat", value_name = "SEAT")]
    seats: Vec<String>,
    /// Replace the seat's current occupant; requires one --seat and --generation.
    #[arg(long, requires = "generation")]
    replace: bool,
    /// Occupant generation the replacement expects to find.
    #[arg(long, value_name = "N", requires = "replace")]
    generation: Option<u64>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Stop new assignments and reconcile outstanding work before closing. Save the external
close inventory with --inventory-file against the suspended group revision, then pass
the returned artifact ID to --inventory --confirm. A verified close
requires current evidence and the colonel's review of every platoon report. An incomplete
close records its gaps and accepting successors from the inventory. Live writers and leases
prevent either close.

A group that nobody used needs none of this, on a host without a close fence checker. From the
general's terminal, name only the group to see what was found, then add --confirm. Any other
group, and any group on a host with a valid fence checker, is told what the full close needs. On a
host whose fence checker is incomplete or not protected, the close refuses instead, and an
administrator must repair or remove the checker.

Examples:
  formation group close g-26 --confirm
  formation group close g-23 --revision 3 --inventory ARTIFACT --confirm")]
struct Close {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Suspended group revision covered by the inventory.
    #[arg(long, value_name = "N")]
    revision: Option<u64>,
    /// Saved close inventory artifact at this revision.
    #[arg(long, value_name = "ARTIFACT")]
    inventory: Option<String>,
    /// Save an inventory file at the suspended revision and return its ID.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["inventory", "confirm", "incomplete"])]
    inventory_file: Option<PathBuf>,
    /// Confirm final closure.
    #[arg(long)]
    confirm: bool,
    /// Record an incomplete closure with the specified reason.
    #[arg(long, value_name = "REASON")]
    incomplete: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
#[command(after_help = "\
Read the current report or closed archive. With --unit, select a platoon. The assigned
lieutenant files that report and the colonel files the group summary from bounded UTF-8
standard input. Use revision zero for a new report and supply UNIT=REVISION for each
reviewed platoon when filing the summary. With --accept, the joined successor records
acceptance of an exact gap at the suspended group revision.")]
struct Handoff {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Select a platoon report.
    #[arg(long, value_name = "UNIT")]
    unit: Option<String>,
    /// File the report from standard input.
    #[arg(long, requires = "revision")]
    write: bool,
    /// Expected latest draft revision (zero to create).
    #[arg(long, value_name = "N", requires = "write")]
    revision: Option<u64>,
    /// Saved evidence the report needs, repeatable.
    #[arg(long, value_name = "GROUP/ARTIFACT", requires = "write")]
    evidence: Vec<String>,
    /// Local evidence file to attach, repeatable.
    #[arg(long, value_name = "PATH", requires = "write")]
    evidence_file: Vec<PathBuf>,
    /// Accept one exact close gap from your joined seat.
    #[arg(
        long,
        value_name = "GAP",
        requires = "group_revision",
        conflicts_with_all = ["write", "unit", "markdown"]
    )]
    accept: Option<String>,
    /// Suspended group revision covered by acceptance.
    #[arg(long, value_name = "N", requires = "accept")]
    group_revision: Option<u64>,
    /// Platoon revision you reviewed, repeatable.
    #[arg(
        long,
        value_name = "UNIT=REVISION",
        requires = "write",
        conflicts_with = "unit"
    )]
    review: Vec<String>,
    /// Export a portable Markdown document.
    #[arg(long, conflicts_with_all = ["json", "write"])]
    markdown: bool,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

pub(crate) fn run(
    env: &Env,
    global: &GlobalOptions,
    args: Group,
    host_env: &[(&'static str, OsString)],
) -> ExitCode {
    match args.action {
        Action::Add(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return output::contract_usage_error(
                    "group_not_supported",
                    "--group cannot be used with group add; pass --scribe-id for a Scribe group ID",
                    mode,
                );
            }
            with_plan(mode, |plan| {
                Command::OpenGroup(OpenRequest {
                    attempt: args.attempt,
                    scribe_id: args.scribe_id,
                    title: args.title,
                    from: args.from,
                    plan,
                })
            })
            .map_or_else(|code| code, |command| exec(env, command, mode))
        }
        Action::List(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("group list", mode);
            }
            exec(env, Command::ListGroups(args.status.map(Into::into)), mode)
        }
        Action::Show(args) => show(env, global, args),
        Action::Handoff(args) => handoff(env, global, args),
        Action::Update(args) => {
            let mode = output::resolve_mode(args.json);
            let group = match target(global, args.group_pos, "group update", mode) {
                Ok(group) => group,
                Err(code) => return code,
            };
            let lifecycle = args.suspend || args.resume;
            if args.reason.is_some() && !lifecycle {
                return output::contract_usage_error(
                    "reason_requires_lifecycle",
                    "--reason is recorded only with --suspend or --resume",
                    mode,
                );
            }
            let change = if args.suspend {
                UpdateChange::Suspend(args.reason)
            } else if args.resume {
                UpdateChange::Resume(args.reason)
            } else if args.clear_title {
                UpdateChange::Title(None)
            } else {
                UpdateChange::Title(args.title)
            };
            let request = UpdateRequest {
                group,
                revision: args.revision,
                change,
            };
            exec(env, Command::UpdateGroup(request), mode)
        }
        Action::Close(args) => {
            let mode = output::resolve_mode(args.json);
            let group = match target(global, args.group_pos, "group close", mode) {
                Ok(group) => group,
                Err(code) => return code,
            };
            let partial = args.revision.is_some()
                || args.inventory.is_some()
                || args.inventory_file.is_some()
                || args.incomplete.is_some();
            let command = match (args.revision, args.inventory_file, args.inventory) {
                (Some(revision), Some(path), _) => {
                    Command::SaveCloseEvidence(CloseEvidenceRequest {
                        group,
                        revision,
                        input: CloseEvidenceInput::Inventory(path),
                    })
                }
                (Some(revision), None, Some(inventory)) => {
                    if !args.confirm {
                        return output::contract_usage_error(
                            "close_confirmation_required",
                            "group close requires --confirm",
                            mode,
                        );
                    }
                    Command::CloseGroup(CloseRequest {
                        group,
                        revision,
                        inventory,
                        incomplete: args.incomplete,
                        host: Box::new(HostFence),
                    })
                }
                _ => Command::CloseUnusedGroup(PlainCloseRequest {
                    group,
                    confirm: args.confirm,
                    partial,
                    host: Box::new(HostFence),
                }),
            };
            exec(env, command, mode)
        }
        Action::Check(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("group check", mode);
            }
            with_plan(mode, Command::CheckPlan)
                .map_or_else(|code| code, |command| exec(env, command, mode))
        }
        Action::Start(args) => {
            let mode = output::resolve_mode(args.json);
            let group = match target(global, args.group_pos, "group start", mode) {
                Ok(group) => group,
                Err(code) => return code,
            };
            let request = StartRequest {
                group,
                seats: args.seats,
                replace: args.generation.filter(|_| args.replace),
                host: Box::new(Host::new(host_env)),
            };
            exec(env, Command::StartSeats(request), mode)
        }
        Action::Apply(args) => {
            let mode = output::resolve_mode(args.json);
            let group = match target(global, args.group_pos, "group apply", mode) {
                Ok(group) => group,
                Err(code) => return code,
            };
            with_plan(mode, |plan| {
                Command::ApplyGroupPlan(ApplyRequest {
                    group,
                    revision: args.revision,
                    confirm: args.confirm,
                    plan,
                })
            })
            .map_or_else(|code| code, |command| exec(env, command, mode))
        }
    }
}

fn handoff(env: &Env, global: &GlobalOptions, args: Handoff) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let group = match target(global, args.group_pos, "group handoff", mode) {
        Ok(group) => group,
        Err(code) => return code,
    };
    if let (Some(item), Some(revision)) = (args.accept, args.group_revision) {
        return exec(
            env,
            Command::SaveCloseEvidence(CloseEvidenceRequest {
                group,
                revision,
                input: CloseEvidenceInput::Acceptance(item),
            }),
            mode,
        );
    }
    let submission = match args.revision {
        Some(revision) => {
            let bytes = match input::read_input(MAX_HANDOFF_BYTES, "handoff report", mode) {
                Ok(bytes) => bytes,
                Err(code) => return code,
            };
            let body = match String::from_utf8(bytes).map_err(std::io::Error::other) {
                Ok(body) => body,
                Err(error) => return output::input_failure("roster_input", &error, mode),
            };
            Some(HandoffSubmission {
                revision,
                body,
                evidence: args.evidence,
                evidence_files: args.evidence_file,
                reviewed: args.review,
            })
        }
        None => None,
    };
    exec(
        env,
        Command::GroupHandoff(HandoffRequest {
            group,
            unit: args.unit,
            markdown: args.markdown,
            submission,
        }),
        mode,
    )
}

fn exec(env: &Env, command: Command, mode: output::Mode) -> ExitCode {
    group::exec(env, command, |result| output::group_result(result, mode))
}

/// Read the bounded plan on stdin and build the command that carries it.
fn with_plan(
    mode: output::Mode,
    command: impl FnOnce(Vec<u8>) -> Command,
) -> Result<Command, ExitCode> {
    input::read_input(MAX_PLAN_BYTES, "platoon plan", mode).map(command)
}

/// The one explicit group a write names, as GROUP or --group.
fn target(
    global: &GlobalOptions,
    group_pos: Option<String>,
    command: &str,
    mode: output::Mode,
) -> Result<String, ExitCode> {
    match (group_pos, global.group.clone()) {
        (Some(_), Some(_)) => Err(output::contract_usage_error(
            "group_selector_conflict",
            "GROUP cannot be used with --group; choose one group selector",
            mode,
        )),
        (Some(group), None) | (None, Some(group)) => Ok(group),
        (None, None) => Err(output::contract_usage_error(
            "group_selector_required",
            &format!("one of GROUP or --group is required for {command}"),
            mode,
        )),
    }
}

fn show(env: &Env, global: &GlobalOptions, args: Show) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = if let Some(group_pos) = args.group_pos {
        if global.group.is_some() {
            return output::contract_usage_error(
                "group_selector_conflict",
                "GROUP cannot be used with --group; choose one group selector",
                mode,
            );
        }
        env.clone().with_mail_options(Some(group_pos), None)
    } else {
        match contract::scope_env(env.clone(), global, None, mode) {
            Ok(env) => env,
            Err(code) => return code,
        }
    };
    exec(&env, Command::ShowGroup, mode)
}
