//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};

use crate::command::Command;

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

/// The derived commands and kit completions.
pub(crate) fn root() -> clap::Command {
    let command = Cli::command().subcommand(cw_cli::completion::command());
    let mut help_command = command.clone();
    help_command.build();
    command.help_template(root_help_template(&help_command))
}

/// Render grouped root help from clap's assembled command tree.
///
/// Each section lists command names; the description for a name is read from
/// that subcommand's clap declaration (`get_about`), so the root list cannot
/// drift from `Command` or attach a summary to the wrong command by position.
fn root_help_template(command: &clap::Command) -> String {
    const SECTIONS: [(&str, &[&str]); 4] = [
        ("Setup and help", &["init", "update", "completions", "help"]),
        (
            "Shift",
            &["group", "status", "roster", "unit", "rank", "duty"],
        ),
        ("Communication", &["mail", "watch", "hook"]),
        ("Authority", &["grant", "house", "rule", "request"]),
    ];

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
    let sections = SECTIONS
        .iter()
        .map(|(heading, names)| {
            let mut section = format!("{heading}:");
            for name in *names {
                let subcommand = command.find_subcommand(name).unwrap_or_else(|| {
                    panic!("root help section {heading} names unknown command {name}")
                });
                if subcommand.is_hide_set() {
                    continue;
                }
                listed += 1;
                let about = subcommand.get_about().map(|about| about.to_string());
                let about = about.unwrap_or_else(|| {
                    panic!("root help command {name} has no clap about description")
                });
                assert!(
                    !about.is_empty(),
                    "root help command {name} has no clap about description"
                );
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
            SECTIONS
                .iter()
                .any(|(_, names)| names.contains(&subcommand.get_name())),
            "root help sections must include visible command {}",
            subcommand.get_name()
        );
    }

    format!(
        "{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{}\n\nOptions:\n{{options}}\n",
        sections.join("\n\n")
    )
}

/// The root command without `--version`, used to generate completions. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root().disable_version_flag(true)
}
