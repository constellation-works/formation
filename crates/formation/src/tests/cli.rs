use crate::cli::{NOUNS, ROOT, tree};

/// The kit leaves out a command that no heading names, and a heading's unknown command, without a
/// word. Neither can be seen in the help text, so this reads the tree.
#[test]
fn help_lists_each_visible_command_once() {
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
        let own = commands.iter().filter(|name| **name != "help").count();
        assert_eq!(own > 10, path.is_empty(), "{path:?} has {own} commands");
        let order = match path.as_slice() {
            [] => Some(
                ROOT.iter()
                    .flat_map(|group| group.commands)
                    .copied()
                    .collect(),
            ),
            [noun] => NOUNS
                .iter()
                .find(|(name, _)| name == noun)
                .map(|(_, names)| {
                    assert_eq!(names.last(), Some(&"help"));
                    names.to_vec()
                }),
            _ => None,
        };
        if let Some(mut named) = order {
            let mut declared = commands;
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
