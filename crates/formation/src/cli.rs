//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};
use cw_cli::help::{self, Group};

use crate::command::Command;

/// The headings of the root page, each with its commands in working order.
pub(crate) const ROOT: &[Group<'_>] = &[
    Group {
        heading: "Setup",
        commands: &["init", "update", "uninstall", "completions", "help"],
    },
    Group {
        heading: "Shift",
        commands: &["group", "status", "unit", "roster", "duty"],
    },
    Group {
        heading: "Reference",
        commands: &["rank", "rule"],
    },
    Group {
        heading: "Communication",
        commands: &["mail", "watch"],
    },
    Group {
        heading: "Authority",
        commands: &["grant", "house", "request"],
    },
    Group {
        heading: "Integration",
        commands: &["hook"],
    },
];

/// Display order for flat pages. Keep clap's declaration order for completions.
pub(crate) const NOUNS: &[(&str, &[&str])] = &[
    (
        "group",
        &[
            "list", "show", "check", "add", "update", "start", "apply", "handoff", "close", "help",
        ],
    ),
    (
        "unit",
        &[
            "list", "show", "kinds", "add", "update", "move", "handoff", "retire", "help",
        ],
    ),
    (
        "roster",
        &["list", "show", "add", "update", "retire", "help"],
    ),
    (
        "duty",
        &[
            "list", "show", "check", "report", "block", "handoff", "verify", "waive", "help",
        ],
    ),
    (
        "mail",
        &[
            "show", "who", "inbox", "sent", "log", "join", "send", "ack", "leave", "help",
        ],
    ),
    (
        "watch",
        &[
            "list", "check", "wait", "add", "pause", "resume", "run", "stop", "remove", "help",
        ],
    ),
    (
        "grant",
        &["list", "check", "add", "withhold", "revoke", "help"],
    ),
    ("house", &["check", "load", "help"]),
    (
        "request",
        &[
            "list", "show", "open", "carry", "advise", "pass", "reopen", "settle", "help",
        ],
    ),
];

/// `--group` on a command that refuses it.
const REFUSED: &str = "Not accepted by this command";

/// `--group` on a command that needs the group named, as GROUP or with the option.
const NAMED: &str = "Group, as an alternative to GROUP [no default]";

/// `--group` on a command that needs a seat, so never takes the only group that is not closed.
const SEATED: &str = "Group [default: $FORMATION_GROUP or session's]";

/// `--group` on a duty read. The first line fits the option row; the rest explains its default.
const DUTY_READ: &str = concat!(
    "With --assigned [default: $FORMATION_GROUP, session, or sole non-closed group]\n",
    "`--group` accepts a stored group name, never a path. When omitted, $FORMATION_GROUP ",
    "takes precedence over the joined session. From a sessionless operator terminal, the ",
    "sole non-closed group is selected (suspended groups are included); zero or several ",
    "such groups are refused.",
);

/// The command paths in [`GROUP_HELP`] whose `--group` takes a stored group name and never a
/// path. Their value is `NAME`, not the root's `NAME|PATH`, because the command refuses a path.
const STORED_NAME: &[&[&str]] = &[&["duty", "list"], &["duty", "show"]];

/// The command paths where the root `--group` text does not hold, each with its own text, or
/// `None` for the root text under a command that has its own. A command passes its text to the
/// commands under it that are not listed.
const GROUP_HELP: &[(&[&str], Option<&str>)] = &[
    (&["init"], Some(REFUSED)),
    (&["update"], Some(REFUSED)),
    (&["uninstall"], Some(REFUSED)),
    (&["completions"], Some(REFUSED)),
    (&["hook"], Some(REFUSED)),
    (&["rank"], Some(REFUSED)),
    (&["duty", "check"], Some(REFUSED)),
    (&["duty", "list"], Some(DUTY_READ)),
    (&["duty", "show"], Some(DUTY_READ)),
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
    (&["unit", "handoff"], Some(SEATED)),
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

/// Render the root headings and flat command lists at the terminal width.
pub(crate) fn root(help_width: Option<usize>) -> clap::Command {
    let command = scope_group_help(tree());
    // A page needs its built form: the full command path, the global options and `help`.
    let mut built = command.clone();
    built.build();
    let command = command.mut_subcommands(|page| {
        let name = page.get_name();
        let order = NOUNS.iter().find(|(noun, _)| *noun == name);
        match (order, built.find_subcommand(name)) {
            (Some((_, commands)), Some(built)) => {
                let flat = [Group {
                    heading: "Commands",
                    commands,
                }];
                let mut rendered = help::grouped(built.clone(), &flat, help_width);
                page.override_help(rendered.render_help())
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
    let command = GROUP_HELP.iter().fold(command, |command, (path, help)| {
        let arg = match help {
            Some(help) => {
                let help = if STORED_NAME.contains(path) {
                    help.lines().next().unwrap_or(*help)
                } else {
                    *help
                };
                group.clone().help(help).long_help(None)
            }
            None => group.clone(),
        };
        let arg = if STORED_NAME.contains(path) {
            arg.value_name("NAME")
        } else {
            arg
        };
        add_at(command, path, arg, Vec::new())
    });
    add_duty_read_help(
        add_duty_read_help(command, &["duty", "list"], "list --json"),
        &["duty", "show"],
        "show lieutenant --json",
    )
}

/// Add the shared selector details and example to each duty read page.
fn add_duty_read_help(command: clap::Command, path: &[&str], example: &str) -> clap::Command {
    let Some((name, rest)) = path.split_first() else {
        return command;
    };
    command.mut_subcommands(|sub| {
        if sub.get_name() != *name {
            return sub;
        }
        if rest.is_empty() {
            let existing = sub
                .get_after_help()
                .map(ToString::to_string)
                .unwrap_or_default();
            let detail = DUTY_READ.lines().skip(1).collect::<Vec<_>>().join("\n");
            let after_help = if existing.is_empty() {
                detail
            } else {
                format!("{existing}\n\n{detail}")
            };
            sub.after_help(format!(
                "{after_help}\n\nExample:\n  formation duty {example}"
            ))
        } else {
            add_duty_read_help(sub, rest, example)
        }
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
