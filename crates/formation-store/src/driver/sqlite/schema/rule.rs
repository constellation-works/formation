//! House catalog subject and rule table migration.

/// Subjects declared by the house catalog and active/retired rules in the room.
pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE room_house_subject(
        name TEXT PRIMARY KEY,
        covers TEXT NOT NULL
    ) STRICT;
    CREATE TABLE room_rule(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        id TEXT NOT NULL,
        rule TEXT NOT NULL,
        targets TEXT NOT NULL,
        workspaces TEXT NOT NULL,
        about TEXT NOT NULL,
        source TEXT NOT NULL,
        supersedes TEXT NOT NULL,
        instead_of TEXT NOT NULL,
        beside TEXT NOT NULL,
        enforced_by TEXT,
        lifetime TEXT NOT NULL CHECK(lifetime IN ('day', 'standing')),
        origin TEXT NOT NULL CHECK(origin IN ('house', 'day')),
        entered_by TEXT,
        entered_at INTEGER NOT NULL,
        entered_at_ns INTEGER NOT NULL DEFAULT 0
            CHECK(entered_at_ns >= 0 AND entered_at_ns < 1000000000),
        retired_at INTEGER,
        retired_by TEXT
    ) STRICT;
    CREATE UNIQUE INDEX room_rule_active_id ON room_rule(id) WHERE retired_at IS NULL;",
);
