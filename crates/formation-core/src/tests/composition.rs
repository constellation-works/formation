#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test builds and reads fixture files; production code reaches files through cw_fs"
)]

use formation_store::{HomeStore, SessionId};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::composition::{
    compose_hook, compose_join, compose_optional_member, open_group, test_env,
};

const LEGACY_ROOM_SQL: &str = include_str!("../../../formation-store/tests/legacy_room.sql");

/// A `python3` fixture child reaped on drop, so a hung interpreter fails
/// the test at the deadline instead of blocking the suite (STD-03 §R17,
/// §R18, §R22).
struct BoundedChild(Option<std::process::Child>);

impl BoundedChild {
    fn wait_within(mut self, timeout: Duration) -> std::process::Output {
        let deadline = Instant::now() + timeout;
        loop {
            if self.0.as_mut().unwrap().try_wait().unwrap().is_some() {
                return self.0.take().unwrap().wait_with_output().unwrap();
            }
            assert!(
                Instant::now() < deadline,
                "child did not exit within {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for BoundedChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn create_private_dirs(path: &Path) {
    let mut missing = Vec::new();
    let mut current = Some(path);
    while let Some(dir) = current {
        if dir.exists() {
            break;
        }
        missing.push(dir.to_path_buf());
        current = dir.parent();
    }
    for dir in missing.into_iter().rev() {
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn seed_legacy_room(path: &Path, extra_sql: &str) {
    create_private_dirs(path);
    let db = path.join("inbox.sqlite3");
    let script = "import sqlite3, sys\n\
                  conn = sqlite3.connect(sys.argv[1])\n\
                  conn.executescript(sys.argv[2])\n\
                  if sys.argv[3]: conn.executescript(sys.argv[3])\n\
                  conn.close()\n";
    let mut command = Command::new("python3");
    command
        .args(["-I", "-c", script])
        .arg(&db)
        .arg(LEGACY_ROOM_SQL)
        .arg(extra_sql);
    let out = BoundedChild(Some(command.spawn().unwrap())).wait_within(Duration::from_secs(10));
    assert!(out.status.success(), "{out:?}");
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
}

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
    seed_legacy_room(&home.join("rooms/old"), "");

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
    seed_legacy_room(
        &home.join("rooms/old"),
        "INSERT INTO seats (name, session_id, seen) VALUES ('chief', 'joined', 0);",
    );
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
