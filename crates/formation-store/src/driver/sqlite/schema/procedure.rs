//! Seat procedure catalog, incarnation, phase run, attempt and handoff table migration.
//!
//! Seat procedures were removed. These steps stay because migrations are append-only; the
//! tables they create are no longer read or written.

/// Append-only tables for house procedure definitions, incarnations, attempts and handoffs.
pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE procedure_catalog(
        revision INTEGER PRIMARY KEY AUTOINCREMENT,
        catalog_version INTEGER NOT NULL CHECK(catalog_version >= 1),
        content_hash TEXT NOT NULL,
        loaded_by TEXT,
        loaded_at INTEGER NOT NULL,
        loaded_at_ns INTEGER NOT NULL DEFAULT 0
            CHECK(loaded_at_ns >= 0 AND loaded_at_ns < 1000000000)
    ) STRICT;
    CREATE TABLE procedure_step_def(
        id TEXT NOT NULL,
        revision TEXT NOT NULL,
        instructions TEXT NOT NULL,
        evidence TEXT NOT NULL
            CHECK(evidence IN ('self_report', 'independent_reader', 'peer_review')),
        reader TEXT,
        entered_by TEXT,
        entered_at INTEGER NOT NULL,
        PRIMARY KEY(id, revision),
        CHECK((evidence = 'independent_reader' AND reader IS NOT NULL)
            OR (evidence != 'independent_reader' AND reader IS NULL))
    ) STRICT;
    CREATE TABLE procedure_step(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        catalog_revision INTEGER NOT NULL REFERENCES procedure_catalog(revision),
        position INTEGER NOT NULL CHECK(position >= 0),
        step_id TEXT NOT NULL,
        step_revision TEXT NOT NULL,
        retired_at INTEGER,
        retired_by TEXT,
        FOREIGN KEY(step_id, step_revision) REFERENCES procedure_step_def(id, revision),
        UNIQUE(catalog_revision, step_id),
        UNIQUE(catalog_revision, position)
    ) STRICT;
    CREATE UNIQUE INDEX procedure_step_active_id
        ON procedure_step(step_id) WHERE retired_at IS NULL;
    CREATE TABLE procedure_binding(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        catalog_revision INTEGER NOT NULL REFERENCES procedure_catalog(revision),
        position INTEGER NOT NULL CHECK(position >= 0),
        role TEXT NOT NULL,
        phase TEXT NOT NULL CHECK(phase IN ('start', 'close')),
        scope TEXT NOT NULL CHECK(scope IN ('seat', 'assigned_workspaces')),
        steps TEXT NOT NULL,
        entered_by TEXT,
        entered_at INTEGER NOT NULL,
        retired_at INTEGER,
        retired_by TEXT,
        UNIQUE(catalog_revision, position)
    ) STRICT;
    CREATE INDEX procedure_binding_active
        ON procedure_binding(role, phase, position) WHERE retired_at IS NULL;
    CREATE TABLE seat_incarnation(
        seat TEXT NOT NULL,
        incarnation INTEGER NOT NULL CHECK(incarnation >= 1),
        session_id TEXT,
        opened_by TEXT,
        opened_at INTEGER NOT NULL,
        replaced_at INTEGER,
        replaced_by TEXT,
        PRIMARY KEY(seat, incarnation)
    ) STRICT;
    CREATE UNIQUE INDEX seat_incarnation_active
        ON seat_incarnation(seat) WHERE replaced_at IS NULL;
    CREATE TABLE procedure_phase_run(
        seat TEXT NOT NULL,
        incarnation INTEGER NOT NULL CHECK(incarnation >= 1),
        phase TEXT NOT NULL CHECK(phase IN ('start', 'close')),
        state TEXT NOT NULL CHECK(state IN ('open', 'complete', 'incomplete', 'no_steps')),
        opened_at INTEGER NOT NULL,
        opened_by TEXT,
        closed_at INTEGER,
        closed_by TEXT,
        pinned_catalog_revision INTEGER REFERENCES procedure_catalog(revision),
        pinned_workspaces TEXT NOT NULL DEFAULT '[]',
        PRIMARY KEY(seat, incarnation, phase),
        FOREIGN KEY(seat, incarnation) REFERENCES seat_incarnation(seat, incarnation),
        CHECK(
            (state = 'open' AND closed_at IS NULL AND pinned_catalog_revision IS NULL)
            OR (state != 'open' AND closed_at IS NOT NULL)
        )
    ) STRICT;
    CREATE TABLE procedure_attempt(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        seat TEXT NOT NULL,
        incarnation INTEGER NOT NULL CHECK(incarnation >= 1),
        phase TEXT NOT NULL CHECK(phase IN ('start', 'close')),
        workspace TEXT,
        step_id TEXT NOT NULL,
        step_revision TEXT NOT NULL,
        attempt INTEGER NOT NULL CHECK(attempt >= 1),
        status TEXT NOT NULL CHECK(status IN (
            'reported', 'verified', 'blocked', 'waived', 'unreadable', 'stale', 'partial'
        )),
        actor TEXT NOT NULL,
        reader TEXT,
        reviewer TEXT,
        observed_target TEXT,
        observed_revision TEXT,
        evidence_ref TEXT,
        reason TEXT,
        recorded_at INTEGER NOT NULL,
        recorded_at_ns INTEGER NOT NULL DEFAULT 0
            CHECK(recorded_at_ns >= 0 AND recorded_at_ns < 1000000000),
        FOREIGN KEY(seat, incarnation) REFERENCES seat_incarnation(seat, incarnation),
        FOREIGN KEY(seat, incarnation, phase)
            REFERENCES procedure_phase_run(seat, incarnation, phase),
        FOREIGN KEY(step_id, step_revision) REFERENCES procedure_step_def(id, revision)
    ) STRICT;
    CREATE UNIQUE INDEX procedure_attempt_key
        ON procedure_attempt(
            seat, incarnation, phase, COALESCE(workspace, ''), step_id, step_revision, attempt
        );
    CREATE INDEX procedure_attempt_lookup
        ON procedure_attempt(seat, incarnation, phase, seq);
    CREATE TABLE procedure_handoff(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        owner TEXT NOT NULL,
        reason TEXT NOT NULL,
        unresolved_items TEXT NOT NULL,
        next_actions TEXT NOT NULL,
        recorded_by TEXT NOT NULL,
        recorded_at INTEGER NOT NULL,
        recorded_at_ns INTEGER NOT NULL DEFAULT 0
            CHECK(recorded_at_ns >= 0 AND recorded_at_ns < 1000000000)
    ) STRICT;",
);

/// Widen the outcome constraint without changing existing attempt keys or sequence numbers.
pub(super) const FAILED: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE procedure_attempt RENAME TO prior_attempt;
    DROP INDEX procedure_attempt_key;
    DROP INDEX procedure_attempt_lookup;
    CREATE TABLE procedure_attempt(
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        seat TEXT NOT NULL,
        incarnation INTEGER NOT NULL CHECK(incarnation >= 1),
        phase TEXT NOT NULL CHECK(phase IN ('start', 'close')),
        workspace TEXT,
        step_id TEXT NOT NULL,
        step_revision TEXT NOT NULL,
        attempt INTEGER NOT NULL CHECK(attempt >= 1),
        status TEXT NOT NULL CHECK(status IN (
            'reported', 'verified', 'blocked', 'waived', 'unreadable', 'stale', 'partial', 'failed'
        )),
        actor TEXT NOT NULL,
        reader TEXT,
        reviewer TEXT,
        observed_target TEXT,
        observed_revision TEXT,
        evidence_ref TEXT,
        reason TEXT,
        recorded_at INTEGER NOT NULL,
        recorded_at_ns INTEGER NOT NULL DEFAULT 0
            CHECK(recorded_at_ns >= 0 AND recorded_at_ns < 1000000000),
        FOREIGN KEY(seat, incarnation) REFERENCES seat_incarnation(seat, incarnation),
        FOREIGN KEY(seat, incarnation, phase)
            REFERENCES procedure_phase_run(seat, incarnation, phase),
        FOREIGN KEY(step_id, step_revision) REFERENCES procedure_step_def(id, revision)
    ) STRICT;
    CREATE UNIQUE INDEX procedure_attempt_key
        ON procedure_attempt(
            seat, incarnation, phase, COALESCE(workspace, ''), step_id, step_revision, attempt
        );
    CREATE INDEX procedure_attempt_lookup
        ON procedure_attempt(seat, incarnation, phase, seq);
    INSERT INTO procedure_attempt SELECT * FROM prior_attempt;
    DROP TABLE prior_attempt;

    -- Existing joined seats keep their bindings when the engine first becomes available.
    INSERT INTO seat_incarnation(seat, incarnation, session_id, opened_by, opened_at)
        SELECT name, 1, session_id, name, unixepoch() FROM seats
        WHERE name != 'admiral' AND NOT EXISTS (SELECT 1 FROM room_close)
          AND NOT EXISTS (SELECT 1 FROM seat_incarnation WHERE seat = seats.name);
    INSERT INTO procedure_phase_run(seat, incarnation, phase, state, opened_at, opened_by)
        SELECT seat, incarnation, 'start', 'open', opened_at, opened_by FROM seat_incarnation
        WHERE replaced_at IS NULL AND NOT EXISTS (SELECT 1 FROM room_close)
        ON CONFLICT(seat, incarnation, phase) DO NOTHING;",
);
