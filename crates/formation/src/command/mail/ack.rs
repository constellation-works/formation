//! `formation mail ack` argument mapping.

use clap::Args;
use formation_core::Env;
use formation_core::app::mail;
use formation_core::app::mail::Command;
use std::process::ExitCode;

use crate::output::{self, Mode};

/// Mark receipts in this seat's inbox as handled, all or none.
#[derive(Args)]
pub(super) struct Ack {
    /// Numeric receipts from the inbox.
    #[arg(required = true, value_name = "RECEIPT")]
    receipts: Vec<i64>,
}

pub(super) fn run(env: &Env, args: Ack, mode: Mode) -> ExitCode {
    mail::exec(env, Command::Ack(args.receipts), |result| {
        output::mail_result(result, mode)
    })
}
