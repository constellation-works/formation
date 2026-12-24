//! Exercise durable verification artifact persistence, privacy, authorization, recovery,
//! historical import provenance and manifest-backed home backup/restore at the public store
//! boundary.

#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "integration tests construct isolated source fixtures and simulate tampering; \
              production code uses cw_fs"
)]

use cw_base::{Error, Kind};
use cw_sqlite::rusqlite::Connection;
use formation_store::contract::{
    ARTIFACT_BACKUP_MANIFEST_VERSION, ArtifactAccess, ArtifactAttribution, ArtifactAuthorRequest,
    ArtifactFileName, ArtifactId, ArtifactOperationId, ArtifactRecord, ArtifactSource,
    ArtifactStatus, ArtifactVisibility, CloseGroup, DEFAULT_MAX_ARTIFACT_BYTES,
    GROUP_FORMAT_VERSION, GroupCloseKind, GroupId, GroupIdentityRequest, HOME_DB_FILENAME,
    HOME_FORMAT_VERSION, OpenGroup, OpeningAttempt, SaveArtifact, SaveArtifactOutcome,
};
use formation_store::{HomeStore, SessionId};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

struct ArtifactAuthCase<'a> {
    label: &'static str,
    seat_id: &'static str,
    generation: u64,
    session_id: Option<&'a SessionId>,
    code: &'static str,
    message: &'static str,
}

fn open_group(
    home: &HomeStore,
    id: &str,
    actor: &str,
    at: i64,
) -> Result<GroupId, Box<dyn std::error::Error>> {
    let group_id = GroupId::try_new(id)?;
    let attempt = OpeningAttempt::try_new(format!("att-{id}"))?;
    let _ = home.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Scribe(&group_id),
        title: Some("artifact test group"),
        actor: Some(actor),
        reason: "open test group",
        at,
        affected_ids: &[],
        evidence_refs: &[],
    })?;
    Ok(group_id)
}

fn mode_bits(path: &Path) -> Result<u32, Box<dyn std::error::Error>> {
    Ok(std::fs::symlink_metadata(path)?.permissions().mode() & 0o777)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dst)?;
    std::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o700))?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&from)?;
        if meta.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            let bytes = std::fs::read(&from)?;
            std::fs::write(&to, bytes)?;
            std::fs::set_permissions(
                &to,
                std::fs::Permissions::from_mode(meta.permissions().mode() & 0o777),
            )?;
        }
    }
    Ok(())
}

fn expect_auth_refusal(label: &str, path: &str, error: &Error, code: &str, message: &str) {
    assert_eq!(error.code(), code, "{label} {path}");
    let text = error.to_string();
    assert!(
        text.contains(message),
        "{label} {path}: expected {message:?} in {text:?}"
    );
}

#[test]
fn first_save_lazily_creates_private_artifact_tree_only_and_copies_immutably()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-23", "0-colonel", 100)?;
    let sess_1 = SessionId::try_new("sess-sgt-gen1")?;
    let sess_2 = SessionId::try_new("sess-sgt-gen2")?;

    // Join and replace a seat before saving evidence: no group folder may exist yet.
    home.write_group(&g1, |tx| {
        let first = tx.seats().bind_at("orbit-sgt-1", Some(&sess_1), 101)?;
        assert_eq!(first.seat.generation, 1);
        let second = tx.seats().bind_at("orbit-sgt-1", Some(&sess_2), 102)?;
        assert_eq!(second.seat.generation, 2);
        tx.messages()
            .insert("0-colonel", "orbit-sgt-1", "m-1", "verify build", 103)?;
        Ok(())
    })?;
    assert!(!home_dir.join("groups").exists());
    assert!(!home_dir.join("seats").exists());
    assert!(!home_dir.join("rooms").exists());
    assert!(!home_dir.join("sessions").exists());

    // Source file is an ordinary workspace regular file (0644).
    let work_dir = root.path().join("workspace");
    std::fs::create_dir(&work_dir)?;
    let source = work_dir.join("verification.log");
    let payload = b"cargo test: 42 passed, 0 failed\n";
    std::fs::write(&source, payload)?;
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o644))?;

    let op = ArtifactOperationId::try_new("op-save-1")?;
    let request = SaveArtifact {
        group_id: &g1,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &source,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 2,
            session_id: Some(&sess_2),
        },
        visibility: ArtifactVisibility::Handoff,
        task_ref: Some("task-verification"),
        group_revision: Some(1),
        at: 110,
    };

    let outcome = home.save_artifact(&request)?;
    let SaveArtifactOutcome::Created(record) = outcome else {
        return Err("first save must return Created".into());
    };
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert_eq!(record.group_id, g1);
    assert_eq!(record.file_name.as_str(), "verification.log");
    assert_eq!(record.original_name, "verification.log");
    assert_eq!(record.author(), Some("orbit-sgt-1"));
    assert_eq!(
        record.attribution,
        ArtifactAttribution::VerifiedSeat {
            seat_id: "orbit-sgt-1".to_owned(),
            occupant_generation: 2,
            session_id: Some(sess_2.clone()),
        }
    );
    assert_eq!(record.visibility, ArtifactVisibility::Handoff);
    assert_eq!(record.byte_size, Some(u64::try_from(payload.len())?));
    assert_eq!(record.sha256.as_deref().map(str::len), Some(64));
    assert_eq!(record.task_ref.as_deref(), Some("task-verification"));
    assert_eq!(record.group_revision, Some(1));
    assert_eq!(record.created_at, 110);
    assert_eq!(record.published_at, Some(110));

    // Only groups/g-23/artifacts/<artifact-id>/verification.log was created.
    let stored_path = home.artifact_path(&g1, &record.artifact_id, &record.file_name);
    assert!(stored_path.is_file());
    assert_eq!(std::fs::read(&stored_path)?, payload);
    assert_eq!(mode_bits(&home_dir.join("groups"))?, 0o700);
    assert_eq!(mode_bits(&home_dir.join("groups/g-23"))?, 0o700);
    assert_eq!(mode_bits(&home_dir.join("groups/g-23/artifacts"))?, 0o700);
    let art_dir = stored_path.parent().ok_or("artifact dir missing")?;
    assert_eq!(mode_bits(art_dir)?, 0o700);
    assert_eq!(mode_bits(&stored_path)?, 0o400);

    // Direct writes to the immutable 0400 copy are refused by the OS.
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&stored_path)
            .is_err()
    );

    // Group directory contains only `artifacts` (no `seats`, no `rooms`).
    let group_entries: Vec<String> = std::fs::read_dir(home_dir.join("groups/g-23"))?
        .map(|entry| entry.map(|item| item.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_, _>>()?;
    assert_eq!(group_entries, vec!["artifacts"]);
    assert!(!home_dir.join("seats").exists());
    assert!(!home_dir.join("rooms").exists());

    // Original source file remains intact.
    assert_eq!(std::fs::read(&source)?, payload);

    // Bytes are stored outside SQLite (group_artifact stores metadata only).
    let conn = Connection::open(home_dir.join(HOME_DB_FILENAME))?;
    let mut cols = conn.prepare("PRAGMA table_info(group_artifact)")?;
    let col_names: Vec<String> = cols
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<_, _>>()?;
    assert!(
        !col_names
            .iter()
            .any(|name| name == "bytes" || name == "content" || name == "blob")
    );

    // Idempotent retry reconciles without duplicating rows or overwriting.
    let retry = home.save_artifact(&request)?;
    let SaveArtifactOutcome::Reconciled(reconciled) = retry else {
        return Err("matching retry must return Reconciled".into());
    };
    assert_eq!(reconciled.artifact_id, record.artifact_id);
    assert_eq!(home.read()?.group(&g1)?.artifacts().list()?.len(), 1);

    // Reusing the same operation_id for different bytes or visibility is refused as a conflict.
    let other_source = work_dir.join("other.log");
    std::fs::write(&other_source, b"different bytes\n")?;
    let conflict = home
        .save_artifact(&SaveArtifact {
            source: ArtifactSource::File {
                path: &other_source,
                file_name: Some(&record.file_name),
                max_bytes: None,
            },
            ..request
        })
        .err()
        .ok_or("conflicting operation_id reuse must fail")?;
    assert_eq!(conflict.kind(), Kind::Refused);
    assert_eq!(std::fs::read(&stored_path)?, payload);
    Ok(())
}

#[test]
fn rejects_unsafe_names_traversal_symlinks_special_files_and_non_private_dirs()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-safety", "0-colonel", 100)?;
    let sess = SessionId::try_new("sess-safety")?;
    home.write_group(&g1, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&sess), 100)?;
        Ok(())
    })?;

    // Table of unsafe ArtifactFileName inputs.
    let oversized = "a".repeat(129);
    for unsafe_name in [
        "",
        ".",
        "..",
        ".hidden",
        ".DS_Store",
        "-rf.log",
        "a/b.log",
        "a\\b.log",
        "foo..bar.log",
        "trailing.",
        "with space.log",
        "nul\0byte.log",
        "ctrl\nchar.log",
        oversized.as_str(),
    ] {
        assert!(
            ArtifactFileName::try_new(unsafe_name).is_err(),
            "unsafe name must be rejected: {unsafe_name:?}"
        );
    }

    let fixtures = root.path().join("fixtures");
    std::fs::create_dir(&fixtures)?;
    let real_file = fixtures.join("good.log");
    std::fs::write(&real_file, b"ok\n")?;

    // Unsafe source filename (leading dot / space) without explicit safe file_name.
    let dot_file = fixtures.join(".secret");
    std::fs::write(&dot_file, b"nope\n")?;
    let op_dot = ArtifactOperationId::try_new("op-dot")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_dot,
            source: ArtifactSource::File {
                path: &dot_file,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("unsafe dotfile name must fail")?;
    assert_eq!(err.kind(), Kind::Usage);

    // Parent traversal in source path.
    let traversal = fixtures.join("..").join("fixtures").join("good.log");
    let op_trav = ArtifactOperationId::try_new("op-trav")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_trav,
            source: ArtifactSource::File {
                path: &traversal,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("source traversal must fail")?;
    assert_eq!(err.kind(), Kind::Usage);

    // Symlink to a regular file is refused.
    let file_link = fixtures.join("link.log");
    std::os::unix::fs::symlink(&real_file, &file_link)?;
    let op_link = ArtifactOperationId::try_new("op-link")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_link,
            source: ArtifactSource::File {
                path: &file_link,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("symlink source must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // Symlinked parent directory is refused.
    let dir_link = root.path().join("linked-fixtures");
    std::os::unix::fs::symlink(&fixtures, &dir_link)?;
    let op_dir_link = ArtifactOperationId::try_new("op-dir-link")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_dir_link,
            source: ArtifactSource::File {
                path: &dir_link.join("good.log"),
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("symlinked parent directory must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // Directory as source is refused.
    let op_dir = ArtifactOperationId::try_new("op-dir")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_dir,
            source: ArtifactSource::File {
                path: &fixtures,
                file_name: Some(&ArtifactFileName::try_new("dir.log")?),
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("directory source must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // Special file (FIFO) is refused without blocking.
    let fifo_path = fixtures.join("pipe.log");
    let fifo_cstr = std::ffi::CString::new(fifo_path.as_os_str().as_encoded_bytes())?;
    let mkfifo_rc = unsafe { libc::mkfifo(fifo_cstr.as_ptr(), 0o600) };
    assert_eq!(mkfifo_rc, 0, "mkfifo failed");
    let op_fifo = ArtifactOperationId::try_new("op-fifo")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_fifo,
            source: ArtifactSource::File {
                path: &fifo_path,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("FIFO source must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // None of the rejected attempts created groups/ or any DB row.
    assert!(!home_dir.join("groups").exists());
    assert!(home.read()?.group(&g1)?.artifacts().list()?.is_empty());

    // A symlink planted at <home>/groups is refused.
    let decoy = root.path().join("decoy");
    std::fs::create_dir(&decoy)?;
    std::fs::set_permissions(&decoy, std::fs::Permissions::from_mode(0o700))?;
    std::os::unix::fs::symlink(&decoy, home_dir.join("groups"))?;
    let op_sym_groups = ArtifactOperationId::try_new("op-sym-groups")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_sym_groups,
            source: ArtifactSource::File {
                path: &real_file,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 111,
        })
        .err()
        .ok_or("symlinked groups dir must fail")?;
    assert_eq!(err.kind(), Kind::Refused);
    assert!(
        home.read()?
            .group(&g1)?
            .artifacts()
            .list_ready()?
            .is_empty()
    );
    Ok(())
}

#[test]
fn binds_author_across_replacement_and_enforces_visibility_and_access_control()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-1", "0-colonel", 100)?;
    let g2 = open_group(&home, "g-2", "0-colonel", 105)?;

    let s1_gen1 = SessionId::try_new("sess-g1-gen1")?;
    let s1_gen2 = SessionId::try_new("sess-g1-gen2")?;
    let s2_colonel = SessionId::try_new("sess-g2-colonel")?;

    home.write_group(&g1, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&s1_gen1), 100)?;
        tx.seats().bind_at("headless-sgt", None, 100)?;
        Ok(())
    })?;
    home.write_group(&g2, |tx| {
        tx.seats().bind_at("0-colonel", Some(&s2_colonel), 106)?;
        Ok(())
    })?;

    let src1 = root.path().join("gen1.log");
    let src2 = root.path().join("gen2.log");
    let src_priv = root.path().join("private.log");
    std::fs::write(&src1, b"gen 1 evidence\n")?;
    std::fs::write(&src2, b"gen 2 evidence\n")?;
    std::fs::write(&src_priv, b"group-private evidence\n")?;

    // Missing session on a session-bound seat is refused.
    let op_bad_nosess = ArtifactOperationId::try_new("op-bad-nosess")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_bad_nosess,
            source: ArtifactSource::File {
                path: &src1,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: None,
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("missing session for session-bound seat must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // Wrong group's session is refused.
    let op_bad_cross = ArtifactOperationId::try_new("op-bad-cross")?;
    let err = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_bad_cross,
            source: ArtifactSource::File {
                path: &src1,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&s2_colonel),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 110,
        })
        .err()
        .ok_or("cross-group session must fail")?;
    assert_eq!(err.kind(), Kind::Refused);

    // Gen 1 saves a Handoff artifact and a GroupPrivate artifact.
    let op_g1_handoff = ArtifactOperationId::try_new("op-g1-handoff")?;
    let art_gen1 = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_g1_handoff,
            source: ArtifactSource::File {
                path: &src1,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&s1_gen1),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: Some("task-gen1"),
            group_revision: Some(1),
            at: 111,
        })?
        .into_record();

    let op_g1_private = ArtifactOperationId::try_new("op-g1-private")?;
    let art_private = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_g1_private,
            source: ArtifactSource::File {
                path: &src_priv,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "headless-sgt",
                occupant_generation: 1,
                session_id: None,
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 112,
        })?
        .into_record();

    // RestrictedReference records opaque ID without writing any local file.
    let op_restricted = ArtifactOperationId::try_new("op-restricted")?;
    let art_restricted = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_restricted,
            source: ArtifactSource::RestrictedReference {
                opaque_ref: "vault://restricted/audit-99",
                file_name: &ArtifactFileName::try_new("audit-99.ref")?,
                original_name: "audit-99.ref",
                byte_size: Some(4096),
                sha256: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&s1_gen1),
            },
            visibility: ArtifactVisibility::RestrictedReference,
            task_ref: None,
            group_revision: None,
            at: 113,
        })?
        .into_record();
    assert!(
        !home
            .artifact_path(&g1, &art_restricted.artifact_id, &art_restricted.file_name)
            .exists()
    );
    let read_restricted = home
        .read_artifact_bytes(&g1, &art_restricted.artifact_id, ArtifactAccess::Operator)
        .err()
        .ok_or("restricted reference must not return local bytes")?;
    assert_eq!(read_restricted.kind(), Kind::Refused);

    // Replace orbit-sgt-1 (gen 1 -> gen 2).
    home.write_group(&g1, |tx| {
        let rebound = tx.seats().bind_at("orbit-sgt-1", Some(&s1_gen2), 120)?;
        assert_eq!(rebound.seat.generation, 2);
        Ok(())
    })?;

    // Displaced occupant (gen 1) can no longer write OR read.
    let op_stale = ArtifactOperationId::try_new("op-stale")?;
    let stale_write = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_stale,
            source: ArtifactSource::File {
                path: &src2,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&s1_gen1),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 121,
        })
        .err()
        .ok_or("stale generation write must fail")?;
    assert_eq!(stale_write.kind(), Kind::Refused);

    let stale_read = home
        .verify_artifact(
            &g1,
            &art_gen1.artifact_id,
            ArtifactAccess::VerifiedSeat {
                group_id: &g1,
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&s1_gen1),
            },
        )
        .err()
        .ok_or("stale generation read must fail")?;
    assert_eq!(stale_read.kind(), Kind::Refused);

    // Gen 2 saves its own artifact; gen 1's attribution remains immutable!
    let op_g1_gen2 = ArtifactOperationId::try_new("op-g1-gen2")?;
    let art_gen2 = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_g1_gen2,
            source: ArtifactSource::File {
                path: &src2,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 2,
                session_id: Some(&s1_gen2),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 122,
        })?
        .into_record();

    let snap = home.read()?;
    let reloaded_gen1 = snap
        .group(&g1)?
        .artifacts()
        .get(&art_gen1.artifact_id)?
        .ok_or("gen 1 artifact missing")?;
    assert_eq!(
        reloaded_gen1.attribution,
        ArtifactAttribution::VerifiedSeat {
            seat_id: "orbit-sgt-1".to_owned(),
            occupant_generation: 1,
            session_id: Some(s1_gen1),
        }
    );
    assert_eq!(
        art_gen2.attribution,
        ArtifactAttribution::VerifiedSeat {
            seat_id: "orbit-sgt-1".to_owned(),
            occupant_generation: 2,
            session_id: Some(s1_gen2),
        }
    );
    drop(snap);

    // Cross-group VerifiedSeat access is refused.
    let cross_direct = home
        .verify_artifact(
            &g1,
            &art_gen1.artifact_id,
            ArtifactAccess::VerifiedSeat {
                group_id: &g2,
                seat_id: "0-colonel",
                occupant_generation: 1,
                session_id: Some(&s2_colonel),
            },
        )
        .err()
        .ok_or("cross-group direct seat access must fail")?;
    assert_eq!(cross_direct.kind(), Kind::Refused);

    // SuccessorGroup can cite and verify Handoff artifacts without copying, but NOT GroupPrivate.
    let successor = ArtifactAccess::SuccessorGroup {
        successor_group_id: &g2,
        seat_id: "0-colonel",
        occupant_generation: 1,
        session_id: Some(&s2_colonel),
    };
    let (cited_rec, cited_bytes) =
        home.read_artifact_bytes(&g1, &art_gen1.artifact_id, successor)?;
    assert_eq!(cited_rec.artifact_id, art_gen1.artifact_id);
    assert_eq!(cited_bytes, b"gen 1 evidence\n");
    assert!(!home_dir.join("groups/g-2").exists());

    let denied_private = home
        .verify_artifact(&g1, &art_private.artifact_id, successor)
        .err()
        .ok_or("successor must not access GroupPrivate artifact")?;
    assert_eq!(denied_private.kind(), Kind::Refused);

    let denied_restricted = home
        .verify_artifact(&g1, &art_restricted.artifact_id, successor)
        .err()
        .ok_or("successor must not access RestrictedReference artifact")?;
    assert_eq!(denied_restricted.kind(), Kind::Refused);

    // Export references carry metadata and opaque ID only, never private file bytes.
    let refs = home.read()?.group(&g1)?.artifacts().export_refs()?;
    assert_eq!(refs.len(), 4);
    let restricted_ref = refs
        .iter()
        .find(|item| item.artifact_id == art_restricted.artifact_id)
        .ok_or("restricted ref missing")?;
    assert_eq!(
        restricted_ref.opaque_ref.as_deref(),
        Some("vault://restricted/audit-99")
    );
    Ok(())
}

#[test]
fn retries_failed_publish_without_false_readiness_or_deleting_original()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-retry", "0-colonel", 100)?;
    let sess = SessionId::try_new("sess-retry")?;
    home.write_group(&g1, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&sess), 100)?;
        Ok(())
    })?;

    // Pre-create private artifacts dir as 0500 (read+exec only) so publishing fails
    // deterministically after Tx 1 records the pending intent.
    let artifacts_dir = home_dir.join("groups/g-retry/artifacts");
    std::fs::create_dir_all(&artifacts_dir)?;
    for dir in [
        home_dir.join("groups"),
        home_dir.join("groups/g-retry"),
        artifacts_dir.clone(),
    ] {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    std::fs::set_permissions(&artifacts_dir, std::fs::Permissions::from_mode(0o500))?;

    let src = root.path().join("build-check.log");
    std::fs::write(&src, b"retryable evidence\n")?;
    let op = ArtifactOperationId::try_new("op-retry-1")?;
    let request = SaveArtifact {
        group_id: &g1,
        operation_id: &op,
        source: ArtifactSource::File {
            path: &src,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "orbit-sgt-1",
            occupant_generation: 1,
            session_id: Some(&sess),
        },
        visibility: ArtifactVisibility::Handoff,
        task_ref: None,
        group_revision: None,
        at: 110,
    };

    let err = home
        .save_artifact(&request)
        .err()
        .ok_or("publish into read-only artifacts dir must fail")?;
    assert_eq!(err.kind(), Kind::Io);

    // Restore 0700 so TempRoot cleanup and retry succeed.
    std::fs::set_permissions(&artifacts_dir, std::fs::Permissions::from_mode(0o700))?;

    // Original source file untouched; DB row is Failed (never Ready).
    assert_eq!(std::fs::read(&src)?, b"retryable evidence\n");
    let snap = home.read()?;
    let failed = snap
        .group(&g1)?
        .artifacts()
        .get_by_operation(&op)?
        .ok_or("failed intent must exist")?;
    assert_eq!(failed.status, ArtifactStatus::Failed);
    assert!(failed.published_at.is_none());
    assert!(snap.group(&g1)?.artifacts().list_ready()?.is_empty());
    drop(snap);

    // Retry reconciles the same artifact_id to Ready and passes verification.
    let outcome = home.save_artifact(&request)?;
    let SaveArtifactOutcome::Reconciled(ready) = outcome else {
        return Err("retry after failure must reconcile".into());
    };
    assert_eq!(ready.artifact_id, failed.artifact_id);
    assert_eq!(ready.status, ArtifactStatus::Ready);
    assert_eq!(std::fs::read(&src)?, b"retryable evidence\n");
    let verified = home.verify_artifact(&g1, &ready.artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(verified.verified_byte_size, Some(19));
    Ok(())
}

#[test]
fn retains_and_verifies_after_source_removal_seat_retirement_group_close_and_restart()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-shift-1", "0-colonel", 100)?;
    let sess = SessionId::try_new("sess-shift-1")?;
    home.write_group(&g1, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&sess), 100)?;
        Ok(())
    })?;

    let scratch = root.path().join("worktree-scratch");
    std::fs::create_dir(&scratch)?;
    let src = scratch.join("ci-pass.log");
    std::fs::write(&src, b"all checks passed\n")?;
    let op = ArtifactOperationId::try_new("op-ci-pass")?;
    let record = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op,
            source: ArtifactSource::File {
                path: &src,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: Some("task-ci"),
            group_revision: Some(1),
            at: 110,
        })?
        .into_record();

    // 1. Delete original source file and scratch worktree.
    std::fs::remove_dir_all(&scratch)?;
    assert!(!src.exists());

    // 2. Retire the originating seat.
    home.write_group(&g1, |tx| {
        let retired = tx.seats().retire("orbit-sgt-1", 1, 120)?;
        assert!(retired.retired_at.is_some());
        Ok(())
    })?;

    // 3. Close the group.
    home.write(|tx| {
        tx.groups().close(
            &g1,
            &CloseGroup {
                expected_revision: 1,
                kind: GroupCloseKind::Verified,
                actor: Some("0-colonel"),
                reason: "shift complete",
                at: 130,
                successors: &[],
                affected_ids: &[],
                evidence_refs: &[record.artifact_id.to_string()],
            },
        )?;
        Ok(())
    })?;

    // 4. Simulate restart by dropping HomeStore and reopening from disk.
    drop(home);
    let reopened = HomeStore::open(&home_dir)?;

    // Late artifact saves into a closed group are refused.
    let late_src = root.path().join("late.log");
    std::fs::write(&late_src, b"too late\n")?;
    let op_late = ArtifactOperationId::try_new("op-late-closed")?;
    let late_err = reopened
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_late,
            source: ArtifactSource::File {
                path: &late_src,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "0-colonel",
                occupant_generation: 1,
                session_id: None,
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: None,
            group_revision: None,
            at: 140,
        })
        .err()
        .ok_or("saving into a closed group must fail")?;
    assert_eq!(late_err.kind(), Kind::Refused);

    // Retained artifact verifies cleanly after restart.
    let verified = reopened.verify_artifact(&g1, &record.artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(verified.record.artifact_id, record.artifact_id);
    assert_eq!(verified.verified_byte_size, Some(18));
    assert_eq!(verified.verified_sha256, record.sha256);

    // Open a successor group and cite the original without copying.
    let g2 = open_group(&reopened, "g-shift-2", "0-colonel", 200)?;
    let sess2 = SessionId::try_new("sess-shift-2")?;
    reopened.write_group(&g2, |tx| {
        tx.seats().bind_at("0-colonel", Some(&sess2), 200)?;
        Ok(())
    })?;
    let successor = ArtifactAccess::SuccessorGroup {
        successor_group_id: &g2,
        seat_id: "0-colonel",
        occupant_generation: 1,
        session_id: Some(&sess2),
    };
    let group_verified = reopened.verify_group_artifacts(&g1, successor)?;
    assert_eq!(group_verified.len(), 1);
    assert_eq!(group_verified[0].record.artifact_id, record.artifact_id);

    // Weakened file permissions fail verification.
    let stored_path = reopened.artifact_path(&g1, &record.artifact_id, &record.file_name);
    std::fs::set_permissions(&stored_path, std::fs::Permissions::from_mode(0o644))?;
    let perm_err = reopened
        .verify_artifact(&g1, &record.artifact_id, ArtifactAccess::Operator)
        .err()
        .ok_or("world-readable artifact must fail verification")?;
    assert_eq!(perm_err.kind(), Kind::Corrupt);

    // Tampered bytes fail verification.
    std::fs::set_permissions(&stored_path, std::fs::Permissions::from_mode(0o600))?;
    std::fs::write(&stored_path, b"all checks TAMPER\n")?;
    std::fs::set_permissions(&stored_path, std::fs::Permissions::from_mode(0o400))?;
    let tamper_err = reopened
        .verify_artifact(&g1, &record.artifact_id, ArtifactAccess::Operator)
        .err()
        .ok_or("tampered artifact must fail verification")?;
    assert_eq!(tamper_err.kind(), Kind::Corrupt);

    // Missing bytes fail verification.
    std::fs::remove_file(&stored_path)?;
    let missing_err = reopened
        .verify_artifact(&g1, &record.artifact_id, ArtifactAccess::Operator)
        .err()
        .ok_or("missing artifact must fail verification")?;
    assert_eq!(missing_err.kind(), Kind::Corrupt);
    Ok(())
}

#[test]
fn backup_and_restore_database_and_files_against_one_consistent_manifest()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;

    let g1 = open_group(&home, "g-alpha", "0-colonel", 100)?;
    let g2 = open_group(&home, "g-beta", "0-colonel", 105)?;
    let _ = home.write_group(&g2, |tx| tx.seats().bind_at("0-colonel", None, 105))?;
    let sess = SessionId::try_new("sess-alpha")?;
    home.write_group(&g1, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&sess), 100)?;
        tx.messages()
            .insert("0-colonel", "orbit-sgt-1", "m-1", "carry into backup", 101)?;
        Ok(())
    })?;

    let src_a = root.path().join("alpha.log");
    let src_b = root.path().join("beta-import.log");
    std::fs::write(&src_a, b"alpha verification bytes\n")?;
    std::fs::write(&src_b, b"beta imported bytes\n")?;

    let op_a = ArtifactOperationId::try_new("op-alpha")?;
    let art_a = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_a,
            source: ArtifactSource::File {
                path: &src_a,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::Handoff,
            task_ref: Some("task-a"),
            group_revision: Some(1),
            at: 110,
        })?
        .into_record();

    let op_b = ArtifactOperationId::try_new("op-beta")?;
    let art_b = home
        .save_artifact(&SaveArtifact {
            group_id: &g2,
            operation_id: &op_b,
            source: ArtifactSource::File {
                path: &src_b,
                file_name: None,
                max_bytes: None,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "0-colonel",
                occupant_generation: 1,
                session_id: None,
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 115,
        })?
        .into_record();

    let op_ref = ArtifactOperationId::try_new("op-ref")?;
    let ref_sha = "b".repeat(64);
    let art_ref = home
        .save_artifact(&SaveArtifact {
            group_id: &g1,
            operation_id: &op_ref,
            source: ArtifactSource::RestrictedReference {
                opaque_ref: "kms://vault/secret-7",
                file_name: &ArtifactFileName::try_new("secret-7.ref")?,
                original_name: "secret-7.ref",
                byte_size: Some(42),
                sha256: Some(&ref_sha),
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "orbit-sgt-1",
                occupant_generation: 1,
                session_id: Some(&sess),
            },
            visibility: ArtifactVisibility::RestrictedReference,
            task_ref: None,
            group_revision: None,
            at: 116,
        })?
        .into_record();

    // Backup DB and files together against one manifest.
    let backup_dir = root.path().join("backup-1");
    let manifest = home.backup_home(&backup_dir, 500)?;
    assert_eq!(manifest.manifest_version, ARTIFACT_BACKUP_MANIFEST_VERSION);
    assert_eq!(manifest.home_format_version, HOME_FORMAT_VERSION);
    assert_eq!(manifest.database.relative_path, HOME_DB_FILENAME);
    assert_eq!(manifest.artifacts.len(), 3);
    assert!(backup_dir.join("manifest.json").is_file());
    assert_eq!(mode_bits(&backup_dir.join("manifest.json"))?, 0o400);

    // Backing up into a non-empty directory is refused.
    let conflict_err = home
        .backup_home(&backup_dir, 501)
        .err()
        .ok_or("backup into non-empty dir must fail")?;
    assert_eq!(conflict_err.kind(), Kind::Refused);

    // Restore into a fresh destination and verify DB + all artifact files.
    let restored_dir = root.path().join("restored-1");
    let report = HomeStore::restore_home(&backup_dir, &restored_dir)?;
    assert_eq!(report.manifest_version, ARTIFACT_BACKUP_MANIFEST_VERSION);
    assert_eq!(report.home_format_version, HOME_FORMAT_VERSION);
    assert_eq!(report.database_sha256, manifest.database.sha256);
    assert_eq!(report.group_count, 2);
    assert_eq!(report.verified_file_artifacts, 2);
    assert_eq!(report.verified_restricted_references, 1);

    let restored = HomeStore::open(&restored_dir)?;
    let restored_snap = restored.read()?;
    assert_eq!(restored_snap.groups().list()?.len(), 2);
    assert_eq!(
        restored_snap
            .group(&g1)?
            .messages()
            .unread("orbit-sgt-1")?
            .len(),
        1
    );
    drop(restored_snap);

    let (_, bytes_a) =
        restored.read_artifact_bytes(&g1, &art_a.artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(bytes_a, b"alpha verification bytes\n");
    let (_, bytes_b) =
        restored.read_artifact_bytes(&g2, &art_b.artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(bytes_b, b"beta imported bytes\n");
    let verified_ref =
        restored.verify_artifact(&g1, &art_ref.artifact_id, ArtifactAccess::Operator)?;
    assert_eq!(
        verified_ref.record.opaque_ref.as_deref(),
        Some("kms://vault/secret-7")
    );
    assert_eq!(verified_ref.record.byte_size, Some(42));
    assert_eq!(
        verified_ref.record.sha256.as_deref(),
        Some(ref_sha.as_str())
    );
    assert_eq!(verified_ref.verified_byte_size, None);
    assert_eq!(verified_ref.verified_sha256, None);
    assert!(
        !restored
            .artifact_path(&g1, &art_ref.artifact_id, &art_ref.file_name)
            .exists()
    );

    // Restoring into an already populated directory is refused.
    let clobber_err = HomeStore::restore_home(&backup_dir, &restored_dir)
        .err()
        .ok_or("restore into non-empty dir must fail")?;
    assert_eq!(clobber_err.kind(), Kind::Refused);

    // Tampered artifact file inside a backup copy fails restore cleanly.
    let tampered_file_backup = root.path().join("backup-tampered-file");
    copy_dir_recursive(&backup_dir, &tampered_file_backup)?;
    let tampered_art = tampered_file_backup
        .join("groups")
        .join(g1.as_str())
        .join("artifacts")
        .join(art_a.artifact_id.as_str())
        .join(art_a.file_name.as_str());
    std::fs::set_permissions(&tampered_art, std::fs::Permissions::from_mode(0o600))?;
    std::fs::write(&tampered_art, b"alpha TAMPERED____ bytes\n")?;
    std::fs::set_permissions(&tampered_art, std::fs::Permissions::from_mode(0o400))?;
    let dst_tampered_file = root.path().join("restored-tampered-file");
    let err = HomeStore::restore_home(&tampered_file_backup, &dst_tampered_file)
        .err()
        .ok_or("tampered artifact in backup must fail restore")?;
    assert_eq!(err.kind(), Kind::Corrupt);
    assert!(!dst_tampered_file.exists());

    // Tampered formation.sqlite3 inside a backup copy fails restore cleanly.
    let tampered_db_backup = root.path().join("backup-tampered-db");
    copy_dir_recursive(&backup_dir, &tampered_db_backup)?;
    let tampered_db = tampered_db_backup.join(HOME_DB_FILENAME);
    let mut db_bytes = std::fs::read(&tampered_db)?;
    db_bytes[0] ^= 0xff;
    std::fs::write(&tampered_db, db_bytes)?;
    let dst_tampered_db = root.path().join("restored-tampered-db");
    let err = HomeStore::restore_home(&tampered_db_backup, &dst_tampered_db)
        .err()
        .ok_or("tampered DB in backup must fail restore")?;
    assert_eq!(err.kind(), Kind::Corrupt);
    assert!(!dst_tampered_db.exists());

    // Tampering a live artifact causes backup_home to fail instead of backing up corrupt state.
    let live_art = home.artifact_path(&g1, &art_a.artifact_id, &art_a.file_name);
    std::fs::set_permissions(&live_art, std::fs::Permissions::from_mode(0o600))?;
    std::fs::write(&live_art, b"corrupt live file\n")?;
    std::fs::set_permissions(&live_art, std::fs::Permissions::from_mode(0o400))?;
    let failed_backup = root.path().join("backup-live-corrupt");
    let backup_err = home
        .backup_home(&failed_backup, 502)
        .err()
        .ok_or("backing up tampered live artifact must fail")?;
    assert_eq!(backup_err.kind(), Kind::Corrupt);
    assert!(!failed_backup.join("manifest.json").exists());
    Ok(())
}

#[test]
fn backup_home_succeeds_when_destination_is_spelled_through_a_symlink()
-> Result<(), Box<dyn std::error::Error>> {
    // Regression: VACUUM INTO attaches its destination with the source
    // connection's SQLITE_OPEN_NOFOLLOW flag, so a destination spelled through
    // a symlink component (as /var is on macOS) failed with
    // SQLITE_CANTOPEN_SYMLINK. The destination must reach SQLite resolved.
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home_dir = root.path().join("home");
    let home = HomeStore::create(&home_dir)?;
    let g1 = open_group(&home, "g-linked", "0-colonel", 100)?;

    let link = root.path().join("linked-root");
    std::os::unix::fs::symlink(root.path(), &link)?;
    let spelled_backup = link.join("backup-linked");
    let manifest = home.backup_home(&spelled_backup, 600)?;
    assert_eq!(manifest.artifacts.len(), 0);
    let real_backup = root.path().join("backup-linked");
    assert!(real_backup.join("manifest.json").is_file());
    assert!(real_backup.join(HOME_DB_FILENAME).is_file());

    let restored_dir = root.path().join("restored-linked");
    let report = HomeStore::restore_home(&real_backup, &restored_dir)?;
    assert_eq!(report.group_count, 1);
    let restored = HomeStore::open(&restored_dir)?;
    assert_eq!(restored.read()?.groups().list()?.len(), 1);
    assert!(restored.read()?.group(&g1).is_ok());
    Ok(())
}

#[test]
fn concurrent_identical_saves_leave_one_ready_artifact_with_a_private_file()
-> Result<(), Box<dyn std::error::Error>> {
    const CALLERS: usize = 4;
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let group_id = open_group(&home, "g-concurrent", "orbit-sgt-1", 100)?;
    let session = SessionId::try_new("sess-concurrent")?;
    home.write_group(&group_id, |tx| {
        tx.seats().bind_at("orbit-sgt-1", Some(&session), 100)?;
        Ok(())
    })?;
    let source = root.path().join("shared.log");
    std::fs::write(&source, b"same bytes\n")?;
    let operation_id = ArtifactOperationId::try_new("op-concurrent")?;
    let barrier = std::sync::Barrier::new(CALLERS);

    let outcomes: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..CALLERS)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    home.save_artifact(&SaveArtifact {
                        group_id: &group_id,
                        operation_id: &operation_id,
                        source: ArtifactSource::File {
                            path: &source,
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
                        at: 110,
                    })
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().map_err(|_| "caller panicked"))
            .collect::<Result<_, _>>()
    })?;

    let mut created = 0;
    for outcome in outcomes {
        match outcome? {
            SaveArtifactOutcome::Created(_) => created += 1,
            SaveArtifactOutcome::Reconciled(record) => {
                assert_eq!(record.status, ArtifactStatus::Ready);
            }
        }
    }
    assert!(created <= 1, "at most one caller creates the artifact");

    let snap = home.read()?;
    let records = snap.group(&group_id)?.artifacts().list()?;
    let [record] = <[_; 1]>::try_from(records).map_err(|_| "exactly one artifact expected")?;
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert!(record.last_error.is_none());
    let file = root
        .path()
        .join("home/groups/g-concurrent/artifacts")
        .join(record.artifact_id.as_str())
        .join(record.file_name.as_str());
    assert_eq!(mode_bits(&file)?, 0o400);
    assert_eq!(std::fs::read(&file)?, b"same bytes\n");
    Ok(())
}

#[test]
fn backup_home_succeeds_for_artifact_larger_than_default_cap()
-> Result<(), Box<dyn std::error::Error>> {
    // Regression: backup_home read back the just-written backup copy with a
    // hardcoded DEFAULT_MAX_ARTIFACT_BYTES cap, so a ready artifact saved
    // with a larger max_bytes override (actual size over the default) failed
    // backup after the file was published, leaving a partial backup without
    // manifest.json. The read-back cap must accommodate the recorded size,
    // as verify_and_read_local_bytes and verify_manifest_against_backup_files
    // already do.
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let group_id = open_group(&home, "g-large-backup", "0-colonel", 100)?;
    let _ = home.write_group(&group_id, |tx| tx.seats().bind_at("0-colonel", None, 100))?;

    let size = DEFAULT_MAX_ARTIFACT_BYTES + 1;
    let payload_len = usize::try_from(size).map_err(|_| "payload size overflow")?;
    let source = root.path().join("large.log");
    std::fs::write(&source, vec![b'x'; payload_len])?;

    let operation_id = ArtifactOperationId::try_new("op-large-backup")?;
    let record = home
        .save_artifact(&SaveArtifact {
            group_id: &group_id,
            operation_id: &operation_id,
            source: ArtifactSource::File {
                path: &source,
                file_name: None,
                max_bytes: Some(size),
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "0-colonel",
                occupant_generation: 1,
                session_id: None,
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 110,
        })?
        .into_record();
    assert_eq!(record.status, ArtifactStatus::Ready);
    assert_eq!(record.byte_size, Some(size));
    assert!(size > DEFAULT_MAX_ARTIFACT_BYTES);

    let backup_dir = root.path().join("backup-large");
    let manifest = home.backup_home(&backup_dir, 700)?;
    assert_eq!(manifest.artifacts.len(), 1);
    assert_eq!(manifest.artifacts[0].byte_size, Some(size));
    assert!(backup_dir.join("manifest.json").is_file());

    let restored_dir = root.path().join("restored-large");
    let report = HomeStore::restore_home(&backup_dir, &restored_dir)?;
    assert_eq!(report.verified_file_artifacts, 1);
    let restored_file = restored_dir
        .join("groups")
        .join(group_id.as_str())
        .join("artifacts")
        .join(record.artifact_id.as_str())
        .join(record.file_name.as_str());
    assert_eq!(std::fs::metadata(&restored_file)?.len(), size);
    Ok(())
}

/// Each artifact seat refusal, on the snapshot write, the transaction write and the read.
#[test]
fn refuses_each_artifact_seat_authorization_mismatch_on_write_and_read()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let home = HomeStore::create(&root.path().join("home"))?;
    let group_id = open_group(&home, "g-auth", "0-colonel", 100)?;
    let bound = SessionId::try_new("sess-bound")?;
    let other = SessionId::try_new("sess-other")?;
    let stale_first = SessionId::try_new("sess-stale-1")?;
    let stale_second = SessionId::try_new("sess-stale-2")?;
    let retired_session = SessionId::try_new("sess-retired")?;
    let unrouted = SessionId::try_new("sess-unrouted")?;
    let file_name = ArtifactFileName::try_new("evidence.log")?;
    let artifact_id = ArtifactId::try_new("art-auth")?;

    home.write_group(&group_id, |tx| {
        tx.seats().bind_at("bound-seat", Some(&bound), 100)?;
        tx.seats().bind_at("headless-seat", None, 101)?;
        tx.seats().bind_at("stale-seat", Some(&stale_first), 102)?;
        let rebound = tx.seats().bind_at("stale-seat", Some(&stale_second), 110)?;
        assert_eq!(rebound.seat.generation, 2);
        tx.seats()
            .bind_at("retire-seat", Some(&retired_session), 103)?;
        let retired = tx.seats().retire("retire-seat", 1, 120)?;
        assert!(retired.retired_at.is_some());
        tx.seats().bind_at("unrouted-seat", Some(&unrouted), 104)?;
        Ok(())
    })?;

    // The seat still names its session; only the route row is gone, so the refusal is the
    // route check rather than a session mismatch.
    let conn = Connection::open(home.db_path())?;
    let deleted = conn.execute(
        "DELETE FROM group_session_route WHERE group_id = ?1 AND seat = ?2",
        (group_id.as_str(), "unrouted-seat"),
    )?;
    assert_eq!(deleted, 1);
    drop(conn);

    let snap = home.read()?;
    let stored = snap
        .group(&group_id)?
        .seats()
        .get("unrouted-seat")?
        .ok_or("unrouted seat missing")?;
    assert_eq!(stored.session_id.as_ref(), Some(&unrouted));
    assert!(!snap.verify_session_route(&group_id, "unrouted-seat", 1, &unrouted)?);
    assert!(snap.verify_session_route(&group_id, "bound-seat", 1, &bound)?);
    drop(snap);

    let stub_operation = ArtifactOperationId::try_new("op-auth-stub")?;
    let stub = ArtifactRecord {
        group_id: group_id.clone(),
        artifact_id: artifact_id.clone(),
        operation_id: stub_operation,
        status: ArtifactStatus::Pending,
        file_name: file_name.clone(),
        original_name: "evidence.log".to_owned(),
        attribution: ArtifactAttribution::VerifiedSeat {
            seat_id: "bound-seat".to_owned(),
            occupant_generation: 1,
            session_id: Some(bound.clone()),
        },
        visibility: ArtifactVisibility::GroupPrivate,
        opaque_ref: None,
        byte_size: Some(8),
        sha256: None,
        task_ref: None,
        group_revision: None,
        created_at: 100,
        published_at: None,
        last_error: None,
    };

    let mismatch = "session does not match verified seat and occupant generation";
    let cases = [
        ArtifactAuthCase {
            label: "unknown-seat",
            seat_id: "missing-seat",
            generation: 1,
            session_id: Some(&bound),
            code: "seat_not_found",
            message: "seat `missing-seat` not found in group",
        },
        ArtifactAuthCase {
            label: "retired-seat",
            seat_id: "retire-seat",
            generation: 1,
            session_id: Some(&retired_session),
            code: "seat_retired",
            message: "seat `retire-seat` is retired and cannot be reused",
        },
        ArtifactAuthCase {
            label: "stale-generation",
            seat_id: "stale-seat",
            generation: 1,
            session_id: Some(&stale_first),
            code: "stale_seat_generation",
            message: "stale seat generation for `stale-seat`: expected 1, current is 2",
        },
        ArtifactAuthCase {
            label: "wrong-session",
            seat_id: "bound-seat",
            generation: 1,
            session_id: Some(&other),
            code: "artifact_unauthorized",
            message: mismatch,
        },
        ArtifactAuthCase {
            label: "unrouted-session",
            seat_id: "unrouted-seat",
            generation: 1,
            session_id: Some(&unrouted),
            code: "artifact_unauthorized",
            message: mismatch,
        },
        ArtifactAuthCase {
            label: "session-required",
            seat_id: "bound-seat",
            generation: 1,
            session_id: None,
            code: "artifact_unauthorized",
            message: "seat is session-bound; verified session id is required",
        },
        ArtifactAuthCase {
            label: "seat-without-session",
            seat_id: "headless-seat",
            generation: 1,
            session_id: Some(&bound),
            code: "artifact_unauthorized",
            message: "seat has no bound session",
        },
    ];

    for case in cases {
        let operation_id = ArtifactOperationId::try_new(format!("op-{}", case.label))?;
        let author = ArtifactAuthorRequest::VerifiedSeat {
            seat_id: case.seat_id,
            occupant_generation: case.generation,
            session_id: case.session_id,
        };
        let write_err = home
            .save_artifact(&SaveArtifact {
                group_id: &group_id,
                operation_id: &operation_id,
                source: ArtifactSource::Bytes {
                    bytes: b"evidence",
                    file_name: &file_name,
                },
                attribution: author,
                visibility: ArtifactVisibility::GroupPrivate,
                task_ref: None,
                group_revision: None,
                at: 200,
            })
            .err()
            .ok_or_else(|| format!("{}: snapshot write was allowed", case.label))?;
        expect_auth_refusal(
            case.label,
            "snapshot write",
            &write_err,
            case.code,
            case.message,
        );

        let read_err = home
            .verify_artifact(
                &group_id,
                &artifact_id,
                ArtifactAccess::VerifiedSeat {
                    group_id: &group_id,
                    seat_id: case.seat_id,
                    occupant_generation: case.generation,
                    session_id: case.session_id,
                },
            )
            .err()
            .ok_or_else(|| format!("{}: read was allowed", case.label))?;
        expect_auth_refusal(case.label, "read", &read_err, case.code, case.message);

        // save_artifact refuses at the snapshot precheck, so the transaction copy is reached
        // through publish, which calls only the transaction check.
        let tx_err = home
            .write(|tx| {
                tx.publish_staged_artifact(
                    &stub,
                    ArtifactAuthorRequest::VerifiedSeat {
                        seat_id: case.seat_id,
                        occupant_generation: case.generation,
                        session_id: case.session_id,
                    },
                    200,
                )
            })
            .err()
            .ok_or_else(|| format!("{}: transaction write was allowed", case.label))?;
        expect_auth_refusal(
            case.label,
            "transaction write",
            &tx_err,
            case.code,
            case.message,
        );
    }

    let operation_id = ArtifactOperationId::try_new("op-auth-ok")?;
    let saved = home
        .save_artifact(&SaveArtifact {
            group_id: &group_id,
            operation_id: &operation_id,
            source: ArtifactSource::Bytes {
                bytes: b"evidence",
                file_name: &file_name,
            },
            attribution: ArtifactAuthorRequest::VerifiedSeat {
                seat_id: "bound-seat",
                occupant_generation: 1,
                session_id: Some(&bound),
            },
            visibility: ArtifactVisibility::GroupPrivate,
            task_ref: None,
            group_revision: None,
            at: 210,
        })?
        .into_record();
    let verified = home.verify_artifact(
        &group_id,
        &saved.artifact_id,
        ArtifactAccess::VerifiedSeat {
            group_id: &group_id,
            seat_id: "bound-seat",
            occupant_generation: 1,
            session_id: Some(&bound),
        },
    )?;
    assert_eq!(verified.record.artifact_id, saved.artifact_id);
    Ok(())
}
