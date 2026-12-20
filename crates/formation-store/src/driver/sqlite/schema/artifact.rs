//! Home database schema step for durable verification artifact metadata (`group_artifact`).

/// Add group-scoped immutable verification artifact intent, attribution, digest, size, visibility
/// and source-binding metadata. Raw artifact bytes stay outside SQLite under
/// `groups/<group_id>/artifacts/<artifact_id>/<file_name>`.
pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_artifact(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        artifact_id TEXT NOT NULL,
        operation_id TEXT NOT NULL,
        status TEXT NOT NULL CHECK(status IN ('pending', 'ready', 'failed')),
        file_name TEXT NOT NULL,
        original_name TEXT NOT NULL,
        source_kind TEXT NOT NULL CHECK(source_kind IN ('live_seat', 'historical_import')),
        author TEXT,
        seat_id TEXT,
        occupant_generation INTEGER CHECK(occupant_generation IS NULL OR occupant_generation >= 1),
        session_id TEXT,
        import_source_room TEXT,
        import_source_path TEXT,
        import_source_seat TEXT,
        visibility TEXT NOT NULL CHECK(
            visibility IN ('group_private', 'handoff', 'restricted_reference')
        ),
        opaque_ref TEXT,
        byte_size INTEGER CHECK(byte_size IS NULL OR byte_size >= 0),
        sha256 TEXT CHECK(sha256 IS NULL OR length(sha256) = 64),
        task_ref TEXT,
        group_revision INTEGER CHECK(group_revision IS NULL OR group_revision >= 1),
        created_at INTEGER NOT NULL,
        published_at INTEGER,
        last_error TEXT,
        PRIMARY KEY (group_id, artifact_id),
        UNIQUE (group_id, operation_id),
        CHECK(
            (source_kind = 'live_seat'
                AND author IS NOT NULL
                AND seat_id IS NOT NULL
                AND occupant_generation IS NOT NULL
                AND import_source_room IS NULL
                AND import_source_path IS NULL
                AND import_source_seat IS NULL)
            OR (source_kind = 'historical_import'
                AND author IS NULL
                AND seat_id IS NULL
                AND occupant_generation IS NULL
                AND session_id IS NULL
                AND import_source_room IS NOT NULL
                AND import_source_path IS NOT NULL)
        ),
        CHECK(
            (visibility IN ('group_private', 'handoff') AND opaque_ref IS NULL)
            OR (visibility = 'restricted_reference' AND opaque_ref IS NOT NULL)
        ),
        CHECK(
            (status = 'ready'
                AND published_at IS NOT NULL
                AND last_error IS NULL
                AND (
                    visibility = 'restricted_reference'
                    OR (byte_size IS NOT NULL AND sha256 IS NOT NULL)
                ))
            OR (status IN ('pending', 'failed')
                AND published_at IS NULL)
        )
    ) STRICT;
    CREATE INDEX group_artifact_group_created
        ON group_artifact(group_id, created_at, artifact_id);
    CREATE INDEX group_artifact_group_status
        ON group_artifact(group_id, status, artifact_id);",
);
