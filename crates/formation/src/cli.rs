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

/// The derived commands and kit completions, with help for the selected CLI contract version.
///
/// Under `--cli-version 1` (the default), `roster` keeps its legacy room verbs (`check`, `show`,
/// `apply`, `list`, `close`) and legacy help output. Under `--cli-version 2`, `roster` surfaces
/// the individual-seat verbs (`add`, `list`, `show`, `update`, `retire`) and their flags while
/// keeping legacy verbs parseable so dispatch refuses them with `unsupported_cli_version_action`.
pub(crate) fn root_for(version: CliVersion) -> clap::Command {
    let mut command = Cli::command().subcommand(cw_cli::completion::command());
    if version == CliVersion::V2 {
        command = command
            .mut_subcommand("card", |sub| sub.hide(true))
            .mut_subcommand("group", |sub| {
                sub.about("Manage shifts and their staffing plans")
            })
            .mut_subcommand("roster", configure_roster_v2);
    }
    let mut help_command = command.clone();
    help_command.build();
    command.help_template(root_help_template(&help_command))
}

fn configure_roster_v2(command: clap::Command) -> clap::Command {
    command
        .about("Manage individual seats and their live briefs within a group")
        .mut_subcommand("add", |sub| sub.hide(false).display_order(1))
        .mut_subcommand("list", |sub| {
            sub.display_order(2)
                .about("List individual seats across groups or within one group")
                .after_help(
                    "Lists active and retired seats. Offline seats remain active. From a terminal \
                     without an agent session, the default is all groups unless a group is \
                     selected. Pass --group to choose one group.\n\n\
                     Examples:\n  \
                     formation --cli-version 2 roster list --rank lieutenant --active true \
                     --group g-23\n  \
                     formation --cli-version 2 roster list --active false --json",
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
        ("Setup and help", &["init", "update", "completions", "help"]),
        (
            "Shift",
            &[
                "group", "status", "roster", "unit", "rank", "duty", "artifact", "card",
            ],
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

/// The default root command without `--version`, used to generate completions. The kit
/// copies the visible arguments onto a bare command, and clap's debug assertions reject a copied
/// version action there, so the script leaves `-V` out.
pub(crate) fn completion_root() -> clap::Command {
    root_for(CliVersion::V1).disable_version_flag(true)
}
