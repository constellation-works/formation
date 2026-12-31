#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test fixture creates a temporary home and duty.toml; production code may not"
)]

use cw_testkit::TempRoot;
use formation_store::contract::duty::{self, Action, Occupant};
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactFileName, ArtifactOperationId, ArtifactRecord, ArtifactSource,
    ArtifactVisibility, GroupChangeKind, GroupUpdate, SaveArtifact, WalMaintenanceOutcome,
};
use formation_store::{GroupId, HomeStore, SessionId};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use crate::Env;
use crate::app::roster::lifecycle::GroupStatus;
use crate::app::roster::staffing::{self, OpenRequest, UpdateChange, UpdateRequest};
use crate::composition::test_env;
use crate::runtime::Ctx;

const PLAN: &[u8] = include_bytes!("../../../../../../examples/plan.json");

const DUTY: &[u8] =
    b"[duty.global]\n[duty.lieutenant]\nstarting=\"Start work\"\nclosing=\"Finish work\"\n";

fn save_seat_artifact(
    store: &HomeStore,
    group_id: &GroupId,
    op: &str,
    seat: &str,
    session: &SessionId,
    bytes: &[u8],
) -> ArtifactRecord {
    let op_id = ArtifactOperationId::try_new(op).unwrap();
    let name = ArtifactFileName::try_new(format!("{op}.txt")).unwrap();
    store
        .save_artifact(&SaveArtifact {
            group_id,
            operation_id: &op_id,
            source: ArtifactSource::Bytes {
                bytes,
                file_name: &name,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: seat,
                occupant_generation: 1,
                session_id: Some(session),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: Some(1),
            at: 1,
        })
        .unwrap()
        .record()
        .clone()
}

fn verify_duty(
    store: &HomeStore,
    group_id: &GroupId,
    pin_digest: &str,
    seat: &str,
    phase: &str,
    artifact_id: &str,
) {
    store
        .write_group(group_id, |tx| {
            let expected = tx.snapshot()?.duty_history(seat)?;
            let event = duty::Event {
                group: group_id.to_string(),
                seat: seat.to_owned(),
                digest: pin_digest.to_owned(),
                rank: "lieutenant".to_owned(),
                generation: 1,
                phase: phase.to_owned(),
                actor: Occupant {
                    seat: "0-colonel".to_owned(),
                    generation: 1,
                },
                at: 1,
                action: Action::Verify,
                reason: "verified".to_owned(),
                artifact: Some(artifact_id.to_owned()),
                recipient: None,
            };
            assert!(tx.append_duty(seat, &expected, &event)?);
            Ok(())
        })
        .unwrap();
}

fn test_ctx(env: &Env) -> Ctx<'_> {
    Ctx {
        env,
        mail: None,
        home_group: None,
        home_join: None,
        home_hook: None,
        actor: None,
        cwd: None,
        clock: || time::OffsetDateTime::from_unix_timestamp(100).unwrap(),
    }
}

/// Open group `g-23` in a new home with lieutenant closing duties.
fn open_group(ctx: &Ctx<'_>, home: &Path, attempt: &str) {
    std::fs::create_dir_all(home).unwrap();
    std::fs::set_permissions(home, std::fs::Permissions::from_mode(0o700)).unwrap();
    let duty_path = home.join("duty.toml");
    std::fs::write(&duty_path, DUTY).unwrap();
    std::fs::set_permissions(&duty_path, std::fs::Permissions::from_mode(0o600)).unwrap();
    staffing::open(
        ctx,
        OpenRequest {
            attempt: attempt.into(),
            scribe_id: Some("g-23".into()),
            title: None,
            from: None,
            plan: PLAN.to_vec(),
        },
    )
    .unwrap();
}

#[test]
fn suspend_releases_report_snapshots_and_verifies_closing_evidence_only() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");

    let colonel_session = SessionId::try_new("colonel-session").unwrap();
    let orbit_session = SessionId::try_new("orbit-lt-session").unwrap();
    let formation_session = SessionId::try_new("formation-lt-session").unwrap();
    let group_id = GroupId::try_new("g-23").unwrap();

    let env = test_env(&home, None, None, Some("colonel-session"), false);
    let ctx = test_ctx(&env);
    open_group(&ctx, &home, "snapshot-boundary");

    let store = HomeStore::open(&home).unwrap();
    let pin_digest = store
        .read()
        .unwrap()
        .group(&group_id)
        .unwrap()
        .pinned_duty()
        .unwrap()
        .unwrap()
        .digest;
    store
        .write_group(&group_id, |tx| {
            tx.seats().bind("0-colonel", Some(&colonel_session))?;
            tx.seats().bind("orbit-lt", Some(&orbit_session))?;
            tx.seats().bind("formation-lt", Some(&formation_session))?;
            Ok(())
        })
        .unwrap();

    let starting_art = save_seat_artifact(
        &store,
        &group_id,
        "op-orbit-starting",
        "orbit-lt",
        &orbit_session,
        b"started",
    );
    let closing_art = save_seat_artifact(
        &store,
        &group_id,
        "op-orbit-closing",
        "orbit-lt",
        &orbit_session,
        b"finished",
    );
    let formation_closing_art = save_seat_artifact(
        &store,
        &group_id,
        "op-formation-closing",
        "formation-lt",
        &formation_session,
        b"later-finished",
    );
    verify_duty(
        &store,
        &group_id,
        &pin_digest,
        "orbit-lt",
        "starting",
        starting_art.artifact_id.as_str(),
    );
    verify_duty(
        &store,
        &group_id,
        &pin_digest,
        "orbit-lt",
        "closing",
        closing_art.artifact_id.as_str(),
    );

    // Positive control: a live reader snapshot prevents PASSIVE checkpointing of a newer write.
    let pinned = store.read().unwrap();
    store
        .write(|tx| {
            tx.groups().update(
                &group_id,
                &GroupUpdate {
                    expected_revision: 1,
                    kind: GroupChangeKind::Update,
                    title: Some(Some("before")),
                    actor: Some("0-colonel"),
                    reason: "set initial title",
                    at: 101,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
            )
        })
        .unwrap();
    let blocked = store.maintain_wal_passive(Duration::ZERO).unwrap();
    assert_eq!(
        blocked.outcome,
        WalMaintenanceOutcome::DeferredContention,
        "open reader must pin WAL frames: {blocked:?}"
    );
    drop(pinned);
    let clear = store.maintain_wal_passive(Duration::ZERO).unwrap();
    assert_eq!(
        clear.outcome,
        WalMaintenanceOutcome::Completed,
        "released reader must allow WAL checkpoint: {clear:?}"
    );

    let mut verified_ids = Vec::new();
    let mut concurrent_update_ran = false;
    let mut wal_during_verify = None;
    let report = staffing::update_with_hooks(
        &ctx,
        UpdateRequest {
            group: "g-23".into(),
            revision: 2,
            change: UpdateChange::Suspend(Some("pause".into())),
        },
        || {},
        &mut |record| {
            verified_ids.push(record.artifact_id.to_string());
            if !concurrent_update_ran {
                concurrent_update_ran = true;
                store
                    .write(|tx| {
                        tx.groups().update(
                            &group_id,
                            &GroupUpdate {
                                expected_revision: 3,
                                kind: GroupChangeKind::Update,
                                title: Some(Some("after")),
                                actor: Some("0-colonel"),
                                reason: "concurrent update before verification",
                                at: 102,
                                affected_ids: &[],
                                evidence_refs: &[],
                            },
                        )?;
                        let group = tx.group(&group_id)?;
                        let expected = group.snapshot()?.duty_history("formation-lt")?;
                        let event = duty::Event {
                            group: group_id.to_string(),
                            seat: "formation-lt".to_owned(),
                            digest: pin_digest.clone(),
                            rank: "lieutenant".to_owned(),
                            generation: 1,
                            phase: "closing".to_owned(),
                            actor: Occupant {
                                seat: "0-colonel".to_owned(),
                                generation: 1,
                            },
                            at: 102,
                            action: Action::Verify,
                            reason: "verified after suspend snapshot".to_owned(),
                            artifact: Some(formation_closing_art.artifact_id.to_string()),
                            recipient: None,
                        };
                        assert!(group.append_duty("formation-lt", &expected, &event)?);
                        Ok(())
                    })
                    .unwrap();
                wal_during_verify = Some(store.maintain_wal_passive(Duration::ZERO).unwrap());
            }
        },
    )
    .unwrap();

    assert!(concurrent_update_ran);
    let wal = wal_during_verify.unwrap();
    assert_eq!(
        wal.outcome,
        WalMaintenanceOutcome::Completed,
        "suspension reporting held a database reader during artifact verification: {wal:?}"
    );
    let frames = wal.frames.unwrap();
    assert!(!frames.busy, "WAL checkpoint hit busy reader: {frames:?}");
    assert_eq!(
        frames.uncheckpointed_frames(),
        Some(0),
        "WAL frames remained pinned during verification: {frames:?}"
    );
    assert_eq!(
        verified_ids,
        vec![closing_art.artifact_id.to_string()],
        "suspension must verify selected closing evidence only, never starting evidence"
    );
    assert_eq!(report.revision, 3);
    assert_eq!(report.status, GroupStatus::Suspended);
    assert_eq!(report.title.as_deref(), Some("before"));
    assert!(
        report
            .closing_duty_gaps
            .iter()
            .any(|gap| gap.starts_with("duty/formation-lt/closing ")),
        "closing_duty_gaps must reflect rev 3 before the concurrent update: {:?}",
        report.closing_duty_gaps
    );
    assert!(
        report
            .closing_duty_gaps
            .iter()
            .all(|gap| !gap.starts_with("duty/orbit-lt/closing ")),
        "intact closing artifact must not report a gap: {:?}",
        report.closing_duty_gaps
    );
}

// STD-04 R23/R25: only the commit hook can deterministically remove the authorizing
// seat before the retained bytes are checked. Keep this separate from the WAL guard.
#[test]
fn suspension_evidence_stays_scoped_to_the_original_caller() {
    use crate::app::roster::close::{select_closing_duties, verify_closing_duties};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    let env = test_env(&home, None, None, Some("colonel-session"), false);
    let ctx = test_ctx(&env);
    open_group(&ctx, &home, "suspension-reader");
    let store = HomeStore::open(&home).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let caller = SessionId::try_new("colonel-session").unwrap();
    let author = SessionId::try_new("orbit-session").unwrap();
    let digest = store
        .write_group(&id, |tx| {
            tx.seats().bind("0-colonel", Some(&caller))?;
            tx.seats().bind("orbit-lt", Some(&author))?;
            Ok(tx.snapshot()?.pinned_duty()?.unwrap().digest)
        })
        .unwrap();
    let record = save_seat_artifact(&store, &id, "orbit-closing", "orbit-lt", &author, b"done");
    verify_duty(
        &store,
        &id,
        &digest,
        "orbit-lt",
        "closing",
        record.artifact_id.as_str(),
    );

    let report = staffing::update_with_hooks(
        &ctx,
        UpdateRequest {
            group: "g-23".into(),
            revision: 1,
            change: UpdateChange::Suspend(Some("pause".into())),
        },
        || {
            store
                .write_group(&id, |tx| {
                    tx.seats().bind("0-colonel", None)?;
                    Ok(())
                })
                .unwrap();
        },
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, GroupStatus::Suspended);
    assert!(
        report
            .closing_duty_gaps
            .iter()
            .any(|gap| gap.starts_with("duty/orbit-lt/closing "))
    );

    // A missing route with a supplied session must never be treated as a terminal call.
    let unbound = || {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let seats = group.seats().list().unwrap();
        let bound = snapshot.session_route(&caller).unwrap();
        assert!(bound.is_none());
        select_closing_duties(&group, &seats, bound).unwrap()
    };
    assert!(verify_closing_duties(&store, &id, None, unbound()).is_empty());
    assert_eq!(
        verify_closing_duties(&store, &id, Some(&caller), unbound()),
        ["closing duty gaps unavailable"]
    );
}

// STD-04 R23: no public boundary can order a second writer between a commit and its response.
#[test]
fn group_update_reports_its_own_transition_when_a_resume_precedes_the_response() {
    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home().join(".formation");
    let env = test_env(&home, None, None, Some("colonel-session"), false);
    let ctx = test_ctx(&env);
    open_group(&ctx, &home, "commit-to-response");
    let store = HomeStore::open(&home).unwrap();
    let group_id = GroupId::try_new("g-23").unwrap();
    let join = |seat: &str, session: &str| {
        let session = SessionId::try_new(session).unwrap();
        store
            .write_group(&group_id, |tx| {
                tx.seats().bind(seat, Some(&session))?;
                Ok(())
            })
            .unwrap();
    };
    join("0-colonel", "colonel-session");
    join("formation-lt", "formation-lt-session");

    let mut resumed = None;
    let suspended = staffing::update_with_hooks(
        &ctx,
        UpdateRequest {
            group: "g-23".into(),
            revision: 1,
            change: UpdateChange::Suspend(Some("pause".into())),
        },
        || {
            let report = staffing::update(
                &ctx,
                UpdateRequest {
                    group: "g-23".into(),
                    revision: 2,
                    change: UpdateChange::Resume(None),
                },
            );
            resumed = Some(report.unwrap());
            join("orbit-lt", "orbit-lt-session");
        },
        &mut |_| {},
    )
    .unwrap();
    let resumed = resumed.unwrap();

    assert_eq!(suspended.revision, 2);
    assert_eq!(suspended.status, GroupStatus::Suspended);
    assert!(suspended.suspended_at.is_some());
    assert_eq!(suspended.suspended_reason.as_deref(), Some("pause"));
    assert_eq!(suspended.joined_seats, 2);
    assert_eq!(
        suspended.closing_duty_gaps,
        [
            "duty/formation-lt/closing (formation-lt closing duty lacks current verified \
             evidence)"
        ],
        "a lieutenant who joined after the suspension owes it nothing"
    );
    assert_eq!(resumed.revision, 3);
    assert_eq!(resumed.status, GroupStatus::Active);
    assert_eq!(resumed.suspended_at, None);
    assert_eq!(resumed.suspended_reason, None);
}
