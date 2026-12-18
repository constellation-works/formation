//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};

use crate::command::Command;

/// Coordinate agent sessions, shifts and communication.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

/// The root command: the derived commands plus the kit's `completions <shell>`.
pub(crate) fn root() -> clap::Command {
    let command = Cli::command().subcommand(cw_cli::completion::command());
    let mut help_command = command.clone();
    help_command.build();
    let template = root_help_template(&help_command);
    command.help_template(template)
}

/// Render grouped root help from clap's assembled command tree and its root summaries.
fn root_help_template(command: &clap::Command) -> String {
    const SECTIONS: [(&str, &[&str]); 4] = [
        (
            "Shift",
            &[
                "Show room status",
                "Inspect and manage shift rosters",
                "File and read seat cards",
                "Track startup and closing duties",
            ],
        ),
        (
            "Communication",
            &[
                "Exchange seat messages",
                "Manage watches and monitor changes",
                "Deliver unread mail to agent sessions",
            ],
        ),
        (
            "Authority",
            &[
                "Manage delegated authority",
                "Validate and load the house catalog",
                "Inspect standing rules",
                "Route and settle decision requests",
            ],
        ),
        (
            "Setup and help",
            &[
                "Install skills and hooks",
                "Update Formation, skills and hooks",
                "Generate shell completions",
                "Show command help",
            ],
        ),
    ];

    let commands: Vec<_> = command
        .get_subcommands()
        .filter(|subcommand| !subcommand.is_hide_set())
        .collect();
    let section_count = SECTIONS
        .iter()
        .map(|(_, descriptions)| descriptions.len())
        .sum::<usize>();
    assert_eq!(
        section_count,
        commands.len(),
        "root help sections must include every visible command"
    );
    let name_width = commands
        .iter()
        .map(|subcommand| subcommand.get_name().len())
        .max()
        .unwrap_or_default();
    let mut offset = 0;
    let sections = SECTIONS
        .iter()
        .map(|(heading, descriptions)| {
            let rows = &commands[offset..offset + descriptions.len()];
            offset += descriptions.len();
            let mut section = format!("{heading}:");
            for (subcommand, about) in rows.iter().zip(*descriptions) {
                section.push_str(&format!(
                    "\n  {:<name_width$}  {about}",
                    subcommand.get_name()
                ));
            }
            section
        })
        .collect::<Vec<_>>();
    debug_assert_eq!(offset, commands.len());

    format!(
        "{{about-with-newline}}\n{{usage-heading}} {{usage}}\n\n{}\n\nOptions:\n{{options}}\n",
        sections.join("\n\n")
    )
}

/// The root command a completion script is generated from: [`root`] without `--version`. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root().disable_version_flag(true)
}
