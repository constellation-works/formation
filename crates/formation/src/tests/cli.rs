use cw_cli::help::Group;

use crate::cli::{NOUNS, ROOT, tree};

/// The kit leaves out a command that no heading names, and a heading's unknown command, without a
/// word. Neither can be seen in the help text, so this reads the tree.
#[test]
fn long_pages_name_each_command_under_one_heading() {
    let mut root = tree();
    root.build();
    let mut pages = vec![(Vec::new(), &root)];
    let mut checked = 0;
    while let Some((path, page)) = pages.pop() {
        let commands: Vec<&str> = page
            .get_subcommands()
            .filter(|command| !command.is_hide_set())
            .map(clap::Command::get_name)
            .collect();
        let sections = sections(&path);
        let own = commands.iter().filter(|name| **name != "help").count();
        assert_eq!(own > 7, sections.is_some(), "{path:?} has {own} commands");
        if let Some(sections) = sections {
            let mut named: Vec<&str> = sections
                .iter()
                .flat_map(|group| group.commands)
                .copied()
                .collect();
            let mut declared = commands.clone();
            named.sort_unstable();
            declared.sort_unstable();
            assert_eq!(named, declared, "{path:?}");
            checked += 1;
        }
        for command in page.get_subcommands() {
            if command.get_name() != "help" {
                pages.push(([path.clone(), vec![command.get_name()]].concat(), command));
            }
        }
    }
    assert_eq!(checked, 1 + NOUNS.len());
}

fn sections(path: &[&str]) -> Option<&'static [Group<'static>]> {
    match path {
        [] => Some(ROOT),
        [noun] => NOUNS
            .iter()
            .find(|(name, _)| name == noun)
            .map(|(_, sections)| *sections),
        _ => None,
    }
}
