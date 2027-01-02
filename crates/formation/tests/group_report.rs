//! Group status, listing, successors and duty reports.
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
#[path = "support/legacy_room.rs"]
mod legacy_room;
#[allow(dead_code, reason = "this crate uses the stdin helper")]
mod support;

use formation_store::contract::{BeginSeatStart, GroupChangeKind};
use formation_store::{GroupId, HomeStore};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

use group::{Home, LIEUTENANT, OPENING, PLAN, save_close_fixture, write_report, write_summary};

#[test]
fn human_status_counts_pickup_gaps_without_retired_seats() {
    let retired_home = Home::new();
    retired_home.open_staffed();
    retired_home.join("orbit-lt", LIEUTENANT);
    retired_home.ok(
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let retired_store = HomeStore::open(&retired_home.path()).unwrap();
    let retired_id = GroupId::try_new("g-23").unwrap();
    let now = time::OffsetDateTime::now_utc();
    retired_store
        .write_group(&retired_id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            Ok(())
        })
        .unwrap();

    let retired_json = retired_home.ok_as(
        Some(LIEUTENANT),
        &["status", "--group", "g-23", "--json"],
        b"",
    );
    let orbit = retired_json["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "orbit")
        .unwrap();
    let retired = orbit["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "orbit-sgt-1")
        .unwrap();
    let incumbent = orbit["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "orbit-lt")
        .unwrap();
    assert_eq!(incumbent["pickup"], "online");
    assert_eq!(retired["pickup"], "retired");
    let mut retired_command = retired_home.command(Some(LIEUTENANT));
    retired_command.args(["status", "--group", "g-23"]);
    let retired_human = support::on_terminal(retired_command);
    assert!(retired_human.status.success(), "{}", retired_human.stderr);
    assert!(
        retired_human
            .stdout
            .lines()
            .any(|line| line.starts_with("orbit ") && line.contains("0 pickup gaps")),
        "{}",
        retired_human.stdout
    );

    let pickup_home = Home::new();
    pickup_home.open_staffed();
    pickup_home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&pickup_home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let generation = store
        .read()
        .unwrap()
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation;
    let now = time::OffsetDateTime::now_utc();
    store
        .write_group(&id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            tx.begin_start(&BeginSeatStart {
                seat: "orbit-lt",
                token: "status-replacement",
                expected_generation: generation,
                replace: true,
                supersedes: None,
                at: now.unix_timestamp(),
            })?;
            Ok(())
        })
        .unwrap();
    let pickup_json = pickup_home.ok_as(
        Some(LIEUTENANT),
        &["status", "--group", "g-23", "--json"],
        b"",
    );
    let orbit = pickup_json["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "orbit")
        .unwrap();
    let seats = orbit["seats"].as_array().unwrap();
    assert!(
        seats
            .iter()
            .any(|seat| { seat["seat"] == "orbit-sgt-1" && seat["pickup"] == "pending" })
    );
    assert!(seats.iter().any(|seat| {
        seat["seat"] == "orbit-lt" && seat["replacement_pending"].as_bool() == Some(true)
    }));
    let mut pickup_command = pickup_home.command(Some(LIEUTENANT));
    pickup_command.args(["status", "--group", "g-23"]);
    let pickup_human = support::on_terminal(pickup_command);
    assert!(pickup_human.status.success(), "{}", pickup_human.stderr);
    assert!(
        pickup_human
            .stdout
            .lines()
            .any(|line| line.starts_with("orbit ") && line.contains("2 pickup gaps")),
        "{}",
        pickup_human.stdout
    );
}

#[test]
fn status_polls_are_read_only_and_page_real_changes() {
    let home = Home::new();
    home.open("status-fixture", PLAN);
    home.join("0-colonel", OPENING);
    let status = |revision: &str| {
        home.ok_as(
            Some(OPENING),
            &[
                "status",
                "--group",
                "g-23",
                "--after-revision",
                revision,
                "--json",
            ],
            b"",
        )
    };
    let initial = status("0");
    assert_eq!(initial["platoons"].as_array().unwrap().len(), 4);
    assert_eq!(initial["changes"].as_array().unwrap().len(), 1);
    assert_eq!(initial["watches_on"], 0);
    assert!(
        initial["duty_digest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    for _ in 0..24 {
        let view = status("1");
        assert_eq!(view["revision"], 1);
        assert!(view["changes"].as_array().unwrap().is_empty());
    }
    for revision in 1..=24 {
        let revision = revision.to_string();
        let title = format!("Review {revision}");
        home.ok_as(
            Some(OPENING),
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                &revision,
                "--title",
                &title,
                "--json",
            ],
            b"",
        );
    }
    let after = status("1");
    let changes = after["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 24);
    assert_eq!(changes[0]["revision"], 2);
    assert_eq!(changes[23]["revision"], 25);
    assert_eq!(changes[23]["actor"], "0-colonel");
    assert_eq!(after["next_after"], 25);
    assert!(status("25")["changes"].as_array().unwrap().is_empty());
}

#[test]
fn status_reports_pending_replacements_overdue_requests_and_missing_evidence() {
    use formation_store::contract::{GroupUpdate, Request, RequestState};

    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nstarting=\"Check the opening state\"\n");
    home.open("status-evidence", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let generation = store
        .read()
        .unwrap()
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap()
        .generation;
    let saved = save_close_fixture(
        &home,
        "status-evidence",
        LIEUTENANT,
        1,
        b"private evidence bytes",
    );
    let artifact = saved["artifact_id"].as_str().unwrap();
    home.ok_as(
        Some(LIEUTENANT),
        &[
            "duty",
            "report",
            "orbit-lt",
            "--group",
            "g-23",
            "--phase",
            "starting",
            "--generation",
            &generation.to_string(),
            "--reason",
            "checked",
            "--artifact",
            artifact,
            "--json",
        ],
        b"",
    );
    let status = |caller: Option<&str>| {
        let args = ["status", "--group", "g-23", "--json"];
        if caller.is_some() {
            return home.ok_as(caller, &args, b"");
        }
        let mut command = home.command(None);
        command.args(args);
        let view = support::on_terminal(command);
        assert!(view.status.success(), "{}", view.stderr);
        serde_json::from_str(&view.stdout).unwrap()
    };
    let gaps = status(None)["gaps"].to_string();
    assert!(gaps.contains("duty/orbit-lt/starting"));
    assert!(!gaps.contains("required duty evidence unavailable"));

    let bytes = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join(saved["file_name"].as_str().unwrap());
    std::fs::rename(&bytes, bytes.with_extension("retained")).unwrap();
    let now = time::OffsetDateTime::now_utc();
    store
        .write_group(&id, |tx| {
            assert!(tx.seats().touch("orbit-lt", now.unix_timestamp())?);
            tx.begin_start(&BeginSeatStart {
                seat: "orbit-lt",
                token: "status-fixture-replacement",
                expected_generation: generation,
                replace: true,
                supersedes: None,
                at: now.unix_timestamp(),
            })?;
            for (request_id, updated_at) in [
                ("overdue", time::OffsetDateTime::UNIX_EPOCH),
                ("fresh", now),
            ] {
                tx.requests().insert(&Request {
                    id: request_id.to_owned(),
                    asker: "orbit-lt".to_owned(),
                    class: "fixture".to_owned(),
                    workspace: "orbit".to_owned(),
                    binds: vec![],
                    record: "example-record".to_owned(),
                    ask: "Choose the next item".to_owned(),
                    options: vec![],
                    recommendation: "first".to_owned(),
                    blocking: false,
                    opened_at: time::OffsetDateTime::UNIX_EPOCH,
                    updated_at,
                    state: RequestState::Open {
                        holder: Some("orbit-lt".to_owned()),
                    },
                    advice: vec![],
                    overturned: vec![],
                })?;
            }
            Ok(())
        })
        .unwrap();
    let qualified = format!("g-23/{artifact}");
    let other_group = format!("unrelated/{artifact}");
    store
        .write(|tx| {
            tx.groups().update(
                &id,
                &GroupUpdate {
                    expected_revision: 1,
                    kind: GroupChangeKind::Update,
                    title: None,
                    actor: Some("orbit-lt"),
                    reason: "preserve original intervention",
                    at: now.unix_timestamp(),
                    affected_ids: &[],
                    evidence_refs: &[
                        artifact.to_owned(),
                        qualified.clone(),
                        other_group.clone(),
                        "private-external-reference".to_owned(),
                    ],
                },
            )
        })
        .unwrap();

    let view = status(None);
    assert_eq!(view["missed_follow_ups"].as_array().unwrap().len(), 1);
    assert_eq!(view["missed_follow_ups"][0]["request"], "overdue");
    let seat = view["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|platoon| platoon["seats"].as_array().unwrap())
        .find(|seat| seat["seat"] == "orbit-lt")
        .unwrap();
    assert_eq!(seat["pickup"], "online");
    assert_eq!(seat["replacement_pending"], true);
    assert_eq!(
        view["gaps"],
        json!([
            "duty/canon-lt/starting (canon-lt starting duty lacks current verified evidence)",
            "duty/formation-lt/starting (formation-lt starting duty lacks current verified evidence)",
            "duty/orbit-lt/starting (orbit-lt starting duty lacks current verified evidence)",
            "duty/scribe-lt/starting (scribe-lt starting duty lacks current verified evidence)",
            "orbit-lt required duty evidence unavailable",
        ])
    );
    assert!(!view.to_string().contains(bytes.to_str().unwrap()));
    assert!(!view.to_string().contains("private evidence bytes"));
    assert_eq!(
        view["changes"][1]["reason"],
        "preserve original intervention"
    );
    assert_eq!(
        view["changes"][1]["evidence_refs"],
        json!([
            artifact,
            qualified,
            other_group,
            "private-external-reference"
        ])
    );
    let author = status(Some(LIEUTENANT));
    assert_eq!(
        author["changes"][1]["reason"],
        "preserve original intervention"
    );
    assert_eq!(
        author["changes"][1]["evidence_refs"],
        json!([artifact, qualified])
    );
    let other = status(Some(OPENING));
    assert_eq!(other["missed_follow_ups"], json!([]));
    assert!(other["changes"][1]["reason"].is_null());
    assert_eq!(
        other["changes"][1]["evidence_refs"],
        json!([artifact, qualified])
    );
    let repeat = status(None);
    assert_eq!(repeat["changes"], view["changes"]);
    assert_eq!(repeat["revision"], view["revision"]);
    assert_eq!(repeat["gaps"], view["gaps"]);
}

#[test]
fn successor_opening_pins_source_and_exports_verified_evidence_within_scope() {
    use formation_store::contract::handoff::ArchivedHandoffGap;
    use formation_store::contract::{CloseGroup, GroupCloseKind};

    let home = Home::new();
    home.write_duty(b"[duty.global]\n");
    let first = home.open("first-order", PLAN);
    assert!(first.get("predecessor").is_none());
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let proof = home.root.path().join("successor-proof.log");
    std::fs::write(&proof, b"artifact body may not appear in an export").unwrap();
    let published = evidence::save(
        &home.path(),
        "g-23",
        "orbit-lt",
        Some(LIEUTENANT),
        &proof,
        None,
    );
    let artifact = published.as_str();
    let evidence = format!("g-23/{artifact}");
    std::fs::remove_file(proof).unwrap();
    write_report(&home, "orbit", LIEUTENANT, "0", Some(&evidence));
    write_summary(&home, "0", &["orbit=1"]);
    let store = HomeStore::open(&home.path()).unwrap();
    let close = |id: &str| {
        let group = GroupId::try_new(id).unwrap();
        store
            .write(|tx| {
                tx.groups().close(
                    &group,
                    &CloseGroup {
                        expected_revision: 1,
                        kind: GroupCloseKind::Verified,
                        actor: Some("general"),
                        reason: "Fixture closure",
                        successors: &[],
                        at: 50,
                        affected_ids: &[],
                        evidence_refs: &[],
                    },
                )
            })
            .unwrap()
            .revision
    };
    let prior_revision = close("g-23");
    let open_as_operator = |id: &str, attempt: &str, from: Option<&str>| {
        let mut command = home.command(None);
        command.args([
            "group",
            "add",
            "--attempt",
            attempt,
            "--scribe-id",
            id,
            "--json",
        ]);
        if let Some(from) = from {
            command.args(["--from", from]);
        }
        support::on_terminal_with_input(command, home.root.path(), PLAN)
    };
    let opened = open_as_operator("g-24", "second-order", None);
    assert!(opened.status.success(), "{}", opened.stderr);
    let opened: Value = serde_json::from_str(&opened.stdout).unwrap();
    let prior = json!({"group":"g-23", "revision":prior_revision, "handoff_available":true});
    assert_eq!(opened["predecessor"], prior);
    let join = |seat, session| {
        home.ok_as(
            Some(session),
            &["mail", "join", seat, "--group", "g-24", "--json"],
            b"",
        )
    };
    join("orbit-lt", "successor-orbit-session");
    join("scribe-lt", "successor-scribe-session");
    let read = ["group", "handoff", "g-23", "--unit", "orbit", "--json"];
    let slate = home.ok_as(Some("successor-orbit-session"), &read, b"");
    assert_eq!(slate["revision"], prior_revision);
    assert_eq!(
        slate["drafts"][0]["evidence"],
        json!([{"group":"g-23", "artifact":artifact}])
    );
    assert_eq!(slate["drafts"].as_array().unwrap().len(), 1);
    home.refused_as(
        Some("successor-scribe-session"),
        &read,
        b"",
        "group_handoff_refused",
    );
    let markdown = home.run_as(
        Some("successor-orbit-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let text = String::from_utf8(markdown.stdout).unwrap();
    assert!(text.contains(&format!("Revision {prior_revision}")));
    assert!(text.contains(&evidence));
    assert!(!text.contains("artifact body may not appear"));
    let goldens = cw_testkit::Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"));
    goldens
        .check(
            "output/group-handoff.md",
            &text.replace(artifact, "ARTIFACT"),
        )
        .unwrap();
    let bytes = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join("successor-proof.log");
    std::fs::remove_file(&bytes).unwrap();
    let blocked = home.ok_as(Some("successor-orbit-session"), &read, b"");
    assert_eq!(blocked["drafts"][0]["evidence"], json!([]));
    assert_eq!(blocked["gaps"][0]["id"], "handoff-evidence/orbit");
    let missing = home.run_as(
        Some("successor-orbit-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(missing.status.success(), "{missing:?}");
    let text = String::from_utf8(missing.stdout).unwrap();
    assert!(text.contains("handoff-evidence/orbit"));
    assert!(!text.contains(&evidence));
    assert!(!text.contains("artifact body may not appear"));
    let denied = home.run_as(
        Some("successor-scribe-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(!denied.status.success(), "{denied:?}");
    assert!(denied.stdout.is_empty(), "{denied:?}");
    let source = GroupId::try_new("g-23").unwrap();
    let snapshot = store.read().unwrap();
    let archive = snapshot
        .group(&source)
        .unwrap()
        .handoff_archive()
        .unwrap()
        .unwrap();
    assert_eq!(archive.revision, prior_revision);
    assert_eq!(archive.drafts[0].evidence.len(), 1);
    drop(snapshot);

    // A second, independent lineage only creates ambiguity for a new opening.
    home.ok(
        &[
            "group",
            "add",
            "--attempt",
            "independent",
            "--scribe-id",
            "g-25",
            "--json",
        ],
        PLAN,
    );
    let incomplete_id = GroupId::try_new("g-25").unwrap();
    store
        .write(|tx| {
            tx.groups().close_with_handoff_gaps(
                &incomplete_id,
                &CloseGroup {
                    expected_revision: 1,
                    kind: GroupCloseKind::Incomplete,
                    actor: Some("general"),
                    reason: "Fixture gap",
                    successors: &["orbit-lt".to_owned()],
                    at: 51,
                    affected_ids: &[],
                    evidence_refs: &[],
                },
                &[
                    ArchivedHandoffGap {
                        id: "handoff/orbit".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                    ArchivedHandoffGap {
                        id: "duty/orbit-lt/closing".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                    ArchivedHandoffGap {
                        id: "duty/scribe-lt/closing".to_owned(),
                        successor: "orbit-lt".to_owned(),
                    },
                ],
            )
        })
        .unwrap();
    let resumed = open_as_operator("g-24", "second-order", None);
    assert!(resumed.status.success(), "{}", resumed.stderr);
    let resumed: Value = serde_json::from_str(&resumed.stdout).unwrap();
    assert_eq!(resumed["predecessor"], prior);
    let ambiguous = open_as_operator("g-26", "third-order", None);
    assert!(!ambiguous.status.success());
    assert!(ambiguous.stderr.contains("multiple closed groups match"));
    let selected = open_as_operator("g-26", "third-order", Some("g-25"));
    assert!(selected.status.success(), "{}", selected.stderr);
    let selected: Value = serde_json::from_str(&selected.stdout).unwrap();
    assert_eq!(
        selected["predecessor"],
        json!({"group":"g-25","revision":2,"handoff_available":true})
    );
    let mut human = home.command(None);
    human.args([
        "group",
        "add",
        "--attempt",
        "third-order",
        "--scribe-id",
        "g-26",
    ]);
    let human = support::on_terminal_with_input(human, home.root.path(), PLAN);
    assert!(human.status.success(), "{}", human.stderr);
    assert!(
        human
            .stdout
            .contains("predecessor g-25 at revision 2  handoff available")
    );
    home.ok_as(
        Some("successor-incomplete-session"),
        &["mail", "join", "orbit-lt", "--group", "g-26", "--json"],
        b"",
    );
    let incomplete = home.ok_as(
        Some("successor-incomplete-session"),
        &["group", "handoff", "g-25", "--unit", "orbit", "--json"],
        b"",
    );
    assert_eq!(incomplete["closure"]["kind"], "incomplete");
    assert_eq!(incomplete["closure"]["successors"], json!(["orbit-lt"]));
    assert_eq!(
        incomplete["gaps"],
        json!([
            {"id":"handoff/orbit","message":"accepted at incomplete close",
             "successor":"orbit-lt"},
            {"id":"duty/orbit-lt/closing","message":"accepted at incomplete close",
             "successor":"orbit-lt"}
        ])
    );
    let markdown = home.run_as(
        Some("successor-incomplete-session"),
        &["group", "handoff", "g-25", "--unit", "orbit", "--markdown"],
        b"",
    );
    assert!(markdown.status.success(), "{markdown:?}");
    let text = String::from_utf8(markdown.stdout).unwrap();
    assert!(text.contains("`duty/orbit-lt/closing` accepted at incomplete close by `orbit-lt`"));
    assert!(!text.contains("duty/scribe-lt/closing"));

    legacy_room::closed(&home.path().join("rooms/legacy-prior"), true);
    let legacy = open_as_operator("g-27", "from-legacy", Some("legacy-prior"));
    assert!(legacy.status.success(), "{}", legacy.stderr);
    let legacy: Value = serde_json::from_str(&legacy.stdout).unwrap();
    assert_eq!(
        legacy["predecessor"],
        json!({"group":"legacy-prior","revision":null,"handoff_available":false})
    );
    home.ok_as(
        Some("legacy-successor-session"),
        &["mail", "join", "orbit-lt", "--group", "g-27", "--json"],
        b"",
    );
    let legacy = home.ok_as(
        Some("legacy-successor-session"),
        &["group", "handoff", "legacy-prior", "--json"],
        b"",
    );
    assert_eq!(legacy["gaps"][0]["id"], "handoff-unavailable");
}

#[test]
fn group_list_keeps_last_seen_after_terminal_unbind_rebind_and_mail_leave() {
    let claude_prompt = |home: &Home, session: &str| {
        let mut hook = home.command(None);
        hook.env("CLAUDE_CODE_SESSION_ID", session).args([
            "hook",
            "--provider",
            "claude",
            "--event",
            "user-prompt",
        ]);
        let input = json!({
            "session_id": session,
            "hook_event_name": "UserPromptSubmit",
            "prompt": "Check the build.",
            "cwd": "/project",
        });
        let out =
            support::output_with_input(&mut hook, home.root.path(), input.to_string().as_bytes());
        assert!(out.status.success(), "{session}: {out:?}");
    };
    let join_claude = |home: &Home, seat: &str, session: &str| {
        let mut command = home.command(None);
        command
            .env("CLAUDE_CODE_SESSION_ID", session)
            .args(["mail", "join", seat, "--group", "g-23", "--json"]);
        let out = support::output_with_input(&mut command, home.root.path(), b"");
        assert!(out.status.success(), "{seat}: {out:?}");
    };
    let terminal_ok = |home: &Home, args: &[&str]| -> Value {
        let mut command = home.command(None);
        command.args(args);
        let out = support::on_terminal(command);
        assert!(out.status.success(), "{args:?}: {}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    };
    let group_last_seen = |home: &Home| -> Value {
        home.groups()
            .into_iter()
            .find(|group| group["id"] == "g-23")
            .unwrap()["last_seen"]
            .clone()
    };
    let group_table_last_seen = |home: &Home| -> Option<String> {
        let mut command = home.command(None);
        command.args(["group", "list"]);
        let out = support::on_terminal_sized(command, 200);
        assert!(out.status.success(), "{}", out.stderr);
        let header = out
            .stdout
            .lines()
            .find(|line| line.starts_with("GROUP"))
            .unwrap_or_else(|| panic!("missing header in:\n{}", out.stdout));
        let col = header.find("LAST SEEN")?;
        let row = out
            .stdout
            .lines()
            .find(|line| line.starts_with("g-23 "))
            .unwrap_or_else(|| panic!("missing g-23 row in:\n{}", out.stdout));
        let cell = row.get(col..).unwrap_or("").trim();
        (!cell.is_empty() && cell != "-").then(|| cell.to_owned())
    };
    let assert_seat_away = |home: &Home, seat: &str, msg_id: &str| {
        let who = terminal_ok(home, &["mail", "who", "--group", "g-23", "--json"]);
        let row = who["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == seat)
            .unwrap_or_else(|| panic!("missing {seat} in {who}"));
        assert_eq!(row["held"], false, "{seat}: {row}");
        assert_eq!(row["recipient_state"], "away", "{seat}: {row}");
        assert_eq!(row["seen"], Value::Null, "{seat}: {row}");

        let sent = terminal_ok(
            home,
            &[
                "mail",
                "send",
                seat,
                "--group",
                "g-23",
                "--id",
                msg_id,
                "--body",
                "Status check.",
                "--json",
            ],
        );
        assert_eq!(sent["held"], false, "{seat}: {sent}");
        assert_eq!(sent["recipient_state"], "away", "{seat}: {sent}");
        assert_eq!(sent["recipient_seen"], Value::Null, "{seat}: {sent}");
    };

    // 1. Terminal unbind (`mail join` with no session) keeps `group list` LAST SEEN.
    let unbind_home = Home::new();
    unbind_home.open("last-seen-unbind", PLAN);
    join_claude(&unbind_home, "0-colonel", "claude-unbind-1");
    claude_prompt(&unbind_home, "claude-unbind-1");
    let before = group_last_seen(&unbind_home);
    assert!(before.is_string(), "{before}");
    let before_cell = group_table_last_seen(&unbind_home);
    assert!(before_cell.is_some());

    let unbound = terminal_ok(
        &unbind_home,
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
    );
    assert_eq!(unbound["rebound"], true, "{unbound}");
    assert_eq!(group_last_seen(&unbind_home), before);
    assert_eq!(group_table_last_seen(&unbind_home), before_cell);
    assert_seat_away(&unbind_home, "0-colonel", "after-terminal-unbind");

    // 2. Session replacement keeps the recent activity even when another seat was active earlier.
    let rebind_home = Home::new();
    rebind_home.open("last-seen-rebind", PLAN);
    join_claude(&rebind_home, "orbit-lt", "claude-older-1");
    claude_prompt(&rebind_home, "claude-older-1");
    rebind_home.sql(
        "UPDATE group_seat SET seen = seen - 7200 WHERE group_id = 'g-23' AND name = 'orbit-lt';",
    );
    join_claude(&rebind_home, "0-colonel", "claude-rebind-1");
    claude_prompt(&rebind_home, "claude-rebind-1");
    let recent = group_last_seen(&rebind_home);
    assert!(recent.is_string(), "{recent}");
    let recent_cell = group_table_last_seen(&rebind_home);
    assert!(recent_cell.is_some());

    join_claude(&rebind_home, "0-colonel", "claude-rebind-2");
    assert_eq!(group_last_seen(&rebind_home), recent);
    assert_eq!(group_table_last_seen(&rebind_home), recent_cell);
    assert_seat_away(&rebind_home, "0-colonel", "after-session-rebind");

    // Once the replacement occupant is active, per-seat presence returns.
    claude_prompt(&rebind_home, "claude-rebind-2");
    let who_after = terminal_ok(&rebind_home, &["mail", "who", "--group", "g-23", "--json"]);
    let colonel = who_after["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "0-colonel")
        .unwrap();
    assert_eq!(colonel["held"], true, "{colonel}");
    assert!(colonel["seen"].is_string(), "{colonel}");
    assert!(
        group_last_seen(&rebind_home).as_str().unwrap() >= recent.as_str().unwrap(),
        "expected last_seen >= {recent}"
    );

    // 3. `mail leave` on an unrostered seat keeps `group list` LAST SEEN.
    let leave_home = Home::new();
    leave_home.open("last-seen-leave", PLAN);
    join_claude(&leave_home, "stray-helper", "claude-leave-1");
    claude_prompt(&leave_home, "claude-leave-1");
    let before_leave = group_last_seen(&leave_home);
    assert!(before_leave.is_string(), "{before_leave}");
    let before_leave_cell = group_table_last_seen(&leave_home);
    assert!(before_leave_cell.is_some());

    let mut leave = leave_home.command(None);
    leave
        .env("CLAUDE_CODE_SESSION_ID", "claude-leave-1")
        .args(["mail", "leave", "--group", "g-23", "--json"]);
    let left = support::output_with_input(&mut leave, leave_home.root.path(), b"");
    assert!(left.status.success(), "{left:?}");
    assert_eq!(group_last_seen(&leave_home), before_leave);
    assert_eq!(group_table_last_seen(&leave_home), before_leave_cell);
    assert_seat_away(&leave_home, "stray-helper", "after-mail-leave");

    // 4. Leaving or unbinding a seat that was never active still reports null / no LAST SEEN.
    let quiet_home = Home::new();
    quiet_home.open("last-seen-quiet", PLAN);
    join_claude(&quiet_home, "stray-quiet", "claude-quiet-1");
    let mut quiet_leave = quiet_home.command(None);
    quiet_leave
        .env("CLAUDE_CODE_SESSION_ID", "claude-quiet-1")
        .args(["mail", "leave", "--group", "g-23", "--json"]);
    let quiet_left = support::output_with_input(&mut quiet_leave, quiet_home.root.path(), b"");
    assert!(quiet_left.status.success(), "{quiet_left:?}");
    assert_eq!(group_last_seen(&quiet_home), Value::Null);
    assert_eq!(group_table_last_seen(&quiet_home), None);
}

#[test]
fn duty_gaps_are_visible_before_and_during_close() {
    let home = Home::new();
    home.write_duty(
        b"[duty.global]\n[duty.lieutenant]\nstarting=\"Start work\"\nclosing=\"Finish work\"\n",
    );
    home.open("duty-gap-visibility", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let status = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        status["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting"),
        "{status}"
    );
    let text = home.run_as(Some(OPENING), &["status", "--group", "g-23"], b"");
    assert!(String::from_utf8_lossy(&text.stdout).contains("duty/orbit-lt/starting"));
    let evidence = home.root.path().join("start-evidence.txt");
    std::fs::write(&evidence, b"started").unwrap();
    let mut duty = vec![
        "duty",
        "report",
        "orbit-lt",
        "--group",
        "g-23",
        "--phase",
        "starting",
        "--generation",
        "1",
        "--reason",
        "started",
        "--json",
    ];
    duty.extend(["--evidence-file", evidence.to_str().unwrap()]);
    home.ok_as(Some(LIEUTENANT), &duty, b"");
    let unverified = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        unverified["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting")
    );
    duty[1] = "verify";
    duty.truncate(duty.len() - 2);
    home.ok_as(Some(OPENING), &duty, b"");
    let verified = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    assert!(
        !verified["gaps"]
            .to_string()
            .contains("duty/orbit-lt/starting")
    );
    let suspend = home.ok(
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
    assert!(
        suspend["closing_duty_gaps"]
            .to_string()
            .contains("duty/orbit-lt/closing"),
        "{suspend}"
    );
    let receipt = json!({
        "admission_fence": {"id": "f", "owner": "o"}, "reconciled": true,
        "active_writers": [], "evidence": [], "outstanding": [],
    })
    .to_string();
    let inventory = save_close_fixture(&home, "gap-inventory", OPENING, 2, receipt.as_bytes());
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let (reader, _) = store
        .write_group(&id, |tx| {
            tx.watch_reader().register("orbit-lt", 1234, 1, i64::MAX)
        })
        .unwrap();
    let close = [
        "group",
        "close",
        "g-23",
        "--revision",
        "2",
        "--inventory",
        inventory["artifact_id"].as_str().unwrap(),
        "--confirm",
        "--json",
    ];
    let output = home.run_as(Some(OPENING), &close, b"");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(
        error.contains("leases are still live") && error.contains("duty/orbit-lt/closing"),
        "{error}"
    );
    home.sql("DROP TRIGGER group_duty_snapshot_no_update;");
    let unreadable = concat!(
        "UPDATE group_duty_snapshot SET text = '[broken', ",
        "digest = 'sha256:af035063bb96e3848cd647faef081c579c0648bae24a80f9ae2a633935da83c2' ",
        "WHERE group_id = 'g-23';",
    );
    let cases = [
        (
            "UPDATE group_duty_snapshot SET digest = 'corrupt' WHERE group_id = 'g-23';",
            "pinned duties failed integrity verification",
        ),
        (unreadable, "pinned duties are unreadable"),
    ];
    for (statement, _) in cases {
        home.sql(statement);
        let output = home.run_as(Some(OPENING), &close, b"");
        assert!(!output.status.success(), "{statement}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused", "{error}");
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains("leases are still live") && message.contains("duty gaps unavailable"),
            "{message}"
        );
    }
    store
        .write_group(&id, |tx| tx.watch_reader().leave(reader, 1))
        .unwrap();
    for (statement, expected) in cases {
        home.sql(statement);
        let output = home.run_as(Some(OPENING), &close, b"");
        assert!(!output.status.success(), "{statement}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["code"], "group_close_refused", "{error}");
        assert!(
            error["error"].as_str().unwrap().contains(expected),
            "{error}"
        );
    }
}

#[test]
fn starting_duty_reminders_skip_retired_and_keep_current_seats() {
    let home = Home::new();
    home.write_duty(
        concat!(
            "[duty.global]\n[duty.lieutenant]\nstarting=\"Start work\"\n",
            "closing=\"Finish work\"\n[duty.sergeant]\nstarting=\"Start work\"\n",
            "closing=\"Finish work\"\n"
        )
        .as_bytes(),
    );
    home.open("starting-duty-current-seats", PLAN);
    home.join("0-colonel", OPENING);
    // Unverified incumbent: joined, with no verified starting evidence.
    home.join("orbit-lt", LIEUTENANT);
    // Active unjoined: its session moved to another seat in the group, so a seat row
    // remains without a session.
    home.join("formation-lt", "formation-lt-session");
    home.join("0-maj-architecture", "formation-lt-session");
    // Retired after joining.
    home.join("orbit-sgt-1", "orbit-sgt-session");
    home.ok(
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--group",
            "g-23",
            "--confirm",
            "--json",
        ],
        b"",
    );
    // Retired while still planned, with no session.
    home.ok(
        &[
            "roster",
            "retire",
            "scribe-lt",
            "--group",
            "g-23",
            "--confirm",
            "--json",
        ],
        b"",
    );
    // `canon-lt` stays planned and assignable, with no seat row.

    let status = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    let gaps = status["gaps"].to_string();
    for kept in [
        "duty/orbit-lt/starting",
        "duty/formation-lt/starting",
        "duty/canon-lt/starting",
    ] {
        assert!(gaps.contains(kept), "missing {kept}: {status}");
    }
    for retired in ["duty/orbit-sgt-1/starting", "duty/scribe-lt/starting"] {
        assert!(!gaps.contains(retired), "retired {retired}: {status}");
    }
    let text = home.run_as(Some(OPENING), &["status", "--group", "g-23"], b"");
    assert!(text.status.success(), "{text:?}");
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(stdout.contains("duty/orbit-lt/starting"), "{stdout}");
    assert!(!stdout.contains("duty/scribe-lt/starting"), "{stdout}");
    assert!(!stdout.contains("duty/orbit-sgt-1/starting"), "{stdout}");
}

#[test]
fn suspend_checks_retained_closing_duty_bytes() {
    let home = Home::new();
    home.write_duty(b"[duty.global]\n[duty.lieutenant]\nclosing=\"Finish work\"\n");
    home.open("duty-closing-bytes", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    let proof = home.root.path().join("closing-evidence.txt");
    std::fs::write(&proof, b"finished").unwrap();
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
        "finished",
        "--json",
    ];
    duty.extend(["--evidence-file", proof.to_str().unwrap()]);
    let report = home.ok_as(Some(LIEUTENANT), &duty, b"");
    duty[1] = "verify";
    duty.truncate(duty.len() - 2);
    home.ok_as(Some(OPENING), &duty, b"");

    let artifact = report["artifact"].as_str().unwrap();
    let stored = home
        .path()
        .join("groups/g-23/artifacts")
        .join(artifact)
        .join("closing-evidence.txt");
    let gap = format!(
        "duty/orbit-lt/closing (orbit-lt closing duty evidence g-23/{artifact} is unavailable \
         or failed integrity checks)"
    );
    let suspend = |session, revision: &str, json: bool| {
        let mut args = vec![
            "group",
            "update",
            "g-23",
            "--revision",
            revision,
            "--suspend",
        ];
        if json {
            args.push("--json");
        }
        let out = home.run_as(session, &args, b"");
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let resume = |revision: &str| {
        home.ok(
            &[
                "group",
                "update",
                "g-23",
                "--revision",
                revision,
                "--resume",
                "--json",
            ],
            b"",
        );
    };

    let intact: Value = serde_json::from_str(&suspend(Some(OPENING), "1", true)).unwrap();
    assert!(intact.get("closing_duty_gaps").is_none(), "{intact}");
    resume("2");

    std::fs::remove_file(&stored).unwrap();
    let missing: Value = serde_json::from_str(&suspend(Some(OPENING), "3", true)).unwrap();
    assert_eq!(missing["closing_duty_gaps"], json!([gap]));
    assert_eq!(missing["status"], "suspended");
    resume("4");
    let text = suspend(None, "5", false);
    assert!(text.contains(&format!("closing gap  {gap}\n")), "{text}");
    resume("6");

    std::fs::write(&stored, b"tampered").unwrap();
    std::fs::set_permissions(&stored, std::fs::Permissions::from_mode(0o400)).unwrap();
    let tampered: Value = serde_json::from_str(&suspend(None, "7", true)).unwrap();
    assert_eq!(tampered["closing_duty_gaps"], json!([gap]));
}

#[test]
fn unit_handoff_transfers_command_from_retired_and_offline_lieutenants() {
    let home = Home::new();
    home.open("unit-handoff-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    home.join("orbit-sgt-1", "orbit-sgt-session");
    home.join("formation-lt", "formation-lt-1-session");
    home.join("formation-sgt-1", "formation-sgt-session");
    home.join("canon-lt", "canon-lt-session");

    let rev = || home.show("g-23")["revision"].as_u64().unwrap().to_string();

    // --- Case 1: Retired first lieutenant (`orbit-lt`) ---
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "retire",
            "orbit-sgt-1",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "retire",
            "orbit-lt",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "orbit-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "orbit",
            "--reports-to",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("orbit-lt-2", "orbit-lt-2-session");

    // Before command transfer, the replacement lieutenant cannot file the handover.
    let before = home.run_as(
        Some("orbit-lt-2-session"),
        &[
            "group",
            "handoff",
            "g-23",
            "--unit",
            "orbit",
            "--write",
            "--revision",
            "0",
            "--json",
        ],
        b"Early attempt",
    );
    assert!(!before.status.success(), "{before:?}");
    let before_err: Value = serde_json::from_slice(&before.stderr).unwrap();
    assert_eq!(before_err["code"], "group_handoff_refused", "{before_err}");
    assert!(
        before_err["error"]
            .as_str()
            .unwrap()
            .contains("this seat does not hold the report's command assignment"),
        "{before_err}"
    );

    // Only the bound colonel session may transfer unit command.
    let current = rev();
    home.refused_as(
        None,
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &current,
            "--reason",
            "terminal attempt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "colonel_required",
    );
    home.refused_as(
        Some("orbit-lt-2-session"),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &current,
            "--reason",
            "lieutenant attempt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "colonel_required",
    );
    home.refused_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            "999",
            "--reason",
            "stale rev",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "stale_revision",
    );

    let orbit_moved = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &current,
            "--generation",
            "1",
            "--reason",
            "replace retired lieutenant",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(orbit_moved["unit"], "orbit", "{orbit_moved}");
    assert_eq!(orbit_moved["from"], "orbit-lt", "{orbit_moved}");
    assert_eq!(orbit_moved["to"], "orbit-lt-2", "{orbit_moved}");
    assert_eq!(orbit_moved["actor"], "0-colonel", "{orbit_moved}");
    assert_eq!(orbit_moved["generation"], 1, "{orbit_moved}");
    assert!(orbit_moved["at"].is_string(), "{orbit_moved}");
    assert_eq!(orbit_moved["watches_transferred"], json!([]));
    assert_eq!(orbit_moved["reports_reparented"], json!([]));

    let orbit_unit = home.ok_as(
        Some(OPENING),
        &["unit", "show", "orbit", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(orbit_unit["commander"], "orbit-lt-2", "{orbit_unit}");

    // New lieutenant files revision 1 and updates to revision 2; old session cannot.
    let filed = write_report(&home, "orbit", "orbit-lt-2-session", "0", None);
    assert_eq!(filed["drafts"][0]["revision"], 1, "{filed}");
    assert_eq!(
        filed["drafts"][0]["author"]["seat"], "orbit-lt-2",
        "{filed}"
    );
    let updated = write_report(&home, "orbit", "orbit-lt-2-session", "1", None);
    assert_eq!(updated["drafts"][0]["revision"], 2, "{updated}");
    home.refused_as(
        Some(LIEUTENANT),
        &[
            "group",
            "handoff",
            "g-23",
            "--unit",
            "orbit",
            "--write",
            "--revision",
            "2",
            "--json",
        ],
        b"Retired lieutenant attempt",
        "group_handoff_refused",
    );

    // --- Case 2: Active-but-offline first lieutenant (`formation-lt`) with watch and squad ---
    let add_watch = home.run_as(
        Some("formation-lt-1-session"),
        &[
            "watch", "add", "ci", "--every", "60", "--group", "g-23", "--", "true",
        ],
        b"",
    );
    assert!(add_watch.status.success(), "{add_watch:?}");
    // Age `formation-lt`'s presence timestamp so status reports it active but offline.
    let store = HomeStore::open(&home.path()).unwrap();
    let gid = GroupId::try_new("g-23").unwrap();
    store
        .write_group(&gid, |tx| {
            assert!(tx.seats().touch("formation-lt", 1)?);
            Ok(())
        })
        .unwrap();
    let status_before = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    let formation_status = status_before["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "formation")
        .unwrap();
    let old_lt_status = formation_status["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "formation-lt")
        .unwrap();
    assert_eq!(old_lt_status["pickup"], "offline", "{old_lt_status}");

    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "formation-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "formation",
            "--reports-to",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "formation-lt-3",
            "--rank",
            "lieutenant",
            "--workspace",
            "formation",
            "--reports-to",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("formation-lt-2", "formation-lt-2-session");

    // Validation refusals before transferring `formation`.
    let current = rev();
    for (args, code) in [
        (
            vec!["unit", "handoff", "formation", "--to", "formation-lt"],
            "same_commander",
        ),
        (
            vec!["unit", "handoff", "formation", "--to", "formation-sgt-1"],
            "invalid_receiver",
        ),
        (
            vec!["unit", "handoff", "formation", "--to", "canon-lt"],
            "workspace_mismatch",
        ),
        (
            vec!["unit", "handoff", "formation", "--to", "formation-lt-3"],
            "receiver_required",
        ),
        (
            vec!["unit", "handoff", "formation", "--to", "orbit-lt"],
            "workspace_mismatch",
        ),
        (
            vec![
                "unit",
                "handoff",
                "formation-squad-1",
                "--to",
                "formation-lt-2",
            ],
            "unit_kind_mismatch",
        ),
        (
            vec!["unit", "handoff", "orbit", "--to", "orbit-lt"],
            "seat_retired",
        ),
    ] {
        let mut full = args;
        full.extend([
            "--revision",
            &current,
            "--reason",
            "negative check",
            "--group",
            "g-23",
            "--json",
        ]);
        home.refused_as(Some(OPENING), &full, b"", code);
    }
    home.refused_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--generation",
            "99",
            "--reason",
            "stale generation",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "stale_seat_generation",
    );

    // Busy commander refusal: give `formation-lt-2` the `canon` workspace too, then try moving
    // `canon` onto `orbit-lt-2` after giving `orbit-lt-2` `canon` workspace.
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "update",
            "orbit-lt-2",
            "--workspace",
            "orbit",
            "--workspace",
            "canon",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let current = rev();
    home.refused_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "canon",
            "--to",
            "orbit-lt-2",
            "--revision",
            &current,
            "--reason",
            "already commands orbit",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "commander_busy",
    );

    // Watch collision refusal leaves command on `formation-lt`.
    let colliding_watch = home.run_as(
        Some("formation-lt-2-session"),
        &[
            "watch", "add", "ci", "--every", "60", "--group", "g-23", "--", "true",
        ],
        b"",
    );
    assert!(colliding_watch.status.success(), "{colliding_watch:?}");
    let current = rev();
    home.refused_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--reason",
            "collision check",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
        "watch_conflict",
    );
    let remove_watch = home.run_as(
        Some("formation-lt-2-session"),
        &["watch", "remove", "ci", "--group", "g-23"],
        b"",
    );
    assert!(remove_watch.status.success(), "{remove_watch:?}");

    // Transfer `formation` in human output mode and verify watch + squad reparenting.
    let current = rev();
    let human = home.run_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--reason",
            "replace offline lieutenant",
            "--group",
            "g-23",
        ],
        b"",
    );
    assert!(human.status.success(), "{human:?}");
    let human_stdout = String::from_utf8(human.stdout).unwrap();
    assert!(
        human_stdout.contains("command       formation-lt -> formation-lt-2"),
        "{human_stdout}"
    );
    assert!(human_stdout.contains("watches       ci"), "{human_stdout}");
    assert!(
        human_stdout.contains("reparented    formation-sgt-1"),
        "{human_stdout}"
    );

    let watches = home.ok_as(
        Some(OPENING),
        &["watch", "list", "--group", "g-23", "--json"],
        b"",
    );
    let ci_watch = watches["watches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|watch| watch["name"] == "ci")
        .unwrap();
    assert_eq!(ci_watch["to"], "formation-lt-2", "{ci_watch}");

    let sgt = home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "show",
            "formation-sgt-1",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(sgt["reports_to"], "formation-lt-2", "{sgt}");

    // New lieutenant files and updates handover; active-but-offline first lieutenant cannot.
    let filed = write_report(&home, "formation", "formation-lt-2-session", "0", None);
    assert_eq!(filed["drafts"][0]["revision"], 1, "{filed}");
    let updated = write_report(&home, "formation", "formation-lt-2-session", "1", None);
    assert_eq!(updated["drafts"][0]["revision"], 2, "{updated}");
    let old_refused = home.run_as(
        Some("formation-lt-1-session"),
        &[
            "group",
            "handoff",
            "g-23",
            "--unit",
            "formation",
            "--write",
            "--revision",
            "2",
            "--json",
        ],
        b"Old active lieutenant attempt",
    );
    assert!(!old_refused.status.success(), "{old_refused:?}");
    let old_err: Value = serde_json::from_slice(&old_refused.stderr).unwrap();
    assert_eq!(old_err["code"], "group_handoff_refused", "{old_err}");
    assert!(
        old_err["error"]
            .as_str()
            .unwrap()
            .contains("this seat does not hold the report's command assignment"),
        "{old_err}"
    );

    // Former offline lieutenant can now retire cleanly because its watch and report moved.
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "retire",
            "formation-lt",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    // History records who held each unit and when (both store history and `status --json`).
    let history = store
        .read()
        .unwrap()
        .group(&gid)
        .unwrap()
        .history()
        .unwrap();
    for (unit, transition, reason) in [
        (
            "orbit",
            "orbit:orbit-lt->orbit-lt-2",
            "replace retired lieutenant",
        ),
        (
            "formation",
            "formation:formation-lt->formation-lt-2",
            "replace offline lieutenant",
        ),
    ] {
        let entry = history
            .iter()
            .find(|change| change.affected_ids.iter().any(|id| id == transition))
            .unwrap_or_else(|| panic!("missing history entry for {transition}: {history:?}"));
        assert_eq!(entry.actor.as_deref(), Some("0-colonel"));
        assert!(entry.at > 0);
        assert_eq!(entry.reason, reason);
        assert!(entry.affected_ids.contains(&unit.to_owned()));
    }

    let status_after = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    let changes = status_after["changes"].as_array().unwrap();
    for transition in [
        "orbit:orbit-lt->orbit-lt-2",
        "formation:formation-lt->formation-lt-2",
    ] {
        let change = changes
            .iter()
            .find(|entry| {
                entry["affected"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|id| id == transition)
            })
            .unwrap_or_else(|| panic!("missing status change for {transition}: {changes:?}"));
        assert_eq!(change["actor"], "0-colonel", "{change}");
        assert!(change["at"].as_i64().unwrap() > 0, "{change}");
    }
}

#[test]
fn unit_handoff_transfers_open_requests_from_offline_lieutenant() {
    let home = Home::new();
    home.open("unit-handoff-request-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("orbit-lt", LIEUTENANT);
    home.join("orbit-sgt-1", "orbit-sgt-session");
    home.join("formation-lt", "formation-lt-1-session");
    home.join("formation-sgt-1", "formation-sgt-session");

    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "formation-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "formation",
            "--reports-to",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("formation-lt-2", "formation-lt-2-session");

    let open_req = |session: &str, record: &str, ask: &str| -> Value {
        home.ok_as(
            Some(session),
            &[
                "request",
                "open",
                "--class",
                "design",
                "--record",
                record,
                "--ask",
                ask,
                "--option",
                "a: Keep local",
                "--option",
                "b: Share service",
                "--recommend",
                "a",
                "--blocking",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        )
    };

    let pass_req = open_req("formation-sgt-session", "task-pass", "Pass after handoff?");
    let pass_id = pass_req["id"].as_str().unwrap().to_owned();
    assert_eq!(pass_req["holder"], "formation-lt", "{pass_req}");

    let settle_req = open_req(
        "formation-sgt-session",
        "task-settle",
        "Settle after handoff?",
    );
    let settle_id = settle_req["id"].as_str().unwrap().to_owned();
    assert_eq!(settle_req["holder"], "formation-lt", "{settle_req}");

    let other_req = open_req(
        "orbit-sgt-session",
        "task-orbit",
        "Unrelated orbit request?",
    );
    let other_id = other_req["id"].as_str().unwrap().to_owned();
    assert_eq!(other_req["holder"], "orbit-lt", "{other_req}");

    // Age `formation-lt` so it reports active but offline, and backdate both requests so the
    // test deterministically verifies `updated_at` advances on transfer.
    let store = HomeStore::open(&home.path()).unwrap();
    let gid = GroupId::try_new("g-23").unwrap();
    let stale_at = time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
    store
        .write_group(&gid, |tx| {
            assert!(tx.seats().touch("formation-lt", 1)?);
            for req_id in [&pass_id, &settle_id] {
                let mut req = tx
                    .requests()
                    .get(req_id)?
                    .unwrap_or_else(|| panic!("missing request {req_id}"));
                req.updated_at = stale_at;
                tx.requests().update(&req)?;
            }
            Ok(())
        })
        .unwrap();

    let unread_before: Vec<String> = store
        .read()
        .unwrap()
        .group(&gid)
        .unwrap()
        .messages()
        .unread("formation-lt")
        .unwrap()
        .into_iter()
        .filter_map(|msg| msg.request_id)
        .collect();
    assert!(unread_before.contains(&pass_id), "{unread_before:?}");
    assert!(unread_before.contains(&settle_id), "{unread_before:?}");

    let status_before = home.ok_as(Some(OPENING), &["status", "--group", "g-23", "--json"], b"");
    let formation_status = status_before["platoons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platoon| platoon["id"] == "formation")
        .unwrap();
    let old_lt_status = formation_status["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == "formation-lt")
        .unwrap();
    assert_eq!(old_lt_status["pickup"], "offline", "{old_lt_status}");

    // Before handoff, retiring `formation-lt` is refused with `open requests:`.
    let retire_before = home.run_as(
        Some(OPENING),
        &[
            "roster",
            "retire",
            "formation-lt",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert!(!retire_before.status.success(), "{retire_before:?}");
    let retire_err: Value = serde_json::from_slice(&retire_before.stderr).unwrap();
    assert_eq!(retire_err["code"], "seat_obligations", "{retire_err}");
    let retire_msg = retire_err["error"].as_str().unwrap();
    assert!(retire_msg.contains("open requests:"), "{retire_err}");

    let current = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let handoff = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--reason",
            "replace offline lieutenant holding open requests",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(handoff["unit"], "formation", "{handoff}");
    assert_eq!(handoff["from"], "formation-lt", "{handoff}");
    assert_eq!(handoff["to"], "formation-lt-2", "{handoff}");
    assert_eq!(handoff["reports_reparented"], json!(["formation-sgt-1"]));

    // Waiting lists reflect the transfer, and `orbit-lt`'s request is untouched.
    let waiting_new = home.ok_as(
        Some(OPENING),
        &[
            "request",
            "list",
            "--waiting",
            "formation-lt-2",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let waiting_new_ids: Vec<&str> = waiting_new
        .as_array()
        .unwrap()
        .iter()
        .map(|req| req["id"].as_str().unwrap())
        .collect();
    assert!(waiting_new_ids.contains(&pass_id.as_str()), "{waiting_new}");
    assert!(
        waiting_new_ids.contains(&settle_id.as_str()),
        "{waiting_new}"
    );
    let waiting_old_out = home.run_as(
        Some(OPENING),
        &[
            "request",
            "list",
            "--waiting",
            "formation-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert!(waiting_old_out.status.success(), "{waiting_old_out:?}");
    let waiting_old: Value = serde_json::from_slice(&waiting_old_out.stdout).unwrap();
    assert_eq!(waiting_old, json!([]), "{waiting_old}");

    let other_after = home.ok_as(
        Some(OPENING),
        &["request", "show", &other_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(other_after["holder"], "orbit-lt", "{other_after}");

    // Both transferred requests have updated `holder` and `updated_at`, and former holder's
    // request mail is acknowledged.
    let read_store = store.read().unwrap();
    let group_read = read_store.group(&gid).unwrap();
    for req_id in [&pass_id, &settle_id] {
        let req = group_read.requests().get(req_id).unwrap().unwrap();
        assert!(
            matches!(
                &req.state,
                formation_store::contract::RequestState::Open { holder: Some(holder) }
                    if holder == "formation-lt-2"
            ),
            "{req:?}"
        );
        assert!(req.updated_at > stale_at, "{req:?}");
    }
    let unread_after: Vec<String> = group_read
        .messages()
        .unread("formation-lt")
        .unwrap()
        .into_iter()
        .filter_map(|msg| msg.request_id)
        .collect();
    assert!(!unread_after.contains(&pass_id), "{unread_after:?}");
    assert!(!unread_after.contains(&settle_id), "{unread_after:?}");

    let history = group_read.history().unwrap();
    let handoff_rev = handoff["revision"].as_u64().unwrap();
    let entry = history
        .iter()
        .find(|change| change.revision == handoff_rev)
        .unwrap_or_else(|| panic!("missing handoff history entry for rev {handoff_rev}"));
    for expected in [
        "formation".to_owned(),
        "formation:formation-lt->formation-lt-2".to_owned(),
        format!("{pass_id}:formation-lt->formation-lt-2"),
        format!("{settle_id}:formation-lt->formation-lt-2"),
    ] {
        assert!(
            entry.affected_ids.contains(&expected),
            "missing {expected} in {:?}",
            entry.affected_ids
        );
    }
    drop(read_store);

    // Former offline lieutenant can now retire cleanly without `seat_obligations`.
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "retire",
            "formation-lt",
            "--confirm",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    // Replacement lieutenant can pass one transferred request and settle the other.
    let passed = home.ok_as(
        Some("formation-lt-2-session"),
        &["request", "pass", &pass_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(passed["holder"], "0-colonel", "{passed}");

    home.ok_as(
        Some(OPENING),
        &[
            "grant",
            "add",
            "--to",
            "formation-lt-2",
            "--class",
            "design",
            "--workspace",
            "formation",
            "--limit",
            "reversible settings",
            "--source",
            "operator chat",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let settled = home.ok_as(
        Some("formation-lt-2-session"),
        &[
            "request", "settle", &settle_id, "--option", "a", "--group", "g-23", "--json",
        ],
        b"",
    );
    assert_eq!(settled["settlement"]["seat"], "formation-lt-2", "{settled}");
    assert_eq!(settled["settlement"]["option"], "a", "{settled}");
}

#[test]
fn unit_handoff_routes_requests_by_reporting_chain() {
    let home = Home::new();
    home.open("unit-handoff-chain-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("formation-lt", "formation-lt-1-session");
    home.join("formation-sgt-1", "formation-sgt-session");

    for (seat, session) in [
        ("formation-lt-2", "formation-lt-2-session"),
        ("formation-lt-3", "formation-lt-3-session"),
    ] {
        home.ok_as(
            Some(OPENING),
            &[
                "roster",
                "add",
                seat,
                "--rank",
                "lieutenant",
                "--workspace",
                "formation",
                "--reports-to",
                "0-colonel",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        );
        home.join(seat, session);
    }

    for (seat, session) in [
        ("formation-sgt-direct", "formation-sgt-direct-session"),
        ("formation-sgt-moved", "formation-sgt-moved-session"),
    ] {
        home.ok_as(
            Some(OPENING),
            &[
                "roster",
                "add",
                seat,
                "--rank",
                "sergeant",
                "--workspace",
                "formation",
                "--reports-to",
                "formation-lt",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        );
        home.join(seat, session);
    }

    let open_req = |session: &str, record: &str, ask: &str| -> Value {
        home.ok_as(
            Some(session),
            &[
                "request",
                "open",
                "--class",
                "design",
                "--record",
                record,
                "--ask",
                ask,
                "--option",
                "a: Keep local",
                "--option",
                "b: Share service",
                "--recommend",
                "a",
                "--blocking",
                "--group",
                "g-23",
                "--json",
            ],
            b"",
        )
    };

    let squad_req = open_req("formation-sgt-session", "task-squad", "Squad req?");
    let squad_id = squad_req["id"].as_str().unwrap().to_owned();
    assert_eq!(squad_req["holder"], "formation-lt", "{squad_req}");

    let direct_req = open_req(
        "formation-sgt-direct-session",
        "task-direct",
        "Direct non-squad req?",
    );
    let direct_id = direct_req["id"].as_str().unwrap().to_owned();
    assert_eq!(direct_req["holder"], "formation-lt", "{direct_req}");

    let moved_req = open_req(
        "formation-sgt-moved-session",
        "task-moved",
        "Previously moved req?",
    );
    let moved_id = moved_req["id"].as_str().unwrap().to_owned();
    assert_eq!(moved_req["holder"], "formation-lt", "{moved_req}");

    // Move `formation-sgt-moved` to `formation-lt-3` before handoff; its open request remains
    // held by `formation-lt` until handoff runs.
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "update",
            "formation-sgt-moved",
            "--reports-to",
            "formation-lt-3",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    let current = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let handoff = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--reason",
            "handoff with mixed reporting chains",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(handoff["reports_reparented"], json!(["formation-sgt-1"]));

    let holder_of = |id: &str| -> String {
        home.ok_as(
            Some(OPENING),
            &["request", "show", id, "--group", "g-23", "--json"],
            b"",
        )["holder"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(holder_of(&squad_id), "formation-lt-2");
    assert_eq!(holder_of(&direct_id), "formation-lt");
    assert_eq!(holder_of(&moved_id), "0-colonel");

    let store = HomeStore::open(&home.path()).unwrap();
    let gid = GroupId::try_new("g-23").unwrap();
    let read_store = store.read().unwrap();
    let group_read = read_store.group(&gid).unwrap();

    let unread_after: Vec<String> = group_read
        .messages()
        .unread("formation-lt")
        .unwrap()
        .into_iter()
        .filter_map(|msg| msg.request_id)
        .collect();
    assert!(!unread_after.contains(&squad_id), "{unread_after:?}");
    assert!(unread_after.contains(&direct_id), "{unread_after:?}");
    assert!(!unread_after.contains(&moved_id), "{unread_after:?}");

    let handoff_rev = handoff["revision"].as_u64().unwrap();
    let history = group_read.history().unwrap();
    let entry = history
        .iter()
        .find(|change| change.revision == handoff_rev)
        .unwrap_or_else(|| panic!("missing handoff history entry for rev {handoff_rev}"));
    assert!(
        entry
            .affected_ids
            .contains(&format!("{squad_id}:formation-lt->formation-lt-2")),
        "{:?}",
        entry.affected_ids
    );
    assert!(
        entry
            .affected_ids
            .contains(&format!("{moved_id}:formation-lt->0-colonel")),
        "{:?}",
        entry.affected_ids
    );
    assert!(
        !entry
            .affected_ids
            .iter()
            .any(|id| id.starts_with(&format!("{direct_id}:"))),
        "{:?}",
        entry.affected_ids
    );
    drop(read_store);

    // Every holder can act on its request without `FormerParent` or `NotHolder`.
    let squad_passed = home.ok_as(
        Some("formation-lt-2-session"),
        &["request", "pass", &squad_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(squad_passed["holder"], "0-colonel", "{squad_passed}");

    let direct_passed = home.ok_as(
        Some("formation-lt-1-session"),
        &["request", "pass", &direct_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(direct_passed["holder"], "0-colonel", "{direct_passed}");

    let moved_passed = home.ok_as(
        Some(OPENING),
        &["request", "pass", &moved_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(moved_passed["holder"], "general", "{moved_passed}");
}

#[test]
fn unit_handoff_routes_retired_commander_requests_to_colonel() {
    let home = Home::new();
    home.open("unit-handoff-retired-fixture", PLAN);
    home.join("0-colonel", OPENING);
    home.join("formation-lt", "formation-lt-1-session");

    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "formation-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "formation",
            "--reports-to",
            "0-colonel",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("formation-lt-2", "formation-lt-2-session");

    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "formation-sgt-direct",
            "--rank",
            "sergeant",
            "--workspace",
            "formation",
            "--reports-to",
            "formation-lt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("formation-sgt-direct", "formation-sgt-direct-session");

    let direct_req = home.ok_as(
        Some("formation-sgt-direct-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-retired-direct",
            "--ask",
            "Direct req under retired commander?",
            "--option",
            "a: Keep local",
            "--option",
            "b: Share service",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let direct_id = direct_req["id"].as_str().unwrap().to_owned();
    assert_eq!(direct_req["holder"], "formation-lt", "{direct_req}");

    // Mark `formation-lt` retired at the seat level while keeping it in the roster so the test
    // exercises `!old_retired` rather than only missing-roster fallback.
    let store = HomeStore::open(&home.path()).unwrap();
    let gid = GroupId::try_new("g-23").unwrap();
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    store
        .write_group(&gid, |tx| {
            let state = tx.seats().get("formation-lt")?.unwrap();
            tx.seats().retire("formation-lt", state.generation, now)?;
            Ok(())
        })
        .unwrap();

    let current = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let handoff = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "formation",
            "--to",
            "formation-lt-2",
            "--revision",
            &current,
            "--reason",
            "handoff from retired commander",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    let after = home.ok_as(
        Some(OPENING),
        &["request", "show", &direct_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after["holder"], "0-colonel", "{after}");

    let read_store = store.read().unwrap();
    let group_read = read_store.group(&gid).unwrap();
    let unread_after: Vec<String> = group_read
        .messages()
        .unread("formation-lt")
        .unwrap()
        .into_iter()
        .filter_map(|msg| msg.request_id)
        .collect();
    assert!(!unread_after.contains(&direct_id), "{unread_after:?}");

    let handoff_rev = handoff["revision"].as_u64().unwrap();
    let history = group_read.history().unwrap();
    let entry = history
        .iter()
        .find(|change| change.revision == handoff_rev)
        .unwrap_or_else(|| panic!("missing handoff history entry for rev {handoff_rev}"));
    assert!(
        entry
            .affected_ids
            .contains(&format!("{direct_id}:formation-lt->0-colonel")),
        "{:?}",
        entry.affected_ids
    );
    drop(read_store);

    let passed = home.ok_as(
        Some(OPENING),
        &["request", "pass", &direct_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(passed["holder"], "general", "{passed}");
}

#[test]
fn unit_handoff_aligns_company_platoon_replacement_to_company_captain() {
    let company_plan = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            {"id": "hq", "kind": "battalion"},
            {"id": "tools", "kind": "company", "parent": "hq"},
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "tools",
                "repo": "orbit",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "formation",
                "kind": "platoon",
                "parent": "tools",
                "repo": "formation",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let home = Home::new();
    home.open("unit-handoff-company-align", &company_plan);
    home.join("0-colonel", OPENING);
    home.join("tools-capt", "tools-capt-session");
    home.join("orbit-lt", "orbit-lt-1-session");
    home.join("formation-lt", "formation-lt-session");

    // Add replacement lieutenant with default `--reports-to` (`0-colonel`), mismatched from
    // company `tools` commander `tools-capt`.
    let added = home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "orbit-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "orbit",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added["reports_to"], "0-colonel", "{added}");
    home.join("orbit-lt-2", "orbit-lt-2-session");

    // Pre-handoff request held by `0-colonel` must stay with `0-colonel` after handoff
    // because `0-colonel` remains in `orbit-lt-2`'s updated chain (`tools-capt -> 0-colonel`).
    let pre_colonel_req = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-pre-handoff-colonel",
            "--ask",
            "Pre-handoff colonel request?",
            "--option",
            "a: Keep",
            "--option",
            "b: Drop",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let pre_colonel_id = pre_colonel_req["id"].as_str().unwrap().to_owned();
    assert_eq!(pre_colonel_req["holder"], "0-colonel", "{pre_colonel_req}");

    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let handoff = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &rev,
            "--reason",
            "replace company platoon lieutenant",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(handoff["to"], "orbit-lt-2", "{handoff}");

    // Replacement lieutenant's `reports_to` is reconciled atomically to `tools-capt`.
    let seat = home.ok_as(
        Some(OPENING),
        &["roster", "show", "orbit-lt-2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(seat["reports_to"], "tools-capt", "{seat}");

    // Eligible higher-echelon holder (`0-colonel`) is preserved rather than demoted.
    let pre_colonel_after = home.ok_as(
        Some(OPENING),
        &[
            "request",
            "show",
            &pre_colonel_id,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(
        pre_colonel_after["holder"], "0-colonel",
        "{pre_colonel_after}"
    );
    let passed_colonel = home.ok_as(
        Some(OPENING),
        &[
            "request",
            "pass",
            &pre_colonel_id,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(passed_colonel["holder"], "general", "{passed_colonel}");

    // `tools-capt` retains handoff read access for `orbit`.
    let slate = home.ok_as(
        Some("tools-capt-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--json"],
        b"",
    );
    assert_eq!(slate["group"], "g-23", "{slate}");

    // New requests from `orbit-lt-2` route to `tools-capt`, not bypassing to `0-colonel`.
    let req = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-company-handoff",
            "--ask",
            "Company routed request?",
            "--option",
            "a: Keep in tools",
            "--option",
            "b: Split out",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let req_id = req["id"].as_str().unwrap().to_owned();
    assert_eq!(req["holder"], "tools-capt", "{req}");

    // `unit move` and `unit retire company` see `old == tools-capt`, transferring the open
    // request and moving `orbit-lt-2` cleanly to `0-colonel`.
    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "move",
            "orbit",
            "--parent",
            "hq",
            "--revision",
            &rev,
            "--reason",
            "return orbit under battalion",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let moved_seat = home.ok_as(
        Some(OPENING),
        &["roster", "show", "orbit-lt-2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(moved_seat["reports_to"], "0-colonel", "{moved_seat}");
    let after_move = home.ok_as(
        Some(OPENING),
        &["request", "show", &req_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_move["holder"], "0-colonel", "{after_move}");

    // Move `orbit` back under `tools`, open a second request, then retire company `tools`
    // and verify `unit retire company` transfers it from `tools-capt` to `0-colonel`.
    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "move",
            "orbit",
            "--parent",
            "tools",
            "--authorize-expansion",
            "--generation",
            "1",
            "--revision",
            &rev,
            "--reason",
            "place orbit back under tools",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let req2 = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-company-retire",
            "--ask",
            "Company retire request?",
            "--option",
            "a: Keep",
            "--option",
            "b: Retire",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let req2_id = req2["id"].as_str().unwrap().to_owned();
    assert_eq!(req2["holder"], "tools-capt", "{req2}");

    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "retire",
            "company",
            "tools",
            "--confirm",
            "--revision",
            &rev,
            "--reason",
            "retire company after handoff",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let after_retire = home.ok_as(
        Some(OPENING),
        &["request", "show", &req2_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(after_retire["holder"], "0-colonel", "{after_retire}");
    let final_seat = home.ok_as(
        Some(OPENING),
        &["roster", "show", "orbit-lt-2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(final_seat["reports_to"], "0-colonel", "{final_seat}");
}

#[test]
fn unit_handoff_aligns_battalion_platoon_replacement_to_battalion_colonel() {
    let mixed_plan = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            {"id": "hq", "kind": "battalion"},
            {"id": "tools", "kind": "company", "parent": "hq"},
            {
                "id": "formation",
                "kind": "platoon",
                "parent": "tools",
                "repo": "formation",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "hq",
                "repo": "orbit",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let home = Home::new();
    home.open("unit-handoff-battalion-align", &mixed_plan);
    home.join("0-colonel", OPENING);
    home.join("tools-capt", "tools-capt-session");
    home.join("orbit-lt", "orbit-lt-1-session");

    // Add replacement lieutenant reporting to unrelated company captain `tools-capt`.
    let added = home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "orbit-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "orbit",
            "--reports-to",
            "tools-capt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(added["reports_to"], "tools-capt", "{added}");
    home.join("orbit-lt-2", "orbit-lt-2-session");

    // Pre-handoff request held by `tools-capt` must not stay stranded on the former superior.
    let pre_req = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-pre-handoff-capt",
            "--ask",
            "Pre-handoff captain request?",
            "--option",
            "a: Proceed",
            "--option",
            "b: Hold",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let pre_req_id = pre_req["id"].as_str().unwrap().to_owned();
    assert_eq!(pre_req["holder"], "tools-capt", "{pre_req}");
    let capt_inbox_before = home.ok_as(
        Some("tools-capt-session"),
        &["mail", "inbox", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        capt_inbox_before["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg["body"].as_str().unwrap_or("").contains(&pre_req_id)),
        "{capt_inbox_before}"
    );

    // Second pre-handoff request already passed up to `0-colonel` stays with `0-colonel`.
    let pre_esc = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-pre-handoff-escalated",
            "--ask",
            "Pre-handoff escalated request?",
            "--option",
            "a: Keep",
            "--option",
            "b: Drop",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let pre_esc_id = pre_esc["id"].as_str().unwrap().to_owned();
    home.ok_as(
        Some("tools-capt-session"),
        &["request", "pass", &pre_esc_id, "--group", "g-23", "--json"],
        b"",
    );

    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    let handoff = home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &rev,
            "--reason",
            "replace battalion platoon lieutenant",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(handoff["to"], "orbit-lt-2", "{handoff}");

    // Replacement lieutenant now reports to `0-colonel`, not `tools-capt`.
    let seat = home.ok_as(
        Some(OPENING),
        &["roster", "show", "orbit-lt-2", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(seat["reports_to"], "0-colonel", "{seat}");

    // Pre-handoff request held by former captain `tools-capt` was rerouted to `0-colonel`,
    // `tools-capt`'s request mail was acknowledged, and `0-colonel` can settle it.
    let pre_req_after = home.ok_as(
        Some(OPENING),
        &["request", "show", &pre_req_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(pre_req_after["holder"], "0-colonel", "{pre_req_after}");
    let capt_inbox_after = home.ok_as(
        Some("tools-capt-session"),
        &["mail", "inbox", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        !capt_inbox_after["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg["body"].as_str().unwrap_or("").contains(&pre_req_id)),
        "{capt_inbox_after}"
    );
    let colonel_inbox_after = home.ok_as(
        Some(OPENING),
        &["mail", "inbox", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        colonel_inbox_after["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg["body"].as_str().unwrap_or("").contains(&pre_req_id)),
        "{colonel_inbox_after}"
    );
    let passed_pre = home.ok_as(
        Some(OPENING),
        &["request", "pass", &pre_req_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(passed_pre["holder"], "general", "{passed_pre}");

    let pre_esc_after = home.ok_as(
        Some(OPENING),
        &["request", "show", &pre_esc_id, "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(pre_esc_after["holder"], "0-colonel", "{pre_esc_after}");

    // Unrelated company captain `tools-capt` cannot read `orbit`'s handoff.
    home.refused_as(
        Some("tools-capt-session"),
        &["group", "handoff", "g-23", "--unit", "orbit", "--json"],
        b"",
        "group_handoff_refused",
    );

    // Requests opened by `orbit-lt-2` route directly to `0-colonel`, never `tools-capt`.
    let req = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-battalion-handoff",
            "--ask",
            "Battalion routed request?",
            "--option",
            "a: Keep direct",
            "--option",
            "b: Move later",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(req["holder"], "0-colonel", "{req}");
}

#[test]
fn unit_handoff_reroutes_cross_company_replacement_open_requests_to_new_captain() {
    let cross_plan = serde_json::to_vec(&json!({
        "version": 1,
        "units": [
            {"id": "hq", "kind": "battalion"},
            {"id": "alpha", "kind": "company", "parent": "hq"},
            {"id": "beta", "kind": "company", "parent": "hq"},
            {
                "id": "formation",
                "kind": "platoon",
                "parent": "alpha",
                "repo": "formation",
                "provider": "claude",
                "mode": "defend"
            },
            {
                "id": "orbit",
                "kind": "platoon",
                "parent": "beta",
                "repo": "orbit",
                "provider": "claude",
                "mode": "defend"
            }
        ]
    }))
    .unwrap();
    let home = Home::new();
    home.open("unit-handoff-cross-company", &cross_plan);
    home.join("0-colonel", OPENING);
    home.join("alpha-capt", "alpha-capt-session");
    home.join("beta-capt", "beta-capt-session");
    home.join("orbit-lt", "orbit-lt-1-session");

    // Replacement lieutenant starts reporting to `alpha-capt` and opens a request there.
    home.ok_as(
        Some(OPENING),
        &[
            "roster",
            "add",
            "orbit-lt-2",
            "--rank",
            "lieutenant",
            "--workspace",
            "orbit",
            "--reports-to",
            "alpha-capt",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    home.join("orbit-lt-2", "orbit-lt-2-session");
    let cross_req = home.ok_as(
        Some("orbit-lt-2-session"),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "task-cross-company",
            "--ask",
            "Cross-company pre-handoff request?",
            "--option",
            "a: Keep",
            "--option",
            "b: Move",
            "--recommend",
            "a",
            "--blocking",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    let cross_req_id = cross_req["id"].as_str().unwrap().to_owned();
    assert_eq!(cross_req["holder"], "alpha-capt", "{cross_req}");

    // Hand off `orbit` (under `beta`) to `orbit-lt-2`.
    let rev = home.show("g-23")["revision"].as_u64().unwrap().to_string();
    home.ok_as(
        Some(OPENING),
        &[
            "unit",
            "handoff",
            "orbit",
            "--to",
            "orbit-lt-2",
            "--revision",
            &rev,
            "--reason",
            "move replacement into beta platoon",
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );

    // Open request moved atomically from `alpha-capt` to `beta-capt`, `alpha-capt`'s mail
    // was acknowledged, and `beta-capt` can act on it.
    let rerouted = home.ok_as(
        Some(OPENING),
        &[
            "request",
            "show",
            &cross_req_id,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(rerouted["holder"], "beta-capt", "{rerouted}");
    let alpha_inbox = home.ok_as(
        Some("alpha-capt-session"),
        &["mail", "inbox", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        !alpha_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg["body"].as_str().unwrap_or("").contains(&cross_req_id)),
        "{alpha_inbox}"
    );
    let beta_inbox = home.ok_as(
        Some("beta-capt-session"),
        &["mail", "inbox", "--group", "g-23", "--json"],
        b"",
    );
    assert!(
        beta_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|msg| msg["body"].as_str().unwrap_or("").contains(&cross_req_id)),
        "{beta_inbox}"
    );
    let passed = home.ok_as(
        Some("beta-capt-session"),
        &[
            "request",
            "pass",
            &cross_req_id,
            "--group",
            "g-23",
            "--json",
        ],
        b"",
    );
    assert_eq!(passed["holder"], "0-colonel", "{passed}");
}
