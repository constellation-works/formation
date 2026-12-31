//! Group closure, archival and host fences.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
#[path = "support/group.rs"]
mod group;
#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use formation_store::contract::{ArtifactStatus, GroupChangeKind, GroupLifecycle, rfc3339};
use formation_store::{GroupId, HomeStore};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;

use group::{
    Home, LIEUTENANT, OPENING, PLAN, edited, history_kinds, save_close_fixture, write_report,
    write_summary,
};

/// Tables whose rows never show use, each with what writes it.
const HARMLESS_TABLES: &[(&str, &str)] = &[
    (
        "group_audit",
        "every command, beside the row that it changed",
    ),
    ("group_duty_snapshot", "opening"),
    (
        "group_history",
        "every change of the revision, beside the row that it changed",
    ),
    ("group_plan", "opening, and each change of the plan"),
    (
        "group_record",
        "opening, and each change of the group itself",
    ),
    (
        "group_roster_application",
        "opening, and each change of the roster",
    ),
    (
        "group_roster_route",
        "nothing now: older rosters named their routes",
    ),
    (
        "group_roster_seat_workspace",
        "opening, and each change of a seat's repositories",
    ),
    (
        "group_roster_workspace",
        "nothing now: older rosters described their repositories",
    ),
    (
        "group_seat_history",
        "joining and leaving, beside the row in group_seat that decides",
    ),
    ("home_store", "creating the database"),
    ("opening_attempt", "opening"),
];

/// Tables whose rows count by what they hold, each covered case by case below.
const CONDITIONAL_TABLES: &[&str] = &[
    "group_hook_waiter",
    "group_roster_seat",
    "group_seat",
    "group_seat_start",
    "group_sequence",
    "group_unit",
];

/// Tables where any row of the group means it was used.
const USED_TABLES: &[&str] = &[
    "group_artifact",
    "group_duty_event",
    "group_grant",
    "group_handoff_archive",
    "group_handoff_draft",
    "group_house_catalog",
    "group_house_subject",
    "group_import",
    "group_message",
    "group_mode",
    "group_predecessor",
    "group_request",
    "group_rule",
    "group_seat_card",
    "group_seat_card_line",
    "group_session_route",
    "group_transfer",
    "group_unit_private",
    "group_watch_failure",
    "group_watch_handover",
    "group_watch_notice",
    "group_watch_participant",
    "group_watch_reader",
    "group_watch_set",
];

#[test]
fn fresh_groups_close_with_cli_evidence_and_preserve_the_archive() {
    for incomplete in [None, Some("Follow up on missing duty and reports")] {
        let home = Home::new();
        home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Verify results\"\n");
        let plan = edited(|plan| {
            plan["units"]
                .as_array_mut()
                .unwrap()
                .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
        });
        home.open("new-close-workflow", &plan);
        home.join("0-colonel", OPENING);
        home.join("orbit-lt", LIEUTENANT);
        let evidence = home.root.path().join("results.txt");
        std::fs::write(&evidence, b"Verified fixture evidence").unwrap();
        let evidence = evidence.to_str().unwrap();
        let mut required = Vec::new();
        if incomplete.is_none() {
            let mut duty = vec![
                "duty",
                "report",
                "orbit-lt",
                "--group",
                "g-23",
                "--phase",
                "closing",
                "--generation",
                "1",
                "--reason",
                "Results ready",
                "--json",
            ];
            duty.extend(["--evidence-file", evidence]);
            let mut handoff = duty.clone();
            handoff[1] = "handoff";
            handoff.extend(["--to", "0-colonel"]);
            let event = home.ok_as(Some(LIEUTENANT), &handoff, b"");
            assert!(event["artifact"].is_string());
            let result = home.ok_as(Some(LIEUTENANT), &duty, b"");
            let id = result["artifact"].as_str().unwrap();
            required.push(format!("g-23/{id}"));
            duty[1] = "verify";
            duty.truncate(duty.len() - 2);
            let verified = home.ok_as(Some(OPENING), &duty, b"");
            assert_eq!(verified["artifact"], id);
            let report = home.ok_as(
                Some(LIEUTENANT),
                &[
                    "group",
                    "handoff",
                    "g-23",
                    "--unit",
                    "orbit",
                    "--write",
                    "--revision",
                    "0",
                    "--evidence-file",
                    evidence,
                    "--json",
                ],
                b"Reviewed results",
            );
            let report_id = report["drafts"][0]["evidence"][0]["artifact"]
                .as_str()
                .unwrap();
            required.push(format!("g-23/{report_id}"));
            write_summary(&home, "0", &["orbit=1"]);
        }
        home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--suspend",
                "--revision",
                "1",
                "--json",
            ],
            b"",
        );
        let mut inventory = json!({
            "admission_fence": {"id": "close-fence", "owner": "external-owner"},
            "reconciled": true, "active_writers": [],
            "evidence": required, "outstanding": [],
        });
        let path = home.root.path().join("close.json");
        let inventory_args = [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory-file",
            path.to_str().unwrap(),
        ];
        let save = |inventory: &Value| {
            write_inventory(&path, inventory);
            let mut args = inventory_args.to_vec();
            args.push("--json");
            home.ok_as(Some(OPENING), &args, b"")
        };
        let human_id = |session, args: &[&str]| {
            let mut command = home.command(Some(session));
            command.args(args).env("FORMATION_FORMAT", "human");
            let output = support::output_with_input(&mut command, home.root.path(), b"");
            assert!(output.status.success(), "{output:?}");
            let stdout = String::from_utf8(output.stdout).unwrap();
            stdout
                .trim_end()
                .strip_prefix("saved ")
                .and_then(|line| line.strip_suffix(" at group revision 2"))
                .unwrap()
                .to_owned()
        };
        if incomplete.is_some() {
            let accept_args = |revision, item| {
                [
                    "group",
                    "handoff",
                    "g-23",
                    "--accept",
                    item,
                    "--group-revision",
                    revision,
                ]
            };
            let gap = "duty/orbit-lt/closing";
            let mut stale = accept_args("1", gap).to_vec();
            stale.push("--json");
            home.refused_as(Some(LIEUTENANT), &stale, b"", "group_close_refused");
            let accept = |session, item| {
                let mut args = accept_args("2", item).to_vec();
                args.push("--json");
                home.ok_as(Some(session), &args, b"")
            };
            let acceptance = accept(LIEUTENANT, gap);
            assert_eq!(
                human_id(LIEUTENANT, &accept_args("2", gap)),
                acceptance["reference"]
            );
            assert_eq!(accept(LIEUTENANT, gap), acceptance);
            let correct = |receipt: &Value| receipt["reference"].as_str().unwrap().to_owned();
            let wrong_author = accept(OPENING, gap);
            let wrong_gap = accept(LIEUTENANT, "another-gap");
            for wrong in [
                correct(&wrong_author),
                correct(&wrong_gap),
                format!("g-24/{}", acceptance["artifact_id"].as_str().unwrap()),
            ] {
                inventory["outstanding"] = json!([{
                    "item": gap, "successor": "orbit-lt", "next_action": "Verify candidate",
                    "acceptance": wrong,
                }]);
                let attempted = save(&inventory);
                let id = attempted["artifact_id"].as_str().unwrap();
                let output = home.run_as(Some(OPENING), &close_args(id, incomplete), b"");
                assert!(!output.status.success(), "{output:?}");
                assert!(String::from_utf8_lossy(&output.stderr).contains("successor acceptance"));
            }
            inventory["outstanding"] = json!(
                [
                    (gap, acceptance),
                    ("handoff/orbit", accept(LIEUTENANT, "handoff/orbit")),
                    ("handoff-summary", accept(LIEUTENANT, "handoff-summary")),
                ]
                .map(|(item, accepted)| json!({
                    "item": item, "successor": "orbit-lt", "next_action": "Verify candidate",
                    "acceptance": accepted["reference"],
                }))
            );
        }
        let saved = save(&inventory);
        assert_eq!(save(&inventory), saved);
        let human_inventory = human_id(OPENING, &inventory_args);
        assert_eq!(human_inventory, saved["artifact_id"]);
        let id = human_inventory.as_str();
        let error = close_without_checker(&home, id, incomplete).unwrap_err();
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("closer_confirmation"),
            "{error}"
        );
        let archived =
            close_with_port(&home, id, incomplete, "external-owner", true, i64::MAX).unwrap();
        let kind = if incomplete.is_some() {
            "incomplete"
        } else {
            "verified"
        };
        assert_eq!(archived["revision"], 3);
        assert_eq!(archived["closure"]["kind"], kind);
        for reference in required {
            assert!(
                archived["evidence"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(reference))
            );
        }
        assert_eq!(
            home.ok_as(Some(OPENING), &close_args(id, incomplete), b""),
            archived
        );

        let archive_args = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
        let mut archive = home.command(None);
        archive.args(archive_args);
        let output = support::on_terminal(archive);
        assert!(output.status.success(), "{}", output.stderr);
        let source_view: Value = serde_json::from_str(&output.stdout).unwrap();
        if incomplete.is_some() {
            assert!(source_view["gaps"].as_array().unwrap().iter().any(|gap| {
                gap["id"] == "duty/orbit-lt/closing" && gap["successor"] == "orbit-lt"
            }));
        }
        let opening_args = [
            "group",
            "add",
            "--attempt",
            "successor",
            "--scribe-id",
            "g-24",
            "--from",
            "g-23",
            "--json",
        ];
        let open_successor = || {
            let mut command = home.command(None);
            command.args(opening_args);
            let output = support::on_terminal_with_input(command, home.root.path(), &plan);
            assert!(output.status.success(), "{}", output.stderr);
            serde_json::from_str::<Value>(&output.stdout).unwrap()
        };
        let opening = open_successor();
        assert_eq!(opening["predecessor"]["group"], "g-23");
        assert_eq!(opening["predecessor"]["revision"], 3);
        assert_eq!(open_successor()["predecessor"], opening["predecessor"]);
        home.ok_as(
            Some("successor-session"),
            &["mail", "join", "orbit-lt", "--group", "g-24", "--json"],
            b"",
        );
        let successor_view = home.ok_as(Some("successor-session"), &archive_args, b"");
        assert_eq!(successor_view["revision"], 3);
        assert_eq!(
            successor_view["closure"]["kind"],
            source_view["closure"]["kind"]
        );
        if incomplete.is_some() {
            assert!(
                successor_view["gaps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|gap| {
                        gap["id"] == "duty/orbit-lt/closing" && gap["successor"] == "orbit-lt"
                    })
            );
        } else {
            assert_eq!(
                successor_view["drafts"][0]["evidence"],
                source_view["drafts"][0]["evidence"]
            );
        }
    }
}

#[test]
fn refused_handoff_reports_publish_no_attachment_and_a_retry_reuses_it() {
    let home = Home::new();
    home.open("refused-report", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let attachment = home.root.path().join("results.txt");
    std::fs::write(&attachment, b"Verified fixture evidence").unwrap();
    let attachment = attachment.to_str().unwrap();
    let missing = home.root.path().join("absent.txt");
    let missing = missing.to_str().unwrap();
    // Resolves to the valid attachment, so only the traversal rule can refuse it.
    std::fs::create_dir(home.root.path().join("sub")).unwrap();
    let traversal = home.root.path().join("sub/../results.txt");
    let traversal = traversal.to_str().unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    let artifacts = || {
        let group = GroupId::try_new("g-23").unwrap();
        let snapshot = store.read().unwrap();
        snapshot.group(&group).unwrap().artifacts().list().unwrap()
    };
    let report = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "0",
        "--evidence-file",
        attachment,
        "--json",
    ];

    // Refusals known before storing leave nothing; later ones leave only an unpublished intent.
    for (extra, body, stored) in [
        (["--evidence", "g-23/a-999999"], "Results", 0),
        (["--review", "orbit"], "Results", 0),
        (["--evidence-file", attachment], "  \n", 1),
        (["--evidence-file", missing], "Results", 1),
        (["--evidence-file", traversal], "Results", 1),
        (["--review", "orbit=1"], "Results", 1),
    ] {
        let mut args = report.to_vec();
        args.extend(extra);
        let out = home.run_as(Some(LIEUTENANT), &args, body.as_bytes());
        assert!(!out.status.success(), "{args:?}: {out:?}");
        let rows = artifacts();
        assert_eq!(rows.len(), stored, "{args:?}: {rows:?}");
        assert!(
            rows.iter().all(|row| row.status != ArtifactStatus::Ready),
            "{args:?}: {rows:?}"
        );
    }

    let filed = home.ok_as(Some(LIEUTENANT), &report, b"Results");
    let rows = artifacts();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].status, ArtifactStatus::Ready);
    assert_eq!(
        filed["drafts"][0]["evidence"],
        json!([{"group": "g-23", "artifact": rows[0].artifact_id.as_str()}])
    );
}

#[test]
fn group_close_checks_authority_leases_and_durable_evidence_before_a_retryable_archive() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    home.open("close-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let report = save_close_fixture(&home, "result", OPENING, 1, b"reviewed output");
    let evidence = format!("g-23/{}", report["artifact_id"].as_str().unwrap());
    let receipt = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true,
        "active_writers": [],
        "evidence": [],
        "outstanding": []
    });
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let mut active_inventory = receipt.clone();
    active_inventory["active_writers"] = json!(["task-1"]);
    let writer = save_close_fixture(
        &home,
        "writers",
        OPENING,
        2,
        serde_json::to_string(&active_inventory).unwrap().as_bytes(),
    );
    let inventory = save_close_fixture(
        &home,
        "close",
        OPENING,
        2,
        serde_json::to_string(&receipt).unwrap().as_bytes(),
    );
    let key = inventory["artifact_id"].as_str().unwrap();
    let args = |key| {
        [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory",
            key,
            "--json",
        ]
    };
    home.refused(&args(key), b"", "close_confirmation_required");
    let mut close = args(key).to_vec();
    close.push("--confirm");
    home.refused_as(Some(LIEUTENANT), &close, b"", "colonel_required");
    let missing_report = home.run_as(Some(OPENING), &close, b"");
    assert!(!missing_report.status.success());
    assert!(String::from_utf8_lossy(&missing_report.stderr).contains("handoff/orbit"));
    write_report(&home, "orbit", LIEUTENANT, "0", Some(&evidence));
    for unit in ["formation", "scribe", "canon"] {
        let session = format!("{unit}-handoff-session");
        home.join(&format!("{unit}-lt"), &session);
        write_report(&home, unit, &session, "0", None);
    }
    let initial_summary = ["orbit=1", "formation=1", "scribe=1", "canon=1"];
    write_summary(&home, "0", &initial_summary);
    let denied = ["group", "handoff", "g-23", "--unit", "formation", "--json"];
    home.refused_as(Some(LIEUTENANT), &denied, b"", "group_handoff_refused");
    let denied_write = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "formation",
        "--write",
        "--revision",
        "1",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &denied_write,
        b"out of scope",
        "group_handoff_refused",
    );
    let stale_write = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "0",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &stale_write,
        b"stale edit",
        "stale_handoff_revision",
    );
    write_report(&home, "orbit", LIEUTENANT, "1", Some(&evidence));
    let stale = home.run_as(Some(OPENING), &close, b"");
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("handoff-review/orbit"));
    write_summary(
        &home,
        "1",
        &["orbit=2", "formation=1", "scribe=1", "canon=1"],
    );
    let mut active = args(writer["artifact_id"].as_str().unwrap()).to_vec();
    active.push("--confirm");
    home.refused_as(Some(OPENING), &active, b"", "group_close_refused");

    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let (reader, _) = store
        .write_group(&id, |tx| {
            tx.watch_reader().register("orbit-lt", 1234, 1, i64::MAX)
        })
        .unwrap();
    home.refused_as(Some(OPENING), &close, b"", "group_close_refused");
    store
        .write_group(&id, |tx| tx.watch_reader().leave(reader, 1))
        .unwrap();

    // Removing original scratch leaves verification possible. Removing the durable bytes
    // blocks close until the exact content is restored.
    let saved = home
        .path()
        .join("groups")
        .join("g-23")
        .join("artifacts")
        .join(report["artifact_id"].as_str().unwrap())
        .join(report["file_name"].as_str().unwrap());
    let retained = saved.with_extension("retained");
    std::fs::rename(&saved, &retained).unwrap();
    home.refused_as(Some(OPENING), &close, b"", "group_close_refused");
    std::fs::rename(&retained, &saved).unwrap();
    // A matching report on the invoking caller's PATH cannot attest the external lease.
    let caller_bin = home.root.bin();
    std::fs::create_dir_all(&caller_bin).unwrap();
    let forged = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": 2, "active": true, "valid_until": i64::MAX, "active_writers": [],
    });
    let ran = home.root.path().join("forged-verifier-ran");
    let forged = format!(
        "#!/bin/sh\n: > '{}'\nprintf '%s\\n' '{}'\n",
        ran.display(),
        forged
    );
    support::write_executable(&caller_bin.join("formation-close-fence"), forged.as_bytes());
    // The built binary reads the real system path, which may hold no checker, a working one or
    // a broken one. Each refuses at the fence without running the caller's verifier.
    let refused_at_fence = |output: Output| {
        assert!(!output.status.success(), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused");
        assert!(
            error["error"].as_str().unwrap().contains("fence"),
            "{error}"
        );
        assert!(!ran.exists(), "the caller's verifier ran");
        assert_eq!(home.show("g-23")["status"], "suspended");
    };
    refused_at_fence(home.run_as(Some(OPENING), &close, b""));
    // Relocating the Formation executable beside a caller-owned verifier cannot
    // change the system authority path either.
    let relocated = caller_bin.join("formation");
    std::fs::copy(env!("CARGO_BIN_EXE_formation"), &relocated).unwrap();
    std::fs::write(caller_bin.join("owner"), "external-owner\n").unwrap();
    let mut command = home.command_for(&relocated, Some(OPENING));
    command.args(&close);
    refused_at_fence(support::output_with_input(
        &mut command,
        home.root.path(),
        b"",
    ));
    for (owner, active, valid_until) in [
        ("external-owner", true, 1),
        ("external-owner", false, i64::MAX),
        ("different-owner", true, i64::MAX),
    ] {
        let error = close_with_port(&home, key, None, owner, active, valid_until).unwrap_err();
        assert_eq!(error["code"], "group_close_refused");
    }
    let archived = close_with_port(&home, key, None, "external-owner", true, i64::MAX).unwrap();
    assert_eq!(archived["revision"], 3);
    assert_eq!(archived["closure"]["kind"], "verified");
    assert_eq!(archived["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(home.ok_as(Some(OPENING), &close, b""), archived);
    home.refused_as(Some(LIEUTENANT), &close, b"", "group_close_refused");
    assert_eq!(
        history_kinds(&home.path())
            .iter()
            .filter(|kind| **kind == GroupChangeKind::Close)
            .count(),
        1
    );
    assert!(saved.is_file());
    let snapshot = store.read().unwrap();
    let archive = snapshot
        .group(&id)
        .unwrap()
        .handoff_archive()
        .unwrap()
        .unwrap();
    assert_eq!(archive.revision, 3);
    assert_eq!(archive.drafts.len(), 5);
    let mut archive_view = home.command(None);
    archive_view.args(["group", "handoff", "g-23", "--json"]);
    let output = support::on_terminal(archive_view);
    assert!(output.status.success(), "{}", output.stderr);
    let view: Value = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(view["revision"], 3);
    assert_eq!(view["closure"]["kind"], "verified");
    let late = [
        "group",
        "handoff",
        "g-23",
        "--unit",
        "orbit",
        "--write",
        "--revision",
        "2",
        "--json",
    ];
    home.refused_as(
        Some(LIEUTENANT),
        &late,
        b"late edit",
        "group_handoff_refused",
    );
}

/// Write a close inventory with a fixed mode. The CLI refuses a file writable by group or other
/// users, so the mode must not follow the umask.
fn write_inventory(path: &Path, inventory: &Value) {
    std::fs::write(path, inventory.to_string()).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn close_args<'a>(id: &'a str, incomplete: Option<&'a str>) -> Vec<&'a str> {
    let mut args = vec![
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory",
        id,
        "--confirm",
        "--json",
    ];
    if let Some(reason) = incomplete {
        args.extend(["--incomplete", reason]);
    }
    args
}

#[test]
fn incomplete_group_close_requires_bound_acceptance_and_keeps_pinned_waivers() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Finish the report\"\n");
    let plan = edited(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
    });
    home.open("incomplete-fixture", &plan);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let snap = store.read().unwrap();
    let group = snap.group(&id).unwrap();
    let generation = group
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation
        .to_string();
    let digest = group.pinned_duty().unwrap().unwrap().digest;
    drop(snap);
    home.ok_as(
        Some(OPENING),
        &[
            "duty",
            "waive",
            "orbit-lt",
            "--group",
            "g-23",
            "--phase",
            "closing",
            "--generation",
            &generation,
            "--reason",
            "original closing waiver",
            "--json",
        ],
        b"",
    );
    home.write_duty(b"[duty.global]\n");
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let mut inventory = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true,
        "active_writers": [],
        "evidence": [],
        "outstanding": [],
    });
    let acceptance = |session: &str, name: &str, item: &str, stored_revision| {
        let saved = save_close_fixture(
            &home,
            name,
            session,
            stored_revision,
            json!({"group":"g-23","revision":2,"item":item})
                .to_string()
                .as_bytes(),
        );
        format!("g-23/{}", saved["artifact_id"].as_str().unwrap())
    };
    let mut capture =
        |name: &str, accepted: &[(&str, String)]| {
            inventory["outstanding"] =
                json!(accepted.iter().map(|(item, reference)| json!({
            "item": item, "successor": "orbit-lt", "next_action": "Verify candidate",
            "acceptance": reference,
        })).collect::<Vec<_>>());
            let saved = save_close_fixture(
                &home,
                name,
                OPENING,
                2,
                serde_json::to_string(&inventory).unwrap().as_bytes(),
            );
            saved["artifact_id"].as_str().unwrap().to_owned()
        };
    let duty = "duty/orbit-lt/closing";
    let wrong = capture(
        "wrong-inventory",
        &[(duty, acceptance(OPENING, "wrong-author", duty, 2))],
    );
    let stale = capture(
        "stale-inventory",
        &[(duty, acceptance(LIEUTENANT, "stale-revision", duty, 1))],
    );
    let unrelated = capture(
        "unrelated-inventory",
        &[(
            "orbit-work",
            acceptance(LIEUTENANT, "unrelated-acceptance", "orbit-work", 2),
        )],
    );
    let key = capture(
        "handoff-inventory",
        &[
            (duty, acceptance(LIEUTENANT, "right-author", duty, 2)),
            (
                "handoff/orbit",
                acceptance(LIEUTENANT, "accept-orbit", "handoff/orbit", 2),
            ),
            (
                "handoff-summary",
                acceptance(LIEUTENANT, "accept-summary", "handoff-summary", 2),
            ),
        ],
    );
    let args = |id| {
        [
            "group",
            "close",
            "g-23",
            "--revision",
            "2",
            "--inventory",
            id,
            "--confirm",
            "--json",
        ]
    };
    let mut incomplete = args(&wrong).to_vec();
    incomplete.extend(["--incomplete", "Duty audit pending"]);
    home.refused_as(Some(OPENING), &incomplete, b"", "group_close_refused");
    let mut stale_close = args(&stale).to_vec();
    stale_close.extend(["--incomplete", "Duty audit pending"]);
    let refusal = home.run_as(Some(OPENING), &stale_close, b"");
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert_eq!(error["code"], "group_close_refused");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("successor acceptance must be stored at the inventory revision")
    );
    let mut missing = args(&unrelated).to_vec();
    missing.extend(["--incomplete", "Wrong item"]);
    let refusal = home.run_as(Some(OPENING), &missing, b"");
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("missing successor acceptance")
    );
    home.refused_as(Some(OPENING), &args(&key), b"", "group_close_refused");
    let mut incomplete = args(&key).to_vec();
    incomplete.extend(["--incomplete", "Duty audit pending"]);
    let archived = close_with_port(
        &home,
        &key,
        Some("Duty audit pending"),
        "external-owner",
        true,
        i64::MAX,
    )
    .unwrap();
    assert_eq!(archived["closure"]["kind"], "incomplete");
    assert_eq!(archived["closure"]["successors"], json!(["orbit-lt"]));
    assert!(
        archived["closure"]["reason"]
            .as_str()
            .unwrap()
            .contains("closing duty")
    );
    assert!(
        archived["closure"]["reason"]
            .as_str()
            .unwrap()
            .contains("handoff/orbit")
    );
    let mut archive_view = home.command(None);
    archive_view.args(["group", "handoff", "g-23", "--json"]);
    let output = support::on_terminal(archive_view);
    assert!(output.status.success(), "{}", output.stderr);
    let view: Value = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(view["revision"], 3);
    assert_eq!(view["available"], false);
    assert_eq!(view["closure"]["kind"], "incomplete");
    assert_eq!(view["closure"]["successors"], json!(["orbit-lt"]));
    assert!(
        view["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["id"] == "handoff/orbit" && entry["successor"] == "orbit-lt" })
    );
    let mut markdown = home.command(None);
    markdown.args(["group", "handoff", "g-23", "--markdown"]);
    let output = support::on_terminal(markdown);
    assert!(output.status.success(), "{}", output.stderr);
    assert!(output.stdout.contains("Closure incomplete"));
    assert!(output.stdout.contains("Accepting successors orbit-lt"));
    assert!(output.stdout.contains("`handoff/orbit`"));
    let snap = store.read().unwrap();
    let group = snap.group(&id).unwrap();
    let history = group.duty_history("orbit-lt").unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].digest, digest);
    assert_eq!(
        history[0].action,
        formation_store::contract::duty::Action::Waive
    );
    assert_eq!(group.pinned_duty().unwrap().unwrap().digest, digest);
}

#[test]
fn verified_group_close_reports_pending_mode_handoffs_as_gaps() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    home.open("pending-mode-fixture", PLAN);
    home.join("0-colonel", OPENING);
    let pending = home.ok_as(
        Some(OPENING),
        &[
            "unit", "update", "orbit", "--mode", "defend", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert!(pending["accepted_by"].is_null());
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "2",
            "--json",
        ],
        b"",
    );
    let inventory = json!({
        "admission_fence": {"id":"close-fence", "owner":"external-owner"},
        "reconciled": true, "active_writers": [], "evidence": [], "outstanding": []
    });
    let receipt = save_close_fixture(
        &home,
        "pending-mode-inventory",
        OPENING,
        3,
        inventory.to_string().as_bytes(),
    );
    let key = receipt["artifact_id"].as_str().unwrap();
    let refusal = home.run_as(
        Some(OPENING),
        &[
            "group",
            "close",
            "g-23",
            "--revision",
            "3",
            "--inventory",
            key,
            "--confirm",
            "--json",
        ],
        b"",
    );
    assert!(!refusal.status.success());
    let error: Value = serde_json::from_slice(&refusal.stderr).unwrap();
    assert!(error["error"].as_str().unwrap().contains("mode/orbit"));
    assert_eq!(home.show("g-23")["status"], "suspended");
}

/// The whole path on a host without a fence checker: open, suspend, close on the closer's word,
/// and open a successor that reads the handoff. The checker's state comes from the close port
/// fixture, never from this host.
#[test]
fn a_group_closes_on_the_closers_confirmation_and_hands_off_to_its_successor() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    let plan = edited(|plan| {
        plan["units"]
            .as_array_mut()
            .unwrap()
            .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
    });
    home.open("confirmed-close", &plan);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    write_report(&home, "orbit", LIEUTENANT, "0", None);
    write_summary(&home, "0", &["orbit=1"]);
    let suspend = [
        "group",
        "update",
        "g-23",
        "--suspend",
        "--revision",
        "1",
        "--json",
    ];
    home.ok(&suspend, b"");

    let path = home.root.path().join("inventory.json");
    let save_args = [
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory-file",
        path.to_str().unwrap(),
        "--json",
    ];
    let inventory = |confirmation: Value| {
        json!({
            "reconciled": true, "active_writers": [], "evidence": [], "outstanding": [],
            "closer_confirmation": confirmation,
        })
    };
    let confirmed = json!({"revision": 2, "no_outside_writers": true});
    for wrong in [
        json!({"revision": 1, "no_outside_writers": true}),
        json!({"revision": 2, "no_outside_writers": false}),
    ] {
        write_inventory(&path, &inventory(wrong));
        home.refused_as(Some(OPENING), &save_args, b"", "group_close_refused");
    }
    for (field, value, reason) in [
        ("reconciled", None, "missing field `reconciled`"),
        (
            "evidence",
            Some(json!("none")),
            "invalid type: string \"none\"",
        ),
        ("notes", Some(json!([])), "unknown field `notes`"),
    ] {
        let mut document = inventory(confirmed.clone());
        let fields = document.as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(field.to_owned(), value),
            None => fields.remove(field),
        };
        write_inventory(&path, &document);
        let out = home.run_as(Some(OPENING), &save_args, b"");
        assert_eq!(out.status.code(), Some(1), "{field}: {out:?}");
        let error = String::from_utf8(out.stderr).unwrap().replace("\\\"", "\"");
        assert!(error.contains(reason), "{field}: {error}");
    }
    let save = |document: &Value| {
        write_inventory(&path, document);
        let saved = home.ok_as(Some(OPENING), &save_args, b"");
        saved["artifact_id"].as_str().unwrap().to_owned()
    };
    let refused = |key: &str, message: &str| {
        let error = close_without_checker(&home, key, None).unwrap_err();
        assert_eq!(error["code"], "group_close_refused");
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
        assert_eq!(home.show("g-23")["status"], "suspended");
    };
    refused(
        &save(&inventory(Value::Null)),
        r#""closer_confirmation": {"revision": 2, "no_outside_writers": true}"#,
    );
    let mut busy = inventory(confirmed.clone());
    busy["active_writers"] = json!(["task-1"]);
    let writer = save_close_fixture(&home, "busy", OPENING, 2, busy.to_string().as_bytes());
    refused(
        writer["artifact_id"].as_str().unwrap(),
        "writers remain active",
    );
    let document = inventory(confirmed);
    let other = save_close_fixture(
        &home,
        "other",
        LIEUTENANT,
        2,
        document.to_string().as_bytes(),
    );
    refused(
        other["artifact_id"].as_str().unwrap(),
        "saved by the closing seat",
    );

    let key = save(&document);
    // An installed checker decides, whatever the closer confirmed.
    for (installed, message) in [
        ("trusted", "admission_fence"),
        ("untrusted", "untrusted checker"),
    ] {
        let port = json!({
            "inventory": key, "incomplete": null, "owner": "external-owner",
            "observation": {}, "installed": installed,
        });
        let error = run_close_port(&home, port).unwrap_err();
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
    }
    let mut both = document.clone();
    both["admission_fence"] = json!({"id": "close-fence", "owner": "external-owner"});
    let both = save(&both);
    let failing = json!({
        "inventory": both, "incomplete": null, "owner": "external-owner",
        "observation": {}, "installed": "failing",
    });
    let error = run_close_port(&home, failing).unwrap_err();
    assert_eq!(error["message"], "checker failed", "{error}");
    close_with_port(&home, &both, None, "external-owner", false, i64::MAX).unwrap_err();
    assert_eq!(home.show("g-23")["status"], "suspended");

    let archived = close_without_checker(&home, &key, None).unwrap();
    assert_eq!(archived["revision"], 3);
    let shown = home.show("g-23");
    let reason = shown["close_reason"].as_str().unwrap();
    assert_eq!(archived["closure"]["reason"], reason);
    let stated = reason
        .strip_prefix("verified close. Stated by 0-colonel at ")
        .unwrap_or_else(|| panic!("{reason}"));
    let (at, rest) = stated.split_once(' ').unwrap();
    assert!(at.ends_with('Z') && at.contains('T'), "{reason}");
    assert_eq!(
        rest,
        "for revision 2: no outside writer still works for this group. \
         This is the closer's statement, not a verified observation"
    );
    assert_eq!(
        home.ok_as(Some(OPENING), &close_args(&key, None), b""),
        archived
    );

    let mut open = home.command(None);
    open.args(["group", "add", "--attempt", "next"]).args([
        "--scribe-id",
        "g-24",
        "--from",
        "g-23",
        "--json",
    ]);
    let opened = support::on_terminal_with_input(open, home.root.path(), &plan);
    assert!(opened.status.success(), "{}", opened.stderr);
    let opened: Value = serde_json::from_str(&opened.stdout).unwrap();
    assert_eq!(
        opened["predecessor"],
        json!({"group": "g-23", "revision": 3, "handoff_available": true})
    );
    home.ok_as(
        Some("successor-session"),
        &["mail", "join", "orbit-lt", "--group", "g-24", "--json"],
        b"",
    );
    let read = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
    let handoff = home.ok_as(Some("successor-session"), &read, b"");
    assert_eq!(handoff["drafts"][0]["body"], "Scoped platoon results");
}

#[test]
fn closing_duties_follow_seats_that_joined_and_skip_a_planned_retirement() {
    for verified_before_release in [false, true] {
        let home = Home::new();
        home.write_duty(b"[duty.global]\n[duty.major]\nclosing=\"Finish work\"\n");
        let plan = edited(|plan| {
            plan["units"]
                .as_array_mut()
                .unwrap()
                .retain(|unit| matches!(unit["id"].as_str(), Some("hq" | "orbit")));
            plan["advisors"] = json!(
                ["never", "unbound", "retired"]
                    .map(|id| json!({"id": id, "rank": "major", "subject": id}))
            );
        });
        home.open("closing-participation", &plan);
        home.join("0-colonel", OPENING);
        home.join("orbit-lt", LIEUTENANT);
        let evidence = home.root.path().join("closing-evidence.txt");
        std::fs::write(&evidence, b"finished").unwrap();
        for seat in ["0-maj-unbound", "0-maj-retired"] {
            let session = format!("{seat}-session");
            home.join(seat, &session);
            if !verified_before_release {
                continue;
            }
            let mut duty = vec![
                "duty",
                "report",
                seat,
                "--group",
                "g-23",
                "--phase",
                "closing",
                "--generation",
                "1",
                "--reason",
                "finished",
                "--json",
            ];
            duty.extend(["--evidence-file", evidence.to_str().unwrap()]);
            home.ok_as(Some(&session), &duty, b"");
            duty[1] = "verify";
            duty.truncate(duty.len() - 2);
            home.ok_as(Some(OPENING), &duty, b"");
        }
        let mut unbind = home.command(None);
        unbind.args(["mail", "join", "0-maj-unbound", "--group", "g-23", "--json"]);
        let unbound = support::on_terminal(unbind);
        assert!(unbound.status.success(), "{}", unbound.stderr);
        for seat in ["0-maj-never", "0-maj-retired"] {
            home.ok(
                &[
                    "roster",
                    "retire",
                    seat,
                    "--group",
                    "g-23",
                    "--confirm",
                    "--json",
                ],
                b"",
            );
        }
        write_report(&home, "orbit", LIEUTENANT, "0", None);
        write_summary(&home, "0", &["orbit=1"]);

        let revision = home.show("g-23")["revision"].as_u64().unwrap();
        let suspended = home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                &revision.to_string(),
                "--suspend",
                "--json",
            ],
            b"",
        );
        let owed = ["0-maj-retired", "0-maj-unbound"];
        let gaps = suspended["closing_duty_gaps"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut gaps = gaps
            .iter()
            .map(|gap| gap.as_str().unwrap().split(' ').next().unwrap())
            .collect::<Vec<_>>();
        gaps.sort_unstable();
        let expected = owed.map(|seat| format!("duty/{seat}/closing"));
        if verified_before_release {
            assert!(gaps.is_empty(), "{suspended}");
        } else {
            assert_eq!(gaps, expected, "{suspended}");
        }

        let revision = revision + 1;
        let receipt = json!({
            "admission_fence": {"id": "close-fence", "owner": "external-owner"},
            "reconciled": true, "active_writers": [], "evidence": [], "outstanding": [],
        })
        .to_string();
        let inventory = save_close_fixture(
            &home,
            "participation-inventory",
            OPENING,
            revision,
            receipt.as_bytes(),
        );
        let closed = close_at_revision(&home, inventory["artifact_id"].as_str().unwrap(), revision);
        if verified_before_release {
            assert_eq!(closed.unwrap()["closure"]["kind"], "verified");
        } else {
            let error = closed.unwrap_err();
            let message = error["message"].as_str().unwrap();
            for gap in &expected {
                assert!(message.contains(gap), "{error}");
            }
            assert!(!message.contains("duty/0-maj-never"), "{error}");
        }
    }
}

#[test]
fn group_close_names_blocking_seats_and_ignores_stale_busy_marks() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    let plan = edited(|plan| {
        plan["units"].as_array_mut().unwrap().retain(|unit| {
            matches!(
                unit["id"].as_str(),
                Some("hq" | "orbit" | "formation" | "canon")
            )
        });
    });
    home.open("stale-busy-close", &plan);
    home.join("0-colonel", OPENING);
    for unit in ["orbit", "formation", "canon"] {
        let session = format!("{unit}-stale-busy-session");
        home.join(&format!("{unit}-lt"), &session);
        write_report(&home, unit, &session, "0", None);
    }
    write_summary(&home, "0", &["orbit=1", "formation=1", "canon=1"]);
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--suspend",
            "--revision",
            "1",
            "--json",
        ],
        b"",
    );
    let inventory = json!({
        "closer_confirmation": {"revision": 2, "no_outside_writers": true},
        "reconciled": true,
        "active_writers": [],
        "evidence": [],
        "outstanding": [],
    });
    let saved = save_close_fixture(
        &home,
        "stale-busy-inventory",
        OPENING,
        2,
        serde_json::to_string(&inventory).unwrap().as_bytes(),
    );
    let key = saved["artifact_id"].as_str().unwrap();
    let close = close_args(key, None);
    let refused = || {
        let output = home.run_as(Some(OPENING), &close, b"");
        assert!(!output.status.success(), "{output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused", "{error}");
        error["error"].as_str().unwrap().to_owned()
    };

    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap();
    let recent = now - 60;
    let inside = now - 3500;
    let outside = now - 3660;
    let stale = now - 19 * 3600;
    let recent_rfc = rfc3339(recent).unwrap();
    let inside_rfc = rfc3339(inside).unwrap();
    let stale_rfc = rfc3339(stale).unwrap();

    // Active busy mark and stale busy + wake reservation block; stale busy alone does not.
    home.sql(&format!(
        "UPDATE group_seat SET hook_provider = 'codex', hook_busy = 1, wake_requested = 0, \
         seen = {recent} WHERE name = 'orbit-lt';
         UPDATE group_seat SET hook_provider = 'codex', hook_busy = 1, wake_requested = 0, \
         seen = {stale} WHERE name = 'formation-lt';
         UPDATE group_seat SET hook_provider = 'codex', hook_busy = 1, wake_requested = 1, \
         seen = {stale} WHERE name = 'canon-lt';"
    ));
    let message = refused();
    assert!(message.contains("1 hour"), "{message}");
    assert!(
        message.contains(&format!(
            "canon-lt (has a wake reservation, last seen {stale_rfc}; \
             retire with `formation roster retire canon-lt --confirm --group g-23`)"
        )),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "orbit-lt (busy, last seen {recent_rfc}; \
             retire with `formation roster retire orbit-lt --confirm --group g-23`)"
        )),
        "{message}"
    );
    assert!(!message.contains("formation-lt"), "{message}");

    // Active busy + wake reservation and a never-seen wake reservation both report accurately.
    home.sql(&format!(
        "UPDATE group_seat SET hook_busy = 1, wake_requested = 1, seen = {recent} \
         WHERE name = 'orbit-lt';
         UPDATE group_seat SET hook_busy = 0, wake_requested = 1, seen = 0 \
         WHERE name = 'canon-lt';"
    ));
    let message = refused();
    assert!(
        message.contains(
            "canon-lt (has a wake reservation, last seen never; \
             retire with `formation roster retire canon-lt --confirm --group g-23`)"
        ),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "orbit-lt (busy and has a wake reservation, last seen {recent_rfc}; \
             retire with `formation roster retire orbit-lt --confirm --group g-23`)"
        )),
        "{message}"
    );
    assert!(!message.contains("formation-lt"), "{message}");

    // Just inside the 1-hour limit still blocks; just outside or never seen does not.
    home.sql(&format!(
        "UPDATE group_seat SET hook_busy = 1, wake_requested = 0, seen = {inside} \
         WHERE name = 'canon-lt';
         UPDATE group_seat SET hook_busy = 1, wake_requested = 0, seen = {outside} \
         WHERE name = 'orbit-lt';
         UPDATE group_seat SET hook_busy = 1, wake_requested = 0, seen = 0 \
         WHERE name = 'formation-lt';"
    ));
    let message = refused();
    assert!(
        message.contains(&format!(
            "canon-lt (busy, last seen {inside_rfc}; \
             retire with `formation roster retire canon-lt --confirm --group g-23`)"
        )),
        "{message}"
    );
    assert!(!message.contains("orbit-lt"), "{message}");
    assert!(!message.contains("formation-lt"), "{message}");

    // Once every busy mark is stale (19h, just past 1h, or never seen), close succeeds.
    home.sql(&format!(
        "UPDATE group_seat SET hook_busy = 1, wake_requested = 0, seen = {stale} \
         WHERE name = 'canon-lt';"
    ));
    let archived = close_without_checker(&home, key, None).unwrap();
    assert_eq!(archived["revision"], 3, "{archived}");
    assert_eq!(archived["closure"]["kind"], "verified", "{archived}");
}

// A system-wide installation requires root. Run the public core command through its
// host port in a fixture subprocess so the test never alters process env or /etc.
fn close_with_port(
    home: &Home,
    inventory: &str,
    incomplete: Option<&str>,
    owner: &str,
    active: bool,
    valid_until: i64,
) -> Result<Value, Value> {
    let observation = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": 2, "active": active, "valid_until": valid_until, "active_writers": []
    });
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": incomplete, "owner": owner,
            "observation": observation, "installed": "trusted",
        }),
    )
}

/// Close as [`close_with_port`] does, under a live fence for a later suspended revision.
fn close_at_revision(home: &Home, inventory: &str, revision: u64) -> Result<Value, Value> {
    let observation = json!({
        "id": "close-fence", "owner": "external-owner", "group": "g-23",
        "revision": revision, "active": true, "valid_until": i64::MAX, "active_writers": []
    });
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": null, "owner": "external-owner",
            "observation": observation, "installed": "trusted",
        }),
    )
}

/// Close as [`close_with_port`] does, on a host with no checker installed.
fn close_without_checker(
    home: &Home,
    inventory: &str,
    incomplete: Option<&str>,
) -> Result<Value, Value> {
    run_close_port(
        home,
        json!({
            "inventory": inventory, "incomplete": incomplete, "owner": "external-owner",
            "observation": {}, "installed": "absent",
        }),
    )
}

fn run_close_port(home: &Home, mut input: Value) -> Result<Value, Value> {
    let result_path = home.root.path().join("close-port-result.json");
    input["result_path"] = json!(result_path);
    let test_binary = std::env::current_exe().unwrap();
    let mut command = home.command_for(&test_binary, Some(OPENING));
    command
        .env("FORMATION_CLOSE_PORT_FIXTURE", input.to_string())
        .args([
            "--exact",
            "close_port_fixture_entry",
            "--nocapture",
            "--ignored",
        ]);
    let out = support::output_with_input(&mut command, home.root.path(), b"");
    assert!(out.status.success(), "{out:?}");
    let result: Value = serde_json::from_slice(&std::fs::read(result_path).unwrap()).unwrap();
    if let Some(error) = result.get("error") {
        Err(error.clone())
    } else {
        Ok(result["ok"].clone())
    }
}

#[test]
#[ignore = "fixture subprocess used by the group close tests"]
fn close_port_fixture_entry() {
    use formation_core::app::group::{self, CloseRequest, Command, FencePort, Outcome};

    struct ObservedPort(String, Vec<u8>, String);

    impl FencePort for ObservedPort {
        fn installed(&self) -> Result<bool, formation_core::Error> {
            match self.2.as_str() {
                "absent" => Ok(false),
                "untrusted" => Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("untrusted checker"),
                )),
                _ => Ok(true),
            }
        }

        fn observe(
            &self,
            args: &[String],
            _: std::time::Duration,
        ) -> Result<(String, Vec<u8>), formation_core::Error> {
            if self.2 == "failing" {
                return Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("checker failed"),
                ));
            }
            let observed: Value = serde_json::from_slice(&self.1).unwrap();
            assert_eq!(
                args,
                [
                    "status",
                    "--group",
                    "g-23",
                    "--revision",
                    &observed["revision"].to_string(),
                    "--fence",
                    "close-fence"
                ],
            );
            Ok((self.0.clone(), self.1.clone()))
        }
    }

    let input = std::env::var("FORMATION_CLOSE_PORT_FIXTURE").unwrap();
    let fixture: Value = serde_json::from_str(&input).unwrap();
    let command = Command::CloseGroup(CloseRequest {
        group: "g-23".into(),
        revision: fixture["observation"]["revision"].as_u64().unwrap_or(2),
        inventory: fixture["inventory"].as_str().unwrap().into(),
        incomplete: fixture["incomplete"].as_str().map(str::to_owned),
        host: Box::new(ObservedPort(
            fixture["owner"].as_str().unwrap().into(),
            serde_json::to_vec(&fixture["observation"]).unwrap(),
            fixture["installed"].as_str().unwrap().into(),
        )),
    });
    let env = formation_core::Env::from_process();
    let value = group::exec(&env, command, |result| match result {
        Ok(Outcome::GroupClosed(archive)) => json!({"ok": archive}),
        Ok(_) => panic!("unexpected roster outcome"),
        Err(error) => json!({"error": {"code": error.code(), "message": error.to_string()}}),
    });
    std::fs::write(fixture["result_path"].as_str().unwrap(), value.to_string()).unwrap();
}

/// Whether this host lets the built program reach the plain close at all.
///
/// The program first checks the real `/etc`, and refuses every close when `/` or `/etc` is not
/// protected and owned by root. Some sandboxes map those to other owners. A test that needs the
/// check then says so and stops, because the program has no way to move or skip it. Hosted CI
/// always runs these tests, so an unsuitable runner fails there.
#[expect(
    clippy::explicit_write,
    reason = "the harness hides what a passing test prints through eprintln"
)]
fn runs_the_host_fence_check(test: &str) -> bool {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;

    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        return true;
    }
    let system = Path::new("/etc").canonicalize().unwrap();
    let unprotected = system.ancestors().find(|path| {
        let meta = std::fs::symlink_metadata(path).unwrap();
        meta.uid() != 0 || meta.mode() & 0o022 != 0
    });
    let Some(path) = unprotected else {
        return true;
    };
    writeln!(
        std::io::stderr(),
        "SKIPPED {test}: {} is not a protected directory owned by root on this host",
        path.display()
    )
    .unwrap();
    false
}

fn plain_close(home: &Home, extra: &[&str]) -> support::OnTerminal {
    let mut command = home.command(None);
    command.args(["group", "close", "g-23"]).args(extra);
    support::on_terminal(command)
}

/// The stored state and revision, which other rows cannot stop from being read.
fn lifecycle(home: &Home) -> (GroupLifecycle, u64) {
    let store = HomeStore::open(&home.path()).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    (group.record().lifecycle.clone(), group.record().revision)
}

/// The plain close refuses, names `found`, and leaves the group as it was.
fn assert_full_close(home: &Home, found: &str) {
    let before = lifecycle(home);
    let refused = plain_close(home, &["--confirm", "--json"]);
    assert_eq!(
        refused.status.code(),
        Some(1),
        "{found}: {}",
        refused.stdout
    );
    let error: Value = serde_json::from_str(&refused.stderr).unwrap();
    assert_eq!(error["code"], "full_close_required", "{error}");
    let message = error["error"].as_str().unwrap();
    assert!(message.contains(found), "{found}: {message}");
    assert!(message.contains("--inventory is the ID of"), "{message}");
    assert_eq!(lifecycle(home), before, "{found}");
}

#[test]
fn an_unused_group_closes_on_the_generals_plain_confirmation() {
    if !runs_the_host_fence_check("an_unused_group_closes_on_the_generals_plain_confirmation") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let opened = home.show("g-23");

    let preview = plain_close(&home, &[]);
    assert!(preview.status.success(), "{}", preview.stderr);
    assert!(
        preview
            .stdout
            .starts_with("group g-23 was never used: opened ")
    );
    assert!(preview.stdout.contains("0-colonel"), "{}", preview.stdout);
    assert_eq!(
        preview.stderr,
        "Nothing changed. Close it for good: formation group close g-23 --confirm\n"
    );
    let json: Value = serde_json::from_str(&plain_close(&home, &["--json"]).stdout).unwrap();
    assert_eq!(
        (&json["group"], &json["closed"]),
        (&json!("g-23"), &json!(false))
    );
    assert_eq!(home.show("g-23"), opened);

    // Only the general can, and only from a terminal.
    for session in [None, Some(OPENING)] {
        for args in [&["--json"][..], &["--confirm", "--json"]] {
            let args = [&["group", "close", "g-23"], args].concat();
            home.refused_as(session, &args, b"", "full_close_required");
        }
    }
    let mut session = home.command(Some(OPENING));
    session.args(["group", "close", "g-23", "--confirm"]);
    let refused = support::on_terminal(session);
    assert!(
        refused.stderr.contains("only the general"),
        "{}",
        refused.stderr
    );
    assert_eq!(home.show("g-23"), opened);

    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
    let archive = home.show("g-23");
    assert_eq!(archive["status"], "closed");
    assert_eq!(archive["closed_by"], "general");
    assert_eq!(
        archive["close_reason"],
        "unused: no seat was held and no work was recorded"
    );
    let mut show = home.command(None);
    show.args(["group", "show", "g-23"]);
    let shown = support::on_terminal(show).stdout;
    assert!(
        shown.contains("by general (verified): unused: no seat was held"),
        "{shown}"
    );
    home.assert_only_the_database();

    let again = plain_close(&home, &["--confirm"]);
    assert_eq!(again.stderr, "error: group is already closed\n");
}

#[test]
fn a_seat_joined_or_a_message_sent_after_the_preview_stops_the_plain_close() {
    if !runs_the_host_fence_check(
        "a_seat_joined_or_a_message_sent_after_the_preview_stops_the_plain_close",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    assert!(plain_close(&home, &[]).status.success());
    home.join("0-colonel", OPENING);
    assert_full_close(&home, "joined seat: 1");

    let mut send = home.command(None);
    send.args([
        "mail",
        "send",
        "0-colonel",
        "--group",
        "g-23",
        "--id",
        "one",
        "--body",
        "hi",
    ]);
    assert!(support::on_terminal(send).status.success());
    assert_full_close(&home, "message: 1");
}

#[test]
fn every_table_of_a_group_is_classified_and_any_work_needs_the_full_close() {
    if !runs_the_host_fence_check(
        "every_table_of_a_group_is_classified_and_any_work_needs_the_full_close",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let database = home.path().join("formation.sqlite3");
    let python = |script: &str| -> Value {
        let mut command = home.root.command("python3");
        command.args(["-c", script, database.to_str().unwrap()]);
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let tables = python(
        "import json, sqlite3, sys\n\
         conn = sqlite3.connect(sys.argv[1])\n\
         out = {}\n\
         names = conn.execute(\"SELECT name FROM sqlite_master WHERE type = 'table' \"\n\
         \x20   \"AND name NOT GLOB 'sqlite_*'\").fetchall()\n\
         for (name,) in names:\n\
         \x20   out[name] = [[r[1], r[2]] for r in conn.execute(f'PRAGMA table_info({name})')]\n\
         print(json.dumps(out))",
    );
    let mut known = [CONDITIONAL_TABLES, USED_TABLES].concat();
    known.extend(HARMLESS_TABLES.iter().map(|(table, _)| *table));
    known.sort_unstable();
    let found: Vec<&str> = tables
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        found, known,
        "decide whether a new table's rows mean that a group was used"
    );

    let mut undo = String::new();
    for table in USED_TABLES {
        let columns: Vec<(&str, &str)> = tables[table]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| (column[0].as_str().unwrap(), column[1].as_str().unwrap()))
            .collect();
        // A row names the group in one column, or on either side of a link.
        let owners = columns
            .iter()
            .filter(|(name, _)| name.ends_with("group_id"));
        for (owner, _) in owners.clone() {
            let names: Vec<&str> = columns.iter().map(|(name, _)| *name).collect();
            let values: Vec<&str> = columns
                .iter()
                .map(|(name, kind)| match *kind {
                    _ if name == owner => "'g-23'",
                    "INTEGER" => "7",
                    "BLOB" => "x'07'",
                    _ => "'other'",
                })
                .collect();
            home.sql(&format!(
                "PRAGMA ignore_check_constraints = ON;
                 {undo}
                 INSERT INTO {table} ({}) VALUES ({});",
                names.join(", "),
                values.join(", ")
            ));
            let what = table.trim_start_matches("group_").replace('_', " ");
            assert_full_close(&home, &format!("{what}: 1"));
            undo = format!("DELETE FROM {table} WHERE {owner} = 'g-23';");
        }
    }

    // A table from a newer build, and records that cannot be read, may hold anything.
    home.sql(&format!("{undo} CREATE TABLE later (note TEXT);"));
    assert_full_close(&home, "later: 1");
    home.sql("DROP TABLE later; ALTER TABLE group_hook_waiter RENAME COLUMN expires_at TO gone;");
    assert_full_close(&home, "live hook waiter: cannot be read");
    home.sql("ALTER TABLE group_hook_waiter RENAME COLUMN gone TO expires_at;");

    let folder = home.path().join("groups/g-23/artifacts");
    std::fs::create_dir_all(&folder).unwrap();
    for dir in ["groups", "groups/g-23", "groups/g-23/artifacts"] {
        let private = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(home.path().join(dir), private).unwrap();
    }
    std::fs::write(folder.join("notes.md"), b"kept").unwrap();
    assert_full_close(&home, "saved file: 1");
    std::fs::remove_file(folder.join("notes.md")).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_full_close(&home, "group folder: cannot be read");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Nothing is left of any case, so the group is unused again.
    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
}

#[test]
fn each_sign_of_work_in_a_planned_row_needs_the_full_close() {
    if !runs_the_host_fence_check("each_sign_of_work_in_a_planned_row_needs_the_full_close") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let seat = "g-23' AND seat = 'orbit-lt";
    let clean = "state = 'planned', token = NULL, expected_generation = NULL, session_id = NULL, \
                 host_provider = NULL, host_model = NULL, host_effort = NULL, generation = NULL, \
                 headless = 0, reason = NULL, title = NULL, title_state = NULL, replacing = 0, \
                 expected_assignment_rev = NULL";
    for (field, value) in [
        ("state", "'starting'"),
        ("state", "'online'"),
        ("state", "'failed'"),
        ("token", "'t'"),
        ("expected_generation", "1"),
        ("session_id", "'s'"),
        ("host_provider", "'claude'"),
        ("host_model", "'m'"),
        ("host_effort", "'e'"),
        ("generation", "1"),
        ("headless", "1"),
        ("reason", "'r'"),
        ("title", "'t'"),
        ("title_state", "'pending'"),
        ("replacing", "1"),
        ("expected_assignment_rev", "1"),
    ] {
        home.sql(&format!(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE group_seat_start SET {clean} WHERE group_id = '{seat}';
             UPDATE group_seat_start SET {field} = {value} WHERE group_id = '{seat}';"
        ));
        assert_full_close(&home, "seat start: 1");
    }

    home.sql(&format!(
        "UPDATE group_seat_start SET {clean} WHERE group_id = '{seat}';
         UPDATE group_roster_seat SET record = 'task-1' WHERE name = 'orbit-lt';"
    ));
    assert_full_close(&home, "was used (orbit-lt names task task-1), so");
    home.sql("UPDATE group_roster_seat SET record = 'task-2' WHERE name = 'canon-lt';");
    assert_full_close(&home, "canon-lt names task task-2, and 1 more");
    home.sql("UPDATE group_roster_seat SET record = unit;");

    // A seat joined without a session is held too. Once released, only its history is left.
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    store
        .write_group(&id, |tx| {
            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
        })
        .unwrap();
    assert_full_close(&home, "joined seat: 1");
    home.sql("UPDATE group_seat SET retired_at = 2, generation = 2;");
    let waiter = |until: i64| {
        home.sql(&format!(
            "INSERT OR REPLACE INTO group_hook_waiter
                 (group_id, seat, token, generation, session_id, pid, heartbeat, expires_at)
             VALUES ('g-23', 'orbit-lt', 1, 1, 's', 1, 1, {until});"
        ));
    };
    waiter(i64::from(u32::MAX));
    assert_full_close(&home, "live hook waiter: 1");
    waiter(1);
    let closed = plain_close(&home, &["--confirm"]);
    assert!(closed.status.success(), "{}", closed.stderr);
}

#[test]
fn one_failed_start_attempt_needs_the_full_close() {
    if !runs_the_host_fence_check("one_failed_start_attempt_needs_the_full_close") {
        return;
    }
    let home = Home::new();
    home.install_fake_hosts();
    home.open("opening-1", PLAN);
    home.steer("orbit-lt.fail", "");
    let mut start = home.command(None);
    start.args(["group", "start", "g-23", "--seat", "orbit-lt"]);
    support::on_terminal(start);
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
    assert_full_close(&home, "seat start: 1");
}

#[test]
fn an_advisors_subject_is_a_task_on_any_other_seat() {
    if !runs_the_host_fence_check("an_advisors_subject_is_a_task_on_any_other_seat") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    // The planned subject is no task on that advisor's own seat, and one on any other.
    home.sql("UPDATE group_roster_seat SET record = 'architecture' WHERE name = 'orbit-lt';");
    assert_full_close(&home, "orbit-lt names task architecture");
    home.sql("UPDATE group_roster_seat SET record = COALESCE(unit, 'architecture');");
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_unit_with_anything_a_plan_does_not_write_needs_the_full_close() {
    if !runs_the_host_fence_check("a_unit_with_anything_a_plan_does_not_write_needs_the_full_close")
    {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let clean = "temporary = 0, scopes = '[]', worktree = NULL, reason = NULL, \
                 exit_condition = NULL, via_seat = NULL, request_id = NULL, retired_at = NULL, \
                 retired_by = NULL, retire_reason = NULL, pickup_claims = NULL, \
                 pickup_evidence = '[]', pickup_worktree = NULL, pickup_helper_results = NULL, \
                 pickup_owner = NULL";
    for (field, value) in [
        ("temporary", "1"),
        ("scopes", "'[\"docs\"]'"),
        ("worktree", "'w'"),
        ("reason", "'r'"),
        ("exit_condition", "'e'"),
        ("via_seat", "'v'"),
        ("request_id", "'q'"),
        ("retired_at", "1"),
        ("retired_by", "'b'"),
        ("retire_reason", "'r'"),
        ("pickup_claims", "'c'"),
        ("pickup_evidence", "'[\"e\"]'"),
        ("pickup_worktree", "'w'"),
        ("pickup_helper_results", "'h'"),
        ("pickup_owner", "'o'"),
    ] {
        home.sql(&format!(
            "UPDATE group_unit SET {clean};
             UPDATE group_unit SET {field} = {value} WHERE unit_id = 'orbit';"
        ));
        assert_full_close(&home, "unit with work: 1");
    }
    home.sql(&format!("UPDATE group_unit SET {clean};"));
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_number_given_out_needs_the_full_close_after_its_row_is_gone() {
    if !runs_the_host_fence_check("a_number_given_out_needs_the_full_close_after_its_row_is_gone") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    // A number that was given out shows a record whose row is gone.
    for field in [
        "last_receipt",
        "last_grant_id",
        "last_rule_seq",
        "last_watch_participant_id",
    ] {
        home.sql(&format!(
            "DELETE FROM group_sequence;
             INSERT INTO group_sequence (group_id, {field}) VALUES ('g-23', 1);"
        ));
        assert_full_close(&home, "numbered record: 1");
    }
    home.sql("DELETE FROM group_sequence;");
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

#[test]
fn a_seat_counts_as_held_until_its_history_says_it_was_left() {
    if !runs_the_host_fence_check("a_seat_counts_as_held_until_its_history_says_it_was_left") {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    store
        .write_group(&id, |tx| {
            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
        })
        .unwrap();
    // The seat counts as held even where its history is missing.
    home.sql("DELETE FROM group_seat_history;");
    assert_full_close(&home, "joined seat: 1");
    home.sql("UPDATE group_seat SET hook_busy = 1, session_id = NULL;");
    assert_full_close(&home, "joined seat: 1");
    home.sql(
        "UPDATE group_seat SET hook_busy = NULL;
         INSERT INTO group_seat_history (group_id, seat, generation, event, at)
         VALUES ('g-23', 'orbit-lt', 1, 'unbind', 2);",
    );
    assert!(plain_close(&home, &["--confirm"]).status.success());
}

/// A host that cannot start a seat releases the start. Its trace outlives the seat.
#[test]
fn a_released_start_needs_the_full_close_after_its_seat_left_the_plan() {
    if !runs_the_host_fence_check(
        "a_released_start_needs_the_full_close_after_its_seat_left_the_plan",
    ) {
        return;
    }
    let home = Home::new();
    home.install_fake_hosts();
    let host = home.root.bin().join("formation-host-codex");
    std::fs::write(
        &host,
        "#!/bin/sh\ncat >/dev/null\necho '{\"unsupported\":true}'\n",
    )
    .unwrap();
    home.open("opening-1", PLAN);
    let mut start = home.command(None);
    start.args(["group", "start", "g-23", "--seat", "orbit-lt", "--json"]);
    let report = support::on_terminal(start).stdout;
    assert!(report.contains("\"manual\""), "{report}");
    assert_full_close(&home, "seat start: 1");

    let smaller = edited(|plan| {
        let units = plan["units"].as_array_mut().unwrap();
        units.retain(|unit| unit["id"] != "orbit");
    });
    let revision = home.show("g-23")["revision"].to_string();
    let args = [
        "group",
        "apply",
        "g-23",
        "--revision",
        &revision,
        "--confirm",
        "--json",
    ];
    let applied = home.ok(&args, &smaller);
    assert_eq!(applied["applied"], true);
    assert_full_close(&home, "seat start: 1");
}

#[test]
fn a_full_close_without_its_arguments_names_them_and_the_next_command() {
    if !runs_the_host_fence_check(
        "a_full_close_without_its_arguments_names_them_and_the_next_command",
    ) {
        return;
    }
    let home = Home::new();
    home.open("opening-1", PLAN);
    let partial = plain_close(&home, &["--revision", "1"]);
    assert_eq!(
        partial.stderr,
        "error: group g-23 was never used. Close it with: formation group close g-23 --confirm\n"
    );
    // Every full-close flag on a group that needs no inventory gets the plain close's own code,
    // and the JSON caller is told the same command as the human one.
    let before = lifecycle(&home);
    for flags in [
        &["--revision", "1"][..],
        &["--inventory", "ARTIFACT"],
        &["--inventory-file", "inventory.json"],
        &["--incomplete", "stopped early"],
    ] {
        let args = [flags, &["--json"]].concat();
        let refused = plain_close(&home, &args);
        assert_eq!(
            refused.status.code(),
            Some(1),
            "{flags:?}: {}",
            refused.stdout
        );
        let error: Value = serde_json::from_str(&refused.stderr).unwrap();
        assert_eq!(error["code"], "plain_close_required", "{flags:?}: {error}");
        assert_eq!(
            error["error"],
            "group g-23 was never used. Close it with: formation group close g-23 --confirm",
            "{flags:?}"
        );
    }
    assert_eq!(lifecycle(&home), before);
    home.join("0-colonel", OPENING);
    let active = plain_close(&home, &[]).stderr;
    assert!(
        active.contains("formation group update g-23 --revision 1 --suspend\n"),
        "{active}"
    );
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--suspend",
            "--json",
        ],
        b"",
    );
    let suspended = plain_close(&home, &["--revision", "2"]).stderr;
    assert!(
        suspended.contains("--revision 2 --inventory-file inventory.json"),
        "{suspended}"
    );
    // A group that was used still needs the full close, so its code stays full_close_required.
    let used = plain_close(&home, &["--revision", "2", "--json"]);
    let error: Value = serde_json::from_str(&used.stderr).unwrap();
    assert_eq!(error["code"], "full_close_required", "{error}");
}

/// The host's checker decides alone where there is one, and a change made between the first read
/// and the archive is seen. The command runs through its host port in a fixture subprocess. A
/// full-close flag (`partial`) on a group nobody used changes only the code of its refusal.
#[test]
fn an_installed_checker_or_a_late_join_stops_the_plain_close() {
    for (host, partial, code) in [
        ("trusted", false, "full_close_required"),
        ("untrusted", false, "group_close_refused"),
        ("late", false, "full_close_required"),
        ("absent", false, ""),
        ("absent", true, "plain_close_required"),
        ("trusted", true, "full_close_required"),
    ] {
        let home = Home::new();
        home.open("opening-1", PLAN);
        let result = home.root.path().join("result.json");
        let mut command = home.command_for(&std::env::current_exe().unwrap(), None);
        command
            .env("FORMATION_PLAIN_CLOSE", host)
            .env("FORMATION_PLAIN_CLOSE_HOME", home.path())
            .env("FORMATION_PLAIN_CLOSE_RESULT", &result)
            .args([
                "--exact",
                "plain_close_fixture_entry",
                "--nocapture",
                "--ignored",
            ]);
        if partial {
            command.env("FORMATION_PLAIN_CLOSE_PARTIAL", "1");
        }
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{out:?}");
        let outcome = std::fs::read_to_string(result).unwrap();
        assert!(
            outcome.starts_with(code) && outcome.is_empty() == code.is_empty(),
            "{host} partial={partial}: {outcome}"
        );
        let status = if code.is_empty() { "closed" } else { "active" };
        assert_eq!(
            home.show("g-23")["status"],
            status,
            "{host} partial={partial}"
        );
    }
}

#[test]
#[ignore = "fixture subprocess used by the plain close test"]
fn plain_close_fixture_entry() {
    use formation_core::app::group::{self, Command, FencePort, PlainCloseRequest};

    struct Port(String, PathBuf);

    impl FencePort for Port {
        fn installed(&self) -> Result<bool, formation_core::Error> {
            match self.0.as_str() {
                "trusted" => Ok(true),
                "untrusted" => Err(formation_core::Error::new(
                    formation_core::Kind::Refused,
                    "group_close_refused",
                    std::io::Error::other("untrusted checker"),
                )),
                "late" => {
                    // The first read is over: this seat joins before the archive commits.
                    HomeStore::open(&self.1)?
                        .write_group(&GroupId::try_new("g-23").unwrap(), |tx| {
                            tx.seats().bind_at("orbit-lt", None, 1).map(|_| ())
                        })?;
                    Ok(false)
                }
                _ => Ok(false),
            }
        }

        fn observe(
            &self,
            _: &[String],
            _: std::time::Duration,
        ) -> Result<(String, Vec<u8>), formation_core::Error> {
            panic!("a plain close never asks the checker")
        }
    }

    let home = PathBuf::from(std::env::var_os("FORMATION_PLAIN_CLOSE_HOME").unwrap());
    let command = Command::CloseUnusedGroup(PlainCloseRequest {
        group: "g-23".into(),
        confirm: true,
        partial: std::env::var_os("FORMATION_PLAIN_CLOSE_PARTIAL").is_some(),
        host: Box::new(Port(std::env::var("FORMATION_PLAIN_CLOSE").unwrap(), home)),
    });
    let env = formation_core::Env::from_process().with_terminal(true);
    let code = group::exec(&env, command, |result| match result {
        Ok(_) => String::new(),
        Err(error) => format!("{} {error}", error.code()),
    });
    std::fs::write(
        std::env::var_os("FORMATION_PLAIN_CLOSE_RESULT").unwrap(),
        code,
    )
    .unwrap();
}
