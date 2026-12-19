//! Card flags and command mapping.

use clap::{Args, Subcommand};
use formation_core::Env;
use formation_core::app::card::{self, Command, MAX_INPUT_BYTES};
use std::process::ExitCode;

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

pub(crate) fn run(env: Env, args: Card) -> ExitCode {
    let positional_room = match &args.verb {
        Verb::Set(value) => value.room_pos.clone(),
        Verb::Show(value) => value.room_pos.clone(),
    };
    if super::duplicate_room(&args.room, &positional_room) {
        return ExitCode::from(2);
    }
    let mode = output::resolve_mode(args.json);
    match args.verb {
        Verb::Set(set) => {
            let env = env.with_mail_options(args.room.or(positional_room), set.as_seat);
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
            let env = env.with_mail_options(args.room.or(positional_room), None);
            card::exec(&env, Command::Show(show.seat), |result| {
                output::card_result(result, mode)
            })
        }
    }
}
