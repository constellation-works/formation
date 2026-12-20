// Deterministic fault-injection unit tests justified under STD-04 R23: ENOSPC (StorageFull),
// crash-after-publish-before-commit and read-back corruption cannot be triggered reliably from the
// public boundary without generating synthetic disk pressure or mutating process-wide storage.

use cw_base::Kind;
use cw_fs::Cap;
use std::cell::Cell;
use std::io;
use std::path::PathBuf;

use crate::contract::{
    ArtifactAccess, ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactStatus,
    ArtifactVisibility, GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, OpenGroup,
    OpeningAttempt, SaveArtifact, SaveArtifactOutcome, SessionId,
};
use crate::error::Failure;
use crate::repository::artifact::{
    PublishHooks, default_publish_file, default_read_back, save, save_with_hooks, verify,
};
use crate::store::HomeStore;

fn open_test_group(
    home: &HomeStore,
    id: &str,
    seat: &str,
    session: &SessionId,
) -> Result<GroupId, Box<dyn std::error::Error>> {
    let group_id = GroupId::try_new(id)?;
    let attempt = OpeningAttempt::try_new(format!("att-{id}"))?;
    let _ = home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&group_id),
        title: Some("artifact test"),
        actor: Some(seat),
        reason: "test",
        at: 100,
        affected_ids: &[],
        evidence_refs: &[],
    })?;
    home.write_group(&group_id, |tx| {
        tx.seats().bind_at(seat, Some(session), 100)?;
        Ok(())
    })?;
    Ok(group_id)
}

#[test]
fn full_disk_enospc_leaves_no_false_readiness_preserves_original_and_recovers_on_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let session = SessionId::try_new("sess-enospc")?;
    let group_id = open_test_group(&home, "g-enospc", "orbit-sgt-1", &session)?;
    let source_path = root.path().join("verification.log");
    cw_fs::write_atomic(&source_path, b"verified pass\n")?;
    let op = ArtifactOperationId::try_new("op-enospc-1")?;
    let request = SaveArtifact {
        group_id: &group_id,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &source_path,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 1,
            session_id: Some(&session),
        },
        visibility: ArtifactVisibility::Handoff,
        task_ref: Some("task-1"),
        group_revision: Some(1),
        at: 110,
    };

    // Inject deterministic StorageFull (ENOSPC) during file publication.
    let full_disk_hooks = PublishHooks {
        publish_file: &|dest, _| {
            Err(Failure::ArtifactFile {
                action: "publish",
                path: dest.to_path_buf(),
                source: Box::new(cw_fs::Error::Io {
                    action: "write",
                    path: dest.to_path_buf(),
                    source: io::Error::from(io::ErrorKind::StorageFull),
                }),
            }
            .into())
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(&home, &request, &full_disk_hooks)
        .err()
        .ok_or("full disk must fail")?;
    assert_eq!(err.kind(), Kind::Io);

    // Original source file must remain intact and DB must record failed (not ready).
    assert_eq!(
        cw_fs::read(&source_path, Cap::bytes(1024))?,
        b"verified pass\n"
    );
    let snap = home.read()?;
    let failed = snap
        .group(&group_id)?
        .artifacts()
        .get_by_operation(&op)?
        .ok_or("failed intent must be recorded")?;
    assert_eq!(failed.status, ArtifactStatus::Failed);
    assert!(failed.published_at.is_none());
    assert!(failed.last_error.is_some());
    assert!(snap.group(&group_id)?.artifacts().list_ready()?.is_empty());
    drop(snap);

    // Verification must refuse a non-ready artifact.
    let verify_err = verify(
        &home,
        &group_id,
        &failed.artifact_id,
        ArtifactAccess::Operator,
    )
    .err()
    .ok_or("non-ready artifact must fail verification")?;
    assert_eq!(verify_err.kind(), Kind::Refused);

    // Retry after space is freed reconciles the same artifact_id to Ready.
    let outcome = save(&home, &request)?;
    let SaveArtifactOutcome::Reconciled(ready) = outcome else {
        return Err("retry of failed intent must reconcile".into());
    };
    assert_eq!(ready.artifact_id, failed.artifact_id);
    assert_eq!(ready.status, ArtifactStatus::Ready);
    assert_eq!(ready.published_at, Some(110));
    assert_eq!(
        cw_fs::read(&source_path, Cap::bytes(1024))?,
        b"verified pass\n"
    );
    Ok(())
}

#[test]
fn interruption_after_publish_before_commit_reconciles_without_overwrite_or_false_readiness()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let session = SessionId::try_new("sess-crash")?;
    let group_id = open_test_group(&home, "g-crash", "orbit-sgt-1", &session)?;
    let source_path = root.path().join("review.log");
    cw_fs::write_atomic(&source_path, b"review ok\n")?;
    let op = ArtifactOperationId::try_new("op-crash-1")?;
    let request = SaveArtifact {
        group_id: &group_id,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &source_path,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 1,
            session_id: Some(&session),
        },
        visibility: ArtifactVisibility::GroupPrivate,
        task_ref: None,
        group_revision: None,
        at: 200,
    };

    // Simulate interruption right after atomic publish, before Tx 2 marks Ready.
    let published_id = Cell::new(false);
    let crash_hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &default_read_back,
        after_publish_before_commit: &|_| {
            published_id.set(true);
            Err(Failure::ArtifactFile {
                action: "commit",
                path: PathBuf::from("interrupted"),
                source: Box::new(cw_fs::Error::Io {
                    action: "commit",
                    path: PathBuf::from("interrupted"),
                    source: io::Error::from(io::ErrorKind::Interrupted),
                }),
            }
            .into())
        },
    };
    let err = save_with_hooks(&home, &request, &crash_hooks)
        .err()
        .ok_or("interrupted commit must fail")?;
    assert!(published_id.get());
    assert_eq!(err.kind(), Kind::Io);

    // Still not ready, file exists on disk, original untouched.
    let snap = home.read()?;
    let interrupted = snap
        .group(&group_id)?
        .artifacts()
        .get_by_operation(&op)?
        .ok_or("interrupted intent must exist")?;
    assert_eq!(interrupted.status, ArtifactStatus::Failed);
    assert!(snap.group(&group_id)?.artifacts().list_ready()?.is_empty());
    drop(snap);

    // Retry reconciles the already-published file without rewriting it and marks Ready.
    let outcome = save(&home, &request)?;
    let SaveArtifactOutcome::Reconciled(ready) = outcome else {
        return Err("retry after interrupted commit must reconcile".into());
    };
    assert_eq!(ready.artifact_id, interrupted.artifact_id);
    assert_eq!(ready.status, ArtifactStatus::Ready);
    let verified = verify(
        &home,
        &group_id,
        &ready.artifact_id,
        ArtifactAccess::Operator,
    )?;
    assert_eq!(verified.verified_byte_size, Some(10));
    Ok(())
}

#[test]
fn corrupt_read_back_during_save_never_marks_ready_or_deletes_original()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let session = SessionId::try_new("sess-corrupt")?;
    let group_id = open_test_group(&home, "g-corrupt", "orbit-sgt-1", &session)?;
    let source_path = root.path().join("check.log");
    cw_fs::write_atomic(&source_path, b"expected bytes\n")?;
    let op = ArtifactOperationId::try_new("op-corrupt-1")?;
    let request = SaveArtifact {
        group_id: &group_id,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &source_path,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 1,
            session_id: Some(&session),
        },
        visibility: ArtifactVisibility::GroupPrivate,
        task_ref: None,
        group_revision: None,
        at: 300,
    };

    let corrupt_hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &|_, _| Ok(b"corrupted bytes\n".to_vec()),
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(&home, &request, &corrupt_hooks)
        .err()
        .ok_or("corrupt read-back must fail")?;
    assert_eq!(err.kind(), Kind::Corrupt);

    // Original remains untouched; DB records Failed, never Ready.
    assert_eq!(
        cw_fs::read(&source_path, Cap::bytes(1024))?,
        b"expected bytes\n"
    );
    let snap = home.read()?;
    let row = snap
        .group(&group_id)?
        .artifacts()
        .get_by_operation(&op)?
        .ok_or("failed intent must be recorded")?;
    assert_eq!(row.status, ArtifactStatus::Failed);
    assert!(row.published_at.is_none());
    assert!(snap.group(&group_id)?.artifacts().list_ready()?.is_empty());
    Ok(())
}
