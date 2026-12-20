//! Owns the root command declaration and may import command, clap and cw-cli.

use clap::{CommandFactory, Parser};

use crate::command::Command;
use crate::command::common::contract::CliVersion;

/// Coordinate agent sessions, shifts and communication.
#[derive(Parser)]
#[command(version)]
pub(crate) struct Cli {
    /// CLI contract version (independent of stored format).
    #[arg(
        long,
        global = true,
        value_name = "VERSION",
        value_enum,
        default_value_t = CliVersion::V1,
        display_order = 900
    )]
    pub(crate) cli_version: CliVersion,
    /// Group name or directory path (default: $FORMATION_GROUP, joined session or sole terminal
    /// group).
    #[arg(long, global = true, value_name = "NAME|PATH", display_order = 901)]
    pub(crate) group: Option<String>,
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

/// The root command adjusted for the selected CLI contract version.
///
/// Under `--cli-version 1` (the default), `roster` keeps its legacy room verbs (`check`, `show`,
/// `apply`, `list`, `close`) and legacy help output. Under `--cli-version 2`, `roster` surfaces
/// the individual-seat verbs (`add`, `list`, `show`, `update`, `retire`) and their flags while
/// keeping legacy verbs parseable so dispatch refuses them with `unsupported_cli_version_action`.
pub(crate) fn root_for(version: CliVersion) -> clap::Command {
    let command = root();
    if version != CliVersion::V2 {
        return command;
    }
    command.mut_subcommand("roster", configure_roster_v2)
}

fn configure_roster_v2(command: clap::Command) -> clap::Command {
    command
        .about("Manage individual seats and live briefs in a versioned group")
        .mut_subcommand("add", |sub| sub.hide(false).display_order(1))
        .mut_subcommand("list", |sub| {
            sub.display_order(2)
                .about("List individual seats in a group, or across groups with --all-groups")
                .after_help(
                    "Lists individual seats stored in formation.sqlite3. Defaults to including \
                     both active and retired seats; offline seats remain active.\n\n\
                     Examples:\n  \
                     formation --cli-version 2 roster list --rank lieutenant --active true \
                     --group g-23\n  \
                     formation --cli-version 2 roster list --all-groups --json",
                )
                .mut_arg("status", |arg| arg.hide(true))
                .mut_arg("rank", |arg| arg.hide(false))
                .mut_arg("unit", |arg| arg.hide(false))
                .mut_arg("active", |arg| arg.hide(false))
                .mut_arg("all_groups", |arg| arg.hide(false))
        })
        .mut_subcommand("show", |sub| {
            sub.display_order(3)
                .about("Show one seat and its single live brief by exact seat ID")
                .after_help(
                    "Reads one seat and its live brief from formation.sqlite3 without joining or \
                     writing events. Rank names are repeatable and refused; pass an exact seat \
                     ID.\n\n\
                     Example:\n  \
                     formation --cli-version 2 roster show orbit-sgt-1 --group g-23 --json",
                )
                .mut_arg("room", |arg| {
                    arg.value_name("SEAT").help("Exact seat ID to inspect")
                })
                .mut_arg("room_flag", |arg| arg.hide(true))
        })
        .mut_subcommand("update", |sub| sub.hide(false).display_order(4))
        .mut_subcommand("retire", |sub| sub.hide(false).display_order(5))
        .mut_subcommand("check", |sub| sub.hide(true))
        .mut_subcommand("apply", |sub| sub.hide(true))
        .mut_subcommand("close", |sub| sub.hide(true))
}

/// Render grouped root help from clap's assembled command tree.
///
/// Each section lists command names; the description for a name is read from
/// that subcommand's clap declaration (`get_about`), so the root list cannot
/// drift from `Command` or attach a summary to the wrong command by position.
fn root_help_template(command: &clap::Command) -> String {
    const SECTIONS: [(&str, &[&str]); 4] = [
        (
            "Shift",
            &[
                "group", "status", "roster", "unit", "rank", "duty", "artifact", "card",
            ],
        ),
        ("Communication", &["mail", "watch", "hook"]),
        ("Authority", &["grant", "house", "rule", "request"]),
        ("Setup and help", &["init", "update", "completions", "help"]),
    ];

    let commands: Vec<_> = command
        .get_subcommands()
        .filter(|subcommand| !subcommand.is_hide_set())
        .collect();
    let section_count = SECTIONS.iter().map(|(_, names)| names.len()).sum::<usize>();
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
    let sections = SECTIONS
        .iter()
        .map(|(heading, names)| {
            let mut section = format!("{heading}:");
            for name in *names {
                let subcommand = commands
                    .iter()
                    .find(|subcommand| subcommand.get_name() == *name)
                    .unwrap_or_else(|| {
                        panic!("root help section {heading} names unknown command {name}")
                    });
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
    for subcommand in &commands {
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

/// The root command a completion script is generated from: [`root`] without `--version`. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root().disable_version_flag(true)
}
