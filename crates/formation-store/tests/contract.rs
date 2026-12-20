//! Check public store contracts, group idempotency, conflict refusal and revision safety.

use cw_base::Kind;
use formation_store::Store;
use formation_store::contract::{
    CloseGroup, GROUP_FORMAT_VERSION, GroupChangeKind, GroupCloseKind, GroupId, GroupIdOrigin,
    GroupIdentityRequest, GroupLifecycle, GroupLifecycleState, GroupTransition, GroupUpdate,
    HOME_DB_FILENAME, HOME_FORMAT_VERSION, LEGACY_ROOM_FORMAT_VERSION, OpenGroup, OpenGroupOutcome,
    OpeningAttempt, StoreFormat, bounded_identifier, group_id, opening_attempt,
};

#[test]
fn bounded_identifier_accepts_names_up_to_96_bytes() {
    assert!(bounded_identifier(&"a".repeat(96)));
    assert!(bounded_identifier("seat_1-x"));
}

#[test]
fn bounded_identifier_rejects_overlong_empty_and_punctuated_names() {
    assert!(!bounded_identifier(&"a".repeat(97)));
    assert!(!bounded_identifier(""));
    assert!(!bounded_identifier("a.b"));
}

#[test]
fn group_contract_validators_and_wire_names_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(LEGACY_ROOM_FORMAT_VERSION, 1);
    assert_eq!(GROUP_FORMAT_VERSION, 2);
    assert_eq!(HOME_DB_FILENAME, "formation.sqlite3");
    assert_eq!(HOME_FORMAT_VERSION, 1);

    assert!(group_id("g-23"));
    assert!(group_id(&"g".repeat(96)));
    assert!(!group_id(""));
    assert!(!group_id(&"g".repeat(97)));
    assert!(!group_id("../escape"));

    assert!(opening_attempt("open_2026-12-20_01"));
    assert!(opening_attempt(&"a".repeat(128)));
    assert!(!opening_attempt(""));
    assert!(!opening_attempt(&"a".repeat(129)));
    assert!(!opening_attempt("open.1"));

    let id = GroupId::try_new("g-23")?;
    assert_eq!(id.as_str(), "g-23");
    assert_eq!(serde_json::to_string(&id)?, r#""g-23""#);
    assert_eq!(serde_json::from_str::<GroupId>(r#""g-23""#)?, id);
    assert!(serde_json::from_str::<GroupId>(r#""bad/id""#).is_err());

    let attempt = OpeningAttempt::try_new("attempt-1")?;
    assert_eq!(attempt.as_str(), "attempt-1");
    assert_eq!(serde_json::to_string(&attempt)?, r#""attempt-1""#);
    assert_eq!(
        serde_json::from_str::<OpeningAttempt>(r#""attempt-1""#)?,
        attempt
    );
    assert!(serde_json::from_str::<OpeningAttempt>(r#""""#).is_err());

    for origin in [GroupIdOrigin::Scribe, GroupIdOrigin::Local] {
        assert_eq!(GroupIdOrigin::from_wire(origin.as_str()), Some(origin));
    }
    assert_eq!(GroupIdOrigin::from_wire("unknown"), None);

    for state in [
        GroupLifecycleState::Active,
        GroupLifecycleState::Suspended,
        GroupLifecycleState::Closed,
    ] {
        assert_eq!(GroupLifecycleState::from_wire(state.as_str()), Some(state));
    }
    assert_eq!(GroupLifecycleState::from_wire("archived"), None);

    for kind in [GroupCloseKind::Verified, GroupCloseKind::Incomplete] {
        assert_eq!(GroupCloseKind::from_wire(kind.as_str()), Some(kind));
    }
    assert_eq!(GroupCloseKind::from_wire("forced"), None);

    for kind in [
        GroupChangeKind::Open,
        GroupChangeKind::Update,
        GroupChangeKind::Apply,
        GroupChangeKind::Suspend,
        GroupChangeKind::Resume,
        GroupChangeKind::Close,
    ] {
        assert_eq!(GroupChangeKind::from_wire(kind.as_str()), Some(kind));
    }
    assert_eq!(GroupChangeKind::from_wire("delete"), None);
    Ok(())
}

#[test]
fn opening_attempt_retry_does_not_duplicate_scribe_or_local_groups_across_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");

    let scribe_id = GroupId::try_new("g-23")?;
    let scribe_attempt = OpeningAttempt::try_new("order-scribe-1")?;
    let affected = vec!["battalion".to_owned(), "orbit".to_owned()];
    let evidence = vec!["req-1".to_owned()];
    let scribe_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &scribe_attempt,
        identity: GroupIdentityRequest::Scribe(&scribe_id),
        title: Some("orbit, formation, scribe, canon"),
        actor: Some("0-colonel"),
        reason: "initial order",
        at: 1000,
        affected_ids: &affected,
        evidence_refs: &evidence,
    };

    let (store, created) = Store::open_group(&rooms, &attempts, &scribe_open)?;
    let created_record = match created {
        OpenGroupOutcome::Created(record) => record,
        OpenGroupOutcome::Resumed(record) => {
            return Err(format!("expected Created, got Resumed({})", record.id).into());
        }
    };
    assert_eq!(created_record.id, scribe_id);
    assert_eq!(created_record.id_origin, GroupIdOrigin::Scribe);
    assert_eq!(created_record.format_version, GROUP_FORMAT_VERSION);
    assert_eq!(created_record.revision, 1);
    assert_eq!(created_record.opening_attempt, scribe_attempt);
    assert_eq!(created_record.lifecycle, GroupLifecycle::Active);
    drop(store);

    // Retry after restart must resume the recorded group without duplicating it or adding history.
    let (reopened, resumed) = Store::open_group(&rooms, &attempts, &scribe_open)?;
    assert_eq!(resumed, OpenGroupOutcome::Resumed(created_record.clone()));
    assert_eq!(Store::room_names(&rooms)?, ["g-23"]);
    assert_eq!(reopened.read()?.group().history()?.len(), 1);
    drop(reopened);

    // Local ID allocation without Scribe must allocate a unique local ID and resume it on retry.
    let local_attempt = OpeningAttempt::try_new("order-local-1")?;
    let local_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &local_attempt,
        identity: GroupIdentityRequest::Local(None),
        title: Some("local shift"),
        actor: Some("0-colonel"),
        reason: "local order without scribe",
        at: 1010,
        affected_ids: &[],
        evidence_refs: &[],
    };

    let (local_store, local_created) = Store::open_group(&rooms, &attempts, &local_open)?;
    let local_record = match local_created {
        OpenGroupOutcome::Created(record) => record,
        OpenGroupOutcome::Resumed(record) => {
            return Err(format!("expected Created, got Resumed({})", record.id).into());
        }
    };
    assert!(local_record.id.as_str().starts_with("local-"));
    assert_eq!(local_record.id_origin, GroupIdOrigin::Local);
    assert_eq!(local_record.revision, 1);
    drop(local_store);

    // Retry with the recorded attempt pointer returns the exact same local group.
    let (_store_again, local_resumed) = Store::open_group(&rooms, &attempts, &local_open)?;
    assert_eq!(
        local_resumed,
        OpenGroupOutcome::Resumed(local_record.clone())
    );

    // Even if the attempt pointer directory was lost before restart, scanning rooms recovers the
    // committed opening attempt without duplicating the group.
    let fresh_attempts = root.path().join("attempts-after-crash");
    let (recovered_store, recovered) = Store::open_group(&rooms, &fresh_attempts, &local_open)?;
    assert_eq!(recovered, OpenGroupOutcome::Resumed(local_record.clone()));
    let mut names = Store::room_names(&rooms)?;
    names.sort();
    let mut expected_names = vec!["g-23".to_owned(), local_record.id.as_str().to_owned()];
    expected_names.sort();
    assert_eq!(names, expected_names);
    assert_eq!(recovered_store.read()?.group().history()?.len(), 1);
    Ok(())
}

#[test]
fn conflicts_unsupported_versions_and_stale_revisions_preserve_snapshot_across_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");

    let g23 = GroupId::try_new("g-23")?;
    let g24 = GroupId::try_new("g-24")?;
    let attempt_one = OpeningAttempt::try_new("attempt-1")?;
    let attempt_two = OpeningAttempt::try_new("attempt-2")?;

    // Unsupported format versions are rejected before creating any group.
    for bad_version in [0, 1, 3, 99] {
        let err = Store::open_group(
            &rooms,
            &attempts,
            &OpenGroup {
                format_version: bad_version,
                opening_attempt: &attempt_one,
                identity: GroupIdentityRequest::Scribe(&g23),
                title: None,
                actor: Some("0-colonel"),
                reason: "unsupported version",
                at: 100,
                affected_ids: &[],
                evidence_refs: &[],
            },
        )
        .err()
        .ok_or("unsupported format version should be refused")?;
        assert_eq!(err.kind(), Kind::Incompatible);
        assert_eq!(err.code(), "unsupported_group_format");
    }
    assert!(Store::room_names(&rooms)?.is_empty());

    // Open g-23 cleanly at revision 1.
    let (store, outcome) = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_one,
            identity: GroupIdentityRequest::Scribe(&g23),
            title: Some("initial scope"),
            actor: Some("0-colonel"),
            reason: "initial open",
            at: 200,
            affected_ids: &["orbit".to_owned()],
            evidence_refs: &["order-1".to_owned()],
        },
    )?;
    assert_eq!(outcome.record().revision, 1);

    // Advance through update (rev 2), apply (rev 3), suspend (rev 4), metadata update while
    // suspended (rev 5), and resume (rev 6).
    let rev2 = store.write_group(|tx| {
        tx.group().update(&GroupUpdate {
            expected_revision: 1,
            kind: GroupChangeKind::Update,
            title: Some(Some("orbit + formation")),
            actor: Some("0-colonel"),
            reason: "rename scope",
            at: 210,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &["note-2".to_owned()],
        })
    })?;
    assert_eq!(rev2.revision, 2);

    let rev3 = store.write_group(|tx| {
        tx.group().update(&GroupUpdate {
            expected_revision: 2,
            kind: GroupChangeKind::Apply,
            title: None,
            actor: Some("0-colonel"),
            reason: "staff initial platoons",
            at: 220,
            affected_ids: &["orbit".to_owned(), "formation".to_owned()],
            evidence_refs: &["plan-3".to_owned()],
        })
    })?;
    assert_eq!(rev3.revision, 3);

    let rev4 = store.write_group(|tx| {
        tx.group().suspend(&GroupTransition {
            expected_revision: 3,
            actor: Some("general"),
            reason: "pause new pickups",
            at: 230,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &["hold-4".to_owned()],
        })
    })?;
    assert_eq!(rev4.revision, 4);
    assert_eq!(rev4.lifecycle.state(), GroupLifecycleState::Suspended);

    // Applying new assignments while suspended is refused, while metadata updates remain allowed.
    let apply_while_suspended = store
        .write_group(|tx| {
            tx.group().update(&GroupUpdate {
                expected_revision: 4,
                kind: GroupChangeKind::Apply,
                title: None,
                actor: Some("0-colonel"),
                reason: "blocked while suspended",
                at: 235,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .err()
        .ok_or("apply while suspended should be refused")?;
    assert_eq!(apply_while_suspended.kind(), Kind::Refused);
    assert_eq!(apply_while_suspended.code(), "group_state");

    let rev5 = store.write_group(|tx| {
        tx.group().update(&GroupUpdate {
            expected_revision: 4,
            kind: GroupChangeKind::Update,
            title: Some(Some("orbit + formation (paused)")),
            actor: Some("0-colonel"),
            reason: "annotate pause",
            at: 240,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &[],
        })
    })?;
    assert_eq!(rev5.revision, 5);

    let rev6 = store.write_group(|tx| {
        tx.group().resume(&GroupTransition {
            expected_revision: 5,
            actor: Some("general"),
            reason: "resume operations",
            at: 250,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &[],
        })
    })?;
    assert_eq!(rev6.revision, 6);
    assert_eq!(rev6.lifecycle, GroupLifecycle::Active);

    // Read-only polls produce zero history events, and paging covers every revision in order.
    let snap = store.read_strict()?;
    assert_eq!(
        snap.group().store_format()?,
        StoreFormat::VersionedGroup(Box::new(rev6.clone()))
    );
    let page1 = snap.group().history_page(None, 2)?;
    let page2 = snap.group().history_page(Some(2), 2)?;
    let page3 = snap.group().history_page(Some(4), 10)?;
    assert_eq!(
        page1.iter().map(|entry| entry.revision).collect::<Vec<_>>(),
        [1, 2]
    );
    assert_eq!(
        page2.iter().map(|entry| entry.revision).collect::<Vec<_>>(),
        [3, 4]
    );
    assert_eq!(
        page3.iter().map(|entry| entry.revision).collect::<Vec<_>>(),
        [5, 6]
    );
    drop(snap);
    drop(store);

    // Conflicting identities (same attempt with different ID, same attempt with local origin,
    // different attempt colliding on g-23) must all fail without creating or mutating any store.
    let diff_id = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_one,
            identity: GroupIdentityRequest::Scribe(&g24),
            title: Some("conflicting id"),
            actor: Some("0-colonel"),
            reason: "bad retry",
            at: 260,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .err()
    .ok_or("same attempt with different group id should fail")?;
    assert_eq!(diff_id.kind(), Kind::Refused);
    assert_eq!(diff_id.code(), "group_identity_conflict");

    let diff_origin = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_one,
            identity: GroupIdentityRequest::Local(None),
            title: Some("conflicting origin"),
            actor: Some("0-colonel"),
            reason: "bad origin",
            at: 261,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .err()
    .ok_or("same attempt with different origin should fail")?;
    assert_eq!(diff_origin.kind(), Kind::Refused);
    assert_eq!(diff_origin.code(), "group_identity_conflict");

    let id_collision = Store::open_group(
        &rooms,
        &attempts,
        &OpenGroup {
            format_version: GROUP_FORMAT_VERSION,
            opening_attempt: &attempt_two,
            identity: GroupIdentityRequest::Scribe(&g23),
            title: Some("collision"),
            actor: Some("0-colonel"),
            reason: "collide on g-23",
            at: 262,
            affected_ids: &[],
            evidence_refs: &[],
        },
    )
    .err()
    .ok_or("different attempt colliding on g-23 should fail")?;
    assert_eq!(id_collision.kind(), Kind::Refused);
    assert_eq!(id_collision.code(), "group_identity_conflict");
    assert_eq!(Store::room_names(&rooms)?, ["g-23"]);

    // Stale revisions (both behind and ahead) must fail and leave revision 6 intact.
    let reopened = Store::open(&rooms.join("g-23"))?;
    for stale in [5, 7] {
        let err = reopened
            .write_group(|tx| {
                tx.group().update(&GroupUpdate {
                    expected_revision: stale,
                    kind: GroupChangeKind::Update,
                    title: Some(Some("stale overwrite")),
                    actor: Some("0-colonel"),
                    reason: "stale write",
                    at: 270,
                    affected_ids: &[],
                    evidence_refs: &[],
                })
            })
            .err()
            .ok_or("stale update should fail")?;
        assert_eq!(err.kind(), Kind::Refused);
        assert_eq!(err.code(), "stale_group_revision");

        let suspend_err = reopened
            .write_group(|tx| {
                tx.group().suspend(&GroupTransition {
                    expected_revision: stale,
                    actor: Some("general"),
                    reason: "stale suspend",
                    at: 271,
                    affected_ids: &[],
                    evidence_refs: &[],
                })
            })
            .err()
            .ok_or("stale suspend should fail")?;
        assert_eq!(suspend_err.code(), "stale_group_revision");

        let close_err = reopened
            .write_group(|tx| {
                tx.group().close(&CloseGroup {
                    expected_revision: stale,
                    kind: GroupCloseKind::Verified,
                    actor: Some("0-colonel"),
                    reason: "stale close",
                    successors: &[],
                    at: 272,
                    affected_ids: &[],
                    evidence_refs: &[],
                })
            })
            .err()
            .ok_or("stale close should fail")?;
        assert_eq!(close_err.code(), "stale_group_revision");
    }

    // Invalid close inputs (verified with successors, incomplete without successors) fail cleanly.
    let bad_verified = reopened
        .write_group(|tx| {
            tx.group().close(&CloseGroup {
                expected_revision: 6,
                kind: GroupCloseKind::Verified,
                actor: Some("0-colonel"),
                reason: "invalid verified close",
                successors: &["next-colonel".to_owned()],
                at: 275,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .err()
        .ok_or("verified close with successors should fail")?;
    assert_eq!(bad_verified.kind(), Kind::Usage);

    let bad_incomplete = reopened
        .write_group(|tx| {
            tx.group().close(&CloseGroup {
                expected_revision: 6,
                kind: GroupCloseKind::Incomplete,
                actor: Some("0-colonel"),
                reason: "missing successor",
                successors: &[],
                at: 276,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .err()
        .ok_or("incomplete close without successors should fail")?;
    assert_eq!(bad_incomplete.kind(), Kind::Usage);
    drop(reopened);

    // Reopen after restart: revision 6 and its 6 history entries are completely intact.
    let after_restart = Store::open(&rooms.join("g-23"))?;
    let snap = after_restart.read()?;
    assert_eq!(snap.group().record()?, Some(rev6.clone()));
    assert_eq!(snap.group().history()?.len(), 6);
    drop(snap);

    // Incomplete close records named successors and makes closure final across restart.
    let closed = after_restart.write_group(|tx| {
        tx.group().close(&CloseGroup {
            expected_revision: 6,
            kind: GroupCloseKind::Incomplete,
            actor: Some("0-colonel"),
            reason: "handed off pending PR",
            successors: &["next-shift-colonel".to_owned()],
            at: 300,
            affected_ids: &["g-23".to_owned()],
            evidence_refs: &["handoff-7".to_owned()],
        })
    })?;
    assert_eq!(closed.revision, 7);
    assert_eq!(closed.lifecycle.state(), GroupLifecycleState::Closed);

    let after_close_err = after_restart
        .write_group(|tx| {
            tx.group().update(&GroupUpdate {
                expected_revision: 7,
                kind: GroupChangeKind::Update,
                title: Some(Some("mutated after close")),
                actor: Some("0-colonel"),
                reason: "must fail",
                at: 310,
                affected_ids: &[],
                evidence_refs: &[],
            })
        })
        .err()
        .ok_or("mutations after close should be refused")?;
    assert_eq!(after_close_err.kind(), Kind::Refused);
    assert_eq!(after_close_err.code(), "group_state");
    drop(after_restart);

    let final_store = Store::open(&rooms.join("g-23"))?;
    let final_snap = final_store.read()?;
    assert_eq!(final_snap.group().record()?, Some(closed));
    assert_eq!(final_snap.group().history()?.len(), 7);
    Ok(())
}

#[test]
fn open_group_refuses_incompatible_stores_during_missing_pointer_recovery()
-> Result<(), Box<dyn std::error::Error>> {
    use cw_sqlite::rusqlite::Connection;

    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let rooms = root.path().join("rooms");
    let attempts = root.path().join("attempts");
    let missing_attempts = root.path().join("attempts-after-crash");

    let attempt = OpeningAttempt::try_new("order-local-incompatible")?;
    let other_id = GroupId::try_new("g-other")?;
    let local_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Local(None),
        title: Some("local shift"),
        actor: Some("0-colonel"),
        reason: "initial local open",
        at: 1000,
        affected_ids: &[],
        evidence_refs: &[],
    };
    let explicit_open = OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&other_id),
        title: Some("mismatched explicit id"),
        actor: Some("0-colonel"),
        reason: "retry with mismatched id",
        at: 1001,
        affected_ids: &[],
        evidence_refs: &[],
    };

    let (store, created) = Store::open_group(&rooms, &attempts, &local_open)?;
    let local_record = created.into_record();
    let expected_rooms = [local_record.id.as_str().to_owned()];
    let db_path = rooms.join(local_record.id.as_str()).join("inbox.sqlite3");
    drop(store);

    // Unsupported group_record.format_version at the current SQLite user_version.
    let conn = Connection::open(&db_path)?;
    let current_user_version: u32 =
        conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    conn.execute(
        "UPDATE group_record SET format_version = ?1 WHERE singleton = 1",
        [GROUP_FORMAT_VERSION + 1],
    )?;
    drop(conn);

    for req in [&local_open, &explicit_open] {
        let err = Store::open_group(&rooms, &missing_attempts, req)
            .err()
            .ok_or("unsupported stored format_version must refuse missing-pointer recovery")?;
        assert_eq!(err.kind(), Kind::Incompatible);
        assert_eq!(err.code(), "unsupported_group_format");
        assert_eq!(Store::room_names(&rooms)?, expected_rooms);
    }

    // Restore format_version and simulate a newer SQLite schema user_version.
    let conn = Connection::open(&db_path)?;
    conn.execute(
        "UPDATE group_record SET format_version = ?1 WHERE singleton = 1",
        [GROUP_FORMAT_VERSION],
    )?;
    conn.pragma_update(None, "user_version", current_user_version + 1)?;
    drop(conn);

    for req in [&local_open, &explicit_open] {
        let err = Store::open_group(&rooms, &missing_attempts, req)
            .err()
            .ok_or("newer SQLite user_version must refuse missing-pointer recovery")?;
        assert_eq!(err.kind(), Kind::Incompatible);
        assert_eq!(Store::room_names(&rooms)?, expected_rooms);
    }

    // Restoring user_version proves the refused retries left the store intact and recoverable.
    let conn = Connection::open(&db_path)?;
    conn.pragma_update(None, "user_version", current_user_version)?;
    drop(conn);

    let (recovered_store, recovered) = Store::open_group(&rooms, &missing_attempts, &local_open)?;
    assert_eq!(recovered, OpenGroupOutcome::Resumed(local_record));
    assert_eq!(Store::room_names(&rooms)?, expected_rooms);
    assert_eq!(recovered_store.read()?.group().history()?.len(), 1);
    Ok(())
}
