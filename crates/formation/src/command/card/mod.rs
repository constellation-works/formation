//! Card flags and command mapping.

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::card::{self, Command, MAX_INPUT_BYTES};
use std::process::ExitCode;

use crate::command::common::contract::{self, GlobalOptions, TargetInput};
use crate::command::common::stdin;
use crate::output;

#[derive(Args)]
pub(crate) struct Card {
    /// Room name or directory path (defaults to the joined room or the sole active terminal room).
    #[arg(long, global = true, value_name = "NAME|PATH")]
    room: Option<String>,
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    verb: Verb,
}

impl Card {
    pub(crate) fn verb_name(&self) -> &'static str {
        match self.verb {
            Verb::Set(_) => "card set",
            Verb::Show(_) => "card show",
        }
    }

    pub(crate) fn json(&self) -> bool {
        self.json
    }
}

#[derive(Subcommand)]
enum Verb {
    Set(Set),
    Show(Show),
}

/// File or remove card lines from stdin (maximum 64 KiB input and 8 KiB of filed text).
#[derive(Args)]
#[command(after_help = concat!(
    "Examples:\n",
    "  printf 'order: Stand by\\n' | formation card set orbit-capt --room g-15\n",
    "  printf 'order:\\n' | formation card set orbit-capt --room g-15",
))]
struct Set {
    /// Seat whose card to change.
    seat: String,
    /// Act as this seat (defaults to the session seat or terminal admiral).
    #[arg(long = "as", value_name = "SEAT")]
    as_seat: Option<String>,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

/// Print a seat's current card without joining the room.
#[derive(Args)]
#[command(after_help = concat!(
    "Examples:\n",
    "  formation card show orbit-capt --room g-15\n",
    "  formation card show orbit-capt --json",
))]
struct Show {
    /// Seat whose card to print.
    seat: String,
    /// Room name or directory path.
    #[arg(value_name = "ROOM", conflicts_with = "room")]
    room_pos: Option<String>,
}

pub(crate) fn run(env: Env, global: &GlobalOptions, args: Card) -> ExitCode {
    let command_name = args.verb_name();
    let positional_room = match &args.verb {
        Verb::Set(value) => value.room_pos.clone(),
        Verb::Show(value) => value.room_pos.clone(),
    };
    let mode = output::resolve_mode(args.json);
    let target = match contract::resolve_target(
        &env,
        global,
        TargetInput {
            room_flag: args.room,
            room_pos: positional_room,
            require_explicit: false,
            command_name,
            legacy_mail_conflict: false,
            uses_env_default: true,
            mode,
        },
    ) {
        Ok(target) => target,
        Err(code) => return code,
    };
    match args.verb {
        Verb::Set(set) => {
            let env = env.with_mail_options(target, set.as_seat);
            let bytes = match stdin::read_bounded(MAX_INPUT_BYTES) {
                Ok(bytes) => bytes,
                Err(error) => {
                    let error = error.into_io(MAX_INPUT_BYTES, "card input");
                    let error = formation_core::Error::new(
                        formation_core::Kind::Usage,
                        "card_input",
                        error,
                    );
                    return output::card_result(Err(error), mode);
                }
            };
            card::exec(&env, Command::Set(set.seat, bytes), |result| {
                output::card_result(result, mode)
            })
        }
        Verb::Show(show) => {
            let env = env.with_mail_options(target, None);
            card::exec(&env, Command::Show(show.seat), |result| {
                output::card_result(result, mode)
            })
        }
    }
}
