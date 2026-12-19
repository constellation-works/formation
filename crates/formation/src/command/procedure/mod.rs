//! Procedure flags and command mapping.

use clap::{Args, Subcommand, ValueEnum};
use formation_core::app::procedure::{
    self, Command, Handoff, HandoffItem, Query, Request, Selector,
};
use formation_core::app::roster;
use formation_core::{Env, Error, Kind};
use std::process::ExitCode;

use crate::output;

#[derive(Args)]
pub(crate) struct Procedure {
    /// Room name or directory path (defaults to the joined room or the sole active terminal room).
    #[arg(long, global = true, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    verb: Verb,
}

#[derive(Subcommand)]
enum Verb {
    List(List),
    Show(Show),
    Report(Report),
    Verify(Verify),
    Block(Block),
    Waive(Waive),
    Handoff(HandoffCmd),
}

/// Phase of a seat's shift.
#[derive(Clone, Copy, ValueEnum)]
enum Phase {
    /// Startup duties, opened when the seat joins.
    Start,
    /// Closing duties, opened by the first close attempt.
    Close,
}

impl From<Phase> for procedure::Phase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Start => Self::Start,
            Phase::Close => Self::Close,
        }
    }
}

/// List every rostered seat's startup and closing duties, one row per duty.
#[derive(Args)]
#[command(after_help = concat!(
    "Every duty is listed unless a filter is given. A seat that never joined shows its duties\n",
    "as absent.\n\n",
    "Examples:\n",
    "  formation procedure list --room g-15\n",
    "  formation procedure list --seat orbit-capt --phase close --history --json",
))]
struct List {
    /// Only this rostered seat (default: every seat).
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    /// Only this phase (default: both).
    #[arg(long, value_enum)]
    phase: Option<Phase>,
    /// Only duties scoped to this assigned workspace (default: every scope).
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
    /// Include every attempt recorded for each duty by the current occupant.
    #[arg(long)]
    history: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Show one seat's readiness, startup and closing duties.
#[derive(Args)]
#[command(after_help = concat!(
    "Examples:\n",
    "  formation procedure show orbit-capt --room g-15\n",
    "  formation procedure show orbit-capt --history --json",
))]
struct Show {
    /// Rostered seat to show.
    seat: String,
    /// Include every attempt the seat has recorded, across occupants.
    #[arg(long)]
    history: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Where a duty is: needed only when the step name alone matches more than one open duty.
#[derive(Args)]
struct Scope {
    /// Phase holding the duty (default: the one open phase listing the step).
    #[arg(long, value_enum)]
    phase: Option<Phase>,
    /// Assigned workspace of the duty (default: the one workspace listing the step).
    #[arg(long, value_name = "WORKSPACE")]
    workspace: Option<String>,
}

/// Report your own self-report duty as done. A report never counts as verified.
#[derive(Args)]
#[command(after_help = concat!(
    "Run from the claimant seat's session. Only a self_report duty is satisfied by a report.\n\n",
    "Examples:\n",
    "  formation procedure report handoff-note --evidence-ref notes/shift.md\n",
    "  formation procedure report board --workspace app --phase close --evidence-ref run-41",
))]
struct Report {
    /// Step name, as `formation procedure list` prints it.
    step: String,
    #[command(flatten)]
    scope: Scope,
    /// Where the evidence for the claim can be found.
    #[arg(long, value_name = "REF")]
    evidence_ref: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Verify a duty: review another seat's duty, or ask the step's registered reader.
#[derive(Args)]
#[command(after_help = concat!(
    "A review is recorded with you as the reviewer and must name the source you read. Run it\n",
    "from your own session; you cannot review your own duty. --reader asks the step's registered\n",
    "reader for your own duty; this build registers none, so it is refused.\n\n",
    "Examples:\n",
    "  formation procedure verify review-note --seat orbit-capt --target notes/shift.md \\\n",
    "    --revision 3f2a91c --evidence-ref review-7\n",
    "  formation procedure verify open-prs --seat orbit-capt --workspace app --target app/pulls \\\n",
    "    --revision 2026-12-13T09:00Z --evidence-ref list-12 --empty",
))]
struct Verify {
    /// Step name, as `formation procedure list` prints it.
    step: String,
    /// Claimant seat (default: your seat, for --reader).
    #[arg(long, value_name = "SEAT")]
    seat: Option<String>,
    #[command(flatten)]
    scope: Scope,
    /// Ask the step's registered reader instead of recording a review.
    #[arg(long, conflicts_with_all = ["target", "revision", "evidence_ref", "empty"])]
    reader: bool,
    /// The source you reviewed (required for a review).
    #[arg(long, value_name = "TARGET", required_unless_present = "reader")]
    target: Option<String>,
    /// The version of that source you reviewed (required for a review).
    #[arg(long, value_name = "REVISION", required_unless_present = "reader")]
    revision: Option<String>,
    /// Your review receipt (required for a review).
    #[arg(long, value_name = "REF", required_unless_present = "reader")]
    evidence_ref: Option<String>,
    /// The complete scoped review found an empty set, such as no open items.
    #[arg(long)]
    empty: bool,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Mark your own duty blocked with a reason. A block never satisfies the duty.
#[derive(Args)]
#[command(after_help = concat!(
    "Examples:\n",
    "  formation procedure block board --workspace app --reason \"source unreachable\"",
))]
struct Block {
    /// Step name, as `formation procedure list` prints it.
    step: String,
    #[command(flatten)]
    scope: Scope,
    /// Why the duty cannot proceed.
    #[arg(long, value_name = "TEXT")]
    reason: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Waive your own duty with a reason. A waiver is an exception, never counted as verified.
#[derive(Args)]
#[command(after_help = concat!(
    "The duty stays unsatisfied and appears in any incomplete-close handoff.\n\n",
    "Examples:\n",
    "  formation procedure waive handoff-note --reason \"no work this shift\"",
))]
struct Waive {
    /// Step name, as `formation procedure list` prints it.
    step: String,
    #[command(flatten)]
    scope: Scope,
    /// Why the duty is waived.
    #[arg(long, value_name = "TEXT")]
    reason: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Handoff flags for an incomplete close. Each --unresolved pairs with the --next-action
/// in the same position.
#[derive(Args)]
pub(crate) struct HandoffArgs {
    /// Seat or person who owns the unresolved duties next.
    #[arg(long, value_name = "OWNER")]
    handoff_owner: Option<String>,
    /// Why the room closes with duties unresolved.
    #[arg(long, value_name = "TEXT")]
    handoff_reason: Option<String>,
    #[arg(
        long,
        value_name = "ITEM",
        help = concat!(
            "An unresolved closing duty as SEAT/STEP, SEAT/WORKSPACE/STEP ",
            "or SEAT/@missing-workspace/STEP (repeat for each)",
        ),
    )]
    unresolved: Vec<String>,
    /// The next action for the --unresolved in the same position (repeat for each).
    #[arg(long, value_name = "TEXT")]
    next_action: Vec<String>,
}

impl HandoffArgs {
    /// None when no handoff flag was given. Every flag must be given once one is.
    pub(crate) fn handoff(self) -> Result<Option<Handoff>, Error> {
        if self.handoff_owner.is_none()
            && self.handoff_reason.is_none()
            && self.unresolved.is_empty()
            && self.next_action.is_empty()
        {
            return Ok(None);
        }
        let (Some(owner), Some(reason)) = (self.handoff_owner, self.handoff_reason) else {
            return Err(usage(
                "an incomplete close needs --handoff-owner and --handoff-reason \
                 with one --unresolved ITEM --next-action TEXT pair per unresolved duty",
            ));
        };
        if self.unresolved.is_empty() || self.unresolved.len() != self.next_action.len() {
            return Err(usage(
                "give each --unresolved ITEM exactly one --next-action TEXT, in the same order",
            ));
        }
        let items = self
            .unresolved
            .iter()
            .zip(self.next_action)
            .map(|(item, action)| HandoffItem::parse(item, action))
            .collect::<Result<_, _>>()?;
        Ok(Some(Handoff {
            owner,
            reason,
            items,
        }))
    }
}

/// Close the room incomplete, handing every unresolved closing duty to a named owner.
#[derive(Args)]
#[command(after_help = concat!(
    "This closes the room, like `formation roster close` with the same flags. Run it from the\n",
    "opening chief's session. Every unresolved closing duty must be named once; list them with\n",
    "`formation procedure list --phase close`.\n\n",
    "Examples:\n",
    "  formation procedure handoff --handoff-owner next-chief --handoff-reason \"source outage\" \\\n",
    "    --unresolved orbit-capt/app/board --next-action \"rerun the board check\"",
))]
struct HandoffCmd {
    #[command(flatten)]
    handoff: HandoffArgs,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

fn usage(message: &str) -> Error {
    Error::new(
        Kind::Usage,
        "invalid_handoff",
        std::io::Error::other(message.to_owned()),
    )
}

fn selector(step: String, seat: Option<String>, scope: Scope) -> Selector {
    Selector {
        seat,
        phase: scope.phase.map(Into::into),
        workspace: scope.workspace,
        step_id: step,
    }
}

pub(crate) fn run(env: Env, args: Procedure) -> ExitCode {
    let positional_room = match &args.verb {
        Verb::List(value) => value.room_pos.clone(),
        Verb::Show(value) => value.room_pos.clone(),
        Verb::Report(value) => value.room_pos.clone(),
        Verb::Verify(value) => value.room_pos.clone(),
        Verb::Block(value) => value.room_pos.clone(),
        Verb::Waive(value) => value.room_pos.clone(),
        Verb::Handoff(value) => value.room_pos.clone(),
    };
    if super::duplicate_room(&args.room, &positional_room) {
        return ExitCode::from(2);
    }
    let mode = output::resolve_mode(args.json);
    let env = env.with_mail_options(args.room.or(positional_room), None);
    let cmd = match args.verb {
        Verb::List(list) => Command::List(Query {
            seat: list.seat,
            phase: list.phase.map(Into::into),
            workspace: list.workspace,
            history: list.history,
        }),
        Verb::Show(show) => Command::Show {
            seat: show.seat,
            history: show.history,
        },
        Verb::Report(report) => Command::Submit(
            selector(report.step, None, report.scope),
            Request::Report(report.evidence_ref),
        ),
        Verb::Verify(verify) => {
            let request = match (verify.target, verify.revision, verify.evidence_ref) {
                (Some(target), Some(revision), Some(evidence_ref)) if !verify.reader => {
                    Request::Review {
                        target,
                        revision,
                        evidence_ref,
                        empty: verify.empty,
                    }
                }
                _ => Request::Read,
            };
            Command::Submit(selector(verify.step, verify.seat, verify.scope), request)
        }
        Verb::Block(block) => Command::Submit(
            selector(block.step, None, block.scope),
            Request::Block(block.reason),
        ),
        Verb::Waive(waive) => Command::Submit(
            selector(waive.step, None, waive.scope),
            Request::Waive(waive.reason),
        ),
        Verb::Handoff(cmd) => {
            let handoff = match cmd.handoff.handoff() {
                Ok(Some(handoff)) => handoff,
                Ok(None) => {
                    return output::procedure_result(
                        Err(usage(
                            "pass --handoff-owner, --handoff-reason and one --unresolved ITEM \
                             --next-action TEXT pair per unresolved closing duty",
                        )),
                        mode,
                    );
                }
                Err(error) => return output::procedure_result(Err(error), mode),
            };
            return roster::exec(&env, roster::Command::CloseIncomplete(handoff), |result| {
                output::roster_result(result, mode)
            });
        }
    };
    procedure::run(&env, cmd, |result| output::procedure_result(result, mode))
}
