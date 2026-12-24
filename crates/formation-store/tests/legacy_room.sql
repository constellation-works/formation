-- Final legacy room database schema (schema version 33) in WAL mode.
-- Verified against `driver::sqlite::schema::MIGRATIONS` by
-- `driver::sqlite::schema::tests::room::legacy_room_fixture_matches_migrations`.

PRAGMA journal_mode = WAL;

CREATE TABLE seats(
    name TEXT PRIMARY KEY,
    session_id TEXT UNIQUE,
    seen INTEGER NOT NULL,
    hook_provider TEXT CHECK(hook_provider IN ('claude', 'codex', 'antigravity')),
    hook_busy INTEGER CHECK(hook_busy IN (0, 1)),
    wake_requested INTEGER NOT NULL DEFAULT 0 CHECK(wake_requested IN (0, 1))
) STRICT;

CREATE TABLE messages(
    receipt INTEGER PRIMARY KEY,
    sender TEXT NOT NULL,
    recipient TEXT NOT NULL,
    id TEXT NOT NULL,
    body TEXT NOT NULL,
    ack INTEGER NOT NULL DEFAULT 0,
    sent INTEGER,
    delivered INTEGER,
    watch_name TEXT,
    watch_added_by TEXT,
    terminal INTEGER NOT NULL DEFAULT 0 CHECK(terminal IN (0, 1)),
    request_id TEXT,
    reply_to INTEGER,
    UNIQUE(sender, id)
);
CREATE INDEX unread ON messages(recipient, ack, receipt);
CREATE INDEX messages_undelivered ON messages(recipient, receipt)
    WHERE ack = 0 AND delivered IS NULL;
CREATE INDEX messages_sent ON messages(sender, receipt);

CREATE TABLE audit(
    seq INTEGER PRIMARY KEY,
    event TEXT NOT NULL
) STRICT;

CREATE TABLE watch_handover(
    seat TEXT NOT NULL,
    probe TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    handed_at INTEGER NOT NULL,
    absent_reads INTEGER NOT NULL DEFAULT 0 CHECK(absent_reads >= 0),
    PRIMARY KEY(seat, probe, fingerprint)
);

CREATE TABLE watch_failure(
    seat TEXT NOT NULL,
    probe TEXT NOT NULL,
    error TEXT NOT NULL,
    failed_at INTEGER NOT NULL,
    PRIMARY KEY(seat, probe)
);

CREATE TABLE watch_set(
    recipient TEXT NOT NULL,
    name TEXT NOT NULL,
    command TEXT NOT NULL,
    cwd TEXT NOT NULL,
    every INTEGER NOT NULL,
    state TEXT NOT NULL,
    added_by TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    last_read INTEGER,
    last_result TEXT,
    revision INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(recipient, name),
    CHECK(state IN ('on', 'paused')),
    CHECK(every >= 10)
) STRICT;

CREATE TABLE watch_participant(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    seat TEXT NOT NULL,
    pid INTEGER NOT NULL,
    heartbeat INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE TABLE watch_reader(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    reader_id INTEGER,
    stopped_at INTEGER,
    released_at INTEGER,
    revision INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE watch_notice(
    seat TEXT PRIMARY KEY
) STRICT;

CREATE TABLE hook_waiter(
    seat TEXT PRIMARY KEY,
    token INTEGER NOT NULL CHECK(token >= 1),
    session_id TEXT,
    pid INTEGER,
    heartbeat INTEGER,
    expires_at INTEGER,
    CHECK(
        (session_id IS NULL AND pid IS NULL AND heartbeat IS NULL AND expires_at IS NULL)
        OR (session_id IS NOT NULL AND pid IS NOT NULL
            AND heartbeat IS NOT NULL AND expires_at IS NOT NULL)
    )
) STRICT;

CREATE TABLE roster_seat(
    name TEXT PRIMARY KEY,
    role TEXT NOT NULL,
    workspace TEXT,
    reports_to TEXT,
    model TEXT,
    effort TEXT,
    record TEXT,
    crew TEXT
) STRICT;

CREATE TABLE roster_application(
    applied_at INTEGER NOT NULL,
    applied_by TEXT,
    version INTEGER,
    skill TEXT,
    house_rules TEXT
) STRICT;

CREATE TABLE roster_route(
    from_seat TEXT NOT NULL,
    to_seat TEXT NOT NULL,
    PRIMARY KEY(from_seat, to_seat)
) STRICT;

CREATE TABLE roster_workspace(
    name TEXT PRIMARY KEY,
    selector TEXT,
    repo TEXT,
    base TEXT
) STRICT;

CREATE TABLE roster_seat_workspace(
    seat TEXT NOT NULL,
    position INTEGER NOT NULL CHECK(position >= 0),
    workspace TEXT NOT NULL,
    PRIMARY KEY(seat, workspace),
    UNIQUE(seat, position)
) STRICT;

CREATE TABLE seat_card(
    seat TEXT PRIMARY KEY,
    filed_at INTEGER NOT NULL,
    filed_by TEXT NOT NULL
) STRICT;

CREATE TABLE seat_card_line(
    seat TEXT NOT NULL REFERENCES seat_card(seat) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    label TEXT NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY(seat, label)
) STRICT;

CREATE TABLE room_grant(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    effect TEXT NOT NULL CHECK(effect IN ('grant', 'withhold')),
    target_kind TEXT NOT NULL CHECK(target_kind IN ('seat', 'rank')),
    target TEXT NOT NULL,
    class TEXT NOT NULL,
    workspace TEXT NOT NULL,
    limit_text TEXT,
    lifetime TEXT NOT NULL CHECK(lifetime IN ('day', 'standing')),
    source TEXT NOT NULL,
    entered_by TEXT,
    entered_at INTEGER NOT NULL,
    entered_at_ns INTEGER NOT NULL DEFAULT 0
        CHECK(entered_at_ns >= 0 AND entered_at_ns < 1000000000),
    revoked_at INTEGER,
    revoked_by TEXT,
    origin TEXT NOT NULL DEFAULT 'room' CHECK(origin IN ('room', 'house_file'))
) STRICT;

CREATE TABLE room_house_catalog(
    name TEXT PRIMARY KEY,
    covers TEXT NOT NULL,
    holder TEXT NOT NULL,
    note TEXT
) STRICT;

CREATE TABLE room_request(
    id TEXT PRIMARY KEY,
    asker TEXT NOT NULL,
    class TEXT NOT NULL,
    workspace TEXT NOT NULL,
    record TEXT NOT NULL,
    ask TEXT NOT NULL,
    options TEXT NOT NULL,
    recommendation TEXT NOT NULL,
    blocking INTEGER NOT NULL CHECK(blocking IN (0, 1)),
    opened_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    holder TEXT,
    settlement TEXT,
    advice TEXT NOT NULL,
    overturned TEXT NOT NULL DEFAULT '[]',
    binds TEXT NOT NULL DEFAULT '[]',
    CHECK(holder IS NULL OR settlement IS NULL)
) STRICT;

CREATE TABLE room_close(
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    closed_at INTEGER NOT NULL,
    closed_by TEXT NOT NULL
) STRICT;

CREATE TABLE room_house_subject(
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
CREATE UNIQUE INDEX room_rule_active_id ON room_rule(id) WHERE retired_at IS NULL;

CREATE TABLE procedure_catalog(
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
) STRICT;

CREATE TABLE group_record(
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
) STRICT;

INSERT INTO seats (name, session_id, seen) VALUES ('admiral', NULL, 0);
INSERT INTO watch_reader (singleton) VALUES (1);

PRAGMA user_version = 33;
