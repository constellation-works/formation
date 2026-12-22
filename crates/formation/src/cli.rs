//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};
use cw_cli::help::{self, Group};

use crate::command::Command;

/// The headings of the root page, each with its commands in working order.
pub(crate) const ROOT: &[Group<'_>] = &[
    Group {
        heading: "Setup",
        commands: &["init", "update", "completions", "help"],
    },
    Group {
        heading: "Shift",
        commands: &["group", "status", "roster", "unit", "rank", "duty"],
    },
    Group {
        heading: "Communication",
        commands: &["mail", "watch", "hook"],
    },
    Group {
        heading: "Authority",
        commands: &["grant", "house", "rule", "request"],
    },
];

/// The headings of each command whose own help page is long enough to need them.
pub(crate) const NOUNS: &[(&str, &[Group<'_>])] = &[
    (
        "group",
        &[
            Group {
                heading: "Inspect",
                commands: &["list", "show"],
            },
            Group {
                heading: "Open",
                commands: &["check", "add", "start"],
            },
            Group {
                heading: "Run",
                commands: &["apply", "update", "handoff"],
            },
            Group {
                heading: "Finish",
                commands: &["close"],
            },
            Group {
                heading: "Help",
                commands: &["help"],
            },
        ],
    ),
    (
        "duty",
        &[
            Group {
                heading: "Inspect",
                commands: &["list", "show", "check"],
            },
            Group {
                heading: "Work",
                commands: &["report", "block", "handoff"],
            },
            Group {
                heading: "Settle",
                commands: &["verify", "waive"],
            },
            Group {
                heading: "Help",
                commands: &["help"],
            },
        ],
    ),
    (
        "mail",
        &[
            Group {
                heading: "Join",
                commands: &["join", "who"],
            },
            Group {
                heading: "Send",
                commands: &["send", "sent"],
            },
            Group {
                heading: "Read",
                commands: &["inbox", "show", "log", "ack"],
            },
            Group {
                heading: "Help",
                commands: &["help"],
            },
        ],
    ),
    (
        "watch",
        &[
            Group {
                heading: "Inspect",
                commands: &["list", "check"],
            },
            Group {
                heading: "Manage",
                commands: &["add", "pause", "resume", "remove"],
            },
            Group {
                heading: "Read",
                commands: &["run", "wait", "stop"],
            },
            Group {
                heading: "Help",
                commands: &["help"],
            },
        ],
    ),
    (
        "request",
        &[
            Group {
                heading: "Inspect",
                commands: &["list", "show"],
            },
            Group {
                heading: "Ask",
                commands: &["open", "advise", "pass"],
            },
            Group {
                heading: "Decide",
                commands: &["settle", "reopen"],
            },
            Group {
                heading: "Transfer",
                commands: &["carry"],
            },
            Group {
                heading: "Help",
                commands: &["help"],
            },
        ],
    ),
];

/// Coordinate agent sessions, shifts and communication.
#[derive(Parser)]
#[command(
    version,
    after_help = concat!(
        "Guide: https://github.com/constellation-works/formation/blob/agent-main/",
        "docs/usage.md"
    )
)]
pub(crate) struct Cli {
    /// Group [default: $FORMATION_GROUP, session's, or sole not closed].
    #[arg(long, global = true, value_name = "NAME|PATH", display_order = 901)]
    pub(crate) group: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// The derived commands and kit completions, with the long help pages grouped by the kit and
/// wrapped to `help_width`.
pub(crate) fn root(help_width: Option<usize>) -> clap::Command {
    let command = tree();
    // A page needs its built form: the full command path, the global options and `help`.
    let mut built = command.clone();
    built.build();
    let command = command.mut_subcommands(|page| {
        let name = page.get_name();
        let sections = NOUNS.iter().find(|(noun, _)| *noun == name);
        match (sections, built.find_subcommand(name)) {
            (Some((_, sections)), Some(built)) => {
                let mut grouped = help::grouped(built.clone(), sections, help_width);
                page.override_help(grouped.render_help())
            }
            _ => page,
        }
    });
    help::grouped(command, ROOT, help_width)
}

/// The commands as declared, before their help is grouped.
pub(crate) fn tree() -> clap::Command {
    Cli::command().subcommand(cw_cli::completion::command())
}

/// The root command without `--version`, used to generate completions. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root(None).disable_version_flag(true)
}
