//! Unit tests for procedure persistence and multi-workspace roster storage.

use crate::contract::{
    CloseProcedurePhase, NewProcedureAttempt, NewProcedureHandoff, ProcedureAttemptStatus,
    ProcedureBindingInput, ProcedureCatalogUpdate, ProcedureEvidenceMode, ProcedureHandoffItem,
    ProcedurePhase, ProcedurePhaseState, ProcedureScope, ProcedureStepInput,
};
use crate::{Role, Store, decode};

fn step(
    id: &str,
    instructions: &str,
    evidence: ProcedureEvidenceMode,
    reader: Option<&str>,
) -> ProcedureStepInput {
    ProcedureStepInput {
        id: id.to_owned(),
        instructions: instructions.to_owned(),
        evidence,
        reader: reader.map(str::to_owned),
    }
}

fn binding(
    role: Role,
    phase: ProcedurePhase,
    scope: ProcedureScope,
    steps: &[&str],
) -> ProcedureBindingInput {
    ProcedureBindingInput {
        role,
        phase,
        scope,
        steps: steps.iter().map(|item| (*item).to_owned()).collect(),
    }
}

#[test]
fn multi_workspace_roster_persists_ordered_union_and_stays_v1_v3_compatible()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;

    // v1 roster with single workspace still decodes cleanly.
    let v1 = decode(
        br#"{
            "version": 1,
            "seats": [
                {"name": "orbit-capt", "role": "captain", "host": "headless", "workspace": "orbit"}
            ],
            "routes": []
        }"#,
    )?;
    assert_eq!(v1.seats[0].assigned_workspaces(), ["orbit"]);

    // v3 roster with single workspace, paired workspace + workspaces, and workspaces-only.
    let v3 = decode(
        br#"{
            "version": 3,
            "workspaces": {
                "orbit": {"selector": "hm_a/ws_orbit", "repo": "orbit", "base": "main"},
                "scribe": {"selector": "hm_a/ws_scribe", "repo": "scribe", "base": "main"}
            },
            "seats": [
                {"name": "0-chief", "role": "chief", "host": "headless"},
                {"name": "paired-capt", "role": "captain", "host": "headless",
                 "workspace": "orbit", "workspaces": ["scribe", "orbit", "formation"]},
                {"name": "list-capt", "role": "captain", "host": "headless",
                 "workspaces": ["docs", "site"]}
            ],
            "routes": []
        }"#,
    )?;
    store.write(|tx| tx.roster().apply(&v3, 100, Some("0-chief")))?;

    let seats = store.read()?.roster().seats()?;
    assert_eq!(seats.len(), 3);
    assert_eq!(seats[0].name, "0-chief");
    assert_eq!(seats[0].workspace, None);
    assert!(seats[0].workspaces.is_empty());

    assert_eq!(seats[1].name, "list-capt");
    assert_eq!(seats[1].workspace, None);
    assert_eq!(seats[1].workspaces, ["docs", "site"]);
    assert_eq!(seats[1].assigned_workspaces(), ["docs", "site"]);
    assert_eq!(
        seats[1].assigned_workspace_names().collect::<Vec<_>>(),
        ["docs", "site"]
    );
    assert_eq!(seats[0].assigned_workspace_names().count(), 0);

    assert_eq!(seats[2].name, "paired-capt");
    assert_eq!(seats[2].workspace.as_deref(), Some("orbit"));
    assert_eq!(seats[2].workspaces, ["orbit", "scribe", "formation"]);
    assert_eq!(
        seats[2].assigned_workspaces(),
        ["orbit", "scribe", "formation"]
    );
    // The borrowed view starts at the primary and may repeat it; the owned view never does.
    let mut repeated = seats[2].clone();
    repeated.workspaces = vec!["orbit".into(), "scribe".into(), "orbit".into()];
    assert_eq!(
        repeated.assigned_workspace_names().collect::<Vec<_>>(),
        ["orbit", "orbit", "scribe", "orbit"]
    );
    assert_eq!(repeated.assigned_workspaces(), ["orbit", "scribe"]);

    // Replacing the roster replaces seat workspace assignments atomically.
    let v2 = decode(
        br#"{
            "version": 2,
            "seats": [
                {"name": "paired-capt", "role": "captain", "host": "headless", "workspace": "orbit"}
            ],
            "routes": []
        }"#,
    )?;
    store.write(|tx| tx.roster().apply(&v2, 200, Some("0-chief")))?;
    let replaced = store.read()?.roster().seats()?;
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].workspace.as_deref(), Some("orbit"));
    assert_eq!(replaced[0].workspaces, ["orbit"]);
    Ok(())
}

#[test]
fn catalog_replacement_preserves_retired_history_and_prior_attempts_and_rolls_back_on_error()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;

    let inspect_v1 = step(
        "inspect-workspace",
        "Inspect assigned workspace health.",
        ProcedureEvidenceMode::IndependentReader,
        Some("workspace-health"),
    );
    let handoff = step(
        "handoff",
        "Record remaining work for the next shift.",
        ProcedureEvidenceMode::SelfReport,
        None,
    );
    let review = step(
        "peer-check",
        "Review close handoff independently.",
        ProcedureEvidenceMode::PeerReview,
        None,
    );

    let first = store.write(|tx| {
        tx.procedures().replace_catalog(&ProcedureCatalogUpdate {
            catalog_version: 3,
            steps: &[inspect_v1.clone(), handoff.clone()],
            bindings: &[
                binding(
                    Role::Captain,
                    ProcedurePhase::Start,
                    ProcedureScope::AssignedWorkspaces,
                    &["inspect-workspace"],
                ),
                binding(
                    Role::Chief,
                    ProcedurePhase::Close,
                    ProcedureScope::Seat,
                    &["handoff"],
                ),
            ],
            loaded_by: Some("0-chief"),
            loaded_at: 100,
            loaded_at_ns: 5,
        })
    })?;
    assert_eq!(first.catalog_revision, 1);
    assert_eq!(first.steps_replaced, 0);
    assert_eq!(first.bindings_replaced, 0);

    // Open incarnation and record an attempt against rev 1.
    let inc = store.write(|tx| {
        let inc = tx.procedures().open_incarnation(
            "paired-capt",
            Some("sess-1"),
            Some("paired-capt"),
            110,
        )?;
        tx.procedures().open_phase_run(
            "paired-capt",
            inc.incarnation,
            ProcedurePhase::Start,
            Some("paired-capt"),
            110,
        )?;
        tx.procedures().append_attempt(&NewProcedureAttempt {
            seat: "paired-capt",
            incarnation: inc.incarnation,
            phase: ProcedurePhase::Start,
            workspace: Some("orbit"),
            step_id: "inspect-workspace",
            step_revision: &inspect_v1.revision(),
            status: ProcedureAttemptStatus::Verified,
            actor: "paired-capt",
            reader: Some("workspace-health"),
            reviewer: None,
            observed_target: Some("orbit"),
            observed_revision: Some("abc123"),
            evidence_ref: Some("artifact://health/1"),
            reason: None,
            recorded_at: 111,
            recorded_at_ns: 42,
        })?;
        Ok(inc)
    })?;

    // Atomic rollback: unknown step ref in binding fails and leaves rev 1 untouched.
    let err = store.write(|tx| {
        tx.procedures().replace_catalog(&ProcedureCatalogUpdate {
            catalog_version: 3,
            steps: std::slice::from_ref(&handoff),
            bindings: &[binding(
                Role::Chief,
                ProcedurePhase::Close,
                ProcedureScope::Seat,
                &["does-not-exist"],
            )],
            loaded_by: Some("0-chief"),
            loaded_at: 150,
            loaded_at_ns: 0,
        })
    });
    assert!(err.is_err());
    let after_rollback = store.read()?;
    assert_eq!(
        after_rollback
            .procedures()
            .latest_catalog()?
            .map(|cat| cat.revision),
        Some(1)
    );
    assert_eq!(after_rollback.procedures().active_steps()?.len(), 2);
    drop(after_rollback);

    // Reload with revised inspect step + peer review step, removing `handoff` from active set.
    let inspect_v2 = step(
        "inspect-workspace",
        "Inspect assigned workspace health and open warns.",
        ProcedureEvidenceMode::IndependentReader,
        Some("workspace-health"),
    );
    assert_ne!(inspect_v1.revision(), inspect_v2.revision());

    let second = store.write(|tx| {
        tx.procedures().replace_catalog(&ProcedureCatalogUpdate {
            catalog_version: 3,
            steps: &[inspect_v2.clone(), review.clone()],
            bindings: &[binding(
                Role::Captain,
                ProcedurePhase::Start,
                ProcedureScope::AssignedWorkspaces,
                &["inspect-workspace", "peer-check"],
            )],
            loaded_by: Some("0-chief"),
            loaded_at: 200,
            loaded_at_ns: 0,
        })
    })?;
    assert_eq!(second.catalog_revision, 2);
    assert_eq!(second.steps_replaced, 2);
    assert_eq!(second.bindings_replaced, 2);

    let snapshot = store.read()?;
    let active_steps = snapshot.procedures().active_steps()?;
    assert_eq!(active_steps.len(), 2);
    assert_eq!(active_steps[0].revision, inspect_v2.revision());
    assert_eq!(active_steps[1].id, "peer-check");

    let retired_steps = snapshot.procedures().retired_steps()?;
    assert_eq!(retired_steps.len(), 2);
    assert_eq!(retired_steps[0].revision, inspect_v1.revision());
    assert_eq!(retired_steps[1].id, "handoff");

    // Historical catalog rev 1 and immutable step definition remain queryable.
    let rev1_steps = snapshot.procedures().steps_for_catalog(1)?;
    assert_eq!(rev1_steps.len(), 2);
    assert_eq!(rev1_steps[0].revision, inspect_v1.revision());
    let rev1_bindings = snapshot.procedures().bindings_for_catalog(1)?;
    assert_eq!(rev1_bindings.len(), 2);
    assert_eq!(
        rev1_bindings[0].steps[0].step_revision,
        inspect_v1.revision()
    );
    assert!(
        snapshot
            .procedures()
            .step_definition("inspect-workspace", &inspect_v1.revision())?
            .is_some()
    );

    // Prior attempts remain intact after catalog reload.
    let attempts =
        snapshot
            .procedures()
            .attempts("paired-capt", inc.incarnation, ProcedurePhase::Start)?;
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].step_revision, inspect_v1.revision());
    assert_eq!(attempts[0].status, ProcedureAttemptStatus::Verified);
    Ok(())
}

#[test]
fn incarnation_lifecycle_phase_pinning_attempts_and_handoffs_persist_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let root = cw_testkit::TempRoot::new("FORMATION")?;
    let store = Store::create(root.path())?;

    let handoff_step = step(
        "handoff",
        "Summarize open work.",
        ProcedureEvidenceMode::SelfReport,
        None,
    );
    let rev = store.write(|tx| {
        tx.procedures().replace_catalog(&ProcedureCatalogUpdate {
            catalog_version: 3,
            steps: std::slice::from_ref(&handoff_step),
            bindings: &[binding(
                Role::Chief,
                ProcedurePhase::Close,
                ProcedureScope::Seat,
                &["handoff"],
            )],
            loaded_by: Some("0-chief"),
            loaded_at: 100,
            loaded_at_ns: 0,
        })
    })?;

    // Open incarnation 1; rejoining with same session resumes it; different session replaces it.
    let (inc1, resumed, inc2) = store.write(|tx| {
        let inc1 =
            tx.procedures()
                .open_incarnation("0-chief", Some("sess-a"), Some("0-chief"), 101)?;
        let resumed =
            tx.procedures()
                .open_incarnation("0-chief", Some("sess-a"), Some("0-chief"), 102)?;
        assert_eq!(inc1.incarnation, 1);
        assert_eq!(resumed.incarnation, 1);

        // Attempts and close require an open run for the current incarnation.
        let handoff_revision = handoff_step.revision();
        let first_entry = NewProcedureAttempt {
            seat: "0-chief",
            incarnation: inc1.incarnation,
            phase: ProcedurePhase::Close,
            workspace: None,
            step_id: "handoff",
            step_revision: &handoff_revision,
            status: ProcedureAttemptStatus::Partial,
            actor: "0-chief",
            reader: None,
            reviewer: None,
            observed_target: None,
            observed_revision: None,
            evidence_ref: None,
            reason: Some("missing second workspace"),
            recorded_at: 103,
            recorded_at_ns: 0,
        };
        assert!(tx.procedures().append_attempt(&first_entry).is_err());
        assert!(
            tx.procedures()
                .close_phase_run(&CloseProcedurePhase {
                    seat: "0-chief",
                    incarnation: inc1.incarnation,
                    phase: ProcedurePhase::Close,
                    state: ProcedurePhaseState::Incomplete,
                    pinned_catalog_revision: Some(rev.catalog_revision),
                    pinned_workspaces: &[],
                    closed_by: Some("0-chief"),
                    closed_at: 103,
                })
                .is_err()
        );
        tx.procedures().open_phase_run(
            "0-chief",
            inc1.incarnation,
            ProcedurePhase::Close,
            Some("0-chief"),
            102,
        )?;

        // Append two attempts (retry) with null workspace sentinel and distinct named workspace.
        let first_attempt = tx.procedures().append_attempt(&first_entry)?;
        let retry_attempt = tx.procedures().append_attempt(&NewProcedureAttempt {
            seat: "0-chief",
            incarnation: inc1.incarnation,
            phase: ProcedurePhase::Close,
            workspace: None,
            step_id: "handoff",
            step_revision: &handoff_revision,
            status: ProcedureAttemptStatus::Reported,
            actor: "0-chief",
            reader: None,
            reviewer: Some("0-advisor-1"),
            observed_target: Some("shift-close"),
            observed_revision: Some("rev-1"),
            evidence_ref: Some("mail://1"),
            reason: None,
            recorded_at: 104,
            recorded_at_ns: 10,
        })?;
        assert_eq!(first_attempt.attempt, 1);
        assert_eq!(retry_attempt.attempt, 2);

        // Close and pin incarnation 1's close phase to catalog rev 1.
        let pinned = tx.procedures().close_phase_run(&CloseProcedurePhase {
            seat: "0-chief",
            incarnation: inc1.incarnation,
            phase: ProcedurePhase::Close,
            state: ProcedurePhaseState::Complete,
            pinned_catalog_revision: Some(rev.catalog_revision),
            pinned_workspaces: &["orbit".to_owned()],
            closed_by: Some("0-chief"),
            closed_at: 105,
        })?;
        assert_eq!(pinned.state, ProcedurePhaseState::Complete);
        assert_eq!(pinned.pinned_catalog_revision, Some(1));
        assert!(tx.procedures().append_attempt(&first_entry).is_err());

        // Already-closed phase refuses re-close.
        assert!(
            tx.procedures()
                .close_phase_run(&CloseProcedurePhase {
                    seat: "0-chief",
                    incarnation: inc1.incarnation,
                    phase: ProcedurePhase::Close,
                    state: ProcedurePhaseState::Incomplete,
                    pinned_catalog_revision: Some(rev.catalog_revision),
                    pinned_workspaces: &[],
                    closed_by: Some("0-chief"),
                    closed_at: 106,
                })
                .is_err()
        );

        // Replacing occupant opens incarnation 2; prior attempts stay isolated on incarnation 1.
        let inc2 =
            tx.procedures()
                .open_incarnation("0-chief", Some("sess-b"), Some("admiral"), 110)?;
        assert_eq!(inc2.incarnation, 2);
        assert!(
            tx.procedures()
                .open_phase_run(
                    "0-chief",
                    inc1.incarnation,
                    ProcedurePhase::Start,
                    Some("0-chief"),
                    111,
                )
                .is_err()
        );

        // Record incomplete-close handoff atomically alongside room close.
        let item = ProcedureHandoffItem {
            seat: "paired-capt".to_owned(),
            incarnation: None,
            phase: ProcedurePhase::Close,
            workspace: Some("scribe".to_owned()),
            missing_assignment: false,
            step_id: "handoff".to_owned(),
            step_revision: Some(handoff_step.revision()),
            status: "absent".to_owned(),
            next_action: "Verify scribe health at next shift start.".to_owned(),
        };
        tx.procedures().record_handoff(&NewProcedureHandoff {
            owner: "next-chief",
            reason: "scribe captain absent at close",
            unresolved_items: &[item],
            next_actions: &["Inspect scribe on next shift".to_owned()],
            recorded_by: "0-chief",
            recorded_at: 120,
            recorded_at_ns: 99,
        })?;
        tx.close_room(120, "0-chief")?;
        Ok((inc1, resumed, inc2))
    })?;

    assert_eq!(inc1.incarnation, resumed.incarnation);
    assert_eq!(inc2.incarnation, 2);

    let snapshot = store.read()?;
    let incarnations = snapshot.procedures().incarnations("0-chief")?;
    assert_eq!(incarnations.len(), 2);
    assert_eq!(incarnations[0].replaced_at, Some(110));
    assert_eq!(incarnations[1].replaced_at, None);
    assert!(
        snapshot
            .procedures()
            .attempts("0-chief", inc2.incarnation, ProcedurePhase::Close)?
            .is_empty()
    );
    assert_eq!(
        snapshot
            .procedures()
            .all_attempts_for_seat("0-chief")?
            .len(),
        2
    );

    let handoff = snapshot
        .procedures()
        .latest_handoff()?
        .ok_or("missing handoff")?;
    assert_eq!(handoff.owner, "next-chief");
    assert_eq!(handoff.reason, "scribe captain absent at close");
    assert_eq!(handoff.unresolved_items.len(), 1);
    assert_eq!(handoff.unresolved_items[0].status, "absent");
    assert_eq!(handoff.next_actions, ["Inspect scribe on next shift"]);
    assert_eq!(snapshot.closure()?, Some((120, "0-chief".to_owned())));
    Ok(())
}
