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
                commands: &["join", "leave", "who"],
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

/// `--group` on a command that refuses it.
const REFUSED: &str = "Not accepted by this command";

/// `--group` on a command that needs the group named, as GROUP or with the option.
const NAMED: &str = "Group, as an alternative to GROUP [no default]";

/// `--group` on a command that needs a seat, so never takes the only group that is not closed.
const SEATED: &str = "Group [default: $FORMATION_GROUP or session's]";

/// The command paths where the root `--group` text does not hold, each with its own text, or
/// `None` for the root text under a command that has its own. A command passes its text to the
/// commands under it that are not listed.
const GROUP_HELP: &[(&[&str], Option<&str>)] = &[
    (&["init"], Some(REFUSED)),
    (&["update"], Some(REFUSED)),
    (&["completions"], Some(REFUSED)),
    (&["hook"], Some(REFUSED)),
    (&["rank"], Some(REFUSED)),
    (&["duty", "check"], Some(REFUSED)),
    (&["house", "check"], Some(REFUSED)),
    (
        &["group"],
        Some("Group; see each command's help for its default"),
    ),
    (&["group", "list"], Some(REFUSED)),
    (&["group", "show"], None),
    (&["group", "add"], Some(REFUSED)),
    (&["group", "check"], Some(REFUSED)),
    (&["group", "update"], Some(NAMED)),
    (&["group", "apply"], Some(NAMED)),
    (&["group", "start"], Some(NAMED)),
    (&["group", "handoff"], Some(NAMED)),
    (&["group", "close"], Some(NAMED)),
    (
        &["roster", "list"],
        Some("Group [default: $FORMATION_GROUP, session's, or all]"),
    ),
    (&["unit", "kinds"], Some(REFUSED)),
    (&["unit", "move"], Some(SEATED)),
    (&["duty", "report"], Some(SEATED)),
    (&["duty", "verify"], Some(SEATED)),
    (&["duty", "block"], Some(SEATED)),
    (&["duty", "waive"], Some(SEATED)),
    (&["duty", "handoff"], Some(SEATED)),
    (&["watch", "add"], Some(SEATED)),
    (&["watch", "pause"], Some(SEATED)),
    (&["watch", "resume"], Some(SEATED)),
    (&["watch", "run"], Some(SEATED)),
    (&["watch", "wait"], Some(SEATED)),
    (&["request", "open"], Some(SEATED)),
    (&["request", "advise"], Some(SEATED)),
    (&["request", "pass"], Some(SEATED)),
    (
        &["request", "carry"],
        Some("Destination group, required [no default]"),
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
    let command = scope_group_help(tree());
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

/// `command` with `--group` reworded on the paths in [`GROUP_HELP`]. A command's own copy of
/// the root option parses as the inherited one does.
fn scope_group_help(command: clap::Command) -> clap::Command {
    let Some(group) = command
        .get_arguments()
        .find(|arg| arg.get_id() == "group")
        .cloned()
    else {
        return command;
    };
    GROUP_HELP.iter().fold(command, |command, (path, help)| {
        let arg = match help {
            Some(help) => group.clone().help(*help).long_help(None),
            None => group.clone(),
        };
        add_at(command, path, arg, Vec::new())
    })
}

/// `command` with `group` added to the command at `path` below it. The other global options that
/// command inherits go in first, so completion scripts list its options in the same order.
fn add_at(
    command: clap::Command,
    path: &[&str],
    group: clap::Arg,
    mut inherited: Vec<clap::Arg>,
) -> clap::Command {
    let Some((name, rest)) = path.split_first() else {
        inherited.retain(|arg| {
            command
                .get_arguments()
                .all(|own| own.get_id() != arg.get_id())
        });
        return command.args(inherited).arg(group);
    };
    inherited.extend(
        command
            .get_arguments()
            .filter(|arg| arg.is_global_set() && arg.get_id() != "group")
            .cloned(),
    );
    command.mut_subcommands(|sub| {
        if sub.get_name() == *name {
            add_at(sub, rest, group.clone(), inherited.clone())
        } else {
            sub
        }
    })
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
