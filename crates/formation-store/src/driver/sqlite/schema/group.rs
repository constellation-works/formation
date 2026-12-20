//! Versioned group header and append-only transaction history tables.

/// Singleton versioned group record and revision-keyed transaction history.
pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_record(
        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
        group_id TEXT NOT NULL,
        id_origin TEXT NOT NULL CHECK(id_origin IN ('scribe', 'local')),
        format_version INTEGER NOT NULL CHECK(format_version >= 2),
        revision INTEGER NOT NULL CHECK(revision >= 1),
        opening_attempt TEXT NOT NULL,
        lifecycle TEXT NOT NULL CHECK(lifecycle IN ('active', 'suspended', 'closed')),
        title TEXT,
        opened_at INTEGER NOT NULL,
        opened_by TEXT,
        updated_at INTEGER NOT NULL,
        updated_by TEXT,
        suspended_at INTEGER,
        suspended_by TEXT,
        suspended_reason TEXT,
        closed_at INTEGER,
        closed_by TEXT,
        close_kind TEXT CHECK(close_kind IS NULL OR close_kind IN ('verified', 'incomplete')),
        close_reason TEXT,
        close_successors TEXT NOT NULL DEFAULT '[]',
        CHECK(
            (lifecycle = 'active'
                AND suspended_at IS NULL
                AND suspended_by IS NULL
                AND suspended_reason IS NULL
                AND closed_at IS NULL
                AND closed_by IS NULL
                AND close_kind IS NULL
                AND close_reason IS NULL
                AND close_successors = '[]')
            OR (lifecycle = 'suspended'
                AND suspended_at IS NOT NULL
                AND closed_at IS NULL
                AND closed_by IS NULL
                AND close_kind IS NULL
                AND close_reason IS NULL
                AND close_successors = '[]')
            OR (lifecycle = 'closed'
                AND suspended_at IS NULL
                AND suspended_by IS NULL
                AND suspended_reason IS NULL
                AND closed_at IS NOT NULL
                AND close_kind IS NOT NULL)
        )
    ) STRICT;
    CREATE TABLE group_history(
        revision INTEGER PRIMARY KEY CHECK(revision >= 1),
        group_id TEXT NOT NULL,
        kind TEXT NOT NULL CHECK(kind IN ('open', 'update', 'apply', 'suspend', 'resume', 'close')),
        at INTEGER NOT NULL,
        actor TEXT,
        reason TEXT NOT NULL,
        affected_ids TEXT NOT NULL DEFAULT '[]',
        evidence_refs TEXT NOT NULL DEFAULT '[]'
    ) STRICT;",
);
