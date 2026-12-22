#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test reads fixture files back; production code reaches files through cw_fs"
)]

use formation_store::{HomeStore, SessionId, Store};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::composition::{
    compose_hook, compose_join, compose_optional_member, open_group, test_env,
};

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(root: &Path, directory: &Path, entries: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                entries.insert(relative, None);
                visit(root, &path, entries);
            } else {
                entries.insert(relative, Some(std::fs::read(path).unwrap()));
            }
        }
    }

    let mut entries = BTreeMap::new();
    visit(root, root, &mut entries);
    entries
}

#[test]
fn a_target_comes_from_the_option_then_the_environment_then_the_session_then_the_terminal() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = open_group(&home, "g-1");
    let session = SessionId::try_new("joined").unwrap();
    HomeStore::open(&home)
        .unwrap()
        .write_group(&group, |tx| {
            tx.seats().bind_at("lt", Some(&session), 100).map(|_| ())
        })
        .unwrap();
    // A legacy room is readable by name and never picked for a call that names nothing.
    Store::create(&home.join("rooms/old"))
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();

    let rooms = home.join("rooms");
    let before = snapshot(&rooms);
    let name = |option, environment, session, terminal| {
        compose_optional_member(&test_env(&home, option, environment, session, terminal))
            .map(|target| target.target_name().to_owned())
            .map_err(|error| error.code())
    };
    assert_eq!(
        name(Some("old"), Some("g-1"), None, false),
        Ok("old".into())
    );
    assert_eq!(
        name(None, Some("old"), Some("joined"), true),
        Ok("old".into())
    );
    assert_eq!(name(None, None, Some("joined"), false), Ok("g-1".into()));
    assert_eq!(name(None, None, None, true), Ok("g-1".into()));
    // A session that joined nothing does not fall back to the terminal's group.
    assert_eq!(name(None, None, Some("other"), true), Err("room_required"));
    assert_eq!(name(None, None, None, false), Err("room_required"));
    assert!(
        snapshot(&rooms) == before,
        "resolving a target changed a legacy room"
    );
}

#[test]
fn a_join_needs_an_existing_group_and_a_hook_follows_only_the_database_route() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = open_group(&home, "g-1");
    let session = SessionId::try_new("joined").unwrap();
    // An old session pointer names a legacy room; nothing reads it any more.
    let old = Store::create(&home.join("rooms/old")).unwrap();
    old.write(|tx| tx.seats().bind("chief", Some(&session)).map(|_| ()))
        .unwrap();
    std::fs::create_dir(home.join("sessions")).unwrap();
    std::fs::write(home.join("sessions/joined"), "old\n").unwrap();

    let join = |target, session| compose_join(&test_env(&home, target, None, session, false), "lt");
    let refused = |target| join(Some(target), Some("joined")).err().unwrap().code();
    assert_eq!(refused("./path"), "invalid_group_id");
    assert_eq!(refused("old"), "legacy_read_only");
    assert_eq!(refused("absent"), "group_not_found");
    assert!(
        compose_hook(&test_env(&home, None, None, None, false), "joined")
            .unwrap()
            .is_none()
    );

    let joined = join(Some("g-1"), Some("joined")).unwrap();
    assert_eq!(joined.group, group);
    joined
        .home
        .write_group(&group, |tx| {
            tx.seats().bind_at("lt", Some(&session), 100).map(|_| ())
        })
        .unwrap();
    let hook = compose_hook(&test_env(&home, None, None, None, false), "joined")
        .unwrap()
        .unwrap();
    assert_eq!(
        (hook.group, hook.seat.as_str(), hook.generation),
        (group, "lt", 1)
    );
}

#[test]
fn an_unnamed_terminal_join_says_which_group_to_name() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let refused = || {
        let error = compose_join(&test_env(&home, None, None, None, true), "lt")
            .err()
            .unwrap();
        assert_eq!(error.code(), "room_required");
        error.to_string()
    };
    assert!(refused().contains("no group is active; open one with `formation group add`"));
    for group in ["g-one", "g-two"] {
        let _ = open_group(&home, group);
    }
    assert!(
        refused().contains("multiple groups are not closed: g-one, g-two; pass --group <group-id>")
    );
}
