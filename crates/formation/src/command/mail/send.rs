//! `formation mail send` argument mapping.

use clap::{ArgGroup, Args};
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;

use crate::command::common::probe::SignalGuard;
use crate::command::common::stdin;
use crate::output::{self, Mode};

/// Largest message text read from standard input, as Formation stores it.
const MAX_BODY_BYTES: u64 = 8192;

/// Send to a joined seat, present or not. Reuse the ID when retrying.
#[derive(Args)]
#[command(group(ArgGroup::new("text").required(true).args(["body", "body_stdin"])))]
pub(super) struct Send {
    /// Joined recipient seat name.
    to: String,
    /// Caller-generated message identifier.
    #[arg(long)]
    id: String,
    /// Message text (up to 8192 bytes).
    #[arg(long)]
    body: Option<String>,
    /// Read the message text from standard input, unchanged.
    #[arg(long)]
    body_stdin: bool,
    /// Reply to a receipt from your mail log.
    #[arg(long = "re", value_name = "RECEIPT")]
    reply_to: Option<i64>,
}

pub(super) fn run(env: &Env, args: Send, queue: &dyn Fn(&str) -> bool, mode: Mode) -> ExitCode {
    let _signals = SignalGuard::install();
    let body = match args.body {
        Some(body) => body,
        None => match stdin_body() {
            Ok(body) => body,
            Err(message) => return output::contract_usage_error("invalid_body", &message, mode),
        },
    };
    let cmd = Command::Send {
        to: args.to,
        id: args.id,
        body,
        reply_to: args.reply_to,
        queue,
    };
    mail::exec(env, cmd, |result| output::mail_result(result, mode))
}

fn stdin_body() -> Result<String, String> {
    let bytes = stdin::read_bounded(MAX_BODY_BYTES)
        .map_err(|error| error.into_io(MAX_BODY_BYTES, "body").to_string())?;
    String::from_utf8(bytes).map_err(|_| "body is not UTF-8 text".to_owned())
}
