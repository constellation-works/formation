//! Isolated-fixture measurements and safety proofs for concurrent Formation home group writers,
//! bounded passive WAL maintenance, idle truncation, contention deferral and close isolation.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "isolated fixture tests inspect sidecar permissions, run read-only copies and verify \
              serialized measurement summaries inside TempRoot"
)]

use cw_base::Kind;
use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{
    CloseGroup, CloseGroupMaintenance, GROUP_FORMAT_VERSION, GroupCloseKind, GroupId,
    GroupIdentityRequest, GroupLifecycleState, HOME_FORMAT_VERSION, HomeWalFileBytes, NewWatch,
    OpenGroup, OpeningAttempt, WalCheckpointFrames, WalCheckpointMode, WalMaintenanceOutcome,
    WalMaintenanceReport,
};
use formation_store::{HomeStore, LogQuery, SessionId};
use serde::{Deserialize, Serialize};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;
use std::sync::{Arc, Barrier, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const WRITER_LOCK_WAIT: Duration = Duration::from_secs(5);

const CONTENTION_WAIT: Duration = Duration::from_millis(40);

const MAINTENANCE_WAIT: Duration = Duration::from_secs(2);

const REPETITIONS: usize = 2;

const ROUNDS_PER_GROUP: usize = 20;

const MAIL_PAYLOAD_REPEAT: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct WriterWaitSummary {
    group_id: String,
    attempts: usize,
    succeeded: usize,
    busy_outcomes: usize,
    min_wait_us: u64,
    p50_wait_us: u64,
    p95_wait_us: u64,
    max_wait_us: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CycleMeasurement {
    cycle: usize,
    baseline_bytes: HomeWalFileBytes,
    post_burst_bytes: HomeWalFileBytes,
    pinned_passive: WalMaintenanceReport,
    pinned_truncate: WalMaintenanceReport,
    idle_passive: WalMaintenanceReport,
    idle_truncate_skipped: WalMaintenanceReport,
    idle_truncate: WalMaintenanceReport,
    final_bytes: HomeWalFileBytes,
    writers: Vec<WriterWaitSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct HomeWalMeasurement {
    repetitions: usize,
    rounds_per_group: usize,
    lock_wait_ms: u64,
    cycles: Vec<CycleMeasurement>,
}

fn all_log_query(limit: i64) -> LogQuery<'static> {
    LogQuery {
        caller: None,
        seat: None,
        with: None,
        since: None,
        no_watch: false,
        limit,
        receipts: None,
    }
}

fn summarize_waits(
    group_id: &str,
    mut waits_us: Vec<u64>,
    succeeded: usize,
    busy_outcomes: usize,
) -> WriterWaitSummary {
    waits_us.sort_unstable();
    let len = waits_us.len();
    let percentile = |num: usize, den: usize| -> u64 {
        if len == 0 {
            return 0;
        }
        let idx = ((len.saturating_sub(1)) * num) / den;
        waits_us.get(idx).copied().unwrap_or(0)
    };
    WriterWaitSummary {
        group_id: group_id.to_owned(),
        attempts: succeeded.saturating_add(busy_outcomes),
        succeeded,
        busy_outcomes,
        min_wait_us: waits_us.first().copied().unwrap_or(0),
        p50_wait_us: percentile(50, 100),
        p95_wait_us: percentile(95, 100),
        max_wait_us: waits_us.last().copied().unwrap_or(0),
    }
}

fn seed_group(
    home: &HomeStore,
    group_name: &str,
    attempt_name: &str,
    session_prefix: &str,
    at: i64,
) -> Result<GroupId, Box<dyn std::error::Error>> {
    let group_id = GroupId::try_new(group_name)?;
    let attempt = OpeningAttempt::try_new(attempt_name)?;
    let _ = home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&group_id),
        title: Some("concurrent maintenance shift"),
        actor: Some("0-colonel"),
        reason: "seed isolated fixture group",
        at,
        affected_ids: &["orbit".to_owned()],
        evidence_refs: &[],
    })?;
    let colonel_session = SessionId::try_new(format!("{session_prefix}-colonel"))?;
    let lt_session = SessionId::try_new(format!("{session_prefix}-lt"))?;
    let sgt_session = SessionId::try_new(format!("{session_prefix}-sgt"))?;
    home.write_group(&group_id, |tx| {
        let _ = tx
            .seats()
            .bind_at("0-colonel", Some(&colonel_session), at)?;
        let _ = tx.seats().bind_at("orbit-lt", Some(&lt_session), at)?;
        let _ = tx.seats().bind_at("orbit-sgt-1", Some(&sgt_session), at)?;
        let _ = tx.watch().put(&NewWatch {
            recipient: "orbit-lt",
            name: "ci-watch",
            command: "check-ci",
            cwd: ".",
            every: 30,
            added_by: "0-colonel",
            added_at: at,
        })?;
        let _ = tx.watch().put(&NewWatch {
            recipient: "0-colonel",
            name: "drain-watch",
            command: "check-drain",
            cwd: ".",
            every: 60,
            added_by: "0-colonel",
            added_at: at,
        })?;
        let _ = tx.watch_reader().register("orbit-lt", 4242, at, at + 600)?;
        Ok(())
    })?;
    Ok(group_id)
}

fn realistic_mail_body(group: &str, cycle: usize, round: usize) -> String {
    let line = format!(
        "group={group} cycle={cycle} round={round} status=verified watch=ci-watch \
         notes=realistic-shift-mail-payload-for-wal-frame-measurement\n"
    );
    line.repeat(MAIL_PAYLOAD_REPEAT)
}

fn run_group_mail_and_watch_burst(
    home_dir: &Path,
    group_id: &GroupId,
    cycle: usize,
    rounds: usize,
    barrier: &Barrier,
) -> Result<WriterWaitSummary, cw_base::Error> {
    let store = HomeStore::open(home_dir)?.with_lock_wait(WRITER_LOCK_WAIT);
    let snap = store.read()?;
    let watches = snap.group(group_id)?.watch().list()?;
    let ci_watch = watches
        .into_iter()
        .find(|entry| entry.name == "ci-watch")
        .ok_or_else(|| {
            cw_base::Error::new(
                Kind::NotFound,
                "missing_watch",
                std::io::Error::other("seeded ci-watch missing"),
            )
        })?;
    let reader_id = snap
        .group(group_id)?
        .watch()
        .readers(1_000)?
        .reader
        .map(|participant| participant.id)
        .unwrap_or(1);
    drop(snap);

    barrier.wait();

    let mut waits_us = Vec::with_capacity(rounds);
    let mut succeeded = 0usize;
    let mut busy_outcomes = 0usize;

    for round in 0..rounds {
        let ts = 2_000 + i64::try_from(cycle * 1_000 + round).unwrap_or(0);
        let msg_id = format!("c{cycle}-r{round}");
        let body = realistic_mail_body(group_id.as_str(), cycle, round);
        let probe_result = format!("green:cycle={cycle}:round={round}");
        let fingerprint = format!("fp-c{cycle}-r{round}");
        let started = Instant::now();
        let write_result = store.write_group(group_id, |tx| {
            let receipt = tx
                .messages()
                .insert("orbit-sgt-1", "orbit-lt", &msg_id, &body, ts)?;
            if round % 2 == 0 {
                tx.messages().mark_watch(receipt, "ci-watch", "0-colonel")?;
                let _ = tx.messages().deliver(receipt, ts + 1)?;
            }
            let updated = tx.watch().record_read(&ci_watch, ts, &probe_result)?;
            if !updated {
                return Err(cw_base::Error::new(
                    Kind::Internal,
                    "watch_update_missed",
                    std::io::Error::other("expected ci-watch record_read to update"),
                ));
            }
            let _ = tx
                .watch()
                .mark_handed("orbit-lt", "ci-watch", &fingerprint, ts)?;
            let _ = tx.watch_reader().pulse(reader_id, ts, Some(ts + 600))?;
            Ok(())
        });
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        waits_us.push(elapsed_us);
        match write_result {
            Ok(()) => succeeded += 1,
            Err(error) if error.kind() == Kind::Busy => busy_outcomes += 1,
            Err(error) => return Err(error),
        }
    }

    Ok(summarize_waits(
        group_id.as_str(),
        waits_us,
        succeeded,
        busy_outcomes,
    ))
}

fn wal_sidecar_paths(home: &HomeStore) -> (std::path::PathBuf, std::path::PathBuf) {
    let db = home.db_path();
    let mut wal = db.as_os_str().to_os_string();
    wal.push("-wal");
    let mut shm = db.as_os_str().to_os_string();
    shm.push("-shm");
    (wal.into(), shm.into())
}

#[test]
fn measure_concurrent_two_group_mail_and_watch_writes_with_pinned_reader_and_reclaim_idle_wal()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?.with_lock_wait(WRITER_LOCK_WAIT);

    let alpha = seed_group(&home, "g-alpha", "attempt-alpha", "alpha", 1_000)?;
    let beta = seed_group(&home, "g-beta", "attempt-beta", "beta", 1_001)?;

    // Establish a clean, truncated baseline before measuring repeated concurrent write cycles.
    let initial_reclaim = home.reclaim_idle_wal(0, MAINTENANCE_WAIT)?;
    assert_eq!(initial_reclaim.mode, WalCheckpointMode::Truncate);
    assert_eq!(initial_reclaim.outcome, WalMaintenanceOutcome::Completed);
    assert_eq!(initial_reclaim.synchronous_full, Some(true));
    assert!(initial_reclaim.sidecars_preserved);
    assert_eq!(initial_reclaim.after_bytes.wal_bytes, Some(0));
    assert!(initial_reclaim.after_bytes.shm_bytes.is_some());

    let (wal_path, shm_path) = wal_sidecar_paths(&home);
    let wal_ino_initial = std::fs::symlink_metadata(&wal_path)?.ino();
    let shm_ino_initial = std::fs::symlink_metadata(&shm_path)?.ino();

    let mut cycles = Vec::with_capacity(REPETITIONS);

    for cycle in 0..REPETITIONS {
        let baseline_bytes = home.wal_file_bytes()?;
        assert_eq!(baseline_bytes.wal_bytes, Some(0));
        assert!(baseline_bytes.shm_bytes.is_some());
        assert!(baseline_bytes.db_bytes > 0);

        // Commit two realistic pre-pin messages (one per group) before opening the pinned reader so
        // the reader pins a non-zero WAL frame and PASSIVE demonstrates partial progress
        // (0 < checkpointed_frames < current_frames) while stopping safely at the read mark.
        for (idx, group_id) in [&alpha, &beta].iter().enumerate() {
            let pre_body = realistic_mail_body(group_id.as_str(), cycle, 900 + idx);
            let pre_id = format!("pre-pin-c{cycle}-{idx}");
            let pre_ts = 1_500 + i64::try_from(cycle * 100 + idx).unwrap_or(0);
            home.write_group(group_id, |tx| {
                let _ =
                    tx.messages()
                        .insert("0-colonel", "orbit-lt", &pre_id, &pre_body, pre_ts)?;
                Ok(())
            })?;
        }

        // Pin a read-only snapshot before the concurrent burst so WAL frames accumulate past its
        // read mark and cannot be fully checkpointed or truncated until it drops.
        let pinned_reader = home.read()?;
        let pre_burst_alpha_count = pinned_reader
            .group(&alpha)?
            .messages()
            .log(&all_log_query(200))?
            .len();
        let pre_burst_beta_count = pinned_reader
            .group(&beta)?
            .messages()
            .log(&all_log_query(200))?
            .len();

        let barrier = Arc::new(Barrier::new(2));
        let alpha_dir = home_dir.clone();
        let alpha_id = alpha.clone();
        let alpha_gate = Arc::clone(&barrier);
        let alpha_handle = thread::spawn(move || {
            run_group_mail_and_watch_burst(
                &alpha_dir,
                &alpha_id,
                cycle,
                ROUNDS_PER_GROUP,
                &alpha_gate,
            )
        });

        let beta_dir = home_dir.clone();
        let beta_id = beta.clone();
        let beta_gate = Arc::clone(&barrier);
        let beta_handle = thread::spawn(move || {
            run_group_mail_and_watch_burst(&beta_dir, &beta_id, cycle, ROUNDS_PER_GROUP, &beta_gate)
        });

        let alpha_summary = alpha_handle
            .join()
            .map_err(|_| "alpha writer thread panicked")??;
        let beta_summary = beta_handle
            .join()
            .map_err(|_| "beta writer thread panicked")??;

        // Explicit deterministic bounds: with WRITER_LOCK_WAIT (5s), every realistic mail+watch
        // write across both concurrent groups succeeds with zero busy rejections and bounded wait.
        let max_allowed_wait_us = u64::try_from(WRITER_LOCK_WAIT.as_micros()).unwrap_or(u64::MAX);
        for summary in [&alpha_summary, &beta_summary] {
            assert_eq!(summary.attempts, ROUNDS_PER_GROUP);
            assert_eq!(summary.succeeded, ROUNDS_PER_GROUP);
            assert_eq!(summary.busy_outcomes, 0);
            assert!(
                summary.max_wait_us <= max_allowed_wait_us,
                "writer {} max wait {}us exceeded bound {}us",
                summary.group_id,
                summary.max_wait_us,
                max_allowed_wait_us
            );
            assert!(summary.min_wait_us <= summary.p50_wait_us);
            assert!(summary.p50_wait_us <= summary.p95_wait_us);
            assert!(summary.p95_wait_us <= summary.max_wait_us);
        }

        let post_burst_bytes = home.wal_file_bytes()?;
        assert!(
            post_burst_bytes.wal_bytes_or_zero() > baseline_bytes.wal_bytes_or_zero(),
            "WAL must grow under concurrent writes while reader is pinned"
        );

        // Passive maintenance while reader is pinned: PASSIVE never blocks on readers (so SQLite
        // may report busy=false while stopping at the reader's read mark with
        // checkpointed_frames < current_frames), and HomeStore classifies remaining uncheckpointed
        // frames as DeferredContention without blocking the reader or removing sidecars.
        let pinned_passive = home.maintain_wal_passive(CONTENTION_WAIT)?;
        assert_eq!(pinned_passive.mode, WalCheckpointMode::Passive);
        assert_eq!(
            pinned_passive.outcome,
            WalMaintenanceOutcome::DeferredContention
        );
        assert_eq!(pinned_passive.synchronous_full, Some(true));
        assert!(pinned_passive.sidecars_preserved);
        let passive_frames = pinned_passive
            .frames
            .ok_or("pinned passive maintenance must report frames")?;
        let passive_current = passive_frames.current_frames.unwrap_or(0);
        let passive_checkpointed = passive_frames.checkpointed_frames.unwrap_or(0);
        assert!(passive_current > 0);
        assert!(
            passive_checkpointed > 0,
            "passive maintenance must make partial progress on frames before the pinned read mark"
        );
        assert!(
            passive_checkpointed < passive_current,
            "pinned reader must hold back uncheckpointed WAL frames"
        );
        assert_eq!(
            passive_frames.uncheckpointed_frames(),
            Some(passive_current - passive_checkpointed)
        );

        // Idle truncation while reader is pinned: defers safely within bounded wait, preserves
        // WAL bytes and leaves the pinned reader snapshot intact.
        let pinned_truncate = home.reclaim_idle_wal(1, CONTENTION_WAIT)?;
        assert_eq!(pinned_truncate.mode, WalCheckpointMode::Truncate);
        assert_eq!(
            pinned_truncate.outcome,
            WalMaintenanceOutcome::DeferredContention
        );
        assert_eq!(pinned_truncate.synchronous_full, Some(true));
        assert!(pinned_truncate.sidecars_preserved);
        assert!(pinned_truncate.after_bytes.wal_bytes_or_zero() > 0);
        let truncate_contention_frames = pinned_truncate
            .frames
            .ok_or("pinned truncate deferral must report frames")?;
        assert!(truncate_contention_frames.busy);
        assert!(truncate_contention_frames.current_frames.unwrap_or(0) > 0);

        // Pinned reader still sees its exact pre-burst committed snapshot.
        assert_eq!(
            pinned_reader
                .group(&alpha)?
                .messages()
                .log(&all_log_query(200))?
                .len(),
            pre_burst_alpha_count
        );
        assert_eq!(
            pinned_reader
                .group(&beta)?
                .messages()
                .log(&all_log_query(200))?
                .len(),
            pre_burst_beta_count
        );

        // Release pinned reader: home is now idle.
        drop(pinned_reader);

        // Passive maintenance completes all remaining frames, while persistent WAL still retains
        // its allocated file bytes until idle truncation runs.
        let idle_passive = home.maintain_wal_passive(MAINTENANCE_WAIT)?;
        assert_eq!(idle_passive.mode, WalCheckpointMode::Passive);
        assert_eq!(idle_passive.outcome, WalMaintenanceOutcome::Completed);
        assert_eq!(idle_passive.synchronous_full, Some(true));
        assert!(idle_passive.sidecars_preserved);
        let idle_passive_frames = idle_passive
            .frames
            .ok_or("idle passive maintenance must report frames")?;
        assert!(!idle_passive_frames.busy);
        assert!(idle_passive_frames.current_frames.unwrap_or(0) > 0);
        assert_eq!(
            idle_passive_frames.checkpointed_frames,
            idle_passive_frames.current_frames
        );
        assert_eq!(idle_passive_frames.uncheckpointed_frames(), Some(0));
        assert!(
            idle_passive.after_bytes.wal_bytes_or_zero() > 0,
            "persistent WAL retains allocated bytes after PASSIVE until TRUNCATE reclaims it"
        );

        // Threshold guard skips truncation when WAL bytes are below min_wal_bytes.
        let high_threshold = idle_passive
            .after_bytes
            .wal_bytes_or_zero()
            .saturating_add(1);
        let idle_truncate_skipped = home.reclaim_idle_wal(high_threshold, MAINTENANCE_WAIT)?;
        assert_eq!(idle_truncate_skipped.mode, WalCheckpointMode::Truncate);
        assert_eq!(
            idle_truncate_skipped.outcome,
            WalMaintenanceOutcome::SkippedBelowThreshold
        );
        assert_eq!(idle_truncate_skipped.frames, None);
        assert_eq!(
            idle_truncate_skipped.before_bytes,
            idle_truncate_skipped.after_bytes
        );
        assert!(idle_truncate_skipped.sidecars_preserved);

        // Idle truncation reclaims the persisted WAL back to 0 bytes without removing sidecars.
        let idle_truncate = home.reclaim_idle_wal(1, MAINTENANCE_WAIT)?;
        assert_eq!(idle_truncate.mode, WalCheckpointMode::Truncate);
        assert_eq!(idle_truncate.outcome, WalMaintenanceOutcome::Completed);
        assert_eq!(idle_truncate.synchronous_full, Some(true));
        assert!(idle_truncate.sidecars_preserved);
        assert_eq!(
            idle_truncate.frames,
            Some(WalCheckpointFrames {
                busy: false,
                current_frames: Some(0),
                checkpointed_frames: Some(0),
            })
        );
        assert!(idle_truncate.before_bytes.wal_bytes_or_zero() > 0);
        assert_eq!(idle_truncate.after_bytes.wal_bytes, Some(0));
        assert!(idle_truncate.after_bytes.shm_bytes.is_some());

        let final_bytes = home.wal_file_bytes()?;
        assert_eq!(final_bytes.wal_bytes, Some(0));
        assert!(final_bytes.shm_bytes.is_some());
        assert!(final_bytes.db_bytes >= baseline_bytes.db_bytes);

        cycles.push(CycleMeasurement {
            cycle,
            baseline_bytes,
            post_burst_bytes,
            pinned_passive,
            pinned_truncate,
            idle_passive,
            idle_truncate_skipped,
            idle_truncate,
            final_bytes,
            writers: vec![alpha_summary, beta_summary],
        });
    }

    // Confirm sidecars were never manually deleted and kept their exact persisted inodes.
    assert_eq!(std::fs::symlink_metadata(&wal_path)?.ino(), wal_ino_initial);
    assert_eq!(std::fs::symlink_metadata(&shm_path)?.ino(), shm_ino_initial);
    assert_eq!(std::fs::symlink_metadata(&wal_path)?.len(), 0);

    // Serialize and round-trip the structured measurement artifact inside isolated TempRoot.
    let measurement = HomeWalMeasurement {
        repetitions: REPETITIONS,
        rounds_per_group: ROUNDS_PER_GROUP,
        lock_wait_ms: u64::try_from(WRITER_LOCK_WAIT.as_millis()).unwrap_or(u64::MAX),
        cycles,
    };
    let report_path = root.path().join("wal-measurement.json");
    let encoded = serde_json::to_string_pretty(&measurement)?;
    std::fs::write(&report_path, &encoded)?;
    let decoded: HomeWalMeasurement =
        serde_json::from_str(&std::fs::read_to_string(&report_path)?)?;
    assert_eq!(decoded, measurement);

    // Simulate restart: close handle, reopen fresh HomeStore, verify integrity, read_strict,
    // read_compat, read, committed rows for both groups and synchronous=FULL preservation.
    drop(home);
    let reopened = HomeStore::open(&home_dir)?;
    reopened.preflight()?;
    reopened.check()?;

    let expected_messages = REPETITIONS * (ROUNDS_PER_GROUP + 1);
    let strict_snap = reopened.read_strict()?;
    for group_id in [&alpha, &beta] {
        let messages = strict_snap
            .group(group_id)?
            .messages()
            .log(&all_log_query(200))?;
        assert_eq!(messages.len(), expected_messages);
        let watches = strict_snap.group(group_id)?.watch().list()?;
        let ci_watch = watches
            .iter()
            .find(|entry| entry.name == "ci-watch")
            .ok_or("ci-watch missing after restart")?;
        let last_cycle = REPETITIONS - 1;
        let last_round = ROUNDS_PER_GROUP - 1;
        assert_eq!(
            ci_watch.last_result.as_deref(),
            Some(format!("green:cycle={last_cycle}:round={last_round}").as_str())
        );
    }
    drop(strict_snap);

    let compat_snap = reopened.read_compat()?;
    assert_eq!(compat_snap.groups().list()?.len(), 2);
    drop(compat_snap);

    let plain_snap = reopened.read()?;
    assert_eq!(plain_snap.groups().list()?.len(), 2);
    drop(plain_snap);

    let post_restart_passive = reopened.maintain_wal_passive(MAINTENANCE_WAIT)?;
    assert_eq!(post_restart_passive.synchronous_full, Some(true));
    assert_eq!(
        post_restart_passive.outcome,
        WalMaintenanceOutcome::Completed
    );

    // Verify read-only directory access succeeds against a truncated home copy.
    let ro_dir = root.path().join("home-ro");
    std::fs::create_dir(&ro_dir)?;
    std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o700))?;
    let ro_db = ro_dir.join("formation.sqlite3");
    std::fs::copy(reopened.db_path(), &ro_db)?;
    std::fs::set_permissions(&ro_db, std::fs::Permissions::from_mode(0o400))?;
    std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o500))?;

    let ro_result = (|| -> Result<usize, cw_base::Error> {
        let ro_store = HomeStore::open(&ro_dir)?;
        let ro_snap = ro_store.read()?;
        let count = ro_snap
            .group(&alpha)?
            .messages()
            .log(&all_log_query(200))?
            .len();
        Ok(count)
    })();
    // Restore writable bits so TempRoot cleanup succeeds even if an assertion fails.
    let _ = std::fs::set_permissions(&ro_dir, std::fs::Permissions::from_mode(0o700));
    let _ = std::fs::set_permissions(&ro_db, std::fs::Permissions::from_mode(0o600));
    assert_eq!(ro_result?, expected_messages);
    Ok(())
}

#[test]
fn defer_safely_on_write_lock_contention_and_measure_bounded_writer_busy_outcomes()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?.with_lock_wait(WRITER_LOCK_WAIT);
    let alpha = seed_group(&home, "g-alpha", "attempt-alpha", "alpha", 1_000)?;

    // Seed enough writes so WAL has non-zero bytes before contention begins.
    for round in 0..6 {
        let body = realistic_mail_body("g-alpha", 0, round);
        let msg_id = format!("pre-{round}");
        let ts = 1_100 + i64::try_from(round).unwrap_or(0);
        home.write_group(&alpha, |tx| {
            let _ = tx
                .messages()
                .insert("orbit-sgt-1", "orbit-lt", &msg_id, &body, ts)?;
            Ok(())
        })?;
    }

    let (wal_path, shm_path) = wal_sidecar_paths(&home);
    let wal_ino = std::fs::symlink_metadata(&wal_path)?.ino();
    let shm_ino = std::fs::symlink_metadata(&shm_path)?.ino();

    // Deterministically hold an IMMEDIATE write transaction open while testing bounded writer
    // busy outcomes and idle truncation deferral.
    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let holder_dir = home_dir.clone();
    let holder_group = alpha.clone();
    let holder = thread::spawn(move || -> Result<i64, cw_base::Error> {
        let store = HomeStore::open(&holder_dir)?.with_lock_wait(WRITER_LOCK_WAIT);
        store.write_group(&holder_group, |tx| {
            let receipt = tx.messages().insert(
                "0-colonel",
                "orbit-lt",
                "held-tx-msg",
                "committed after lock release",
                1_500,
            )?;
            let _ = ready_tx.send(());
            let _ = release_rx.recv();
            Ok(receipt)
        })
    });

    ready_rx.recv_timeout(Duration::from_secs(5))?;

    // 1. A competing writer with a tight 35ms lock bound fails cleanly with Kind::Busy and
    // honors the clock-bounded busy handler.
    let tight_wait = Duration::from_millis(35);
    let tight_writer = HomeStore::open(&home_dir)?.with_lock_wait(tight_wait);
    let started = Instant::now();
    let busy_err = tight_writer
        .write_group(&alpha, |tx| {
            let _ = tx.messages().insert(
                "orbit-sgt-1",
                "orbit-lt",
                "contended",
                "should time out",
                1_501,
            )?;
            Ok(())
        })
        .err()
        .ok_or("writer with tight bound must fail while another writer holds write lock")?;
    let wait_elapsed = started.elapsed();
    assert_eq!(busy_err.kind(), Kind::Busy);
    assert_eq!(busy_err.code(), "mail_database");
    assert!(
        wait_elapsed >= Duration::from_millis(20),
        "bounded writer should wait near its lock_wait budget (observed {wait_elapsed:?})"
    );
    assert!(
        wait_elapsed < Duration::from_secs(2),
        "bounded writer must not stall indefinitely (observed {wait_elapsed:?})"
    );

    // 2. Idle truncation defers safely under the active write lock without deleting sidecars.
    let deferred_truncate = home.reclaim_idle_wal(1, tight_wait)?;
    assert_eq!(deferred_truncate.mode, WalCheckpointMode::Truncate);
    assert_eq!(
        deferred_truncate.outcome,
        WalMaintenanceOutcome::DeferredContention
    );
    assert_eq!(deferred_truncate.synchronous_full, Some(true));
    assert!(deferred_truncate.sidecars_preserved);
    assert!(deferred_truncate.frames.is_some_and(|frames| frames.busy));

    // 3. Passive maintenance also never fails or deletes sidecars while a writer holds the lock.
    let during_write_passive = home.maintain_wal_passive(tight_wait)?;
    assert_eq!(during_write_passive.mode, WalCheckpointMode::Passive);
    assert_eq!(during_write_passive.synchronous_full, Some(true));
    assert!(during_write_passive.sidecars_preserved);

    // Release the held write transaction and confirm it commits cleanly.
    release_tx.send(())?;
    let held_receipt = holder.join().map_err(|_| "holder thread panicked")??;
    assert_eq!(held_receipt, 7);

    // Once idle, truncation reclaims WAL space cleanly without removing sidecars.
    let reclaimed = home.reclaim_idle_wal(1, MAINTENANCE_WAIT)?;
    assert_eq!(reclaimed.outcome, WalMaintenanceOutcome::Completed);
    assert_eq!(reclaimed.after_bytes.wal_bytes, Some(0));
    assert!(reclaimed.sidecars_preserved);
    assert_eq!(std::fs::symlink_metadata(&wal_path)?.ino(), wal_ino);
    assert_eq!(std::fs::symlink_metadata(&shm_path)?.ino(), shm_ino);

    // Restart and confirm the held transaction's committed row survived truncation intact.
    drop(home);
    let reopened = HomeStore::open(&home_dir)?;
    reopened.check()?;
    let snap = reopened.read_strict()?;
    let log = snap.group(&alpha)?.messages().log(&all_log_query(32))?;
    assert_eq!(log.len(), 7);
    assert!(log.iter().any(|msg| msg.id == "held-tx-msg"));
    Ok(())
}

#[test]
fn closing_one_group_cannot_stall_second_group_or_invalidate_close()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?.with_lock_wait(WRITER_LOCK_WAIT);

    let alpha = seed_group(&home, "g-alpha", "attempt-alpha", "alpha", 1_000)?;
    let beta = seed_group(&home, "g-beta", "attempt-beta", "beta", 1_001)?;

    // Hold a pinned reader on the home store so any blocking TRUNCATE checkpoint would stall or
    // fail, proving group close relies only on a short tx + bounded passive maintenance.
    let pinned_reader = home.read()?;

    // Write initial mail into both groups so WAL has active frames past the pinned reader.
    for group_id in [&alpha, &beta] {
        let body = realistic_mail_body(group_id.as_str(), 0, 0);
        home.write_group(group_id, |tx| {
            let _ = tx
                .messages()
                .insert("orbit-sgt-1", "orbit-lt", "seed-msg", &body, 1_100)?;
            Ok(())
        })?;
    }

    let barrier = Arc::new(Barrier::new(2));
    let beta_rounds = 16usize;

    let beta_dir = home_dir.clone();
    let beta_id = beta.clone();
    let beta_gate = Arc::clone(&barrier);
    let beta_writer = thread::spawn(move || {
        run_group_mail_and_watch_burst(&beta_dir, &beta_id, 1, beta_rounds, &beta_gate)
    });

    let alpha_dir = home_dir.clone();
    let alpha_id = alpha.clone();
    let alpha_gate = Arc::clone(&barrier);
    let alpha_closer = thread::spawn(move || -> Result<_, cw_base::Error> {
        let store = HomeStore::open(&alpha_dir)?.with_lock_wait(WRITER_LOCK_WAIT);
        alpha_gate.wait();
        let started = Instant::now();
        let outcome = store.close_group(
            &alpha_id,
            &CloseGroup {
                expected_revision: 1,
                kind: GroupCloseKind::Verified,
                actor: Some("0-colonel"),
                reason: "alpha shift completed while beta continues",
                successors: &[],
                at: 2_500,
                affected_ids: &["g-alpha".to_owned()],
                evidence_refs: &["handoff-alpha".to_owned()],
            },
            CONTENTION_WAIT,
        )?;
        Ok((outcome, started.elapsed()))
    });

    let beta_summary = beta_writer
        .join()
        .map_err(|_| "beta writer thread panicked")??;
    let (alpha_close, close_elapsed) = alpha_closer
        .join()
        .map_err(|_| "alpha closer thread panicked")??;

    // 1. Alpha closed cleanly and stayed valid even though the pinned reader prevented full
    // checkpointing during post-close passive maintenance.
    assert_eq!(alpha_close.record.revision, 2);
    assert_eq!(
        alpha_close.record.lifecycle.state(),
        GroupLifecycleState::Closed
    );
    assert!(
        close_elapsed < Duration::from_secs(3),
        "closing alpha must not stall behind beta or pinned reader (observed {close_elapsed:?})"
    );
    match alpha_close.maintenance {
        CloseGroupMaintenance::Attempted(report) => {
            assert_eq!(report.mode, WalCheckpointMode::Passive);
            assert_eq!(report.outcome, WalMaintenanceOutcome::DeferredContention);
            assert_eq!(report.synchronous_full, Some(true));
            assert!(report.sidecars_preserved);
        }
        CloseGroupMaintenance::Skipped(reason) => {
            return Err(format!("expected Attempted passive report, got Skipped({reason})").into());
        }
    }

    // 2. Beta's concurrent writes were never stalled or rejected by alpha's close.
    assert_eq!(beta_summary.attempts, beta_rounds);
    assert_eq!(beta_summary.succeeded, beta_rounds);
    assert_eq!(beta_summary.busy_outcomes, 0);

    // 3. Closed alpha refuses late writes while active beta continues accepting writes and then
    // closes cleanly while the pinned reader is still held.
    let late_alpha_err = home
        .write_group(&alpha, |tx| {
            let _ = tx
                .messages()
                .insert("0-colonel", "orbit-lt", "late", "must fail", 2_600)?;
            Ok(())
        })
        .err()
        .ok_or("closed alpha must refuse late writes")?;
    assert_eq!(late_alpha_err.code(), "group_state");

    let beta_close = home.close_group(
        &beta,
        &CloseGroup {
            expected_revision: 1,
            kind: GroupCloseKind::Incomplete,
            actor: Some("0-colonel"),
            reason: "beta shift handed off with pinned reader active",
            successors: &["next-colonel".to_owned()],
            at: 2_700,
            affected_ids: &["g-beta".to_owned()],
            evidence_refs: &["handoff-beta".to_owned()],
        },
        CONTENTION_WAIT,
    )?;
    assert_eq!(beta_close.record.revision, 2);
    assert_eq!(
        beta_close.record.lifecycle.state(),
        GroupLifecycleState::Closed
    );

    // Release the pinned reader, reclaim idle WAL, restart, and verify both closes and all rows.
    drop(pinned_reader);
    let reclaimed = home.reclaim_idle_wal(1, MAINTENANCE_WAIT)?;
    assert_eq!(reclaimed.outcome, WalMaintenanceOutcome::Completed);
    assert_eq!(reclaimed.after_bytes.wal_bytes, Some(0));
    assert!(reclaimed.sidecars_preserved);

    drop(home);
    let reopened = HomeStore::open(&home_dir)?;
    reopened.check()?;
    let snap = reopened.read_strict()?;
    assert_eq!(
        snap.groups()
            .get(&alpha)?
            .ok_or("alpha missing after restart")?
            .lifecycle
            .state(),
        GroupLifecycleState::Closed
    );
    assert_eq!(
        snap.groups()
            .get(&beta)?
            .ok_or("beta missing after restart")?
            .lifecycle
            .state(),
        GroupLifecycleState::Closed
    );
    assert_eq!(
        snap.group(&beta)?.messages().log(&all_log_query(64))?.len(),
        beta_rounds + 1
    );
    Ok(())
}

#[test]
fn concurrent_closes_of_two_groups_with_pinned_reader_both_succeed_cleanly()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?.with_lock_wait(WRITER_LOCK_WAIT);

    let alpha = seed_group(&home, "g-alpha", "attempt-alpha", "alpha", 1_000)?;
    let beta = seed_group(&home, "g-beta", "attempt-beta", "beta", 1_001)?;
    let pinned_reader = home.read()?;

    for group_id in [&alpha, &beta] {
        let body = realistic_mail_body(group_id.as_str(), 0, 0);
        home.write_group(group_id, |tx| {
            let _ = tx
                .messages()
                .insert("orbit-sgt-1", "orbit-lt", "final-note", &body, 1_200)?;
            Ok(())
        })?;
    }

    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for (group_id, at) in [(alpha.clone(), 2_000), (beta.clone(), 2_001)] {
        let dir = home_dir.clone();
        let gate = Arc::clone(&barrier);
        handles.push(thread::spawn(move || -> Result<_, cw_base::Error> {
            let store = HomeStore::open(&dir)?.with_lock_wait(WRITER_LOCK_WAIT);
            gate.wait();
            store.close_group(
                &group_id,
                &CloseGroup {
                    expected_revision: 1,
                    kind: GroupCloseKind::Verified,
                    actor: Some("0-colonel"),
                    reason: "concurrent shift closure",
                    successors: &[],
                    at,
                    affected_ids: &[group_id.as_str().to_owned()],
                    evidence_refs: &[],
                },
                CONTENTION_WAIT,
            )
        }));
    }

    for handle in handles {
        let outcome = handle.join().map_err(|_| "closer thread panicked")??;
        assert_eq!(
            outcome.record.lifecycle.state(),
            GroupLifecycleState::Closed
        );
        assert_eq!(outcome.record.revision, 2);
        match outcome.maintenance {
            CloseGroupMaintenance::Attempted(report) => {
                assert_eq!(report.mode, WalCheckpointMode::Passive);
                assert_eq!(report.outcome, WalMaintenanceOutcome::DeferredContention);
                assert!(report.sidecars_preserved);
            }
            CloseGroupMaintenance::Skipped(reason) => {
                return Err(
                    format!("expected Attempted passive report, got Skipped({reason})").into(),
                );
            }
        }
    }

    drop(pinned_reader);
    let reclaimed = home.reclaim_idle_wal(1, MAINTENANCE_WAIT)?;
    assert_eq!(reclaimed.outcome, WalMaintenanceOutcome::Completed);
    assert_eq!(reclaimed.after_bytes.wal_bytes, Some(0));

    drop(home);
    let reopened = HomeStore::open(&home_dir)?;
    reopened.check()?;
    let snap = reopened.read_strict()?;
    for group_id in [&alpha, &beta] {
        assert_eq!(
            snap.groups()
                .get(group_id)?
                .ok_or("group missing after concurrent close")?
                .lifecycle
                .state(),
            GroupLifecycleState::Closed
        );
        assert_eq!(
            snap.group(group_id)?
                .messages()
                .log(&all_log_query(16))?
                .len(),
            1
        );
    }
    Ok(())
}

#[test]
fn maintenance_refuses_missing_home_unsafe_sidecars_and_incompatible_versions()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let missing_dir = root.path().join("empty-home");
    let empty_home = HomeStore::create(&missing_dir)?;

    // Maintenance on a home without formation.sqlite3 returns HomeNotFound and creates no file.
    for err in [
        empty_home
            .wal_file_bytes()
            .err()
            .ok_or("wal_file_bytes must fail without db")?,
        empty_home
            .maintain_wal_passive(CONTENTION_WAIT)
            .err()
            .ok_or("maintain_wal_passive must fail without db")?,
        empty_home
            .reclaim_idle_wal(0, CONTENTION_WAIT)
            .err()
            .ok_or("reclaim_idle_wal must fail without db")?,
    ] {
        assert_eq!(err.kind(), Kind::NotFound);
        assert_eq!(err.code(), "home_not_found");
    }
    assert!(!empty_home.db_path().exists());

    // Seed a real home database.
    let home_dir = root.path().join("real-home");
    let home = HomeStore::create(&home_dir)?;
    let _ = seed_group(&home, "g-check", "attempt-check", "chk", 1_000)?;
    let (wal_path, _) = wal_sidecar_paths(&home);

    // Loose permissions on -wal are refused without mutating or removing the sidecar.
    std::fs::set_permissions(&wal_path, std::fs::Permissions::from_mode(0o644))?;
    assert_eq!(
        home.wal_file_bytes()
            .err()
            .ok_or("0644 -wal must be refused")?
            .kind(),
        Kind::Refused
    );
    assert_eq!(
        home.maintain_wal_passive(CONTENTION_WAIT)
            .err()
            .ok_or("maintain_wal_passive must refuse 0644 -wal")?
            .kind(),
        Kind::Refused
    );
    assert_eq!(
        home.reclaim_idle_wal(0, CONTENTION_WAIT)
            .err()
            .ok_or("reclaim_idle_wal must refuse 0644 -wal")?
            .kind(),
        Kind::Refused
    );
    assert!(wal_path.exists());
    std::fs::set_permissions(&wal_path, std::fs::Permissions::from_mode(0o600))?;

    // Symlinked -wal is refused cleanly.
    let symlink_dir = root.path().join("symlink-wal-home");
    let symlink_home = HomeStore::create(&symlink_dir)?;
    let _ = seed_group(&symlink_home, "g-link", "attempt-link", "lnk", 1_000)?;
    let (link_wal, _) = wal_sidecar_paths(&symlink_home);
    let decoy = root.path().join("decoy.wal");
    std::fs::write(&decoy, b"decoy")?;
    std::fs::remove_file(&link_wal)?;
    symlink(&decoy, &link_wal)?;
    assert_eq!(
        symlink_home
            .wal_file_bytes()
            .err()
            .ok_or("symlinked -wal must be refused")?
            .kind(),
        Kind::Refused
    );
    assert_eq!(
        symlink_home
            .reclaim_idle_wal(0, CONTENTION_WAIT)
            .err()
            .ok_or("reclaim_idle_wal must refuse symlinked -wal")?
            .kind(),
        Kind::Refused
    );

    // Unsupported home_store.format_version = 99 refuses maintenance cleanly.
    let conn = Connection::open(home.db_path())?;
    conn.execute(
        "UPDATE home_store SET format_version = 99 WHERE singleton = 1",
        [],
    )?;
    drop(conn);
    assert_eq!(
        home.maintain_wal_passive(CONTENTION_WAIT)
            .err()
            .ok_or("unsupported format_version must fail passive maintenance")?
            .kind(),
        Kind::Incompatible
    );
    assert_eq!(
        home.reclaim_idle_wal(0, CONTENTION_WAIT)
            .err()
            .ok_or("unsupported format_version must fail idle truncate")?
            .kind(),
        Kind::Incompatible
    );

    // Restore format_version and test future PRAGMA user_version = 99.
    let conn = Connection::open(home.db_path())?;
    conn.execute(
        "UPDATE home_store SET format_version = ?1 WHERE singleton = 1",
        [HOME_FORMAT_VERSION],
    )?;
    conn.execute_batch("PRAGMA user_version = 99;")?;
    drop(conn);
    assert_eq!(
        home.maintain_wal_passive(CONTENTION_WAIT)
            .err()
            .ok_or("future user_version must fail passive maintenance")?
            .kind(),
        Kind::Incompatible
    );
    assert_eq!(
        home.reclaim_idle_wal(u64::MAX, CONTENTION_WAIT)
            .err()
            .ok_or("future user_version must fail idle truncate even below threshold")?
            .kind(),
        Kind::Incompatible
    );
    Ok(())
}
