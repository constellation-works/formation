#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test reads fixture files back; production code reaches files through cw_fs"
)]

use formation_store::Store;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::composition::{
    compose_optional_member, compose_optional_seat, resolve_admiral_room_in, test_env,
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
fn resolving_one_active_room_reads_without_changing_home_files() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let room_path = home.join("rooms/trial");
    Store::create(&room_path)
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();

    let before = snapshot(&home);
    let room = resolve_admiral_room_in(&home).unwrap();

    assert_eq!(room, "trial");
    assert_eq!(snapshot(&home), before);
}

#[test]
fn centralized_target_resolution_covers_explicit_env_session_and_sole_terminal() {
    let root = cw_testkit::TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    Store::create(&home.join("rooms/trial"))
        .unwrap()
        .write(|_| Ok(()))
        .unwrap();

    let before = snapshot(&home);

    // OptionalSeat (used by `roster show`) and OptionalMember both resolve the sole active
    // terminal group with zero writes.
    let terminal_env = test_env(&home, None, None, None, None, true, false);
    assert_eq!(compose_optional_seat(&terminal_env).unwrap().room, "trial");
    assert_eq!(
        compose_optional_member(&terminal_env).unwrap().room,
        "trial"
    );

    // Unjoined agent session on a terminal must not fall back to the sole active terminal group.
    let unjoined_v2 = test_env(&home, None, None, None, Some("unjoined-sess"), true, true);
    let err = compose_optional_member(&unjoined_v2).err().unwrap();
    assert_eq!(err.code(), "room_required");
    assert!(err.to_string().contains("--group"), "{err}");

    // FORMATION_GROUP resolves cleanly; FORMATION_GROUP + FORMATION_ROOM refuses without writes.
    let group_env = test_env(&home, None, Some("trial"), None, None, false, true);
    assert_eq!(compose_optional_member(&group_env).unwrap().room, "trial");
    assert!(!group_env.uses_legacy_room_env());

    let conflict_env = test_env(&home, None, Some("trial"), Some("trial"), None, true, true);
    assert!(conflict_env.has_conflicting_group_env());
    let err = compose_optional_member(&conflict_env).err().unwrap();
    assert_eq!(err.code(), "group_selector_conflict");

    // Explicit CLI selector overrides conflicting env vars cleanly.
    let override_env = test_env(
        &home,
        Some("trial"),
        Some("other"),
        Some("another"),
        None,
        false,
        true,
    );
    assert!(!override_env.has_conflicting_group_env());
    assert_eq!(
        compose_optional_member(&override_env).unwrap().room,
        "trial"
    );

    assert_eq!(snapshot(&home), before);
}
