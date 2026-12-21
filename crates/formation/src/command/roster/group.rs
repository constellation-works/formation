//! `formation group` subcommands: open, read, change and staff groups.

use clap::{ArgGroup, Args, Subcommand, ValueEnum};
use formation_core::Env;
use formation_core::app::roster::{
    self, ApplyRequest, CloseEvidenceInput, CloseEvidenceRequest, CloseRequest, Command,
    GroupStatus, HandoffRequest, HandoffSubmission, ImportRequest, OpenRequest, StartRequest,
    UpdateChange, UpdateRequest,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::command::common::host::{Host, HostFence};
use crate::command::common::stdin;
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
    /// List groups in the Formation home and unimported legacy rooms, newest first.
    List(List),
    /// Show a group or historical room without joining or writing events.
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
    /// Verify and archive a suspended group at a confirmed revision.
    Close(Close),
    /// Preview or explicitly import a closed legacy room.
    Import(Import),
}

#[derive(Args)]
#[command(after_help = "\
Reads one JSON platoon plan on stdin (maximum 256 KiB) and validates it and one complete read of
duty.toml before anything is written. One transaction then records the group, its opening attempt,
the exact duty.toml text and digest, the planned seats and their pending host starts. Formation
starts no host and binds no session: each pending start names the join that completes it. It creates
no room database, session pointer or group directory.

Repeating the same --attempt resumes the group it opened, from the pinned duty snapshot, without
reading duty.toml again. A different plan, title or group ID under that attempt is refused.

Example:
  formation --cli-version 2 group add --attempt opening-1 --json < examples/plan.json")]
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
    /// Select the prior closed group or legacy room explicitly.
    #[arg(long, value_name = "GROUP")]
    from: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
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
  formation --cli-version 2 group update g-23 --revision 2 --suspend --reason \"host upgrade\"
  formation --cli-version 2 group update g-23 --revision 3 --resume"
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
  formation --cli-version 2 group check --json < examples/plan.json")]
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
  formation --cli-version 2 group apply g-23 --revision 1 < plan.json
  formation --cli-version 2 group apply g-23 --revision 1 --confirm --json < plan.json")]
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
and verified identity commit together, and Formation never substitutes a provider or model. A seat
with no adapter stays a pending manual start with its join command. Online seats get one chat
title with a single [<group>] prefix; a host that cannot rename is reported once, and headless
sessions need no title.

--replace hands one seat to a new session at the occupant generation you read. Only the seat's
own session, the colonel or the general may hand it off. The seat, its history and its workspace
stay; the replaced session can no longer write, deliver hooks or join the seat again.

Examples:
  formation --cli-version 2 group start g-23 --json
  formation --cli-version 2 group start g-23 --seat scribe-lt
  formation --cli-version 2 group start g-23 --seat 0-colonel --replace --generation 1")]
struct Start {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Start only this seat; repeat for more. Defaults to all non-retired planned seats.
    /// After admission, selecting a retired planned seat returns seat_retired.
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

Example:
  formation --cli-version 2 group close g-23 --revision 3 --inventory ARTIFACT --confirm")]
struct Close {
    /// Group ID.
    #[arg(value_name = "GROUP")]
    group_pos: Option<String>,
    /// Suspended group revision covered by the inventory.
    #[arg(long, value_name = "N")]
    revision: u64,
    /// Saved close inventory artifact at this revision.
    #[arg(
        long,
        value_name = "ARTIFACT",
        required_unless_present = "inventory_file"
    )]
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
    /// Required saved evidence reference (repeat for multiple artifacts).
    #[arg(long, value_name = "GROUP/ARTIFACT", requires = "write")]
    evidence: Vec<String>,
    /// Attach a local evidence file to the report (repeat for multiple files).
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
    /// Exact platoon revision reviewed for the summary (repeat for multiple platoons).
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

#[derive(Args)]
#[command(after_help = "\
Preview a closed room under the Formation home's rooms/ directory, including committed
database rows and legacy files. To publish its history, repeat with --confirm and
the exact --fingerprint from preview. Repeat --evidence only for selected relative
files to preserve as historical artifacts. The source and its backup remain in place.")]
struct Import {
    /// Closed room name under rooms/.
    room: String,
    /// Publish a previewed import.
    #[arg(long, requires = "fingerprint")]
    confirm: bool,
    /// Fingerprint returned by preview.
    #[arg(long, requires = "confirm")]
    fingerprint: Option<String>,
    /// Explicitly select a relative legacy file to publish as evidence.
    #[arg(long, requires = "confirm", value_name = "RELATIVE_FILE")]
    evidence: Vec<String>,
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
            if let Some(path) = args.inventory_file {
                return exec(
                    env,
                    Command::SaveCloseEvidence(CloseEvidenceRequest {
                        group,
                        revision: args.revision,
                        input: CloseEvidenceInput::Inventory(path),
                    }),
                    mode,
                );
            }
            let Some(inventory) = args.inventory.filter(|_| args.confirm) else {
                return output::contract_usage_error(
                    "close_confirmation_required",
                    "group close requires --confirm",
                    mode,
                );
            };
            exec(
                env,
                Command::CloseGroup(CloseRequest {
                    group,
                    revision: args.revision,
                    inventory,
                    incomplete: args.incomplete,
                    host: Box::new(HostFence),
                }),
                mode,
            )
        }
        Action::Import(args) => {
            let mode = output::resolve_mode(args.json);
            if global.group.is_some() {
                return contract::reject_group_for_command("group import", mode);
            }
            exec(
                env,
                Command::ImportGroup(ImportRequest {
                    room: args.room,
                    fingerprint: args.fingerprint,
                    evidence: args.evidence,
                }),
                mode,
            )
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
    if global.cli_version != contract::CliVersion::V2 {
        return output::contract_usage_error(
            "cli_version_required",
            "group handoff requires --cli-version 2",
            mode,
        );
    }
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
            let body = stdin::read_bounded(MAX_HANDOFF_BYTES)
                .map_err(|error| error.into_io(MAX_HANDOFF_BYTES, "handoff report"))
                .and_then(|bytes| String::from_utf8(bytes).map_err(std::io::Error::other));
            let body = match body {
                Ok(body) => body,
                Err(error) => return output::roster_input_failure(&error, mode),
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
    roster::exec(env, command, |result| output::roster_result(result, mode))
}

/// Read the bounded plan on stdin and build the command that carries it.
fn with_plan(
    mode: output::Mode,
    command: impl FnOnce(Vec<u8>) -> Command,
) -> Result<Command, ExitCode> {
    stdin::read_bounded(MAX_PLAN_BYTES)
        .map(command)
        .map_err(|error| {
            output::roster_input_failure(&error.into_io(MAX_PLAN_BYTES, "platoon plan"), mode)
        })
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
    exec(&env, Command::ShowGroup, mode)
}
