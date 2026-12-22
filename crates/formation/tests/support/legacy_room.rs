//! A legacy room written through the store, as earlier releases left it. The CLI only reads one.

use formation_store::Store;
use std::path::Path;

/// A version 3 roster with a chief, a captain under it and a sergeant that never joined.
pub(crate) const ROSTER: &str = r#"{
    "version": 3, "skill": "/skill", "house_rules": "/house", "routes": [],
    "workspaces": {"demo": {"repo": "example/demo"}},
    "seats": [
        {"name": "0-chief", "role": "chief", "host": "claude-desktop"},
        {"name": "demo-capt", "role": "captain", "workspace": "demo",
         "host": "claude-desktop", "reports_to": "0-chief", "crew": "opus"},
        {"name": "demo-sgt", "role": "sergeant", "workspace": "demo",
         "host": "claude-desktop", "reports_to": "demo-capt"}
    ]
}"#;

/// Create the room at `path`: the chief and the captain joined, one message each way and, with
/// `roster`, [`ROSTER`] applied.
pub(crate) fn create(path: &Path, roster: bool) -> Store {
    let store = Store::create(path).unwrap();
    store
        .write(|tx| {
            for seat in ["0-chief", "demo-capt"] {
                tx.seats().bind(seat, None)?;
            }
            if roster {
                let roster = formation_store::decode(ROSTER.as_bytes()).unwrap();
                tx.roster().apply(&roster, 1_699_999_000, Some("0-chief"))?;
            }
            for (from, to) in [("0-chief", "demo-capt"), ("demo-capt", "0-chief")] {
                tx.messages()
                    .insert(from, to, from, "note", 1_699_999_100)?;
            }
            Ok(())
        })
        .unwrap();
    store
}

/// Create the room and close it.
#[allow(
    dead_code,
    reason = "only suites that need a closed room build one here"
)]
pub(crate) fn closed(path: &Path, roster: bool) -> Store {
    let store = create(path, roster);
    close(&store);
    store
}

pub(crate) fn close(store: &Store) {
    store
        .write_closing(|tx| tx.close_room(1_700_000_000, "0-chief"))
        .unwrap();
}
