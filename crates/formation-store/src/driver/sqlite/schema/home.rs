//! Per-home Formation database schema (`formation.sqlite3`).

/// Initial per-home schema: container metadata, ID-keyed group records, transactional opening
/// attempts and `(group_id, revision)`-keyed history.
pub(super) const CREATE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE home_store(
        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
        format_version INTEGER NOT NULL CHECK(format_version >= 1)
    ) STRICT;
    INSERT INTO home_store(singleton, format_version) VALUES (1, 1);
    CREATE TABLE group_record(
        group_id TEXT PRIMARY KEY,
        id_origin TEXT NOT NULL CHECK(id_origin IN ('scribe', 'local')),
        format_version INTEGER NOT NULL CHECK(format_version >= 2),
        revision INTEGER NOT NULL CHECK(revision >= 1),
        opening_attempt TEXT NOT NULL UNIQUE,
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
    CREATE TABLE opening_attempt(
        attempt_id TEXT PRIMARY KEY,
        group_id TEXT NOT NULL UNIQUE REFERENCES group_record(group_id),
        id_origin TEXT NOT NULL CHECK(id_origin IN ('scribe', 'local')),
        format_version INTEGER NOT NULL CHECK(format_version >= 2),
        title TEXT,
        reason TEXT NOT NULL,
        affected_ids TEXT NOT NULL DEFAULT '[]',
        evidence_refs TEXT NOT NULL DEFAULT '[]',
        opened_at INTEGER NOT NULL,
        opened_by TEXT
    ) STRICT;
    CREATE TABLE group_history(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        revision INTEGER NOT NULL CHECK(revision >= 1),
        kind TEXT NOT NULL CHECK(kind IN ('open', 'update', 'apply', 'suspend', 'resume', 'close')),
        at INTEGER NOT NULL,
        actor TEXT,
        reason TEXT NOT NULL,
        affected_ids TEXT NOT NULL DEFAULT '[]',
        evidence_refs TEXT NOT NULL DEFAULT '[]',
        PRIMARY KEY (group_id, revision)
    ) STRICT;",
);

/// Group-scoped coordination tables: sequences, seat state with occupant generations, hook
/// waiters, mail, applied roster and seat cards, grants and house catalog, requests, rules and
/// house subjects, audit log, watches and watch reader leases, and explicit cross-group transfers.
pub(super) const COORDINATION: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_sequence(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        last_receipt INTEGER NOT NULL DEFAULT 0 CHECK(last_receipt >= 0),
        last_grant_id INTEGER NOT NULL DEFAULT 0 CHECK(last_grant_id >= 0),
        last_rule_seq INTEGER NOT NULL DEFAULT 0 CHECK(last_rule_seq >= 0),
        last_audit_seq INTEGER NOT NULL DEFAULT 0 CHECK(last_audit_seq >= 0),
        last_watch_participant_id INTEGER NOT NULL DEFAULT 0 CHECK(last_watch_participant_id >= 0)
    ) STRICT;
    CREATE TABLE group_seat(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        name TEXT NOT NULL,
        generation INTEGER NOT NULL DEFAULT 1 CHECK(generation >= 1),
        session_id TEXT UNIQUE,
        seen INTEGER NOT NULL DEFAULT 0,
        hook_provider TEXT CHECK(hook_provider IN ('claude', 'codex', 'antigravity')),
        hook_busy INTEGER CHECK(hook_busy IN (0, 1)),
        wake_requested INTEGER NOT NULL DEFAULT 0 CHECK(wake_requested IN (0, 1)),
        retired_at INTEGER,
        PRIMARY KEY (group_id, name),
        CHECK(
            retired_at IS NULL
            OR (session_id IS NULL
                AND hook_provider IS NULL
                AND hook_busy IS NULL
                AND wake_requested = 0)
        )
    ) STRICT;
    CREATE TABLE group_hook_waiter(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        token INTEGER NOT NULL CHECK(token >= 1),
        generation INTEGER CHECK(generation IS NULL OR generation >= 1),
        session_id TEXT,
        pid INTEGER,
        heartbeat INTEGER,
        expires_at INTEGER,
        PRIMARY KEY (group_id, seat),
        FOREIGN KEY (group_id, seat) REFERENCES group_seat(group_id, name),
        CHECK(
            (session_id IS NULL AND generation IS NULL AND pid IS NULL
                AND heartbeat IS NULL AND expires_at IS NULL)
            OR (session_id IS NOT NULL AND generation IS NOT NULL AND pid IS NOT NULL
                AND heartbeat IS NOT NULL AND expires_at IS NOT NULL)
        )
    ) STRICT;
    CREATE TABLE group_message(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        receipt INTEGER NOT NULL CHECK(receipt >= 1),
        sender TEXT NOT NULL,
        recipient TEXT NOT NULL,
        id TEXT NOT NULL,
        body TEXT NOT NULL,
        ack INTEGER NOT NULL DEFAULT 0 CHECK(ack IN (0, 1)),
        sent INTEGER,
        delivered INTEGER,
        watch_name TEXT,
        watch_added_by TEXT,
        terminal INTEGER NOT NULL DEFAULT 0 CHECK(terminal IN (0, 1)),
        request_id TEXT,
        reply_to INTEGER,
        PRIMARY KEY (group_id, receipt),
        UNIQUE (group_id, sender, id),
        FOREIGN KEY (group_id, reply_to) REFERENCES group_message(group_id, receipt)
    ) STRICT;
    CREATE INDEX group_message_unread
        ON group_message(group_id, recipient, ack, receipt);
    CREATE INDEX group_message_undelivered
        ON group_message(group_id, recipient, receipt)
        WHERE ack = 0 AND delivered IS NULL;
    CREATE INDEX group_message_sent
        ON group_message(group_id, sender, receipt);
    CREATE TABLE group_audit(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seq INTEGER NOT NULL CHECK(seq >= 1),
        event TEXT NOT NULL,
        PRIMARY KEY (group_id, seq)
    ) STRICT;
    CREATE TABLE group_roster_seat(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        name TEXT NOT NULL,
        role TEXT NOT NULL,
        workspace TEXT,
        reports_to TEXT,
        model TEXT,
        effort TEXT,
        record TEXT,
        crew TEXT,
        PRIMARY KEY (group_id, name)
    ) STRICT;
    CREATE TABLE group_roster_seat_workspace(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        position INTEGER NOT NULL CHECK(position >= 0),
        workspace TEXT NOT NULL,
        PRIMARY KEY (group_id, seat, workspace),
        UNIQUE (group_id, seat, position),
        FOREIGN KEY (group_id, seat)
            REFERENCES group_roster_seat(group_id, name) ON DELETE CASCADE
    ) STRICT;
    CREATE TABLE group_roster_application(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        applied_at INTEGER NOT NULL,
        applied_by TEXT,
        version INTEGER,
        skill TEXT,
        house_rules TEXT
    ) STRICT;
    CREATE TABLE group_roster_route(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        from_seat TEXT NOT NULL,
        to_seat TEXT NOT NULL,
        PRIMARY KEY (group_id, from_seat, to_seat)
    ) STRICT;
    CREATE TABLE group_roster_workspace(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        name TEXT NOT NULL,
        selector TEXT,
        repo TEXT,
        base TEXT,
        PRIMARY KEY (group_id, name)
    ) STRICT;
    CREATE TABLE group_seat_card(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        filed_at INTEGER NOT NULL,
        filed_by TEXT NOT NULL,
        PRIMARY KEY (group_id, seat)
    ) STRICT;
    CREATE TABLE group_seat_card_line(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        position INTEGER NOT NULL,
        label TEXT NOT NULL,
        text TEXT NOT NULL,
        PRIMARY KEY (group_id, seat, label),
        FOREIGN KEY (group_id, seat)
            REFERENCES group_seat_card(group_id, seat) ON DELETE CASCADE
    ) STRICT;
    CREATE TABLE group_grant(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        id INTEGER NOT NULL CHECK(id >= 1),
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
        origin TEXT NOT NULL DEFAULT 'room' CHECK(origin IN ('room', 'house_file')),
        PRIMARY KEY (group_id, id)
    ) STRICT;
    CREATE TABLE group_house_catalog(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        name TEXT NOT NULL,
        covers TEXT NOT NULL,
        holder TEXT NOT NULL,
        note TEXT,
        PRIMARY KEY (group_id, name)
    ) STRICT;
    CREATE TABLE group_request(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        id TEXT NOT NULL,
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
        PRIMARY KEY (group_id, id),
        CHECK(holder IS NULL OR settlement IS NULL)
    ) STRICT;
    CREATE TABLE group_house_subject(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        name TEXT NOT NULL,
        covers TEXT NOT NULL,
        PRIMARY KEY (group_id, name)
    ) STRICT;
    CREATE TABLE group_rule(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seq INTEGER NOT NULL CHECK(seq >= 1),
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
        retired_by TEXT,
        PRIMARY KEY (group_id, seq)
    ) STRICT;
    CREATE UNIQUE INDEX group_rule_active_id
        ON group_rule(group_id, id) WHERE retired_at IS NULL;
    CREATE TABLE group_watch_set(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        recipient TEXT NOT NULL,
        name TEXT NOT NULL,
        command TEXT NOT NULL,
        cwd TEXT NOT NULL,
        every INTEGER NOT NULL CHECK(every >= 10),
        state TEXT NOT NULL CHECK(state IN ('on', 'paused')),
        added_by TEXT NOT NULL,
        added_at INTEGER NOT NULL,
        last_read INTEGER,
        last_result TEXT,
        revision INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (group_id, recipient, name)
    ) STRICT;
    CREATE TABLE group_watch_handover(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        probe TEXT NOT NULL,
        fingerprint TEXT NOT NULL,
        handed_at INTEGER NOT NULL,
        absent_reads INTEGER NOT NULL DEFAULT 0 CHECK(absent_reads >= 0),
        PRIMARY KEY (group_id, seat, probe, fingerprint)
    ) STRICT;
    CREATE TABLE group_watch_failure(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        probe TEXT NOT NULL,
        error TEXT NOT NULL,
        failed_at INTEGER NOT NULL,
        PRIMARY KEY (group_id, seat, probe)
    ) STRICT;
    CREATE TABLE group_watch_participant(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        id INTEGER NOT NULL CHECK(id >= 1),
        seat TEXT NOT NULL,
        pid INTEGER NOT NULL,
        heartbeat INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        PRIMARY KEY (group_id, id)
    ) STRICT;
    CREATE TABLE group_watch_reader(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        reader_id INTEGER,
        stopped_at INTEGER,
        released_at INTEGER,
        revision INTEGER NOT NULL DEFAULT 0,
        FOREIGN KEY (group_id, reader_id)
            REFERENCES group_watch_participant(group_id, id)
    ) STRICT;
    CREATE TABLE group_watch_notice(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        PRIMARY KEY (group_id, seat)
    ) STRICT;
    CREATE TABLE group_transfer(
        transfer_id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL CHECK(kind IN ('session', 'request')),
        source_group_id TEXT NOT NULL REFERENCES group_record(group_id),
        destination_group_id TEXT NOT NULL REFERENCES group_record(group_id),
        subject TEXT NOT NULL,
        actor TEXT NOT NULL,
        auth_kind TEXT NOT NULL CHECK(auth_kind IN ('operator', 'delegated')),
        auth_source TEXT,
        source_grant_id INTEGER,
        destination_grant_id INTEGER,
        reason TEXT NOT NULL,
        at INTEGER NOT NULL,
        CHECK(source_group_id != destination_group_id),
        CHECK(
            (auth_kind = 'operator'
                AND auth_source IS NOT NULL
                AND source_grant_id IS NULL
                AND destination_grant_id IS NULL)
            OR (auth_kind = 'delegated'
                AND auth_source IS NULL
                AND source_grant_id IS NOT NULL
                AND destination_grant_id IS NOT NULL)
        ),
        FOREIGN KEY (source_group_id, source_grant_id)
            REFERENCES group_grant(group_id, id),
        FOREIGN KEY (destination_group_id, destination_grant_id)
            REFERENCES group_grant(group_id, id)
    ) STRICT;",
);

/// Indexed host-session routing table and immutable occupant generation history.
pub(super) const SESSION_ROUTING: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_session_route(
        session_id TEXT PRIMARY KEY,
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        generation INTEGER NOT NULL CHECK(generation >= 1),
        bound_at INTEGER NOT NULL DEFAULT 0,
        UNIQUE (group_id, seat),
        FOREIGN KEY (group_id, seat) REFERENCES group_seat(group_id, name)
    ) STRICT;
    CREATE INDEX group_session_route_group_seat
        ON group_session_route(group_id, seat, generation);
    CREATE TABLE group_seat_history(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        generation INTEGER NOT NULL CHECK(generation >= 1),
        event TEXT NOT NULL CHECK(event IN (
            'join', 'rebind', 'unbind', 'transfer_out', 'transfer_in', 'retire', 'group_close'
        )),
        session_id TEXT,
        replaced_session_id TEXT,
        at INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (group_id, seat, generation),
        FOREIGN KEY (group_id, seat) REFERENCES group_seat(group_id, name)
    ) STRICT;
    CREATE INDEX group_seat_history_session
        ON group_seat_history(session_id, group_id, seat, generation)
        WHERE session_id IS NOT NULL;
    INSERT INTO group_session_route(session_id, group_id, seat, generation, bound_at)
    SELECT s.session_id, s.group_id, s.name, s.generation, s.seen
      FROM group_seat AS s
      JOIN group_record AS g ON g.group_id = s.group_id
     WHERE s.session_id IS NOT NULL
       AND s.retired_at IS NULL
       AND g.lifecycle != 'closed';
    INSERT INTO group_seat_history(
        group_id, seat, generation, event, session_id, replaced_session_id, at
    )
    SELECT s.group_id,
           s.name,
           s.generation,
           CASE
               WHEN s.retired_at IS NOT NULL THEN 'retire'
               WHEN g.lifecycle = 'closed' THEN 'group_close'
               WHEN s.generation = 1 THEN 'join'
               ELSE 'rebind'
           END,
           s.session_id,
           NULL,
           COALESCE(s.retired_at, s.seen, 0)
      FROM group_seat AS s
      JOIN group_record AS g ON g.group_id = s.group_id;",
);

/// Group staffing records: the `duty.toml` text and digest pinned once at opening, the current
/// platoon plan with the digest the opening attempt was bound to, and planned host starts
/// persisted before any external effect.
pub(super) const STAFFING: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_duty_snapshot(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        source TEXT NOT NULL,
        digest TEXT NOT NULL,
        text TEXT NOT NULL,
        pinned_at INTEGER NOT NULL
    ) STRICT;
    CREATE TRIGGER group_duty_snapshot_no_update BEFORE UPDATE ON group_duty_snapshot
    BEGIN
        SELECT RAISE(ABORT, 'a pinned duty snapshot is immutable');
    END;
    CREATE TRIGGER group_duty_snapshot_no_delete BEFORE DELETE ON group_duty_snapshot
    BEGIN
        SELECT RAISE(ABORT, 'a pinned duty snapshot is immutable');
    END;
    CREATE TABLE group_plan(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        attempt_id TEXT NOT NULL UNIQUE REFERENCES opening_attempt(attempt_id),
        opening_digest TEXT NOT NULL,
        digest TEXT NOT NULL,
        plan TEXT NOT NULL,
        revision INTEGER NOT NULL CHECK(revision >= 1)
    ) STRICT;
    CREATE TABLE group_seat_start(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        seat TEXT NOT NULL,
        state TEXT NOT NULL CHECK(state IN ('planned', 'starting', 'online', 'failed')),
        action TEXT NOT NULL,
        planned_revision INTEGER NOT NULL CHECK(planned_revision >= 1),
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (group_id, seat)
    ) STRICT;",
);

/// Optional unit identifier stored directly on group-scoped roster seats so individual seat
/// management (`roster add`/`list`/`show`/`update`/`retire`) keeps unit membership separate from
/// workspaces and task records.
pub(super) const ROSTER_UNIT: cw_sqlite::Step =
    cw_sqlite::Step::sql("ALTER TABLE group_roster_seat ADD COLUMN unit TEXT;");

/// Host pickup records on planned starts: the start token persisted before a host is invoked,
/// the occupant generation the start expects to replace, and the verified host session identity
/// with its actual provider, model and effort, bound generation and chat-title outcome.
pub(super) const PICKUP: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE group_seat_start ADD COLUMN token TEXT;
    ALTER TABLE group_seat_start ADD COLUMN expected_generation INTEGER
        CHECK(expected_generation IS NULL OR expected_generation >= 0);
    ALTER TABLE group_seat_start ADD COLUMN session_id TEXT;
    ALTER TABLE group_seat_start ADD COLUMN host_provider TEXT;
    ALTER TABLE group_seat_start ADD COLUMN host_model TEXT;
    ALTER TABLE group_seat_start ADD COLUMN host_effort TEXT;
    ALTER TABLE group_seat_start ADD COLUMN generation INTEGER
        CHECK(generation IS NULL OR generation >= 1);
    ALTER TABLE group_seat_start ADD COLUMN headless INTEGER NOT NULL DEFAULT 0
        CHECK(headless IN (0, 1));
    ALTER TABLE group_seat_start ADD COLUMN reason TEXT;
    ALTER TABLE group_seat_start ADD COLUMN title TEXT;
    ALTER TABLE group_seat_start ADD COLUMN title_state TEXT
        CHECK(title_state IS NULL OR title_state IN ('renamed', 'unavailable'));",
);

/// Deployed unit lifecycle records (platoons, squads, companies, battalion) with reinforcement
/// scope/exit metadata, retirement pickup records, and temporary same-family private helpers
/// under a squad's sergeant (holding no Formation seat).
pub(super) const UNIT: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_unit(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        unit_id TEXT NOT NULL,
        kind TEXT NOT NULL CHECK(
            kind IN ('army-group', 'battalion', 'company', 'platoon', 'squad')
        ),
        parent_id TEXT,
        commander_seat TEXT,
        repo TEXT,
        provider TEXT,
        mode TEXT CHECK(mode IS NULL OR mode IN ('attack', 'defend')),
        scopes TEXT NOT NULL DEFAULT '[]',
        worktree TEXT,
        reason TEXT,
        exit_condition TEXT,
        via_seat TEXT,
        request_id TEXT,
        temporary INTEGER NOT NULL DEFAULT 0 CHECK(temporary IN (0, 1)),
        created_at INTEGER NOT NULL,
        created_by TEXT,
        retired_at INTEGER,
        retired_by TEXT,
        retire_reason TEXT,
        pickup_claims TEXT,
        pickup_evidence TEXT NOT NULL DEFAULT '[]',
        pickup_worktree TEXT,
        pickup_helper_results TEXT,
        pickup_owner TEXT,
        PRIMARY KEY (group_id, unit_id),
        UNIQUE (group_id, request_id)
    ) STRICT;
    CREATE INDEX group_unit_parent
        ON group_unit(group_id, parent_id, unit_id);
    CREATE TABLE group_unit_private(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        private_id TEXT NOT NULL,
        squad_id TEXT NOT NULL,
        platoon_id TEXT NOT NULL,
        reports_to TEXT NOT NULL,
        provider TEXT NOT NULL,
        model TEXT,
        effort TEXT,
        status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active', 'reconciled')),
        result_summary TEXT,
        created_at INTEGER NOT NULL,
        reconciled_at INTEGER,
        PRIMARY KEY (group_id, private_id),
        FOREIGN KEY (group_id, squad_id) REFERENCES group_unit(group_id, unit_id)
    ) STRICT;
    CREATE INDEX group_unit_private_squad
        ON group_unit_private(group_id, squad_id, private_id);",
);

/// Per-seat assignment revision fencing for in-flight host pickup confirmations.
///
/// `assignment_rev` increments whenever a seat's launch assignment changes or the seat is removed
/// from the plan, without disturbing `state`, `action`, `token` or `planned_revision`.
/// `begin_start` snapshots `assignment_rev` into `expected_assignment_rev`, and `confirm_start`
/// rejects any reply whose snapshot no longer matches.
pub(super) const PICKUP_ASSIGNMENT: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE group_seat_start ADD COLUMN assignment_rev INTEGER NOT NULL DEFAULT 0
        CHECK(assignment_rev >= 0);
    ALTER TABLE group_seat_start ADD COLUMN expected_assignment_rev INTEGER
        CHECK(expected_assignment_rev IS NULL OR expected_assignment_rev >= 0);",
);

/// Persisted replacement intent for in-flight host pickup requests.
///
/// `replacing` is set when `begin_start` records a replacement request and cleared once that
/// request confirms, fails or is released, so reconciling a saved replacement token through
/// ordinary pickup keeps enforcing a distinct successor session. Pre-v10 tokenized `starting`
/// rows with `expected_generation > 0` predate this column, so their intent is ambiguous: the
/// migration conservatively marks them `replacing = 1` with
/// `reason = 'replacement_intent_unknown'` (unless a reason is already stored) instead of
/// allowing ordinary reconciliation to accept the incumbent.
pub(super) const PICKUP_REPLACE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE group_seat_start ADD COLUMN replacing INTEGER NOT NULL DEFAULT 0
        CHECK(replacing IN (0, 1));
    UPDATE group_seat_start
       SET replacing = 1,
           reason = COALESCE(reason, 'replacement_intent_unknown')
     WHERE state = 'starting'
       AND token IS NOT NULL
       AND expected_generation > 0;",
);

/// Repeat of the [`PICKUP_REPLACE`] protection for homes that ran its first form, which added the
/// column without marking pending replacements.
///
/// Those homes hold an unmarked `starting` request over a bound occupant, and the row does not say
/// whether it was a replacement. Only a request whose expected occupant still holds the seat can be
/// completed by that occupant by mistake, so only those are marked. Explicit intent stays as
/// recorded.
pub(super) const PICKUP_INTENT: cw_sqlite::Step = cw_sqlite::Step::sql(
    "UPDATE group_seat_start
       SET replacing = 1,
           reason = COALESCE(reason, 'replacement_intent_unknown')
     WHERE state = 'starting'
       AND token IS NOT NULL
       AND replacing = 0
       AND expected_generation > 0
       AND EXISTS (
           SELECT 1 FROM group_seat
            WHERE group_seat.group_id = group_seat_start.group_id
              AND group_seat.name = group_seat_start.seat
              AND group_seat.session_id IS NOT NULL
              AND group_seat.generation = group_seat_start.expected_generation
       );",
);

/// Group-scoped mode handoff history, including unreleased reservations.
pub(super) const MODE: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_mode(
        group_id TEXT NOT NULL REFERENCES group_record(group_id),
        unit_id TEXT NOT NULL,
        revision INTEGER NOT NULL,
        checkpoint TEXT NOT NULL,
        PRIMARY KEY (group_id, unit_id, revision)
    );",
);

/// Rooms imported by unreleased builds. No code reads or writes this table any more; the step stays
/// because migrations are append-only.
pub(super) const IMPORT: cw_sqlite::Step = cw_sqlite::Step::sql(
    "CREATE TABLE group_import(
        group_id TEXT PRIMARY KEY REFERENCES group_record(group_id),
        source_room TEXT NOT NULL UNIQUE,
        manifest TEXT NOT NULL CHECK(json_valid(manifest)),
        snapshot BLOB NOT NULL
    ) STRICT;",
);

/// Prior occupant presence preserved on seat history rows so group-level `LAST SEEN` survives
/// rebind and unbind while per-seat `group_seat.seen` stays scoped to the current occupant.
pub(super) const SEAT_PRIOR_SEEN: cw_sqlite::Step = cw_sqlite::Step::sql(
    "ALTER TABLE group_seat_history ADD COLUMN prior_seen INTEGER NOT NULL DEFAULT 0
        CHECK(prior_seen >= 0);",
);
