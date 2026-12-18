//! Room close arguments.

use clap::Args;
use formation_core::Env;
use formation_core::app::roster::{self, Command};
use std::process::ExitCode;

use crate::command::procedure::HandoffArgs;
use crate::output;

/// Record the room's close as its opening chief, from its session, or the admiral at a terminal.
#[derive(Args)]
#[command(after_help = concat!(
    "When closing duties apply, the first close from the opening chief's session opens them and\n",
    "a clean close needs every one satisfied. To close with duties unresolved, name a handoff\n",
    "owner and reason and give one --unresolved ITEM --next-action TEXT pair per unresolved\n",
    "duty; `formation procedure list --phase close` prints the items. The handoff and an\n",
    "incomplete close are recorded together and shown by `formation status`.\n\n",
    "Examples:\n",
    "  formation roster close\n",
    "  formation roster close --handoff-owner next-chief --handoff-reason \"source outage\" \\\n",
    "    --unresolved orbit-capt/app/board --next-action \"rerun the board check\"",
))]
pub(super) struct Close {
    /// Room name or directory path. Defaults to the joined session room.
    #[arg(long)]
    room: Option<String>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    handoff: HandoffArgs,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

pub(super) fn run(env: &Env, args: Close) -> ExitCode {
    let mode = output::resolve_mode(args.json);
    let env = env
        .clone()
        .with_mail_options(args.room.or(args.room_pos), None);
    let cmd = match args.handoff.handoff() {
        Ok(None) => Command::Close,
        Ok(Some(handoff)) => Command::CloseIncomplete(handoff),
        Err(error) => return output::procedure_result(Err(error), mode),
    };
    roster::exec(&env, cmd, |result| output::roster_result(result, mode))
}
