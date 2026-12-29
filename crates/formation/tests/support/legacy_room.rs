//! A legacy room built from the shipped room schema SQL, as earlier releases left it. The CLI
//! only reads one.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    dead_code,
    reason = "fixture helpers write private room databases through python3"
)]

use formation_store::Store;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const SCHEMA: &str = include_str!("../../../formation-store/tests/legacy_room.sql");

/// SQL matching the legacy v3 roster: a chief, a captain under it and a sergeant that never
/// joined.
const ROSTER_SQL: &str = "
    INSERT INTO roster_seat (name, role, workspace, reports_to, crew) VALUES
        ('0-chief', 'chief', NULL, NULL, NULL),
        ('demo-capt', 'captain', 'demo', '0-chief', 'opus'),
        ('demo-sgt', 'sergeant', 'demo', 'demo-capt', NULL);
    INSERT INTO roster_seat_workspace (seat, position, workspace) VALUES
        ('demo-capt', 0, 'demo'),
        ('demo-sgt', 0, 'demo');
    INSERT INTO roster_workspace (name, selector, repo, base) VALUES
        ('demo', NULL, 'example/demo', NULL);
    INSERT INTO roster_application (applied_at, applied_by, version, skill, house_rules)
    VALUES (1699999000, '0-chief', 3, '/skill', '/house');
";

const BASE_ROOM_SQL: &str = "
    INSERT INTO seats (name, session_id, seen) VALUES
        ('0-chief', NULL, 0),
        ('demo-capt', NULL, 0);
    INSERT INTO messages (sender, recipient, id, body, sent) VALUES
        ('0-chief', 'demo-capt', '0-chief', 'note', 1699999100),
        ('demo-capt', '0-chief', 'demo-capt', 'note', 1699999100);
";

const CLOSE_ROOM_SQL: &str = "
    INSERT INTO room_close (singleton, closed_at, closed_by)
    VALUES (1, 1700000000, '0-chief');
";

const SEED_SCRIPT: &str = "
import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
conn.executescript(sys.argv[2])
if sys.argv[3]:
    conn.executescript(sys.argv[3])
conn.close()
";

const SEED_MAIL_SCRIPT: &str = "
import json, sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
conn.executescript(sys.argv[2])
payload = json.loads(sys.argv[3])
for seat in payload['seats']:
    conn.execute(
        'INSERT OR IGNORE INTO seats (name, session_id, seen) VALUES (?, NULL, 0)',
        (seat,),
    )
for sender, recipient, msg_id, body in payload['mail']:
    conn.execute(
        'INSERT INTO messages (sender, recipient, id, body, sent) VALUES (?, ?, ?, ?, 1700000000)',
        (sender, recipient, msg_id, body),
    )
conn.commit()
conn.close()
";

const EXEC_SCRIPT: &str = "
import sqlite3, sys
conn = sqlite3.connect(sys.argv[1])
conn.executescript(sys.argv[2])
conn.close()
";

const CLOSE_WITH_WAL_SCRIPT: &str = "
import os, shutil, sqlite3, sys
live_dir, target_dir, close_sql = sys.argv[1], sys.argv[2], sys.argv[3]
db = os.path.join(live_dir, 'inbox.sqlite3')
reader = sqlite3.connect(db, isolation_level=None)
reader.execute('BEGIN')
reader.execute('SELECT 1 FROM seats').fetchone()
writer = sqlite3.connect(db)
writer.executescript(close_sql)
writer.commit()
writer.close()
shutil.copytree(live_dir, target_dir)
for name in ('inbox.sqlite3', 'inbox.sqlite3-wal', 'inbox.sqlite3-shm'):
    path = os.path.join(target_dir, name)
    if os.path.exists(path):
        os.chmod(path, 0o600)
reader.close()
";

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

fn run_python(script: &str, args: &[&str]) {
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-c", script]).args(args);
    let out = crate::support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
    assert!(out.status.success(), "{out:?}");
}

/// Create a legacy room at `path` from the shipped schema and apply `extra_sql`.
pub(crate) fn seed_sql(path: &Path, extra_sql: &str) -> Store {
    create_private_dirs(path);
    let db = path.join("inbox.sqlite3");
    run_python(SEED_SCRIPT, &[db.to_str().unwrap(), SCHEMA, extra_sql]);
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    Store::open(path).unwrap()
}

/// Create a legacy room at `path` holding `seats` and `mail` as `(from, to, id, body)`.
pub(crate) fn seed_mail(path: &Path, seats: &[&str], mail: &[(&str, &str, &str, &str)]) -> Store {
    create_private_dirs(path);
    let db = path.join("inbox.sqlite3");
    let payload = serde_json::json!({ "seats": seats, "mail": mail }).to_string();
    run_python(SEED_MAIL_SCRIPT, &[db.to_str().unwrap(), SCHEMA, &payload]);
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    Store::open(path).unwrap()
}

/// Run additional SQL statements against an existing legacy room database at `path`.
pub(crate) fn exec_sql(path: &Path, sql: &str) {
    let db = path.join("inbox.sqlite3");
    run_python(EXEC_SCRIPT, &[db.to_str().unwrap(), sql]);
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
}

/// Create the room at `path`: the chief and the captain joined, one message each way and, with
/// `roster`, the v3 fixture roster applied.
pub(crate) fn create(path: &Path, roster: bool) -> Store {
    let mut sql = String::from(BASE_ROOM_SQL);
    if roster {
        sql.push_str(ROSTER_SQL);
    }
    seed_sql(path, &sql)
}

/// Create the room and close it.
pub(crate) fn closed(path: &Path, roster: bool) -> Store {
    let mut sql = String::from(BASE_ROOM_SQL);
    if roster {
        sql.push_str(ROSTER_SQL);
    }
    sql.push_str(CLOSE_ROOM_SQL);
    seed_sql(path, &sql)
}

/// Close `live` while holding a reader open, and copy the directory to `target` with its `-wal`
/// file intact.
pub(crate) fn close_keeping_wal(live: &Path, target: &Path) {
    if let Some(parent) = target.parent() {
        create_private_dirs(parent);
    }
    run_python(
        CLOSE_WITH_WAL_SCRIPT,
        &[
            live.to_str().unwrap(),
            target.to_str().unwrap(),
            CLOSE_ROOM_SQL,
        ],
    );
    std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o700)).unwrap();
}
