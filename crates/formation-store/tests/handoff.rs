//! Public HomeStore snapshots and transactional handoff persistence.

#![expect(
    clippy::disallowed_methods,
    reason = "the fixture writes original evidence before calling the public artifact store"
)]

use cw_base::{Error, Kind};
use formation_store::contract::handoff::{
    HandoffEvidence, HandoffTarget, ReviewedPlatoon, WriteHandoff,
};
use formation_store::contract::redaction::RedactedText;
use formation_store::contract::roster::{PlatoonMode, UnitKind};
use formation_store::contract::{
    ArtifactAuthorRequest, ArtifactOperationId, ArtifactSource, ArtifactVisibility, CloseGroup,
    GROUP_FORMAT_VERSION, GroupCloseKind, GroupIdentityRequest, NewGroupUnit, OpenGroup,
    RetireGroupUnit, SaveArtifact, StageOpening,
};
use formation_store::{GroupId, HomeStore, OpeningAttempt, RosterSeat, SessionId};
use std::sync::Barrier;

fn open(
    store: &HomeStore,
    group: &GroupId,
    lieutenant: &SessionId,
    colonel: &SessionId,
) -> Result<(), Box<dyn std::error::Error>> {
    let attempt = OpeningAttempt::try_new(group.as_str())?;
    store.open_group(&OpenGroup {
        format_version: GROUP_FORMAT_VERSION,
        opening_attempt: &attempt,
        identity: GroupIdentityRequest::Local(Some(group)),
        title: None,
        actor: None,
        reason: "fixture",
        at: 1,
        affected_ids: &[],
        evidence_refs: &[],
    })?;
    store.write_group(group, |tx| {
        tx.stage_opening(&StageOpening {
            duty_source: "duty.toml",
            duty_digest: "sha256:fixture-duty",
            duty_text: "[duty.global]",
            plan_digest: "fixture-plan",
            plan: "{}",
            starts: &[],
            at: 1,
        })?;
        let roster = [
            ("0-colonel", "colonel", None),
            ("repo-lt", "lieutenant", Some("0-colonel")),
        ]
        .into_iter()
        .map(|(seat, role, parent)| RosterSeat {
            name: seat.to_owned(),
            role: role.to_owned(),
            workspace: None,
            workspaces: vec![],
            model: None,
            effort: None,
            record: None,
            reports_to: parent.map(str::to_owned),
        })
        .collect::<Vec<_>>();
        tx.roster()
            .apply_seats(&roster, 1, Some("0-colonel"), Some(2))?;
        tx.seats().bind_at("repo-lt", Some(lieutenant), 1)?;
        tx.seats().bind_at("0-colonel", Some(colonel), 1)?;
        tx.insert_unit(&NewGroupUnit {
            unit_id: "repo",
            kind: UnitKind::Platoon,
            parent_id: None,
            commander_seat: Some("repo-lt"),
            repo: Some("repo"),
            provider: Some("codex"),
            mode: Some(PlatoonMode::Attack),
            scopes: &[],
            worktree: None,
            reason: None,
            exit_condition: None,
            via_seat: None,
            request_id: None,
            temporary: false,
            created_at: 1,
            created_by: Some("0-colonel"),
        })
    })?;
    Ok(())
}

#[test]
fn drafts_reopen_without_lost_revisions_and_close_atomically_with_group_history()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = cw_testkit::TempRoot::new("FORMATION")?;
    let store = HomeStore::create(&temp.path().join("home"))?;
    let first = GroupId::try_new("first")?;
    let other = GroupId::try_new("other")?;
    let lieutenant = SessionId::try_new("first-lieutenant")?;
    let colonel = SessionId::try_new("first-colonel")?;
    let replacement = SessionId::try_new("first-replacement")?;
    let other_lieutenant = SessionId::try_new("other-lieutenant")?;
    let other_colonel = SessionId::try_new("other-colonel")?;
    open(&store, &first, &lieutenant, &colonel)?;
    open(&store, &other, &other_lieutenant, &other_colonel)?;

    let file = temp.path().join("proof.txt");
    std::fs::write(&file, b"fixture evidence")?;
    let saved = store.save_artifact(&SaveArtifact {
        group_id: &first,
        operation_id: &ArtifactOperationId::try_new("handoff-proof")?,
        source: ArtifactSource::File {
            path: &file,
            file_name: None,
            max_bytes: None,
        },
        attribution: ArtifactAuthorRequest::VerifiedSeat {
            seat_id: "repo-lt",
            occupant_generation: 1,
            session_id: Some(&lieutenant),
        },
        visibility: ArtifactVisibility::Handoff,
        task_ref: None,
        group_revision: Some(1),
        at: 2,
    })?;
    let evidence = [HandoffEvidence {
        group: first.clone(),
        artifact: saved.record().artifact_id.clone(),
    }];
    let target = HandoffTarget::Platoon {
        unit: "repo".to_owned(),
    };
    let configured = ["fixture-configured-value".to_owned()];
    let report = RedactedText::new("first report fixture-configured-value", &configured);
    let other_report = RedactedText::new("other report", &[]);
    let initial = WriteHandoff {
        target: &target,
        expected_revision: 0,
        expected_group_revision: 1,
        session: &lieutenant,
        generation: 1,
        at: 3,
        body: &report,
        evidence: &evidence,
        reviewed: &[],
    };
    let draft = store.write_group(&first, |tx| tx.write_handoff(&initial))?;
    assert_eq!(draft.roster_revision, Some(1));
    assert_eq!(draft.duty_digest.as_deref(), Some("sha256:fixture-duty"));
    let separate = store.write_group(&other, |tx| {
        tx.write_handoff(&WriteHandoff {
            session: &other_lieutenant,
            evidence: &[],
            body: &other_report,
            ..initial
        })
    })?;
    let wrong_group = store.write_group(&other, |tx| {
        tx.write_handoff(&WriteHandoff {
            expected_revision: 1,
            ..initial
        })
    });
    assert_eq!(
        wrong_group
            .err()
            .ok_or("wrong group author must be refused")?
            .code(),
        "invalid_handoff"
    );
    let cancelled = store.write_group(&first, |tx| {
        tx.write_handoff(&WriteHandoff {
            expected_revision: 1,
            ..initial
        })?;
        Err::<(), _>(Error::new(
            Kind::Io,
            "fixture_abort",
            std::io::Error::other("abort"),
        ))
    });
    assert!(cancelled.is_err());

    let barrier = Barrier::new(2);
    let (left_edit, right_edit) = std::thread::scope(|scope| {
        let write = |body| {
            let body = RedactedText::new(body, &[]);
            barrier.wait();
            store.write_group(&first, |tx| {
                tx.write_handoff(&WriteHandoff {
                    expected_revision: 1,
                    body: &body,
                    ..initial
                })
            })
        };
        let left = scope.spawn(move || write("editor one Bearer fixture-bearer-value"));
        let right = scope.spawn(move || write("editor two Bearer fixture-bearer-value"));
        (left.join(), right.join())
    });
    let (left_edit, right_edit) = (
        left_edit.map_err(|_| "editor one panicked")?,
        right_edit.map_err(|_| "editor two panicked")?,
    );
    assert_eq!(
        usize::from(left_edit.is_ok()) + usize::from(right_edit.is_ok()),
        1
    );
    assert_eq!(
        left_edit
            .err()
            .or_else(|| right_edit.err())
            .ok_or("one stale edit is required")?
            .code(),
        "stale_handoff_revision"
    );

    store.write_group(&first, |tx| {
        tx.seats().bind_at("repo-lt", Some(&replacement), 4)
    })?;
    let summary = HandoffTarget::Summary;
    let summary_body = RedactedText::new("reviewed summary fixture-configured-value", &configured);
    let reviewed = [ReviewedPlatoon {
        unit: "repo".to_owned(),
        revision: 2,
    }];
    let summary = WriteHandoff {
        target: &summary,
        session: &colonel,
        reviewed: &reviewed,
        body: &summary_body,
        ..initial
    };
    assert!(
        store
            .write_group(&first, |tx| tx.write_handoff(&WriteHandoff {
                reviewed: &[ReviewedPlatoon {
                    unit: "repo".to_owned(),
                    revision: 1
                }],
                ..summary
            }))
            .is_err()
    );
    store.write_group(&first, |tx| {
        tx.write_handoff(&summary)?;
        tx.retire_unit(&RetireGroupUnit {
            unit_id: "repo",
            retired_at: 5,
            retired_by: "0-colonel",
            retire_reason: None,
            pickup_claims: "assigned",
            pickup_evidence: &[],
            pickup_worktree: "saved",
            pickup_helper_results: "none",
            pickup_owner: "0-colonel",
        })?;
        Ok(())
    })?;

    let close = CloseGroup {
        expected_revision: 1,
        kind: GroupCloseKind::Verified,
        actor: Some("0-colonel"),
        reason: "fixture closure",
        successors: &[],
        at: 6,
        affected_ids: &[],
        evidence_refs: &[],
    };
    let abandoned = store.write(|tx| {
        tx.groups().close(&first, &close)?;
        Err::<(), _>(Error::new(
            Kind::Io,
            "fixture_abort",
            std::io::Error::other("abort"),
        ))
    });
    assert!(abandoned.is_err());
    assert_eq!(store.read()?.group(&first)?.handoff_archive()?, None);
    let closed = store.write(|tx| tx.groups().close(&first, &close))?;
    let root = store.root().to_path_buf();
    drop(store);
    let reopened = HomeStore::open(&root)?;
    let snapshot = reopened.read()?;
    let historical = snapshot.group(&first)?;
    let archive = historical.handoff_archive()?.ok_or("missing archive")?;
    assert_eq!(archive.revision, closed.revision);
    assert_eq!(archive.drafts.len(), 2);
    assert_eq!(archive.drafts[0].author.session, lieutenant);
    assert_eq!(archive.drafts[0].evidence, evidence);
    assert!(archive.drafts[0].body.ends_with("Bearer [REDACTED]"));
    assert_eq!(archive.drafts[1].body, "reviewed summary [REDACTED]");
    assert_eq!(archive.drafts[1].reviewed, reviewed);
    assert_eq!(archive.units[0].retired_at, Some(5));
    assert!(
        archive
            .occupants
            .iter()
            .any(|entry| entry.session_id.as_ref() == Some(&replacement))
    );
    let history = historical.handoff_history(&target)?;
    assert_eq!(history[0].body, "first report [REDACTED]");
    assert_eq!(history[0], draft);
    let live = snapshot.group(&other)?;
    assert_eq!(live.handoff_drafts()?, [separate]);
    assert_eq!(
        live.seats()
            .get("repo-lt")?
            .and_then(|seat| seat.session_id),
        Some(other_lieutenant)
    );
    assert_eq!(live.handoff_archive()?, None);
    assert!(
        reopened
            .write_group(&first, |tx| tx.write_handoff(&initial))
            .is_err()
    );
    Ok(())
}
