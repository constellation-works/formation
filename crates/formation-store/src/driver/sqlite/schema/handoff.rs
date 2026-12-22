//! Append-only handoff report revisions and the close snapshot.

pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_handoff_draft(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        unit_id TEXT NOT NULL,
        revision INTEGER NOT NULL CHECK (revision > 0),
        draft TEXT NOT NULL,
        PRIMARY KEY (group_id, unit_id, revision)
    ) STRICT;
    CREATE TABLE group_handoff_archive(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        archive TEXT NOT NULL
    ) STRICT;",
);

pub(super) const PREDECESSOR: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_predecessor(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        source_group_id TEXT NOT NULL CHECK (source_group_id <> group_id),
        source_revision INTEGER CHECK (source_revision > 0)
    ) STRICT;",
);
