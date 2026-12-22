//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};

use crate::command::Command;

/// The headings of the root page.
const ROOT: Sections = &[
    ("Setup and help", &["init", "update", "completions", "help"]),
    (
        "Shift",
        &["group", "status", "roster", "unit", "rank", "duty"],
    ),
    ("Communication", &["mail", "watch", "hook"]),
    ("Authority", &["grant", "house", "rule", "request"]),
];

/// The commands whose own help page is long enough to need headings.
const NOUNS: &[(&str, Sections)] = &[
    (
        "group",
        &[
            ("Inspect", &["list", "show"]),
            ("Open", &["check", "add", "start"]),
            ("Run", &["apply", "update", "handoff"]),
            ("Finish", &["close"]),
            ("Help", &["help"]),
        ],
    ),
    (
        "duty",
        &[
            ("Inspect", &["list", "show", "check"]),
            ("Work", &["report", "block", "handoff"]),
            ("Settle", &["verify", "waive"]),
            ("Help", &["help"]),
        ],
    ),
    (
        "mail",
        &[
            ("Join", &["join", "who"]),
            ("Send", &["send", "sent"]),
            ("Read", &["inbox", "show", "log", "ack"]),
            ("Help", &["help"]),
        ],
    ),
    (
        "watch",
        &[
            ("Inspect", &["list", "check"]),
            ("Set up", &["add", "pause", "resume", "remove"]),
            ("Read", &["run", "wait", "stop"]),
            ("Help", &["help"]),
        ],
    ),
    (
        "request",
        &[
            ("Inspect", &["list", "show"]),
            ("Ask", &["open", "advise", "pass"]),
            ("Decide", &["settle", "reopen"]),
            ("Between groups", &["carry"]),
            ("Help", &["help"]),
        ],
    ),
];

/// Coordinate agent sessions, shifts and communication.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    /// Group name or directory path (default: $FORMATION_GROUP, joined session or sole terminal
    /// group).
    #[arg(long, global = true, value_name = "NAME|PATH", display_order = 901)]
    pub(crate) group: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// The headings of one help page, each with its commands in working order.
type Sections = &'static [(&'static str, &'static [&'static str])];

/// The derived commands and kit completions.
pub(crate) fn root() -> clap::Command {
    let command = Cli::command().subcommand(cw_cli::completion::command());
    // Building adds each page's `help` command, which the lists name too.
    let mut built = command.clone();
    built.build();
    let pages: Vec<(&str, String)> = NOUNS
        .iter()
        .map(|(noun, sections)| {
            let page = built
                .find_subcommand(noun)
                .unwrap_or_else(|| panic!("help sections name unknown command {noun}"));
            (*noun, help_template(page, sections))
        })
        .collect();
    // Changing one command by name would move it to the end of the completions.
    command
        .mut_subcommands(|page| {
            let template = pages.iter().find(|(noun, _)| *noun == page.get_name());
            match template {
                Some((_, template)) => page.help_template(template.clone()),
                None => page,
            }
        })
        .help_template(help_template(&built, ROOT))
}

/// Render the grouped help page of `command` from clap's assembled command tree.
///
/// Each section lists command names; the description for a name is read from
/// that subcommand's clap declaration (`get_about`), so the list cannot
/// drift from the declared commands or attach a summary to the wrong command by position.
fn help_template(command: &clap::Command, sections: Sections) -> String {
    let page = command.get_name();
    let visible_commands = || {
        command
            .get_subcommands()
            .filter(|subcommand| !subcommand.is_hide_set())
    };
    let name_width = visible_commands()
        .map(|subcommand| subcommand.get_name().len())
        .max()
        .unwrap_or_default();
    let mut listed = 0;
    let lists = sections
        .iter()
        .map(|(heading, names)| {
            let mut section = format!("{heading}:");
            for name in *names {
                let subcommand = command.find_subcommand(name).unwrap_or_else(|| {
                    panic!("{page} help section {heading} names unknown command {name}")
                });
                if subcommand.is_hide_set() {
                    continue;
                }
                listed += 1;
                let about = subcommand.get_about().map(|about| about.to_string());
                let about = about.filter(|about| !about.is_empty()).unwrap_or_else(|| {
                    panic!("{page} help command {name} has no clap about description")
                });
                section.push_str(&format!(
                    "\n  {:<name_width$}  {about}",
                    subcommand.get_name()
                ));
            }
            section
        })
        .collect::<Vec<_>>();
    assert_eq!(listed, visible_commands().count());
    for subcommand in visible_commands() {
        assert!(
            sections
                .iter()
                .any(|(_, names)| names.contains(&subcommand.get_name())),
            "{page} help sections must include visible command {}",
            subcommand.get_name()
        );
    }

    format!(
        "{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{}\n\nOptions:\n{{options}}\n",
        lists.join("\n\n")
    )
}

/// The root command without `--version`, used to generate completions. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root().disable_version_flag(true)
}
