// Deterministic fault-injection unit tests justified under STD-04 R23: ENOSPC (StorageFull),
// crash-after-publish-before-commit and read-back corruption cannot be triggered reliably from the
// public boundary without generating synthetic disk pressure or mutating process-wide storage.

use cw_base::Kind;
use cw_fs::Cap;
use std::cell::Cell;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crate::contract::{
    ArtifactAccess, ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactStatus,
    ArtifactVisibility, GROUP_FORMAT_VERSION, GroupId, GroupIdentityRequest, OpenGroup,
    OpeningAttempt, SaveArtifact, SaveArtifactOutcome, SessionId,
};
use crate::error::Failure;
use crate::repository::artifact::{
    PublishHooks, artifact_file_path, default_publish_file, default_read_back, save,
    save_with_hooks, verify,
};
use crate::store::HomeStore;

/// One group, one seat and one source file shared by the concurrent-save regression tests.
struct ConcurrentFixture {
    _root: cw_testkit::TempRoot,
    home: HomeStore,
    session: SessionId,
    group_id: GroupId,
    operation_id: ArtifactOperationId,
    source_path: PathBuf,
}

impl ConcurrentFixture {
    fn request(&self) -> SaveArtifact<'_> {
        SaveArtifact {
            group_id: &self.group_id,
            operation_id: &self.operation_id,
            source: ArtifactSource::File {
                path: &self.source_path,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&self.session),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 400,
        }
    }

    fn only_artifact(&self) -> Result<crate::contract::ArtifactRecord, Box<dyn std::error::Error>> {
        let snap = self.home.read()?;
        let records = snap.group(&self.group_id)?.artifacts().list()?;
        let [record] = <[_; 1]>::try_from(records).map_err(|_| "exactly one artifact expected")?;
        Ok(record)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "unit test inspects the published file's mode without following links"
    )]
    fn assert_ready_with_private_file(&self) -> Result<(), Box<dyn std::error::Error>> {
        let record = self.only_artifact()?;
        assert_eq!(record.status, ArtifactStatus::Ready);
        assert!(record.last_error.is_none());
        let path = artifact_file_path(
            self.home.root(),
            &record.group_id,
            &record.artifact_id,
            &record.file_name,
        );
        assert_eq!(
            std::fs::symlink_metadata(&path)?.permissions().mode() & 0o777,
            0o400
        );
        verify(
            self.home.db(),
            &record.group_id,
            &record.artifact_id,
            ArtifactAccess::Operator,
        )?;
        Ok(())
    }

    fn dest_path(&self) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let record = self.only_artifact()?;
        Ok(artifact_file_path(
            self.home.root(),
            &record.group_id,
            &record.artifact_id,
            &record.file_name,
        ))
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "unit test inspects the destination file's mode without following links"
    )]
    fn dest_mode(&self) -> Result<u32, Box<dyn std::error::Error>> {
        Ok(std::fs::symlink_metadata(self.dest_path()?)?
            .permissions()
            .mode()
            & 0o777)
    }
}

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
    let err = save_with_hooks(home.db(), &request, &full_disk_hooks)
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
        home.db(),
        &group_id,
        &failed.artifact_id,
        ArtifactAccess::Operator,
    )
    .err()
    .ok_or("non-ready artifact must fail verification")?;
    assert_eq!(verify_err.kind(), Kind::Refused);

    // Retry after space is freed reconciles the same artifact_id to Ready.
    let outcome = save(home.db(), &request)?;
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
    let err = save_with_hooks(home.db(), &request, &crash_hooks)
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
    let outcome = save(home.db(), &request)?;
    let SaveArtifactOutcome::Reconciled(ready) = outcome else {
        return Err("retry after interrupted commit must reconcile".into());
    };
    assert_eq!(ready.artifact_id, interrupted.artifact_id);
    assert_eq!(ready.status, ArtifactStatus::Ready);
    let verified = verify(
        home.db(),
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
    let err = save_with_hooks(home.db(), &request, &corrupt_hooks)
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

fn concurrent_fixture(tag: &str) -> Result<ConcurrentFixture, Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let session = SessionId::try_new(format!("sess-{tag}"))?;
    let group_id = open_test_group(&home, &format!("g-{tag}"), "orbit-sgt-1", &session)?;
    let source_path = root.path().join("shared.log");
    cw_fs::write_atomic(&source_path, b"same bytes\n")?;
    let operation_id = ArtifactOperationId::try_new(format!("op-{tag}"))?;
    Ok(ConcurrentFixture {
        _root: root,
        home,
        session,
        group_id,
        operation_id,
        source_path,
    })
}

#[test]
fn publish_race_lost_to_identical_peer_adopts_the_peer_file_without_failing_the_intent()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("pub-race")?;
    let request = fixture.request();

    // The peer wins the exclusive create between this caller's inspect and its own create.
    let hooks = PublishHooks {
        publish_file: &|dest, bytes| {
            default_publish_file(dest, bytes)?;
            default_publish_file(dest, bytes)
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let outcome = save_with_hooks(fixture.home.db(), &request, &hooks)?;
    let (SaveArtifactOutcome::Created(record) | SaveArtifactOutcome::Reconciled(record)) = outcome;
    assert_eq!(record.status, ArtifactStatus::Ready);
    fixture.assert_ready_with_private_file()?;
    assert_eq!(fixture.only_artifact()?.artifact_id, record.artifact_id);
    Ok(())
}

#[test]
fn publish_race_lost_to_a_different_peer_file_still_refuses_and_records_failure()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("pub-foreign")?;
    let request = fixture.request();

    let hooks = PublishHooks {
        publish_file: &|dest, _| {
            default_publish_file(dest, b"foreign bytes\n")?;
            default_publish_file(dest, b"foreign bytes\n")
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(fixture.home.db(), &request, &hooks)
        .err()
        .ok_or("mismatching destination must be refused")?;
    assert_eq!(err.kind(), Kind::Refused);
    assert_eq!(fixture.only_artifact()?.status, ArtifactStatus::Failed);
    Ok(())
}

#[test]
fn publish_race_lost_to_a_0o600_foreign_file_refuses_without_narrowing_its_mode()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("pub-race-mode")?;
    let request = fixture.request();

    // The peer wins the exclusive create with a writable foreign file: the
    // refusal must not narrow that file to read-only before verifying it.
    let hooks = PublishHooks {
        publish_file: &|dest, _| {
            crate::repository::scaffold::write(dest, b"foreign bytes\n", 0o600)?;
            default_publish_file(dest, b"foreign bytes\n")
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(fixture.home.db(), &request, &hooks)
        .err()
        .ok_or("mismatching destination must be refused")?;
    assert_eq!(err.kind(), Kind::Refused);
    assert_eq!(fixture.only_artifact()?.status, ArtifactStatus::Failed);
    assert_eq!(fixture.dest_mode()?, 0o600);
    Ok(())
}

#[test]
fn publish_race_lost_to_an_identical_0o600_peer_file_narrows_it_to_0o400_after_verification()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("pub-race-match-mode")?;
    let request = fixture.request();

    // The peer wins with the identical bytes still writable: adoption is
    // verified first, then the file becomes read-only before ready.
    let hooks = PublishHooks {
        publish_file: &|dest, bytes| {
            crate::repository::scaffold::write(dest, bytes, 0o600)?;
            default_publish_file(dest, bytes)
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let outcome = save_with_hooks(fixture.home.db(), &request, &hooks)?;
    let (SaveArtifactOutcome::Created(record) | SaveArtifactOutcome::Reconciled(record)) = outcome;
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert_eq!(fixture.dest_mode()?, 0o400);
    fixture.assert_ready_with_private_file()?;
    Ok(())
}

/// Fail the first publish without writing any file, leaving a failed intent
/// whose destination the test can then occupy before a retry.
fn fail_first_publish(fixture: &ConcurrentFixture) -> Result<(), Box<dyn std::error::Error>> {
    let owned_request = fixture.request();
    let hooks = PublishHooks {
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
    let err = save_with_hooks(fixture.home.db(), &owned_request, &hooks)
        .err()
        .ok_or("full disk must fail")?;
    assert_eq!(err.kind(), Kind::Io);
    assert_eq!(fixture.only_artifact()?.status, ArtifactStatus::Failed);
    Ok(())
}

#[test]
fn preexisting_0o600_foreign_file_refuses_without_narrowing_its_mode_on_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("preexist-mode")?;
    fail_first_publish(&fixture)?;

    let dest = fixture.dest_path()?;
    crate::repository::scaffold::write(&dest, b"foreign bytes\n", 0o600)
        .map_err(|err| err.to_string())?;
    assert_eq!(fixture.dest_mode()?, 0o600);

    let request = fixture.request();
    let err = save(fixture.home.db(), &request)
        .err()
        .ok_or("mismatching destination must be refused")?;
    assert_eq!(err.kind(), Kind::Corrupt);
    assert_eq!(fixture.only_artifact()?.status, ArtifactStatus::Failed);
    assert_eq!(fixture.dest_mode()?, 0o600);
    Ok(())
}

#[test]
fn preexisting_identical_0o600_file_is_adopted_and_narrowed_to_0o400_on_retry()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("preexist-match-mode")?;
    fail_first_publish(&fixture)?;

    let dest = fixture.dest_path()?;
    crate::repository::scaffold::write(&dest, b"same bytes\n", 0o600)
        .map_err(|err| err.to_string())?;
    assert_eq!(fixture.dest_mode()?, 0o600);

    let request = fixture.request();
    let outcome = save(fixture.home.db(), &request)?;
    let SaveArtifactOutcome::Reconciled(record) = outcome else {
        return Err("retry adopting the identical file must reconcile".into());
    };
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert_eq!(fixture.dest_mode()?, 0o400);
    fixture.assert_ready_with_private_file()?;
    Ok(())
}

#[test]
fn non_conflict_publish_error_after_writing_matching_dest_propagates_and_stays_failed()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("nonconflict")?;
    let request = fixture.request();

    // Simulate a directory-fsync failure after the bytes reached dest_path: the
    // file exists with matching bytes, but publish_file reports a non-conflict
    // error that must propagate instead of being adopted as a peer publish.
    let hooks = PublishHooks {
        publish_file: &|dest, bytes| {
            default_publish_file(dest, bytes)?;
            Err(Failure::ArtifactFile {
                action: "publish",
                path: dest.to_path_buf(),
                source: Box::new(cw_fs::Error::Io {
                    action: "sync_parent",
                    path: dest.to_path_buf(),
                    source: io::Error::from(io::ErrorKind::StorageFull),
                }),
            }
            .into())
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(fixture.home.db(), &request, &hooks)
        .err()
        .ok_or("non-conflict publish error must propagate")?;
    assert_eq!(err.code(), "artifact_file");
    assert_eq!(err.kind(), Kind::Io);
    let record = fixture.only_artifact()?;
    assert_eq!(record.status, ArtifactStatus::Failed);
    assert!(record.published_at.is_none());
    Ok(())
}

#[test]
fn non_conflict_publish_error_after_writing_foreign_dest_propagates_the_original_error()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("nonconflict-foreign")?;
    let request = fixture.request();

    let hooks = PublishHooks {
        publish_file: &|dest, _| {
            default_publish_file(dest, b"foreign bytes\n")?;
            Err(Failure::ArtifactFile {
                action: "publish",
                path: dest.to_path_buf(),
                source: Box::new(cw_fs::Error::Io {
                    action: "sync_parent",
                    path: dest.to_path_buf(),
                    source: io::Error::from(io::ErrorKind::StorageFull),
                }),
            }
            .into())
        },
        read_back: &default_read_back,
        after_publish_before_commit: &|_| Ok(()),
    };
    let err = save_with_hooks(fixture.home.db(), &request, &hooks)
        .err()
        .ok_or("non-conflict publish error must propagate")?;
    assert_eq!(err.code(), "artifact_file");
    assert_eq!(err.kind(), Kind::Io);
    assert_eq!(fixture.only_artifact()?.status, ArtifactStatus::Failed);
    Ok(())
}

#[test]
fn commit_race_lost_to_identical_peer_reconciles_the_ready_record()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("commit-race")?;
    let request = fixture.request();

    // A peer sharing the pending intent publishes, verifies and commits before this caller's
    // commit transaction runs.
    let peer_outcome = Cell::new(None);
    let hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &default_read_back,
        after_publish_before_commit: &|_| {
            peer_outcome.set(Some(save(fixture.home.db(), &request)?));
            Ok(())
        },
    };
    let outcome = save_with_hooks(fixture.home.db(), &request, &hooks)?;
    let SaveArtifactOutcome::Reconciled(record) = outcome else {
        return Err("a caller that lost the commit race must reconcile".into());
    };
    let Some(SaveArtifactOutcome::Reconciled(peer)) = peer_outcome.take() else {
        return Err("the peer sharing a pending intent must reconcile".into());
    };
    assert_eq!(record.artifact_id, peer.artifact_id);
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert_eq!(record.published_at, Some(400));
    fixture.assert_ready_with_private_file()?;
    Ok(())
}

#[test]
fn commit_after_a_peer_failed_the_shared_intent_makes_the_verified_file_ready()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = concurrent_fixture("poisoned")?;
    let request = fixture.request();

    let hooks = PublishHooks {
        publish_file: &default_publish_file,
        read_back: &default_read_back,
        after_publish_before_commit: &|_| {
            fixture.home.write(|tx| {
                tx.conn
                    .execute(
                        "UPDATE group_artifact SET status = 'failed', last_error = 'peer'
                          WHERE status = 'pending'",
                        [],
                    )
                    .map_err(crate::error::sql)?;
                Ok(())
            })?;
            Ok(())
        },
    };
    let outcome = save_with_hooks(fixture.home.db(), &request, &hooks)?;
    assert!(matches!(outcome, SaveArtifactOutcome::Created(_)));
    fixture.assert_ready_with_private_file()?;
    Ok(())
}
