//! Host pickup, launches, replacements and handoffs.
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

use formation_store::contract::{BeginSeatStart, ConfirmSeatStart, SeatStartState};
use formation_store::{GroupId, HomeStore, SessionId};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;

use group::{Home, OPENING, ORDER, edited, seat_json, staffed_plan, stored_start, stored_starts};

fn pickup<'a>(report: &'a Value, seat: &str) -> &'a Value {
    report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["seat"] == seat)
        .unwrap_or_else(|| panic!("{seat} missing from {report}"))
}

#[test]
fn manual_pickup_commands_join_hyphenated_identifiers() {
    for (group_id, unit, seat) in [
        ("-shift", "orbit", "orbit-lt"),
        ("g-23", "-orbit", "-orbit-lt"),
        ("-shift", "-orbit", "-orbit-lt"),
    ] {
        let home = Home::new();
        let plan = edited(|plan| plan["units"][1]["id"] = json!(unit));
        let id = format!("--scribe-id={group_id}");
        home.ok(
            &["group", "add", "--attempt", "opening-1", &id, "--json"],
            &plan,
        );
        let group = format!("--group={group_id}");
        home.ok_as(
            Some(OPENING),
            &["mail", "join", &group, "--json", "--", "0-colonel"],
            b"",
        );
        let seat_arg = format!("--seat={seat}");
        for (session, replacement) in [("manual-first", false), ("manual-next", true)] {
            let mut args = vec!["group", "start", &seat_arg, "--json"];
            if replacement {
                args.extend(["--replace", "--generation", "1"]);
            }
            args.extend(["--", group_id]);
            let report = home.ok_as(Some(OPENING), &args, b"");
            let entry = pickup(&report, seat);
            assert_eq!(entry["outcome"], "manual", "{entry}");
            let action = entry["action"].as_str().unwrap();
            let command = action.split_once(": ").unwrap().1;
            let mut words = command.split_whitespace();
            assert_eq!(words.next(), Some("formation"));
            let args: Vec<_> = words.collect();
            let output = home.run_as(Some(session), &args, b"");
            assert!(output.status.success(), "{command}: {output:?}");
            let store = HomeStore::open(&home.path()).unwrap();
            let snapshot = store.read().unwrap();
            let stored_group = snapshot
                .group(&GroupId::try_new(group_id).unwrap())
                .unwrap();
            let joined = stored_group.seats().get(seat).unwrap().unwrap();
            assert_eq!(
                joined.session_id,
                Some(SessionId::try_new(session).unwrap())
            );
            assert_eq!(joined.generation, if replacement { 2 } else { 1 });
        }
    }
}

#[test]
fn an_interrupted_launch_retries_only_the_missing_start_across_eight_agent_seats() {
    let home = Home::new();
    home.open_staffed();
    // The scribe launch reaches the host, which starts its session, and then Formation dies
    // before it can record the reply.
    home.steer("scribe-lt.kill", "");
    let out = home.run(&["group", "start", "g-23", "--json"], b"");
    assert!(!out.status.success(), "{out:?}");

    let starts = stored_starts(&home.path());
    for seat in &ORDER[..6] {
        assert_eq!(
            stored_start(&starts, seat).state,
            SeatStartState::Online,
            "{seat}"
        );
    }
    let interrupted = stored_start(&starts, "scribe-lt");
    assert_eq!(interrupted.state, SeatStartState::Starting);
    assert!(interrupted.token.is_some());
    assert_eq!(interrupted.session_id, None);
    assert_eq!(
        stored_start(&starts, "canon-lt").state,
        SeatStartState::Planned
    );
    // The uncertain start holds the seat against a join from an unverified session.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "scribe-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // The retry reconciles the uncertain start by its token and launches only the missing seat.
    let retried = home.start();
    assert_eq!(pickup(&retried, "scribe-lt")["outcome"], "reconciled");
    assert_eq!(
        pickup(&retried, "scribe-lt")["session_id"],
        "codex-scribe-lt-1"
    );
    assert_eq!(pickup(&retried, "canon-lt")["outcome"], "launched");
    for seat in &ORDER[..6] {
        assert_eq!(pickup(&retried, seat)["outcome"], "online", "{seat}");
    }
    assert_eq!(retried["agent_seats"], 8);
    assert_eq!(retried["online"], 8);
    assert_eq!(retried["pending_manual"], 0);
    assert_eq!(retried["failed"], 0);
    let colonel = pickup(&retried, "0-colonel");
    assert_eq!(colonel["session_id"], OPENING);
    assert_eq!(colonel["host_provider"], "claude");
    assert_eq!(colonel["host_model"], "opus");
    assert_eq!(colonel["host_effort"], "high");
    assert_eq!(pickup(&retried, "scribe-lt")["host_model"], "sol");
    assert_eq!(pickup(&retried, "scribe-lt")["host_effort"], "medium");
    let launched: Vec<String> = home
        .ledger()
        .into_iter()
        .filter(|line| line.starts_with("start|"))
        .collect();
    assert_eq!(launched.len(), 7, "{launched:#?}");
    for seat in &ORDER[1..] {
        assert_eq!(home.requests("start", seat).len(), 1, "{seat}");
    }
    assert!(home.requests("start", "0-colonel").is_empty());
    let sessions: std::collections::BTreeSet<String> = retried["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["session_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(sessions.len(), 8);

    // A further run changes nothing and starts nobody; staffing shows eight online seats.
    let again = home.start();
    assert_eq!(again["online"], 8);
    assert_eq!(
        home.ledger()
            .iter()
            .filter(|line| line.starts_with("start|"))
            .count(),
        7
    );
    let staffing = home.open("opening-1", &staffed_plan());
    assert_eq!(staffing["agent_seats"], 8);
    assert_eq!(staffing["pending_starts"], 0);
    for seat in ORDER {
        assert_eq!(seat_json(&staffing, seat)["start"], "online", "{seat}");
    }
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn unrecognized_status_replies_leave_an_uncertain_start_untouched_until_an_explicit_negative() {
    let home = Home::new();
    home.open_staffed();
    // The first launch exits non-zero before any session exists, leaving a starting token
    // whose outcome is unknown.
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&failed, "orbit-lt");
    assert_eq!(entry["outcome"], "uncertain", "{entry}");
    assert_eq!(entry["start"], "starting", "{entry}");
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // Only the explicit {"session_id":null} negative proves no session started. An empty
    // or otherwise unrecognized status object must not authorize a second start: the seat
    // stays uncertain and keeps its token.
    for reply in ["{}", r#"{"unrelated":true}"#, r#"{"provider":"codex"}"#] {
        home.steer("orbit-lt.status-reply", reply);
        let retried = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retried, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{reply}: {entry}");
        assert_eq!(entry["start"], "starting", "{reply}: {entry}");
        assert_eq!(
            stored_start(&stored_starts(&home.path()), "orbit-lt")
                .token
                .as_deref(),
            Some(token.as_str()),
            "{reply}"
        );
        assert_eq!(home.requests("start", "orbit-lt").len(), 1, "{reply}");
    }
    assert_eq!(home.requests("status", "orbit-lt").len(), 3);

    // With the explicit negative restored, the retry supersedes the token and relaunches.
    home.unsteer("orbit-lt.status-reply");
    let relaunched = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&relaunched, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(home.requests("start", "orbit-lt").len(), 2);
    assert_ne!(
        stored_start(&stored_starts(&home.path()), "orbit-lt")
            .token
            .as_deref(),
        Some(token.as_str())
    );
}

#[test]
fn missing_adapter_keeps_uncertain_start_visible_while_planned_seat_stays_manual() {
    let home = Home::new();
    home.open_staffed();
    let codex_bin = home.root.bin().join("formation-host-codex");
    let saved_codex = std::fs::read(&codex_bin).unwrap();
    let restore_codex = || {
        std::fs::write(&codex_bin, &saved_codex).unwrap();
        std::fs::set_permissions(&codex_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    };

    // 1. A genuinely planned seat with no adapter stays manual with a usable join action.
    std::fs::remove_file(&codex_bin).unwrap();
    let manual = home.start_as(None, &["--seat", "orbit-sgt-1"]);
    let planned = pickup(&manual, "orbit-sgt-1");
    assert_eq!(planned["outcome"], "manual", "{planned}");
    assert_eq!(planned["start"], "planned", "{planned}");
    assert_eq!(manual["pending_manual"], 1);
    assert_eq!(manual["uncertain"], 0);
    let join_action = planned["action"].as_str().unwrap();
    assert!(
        join_action.contains("formation mail join orbit-sgt-1 --group g-23"),
        "{join_action}"
    );
    let joined = home.ok_as(
        Some("manual-orbit-sgt"),
        &["mail", "join", "orbit-sgt-1", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(joined["generation"], 1);

    // 2. An interrupted launch whose adapter disappears stays uncertain, keeps its pending
    // token, names the reconciliation command (not mail join), and reconciles once restored.
    restore_codex();
    home.steer("scribe-lt.kill", "");
    let out = home.run(
        &["group", "start", "g-23", "--seat", "scribe-lt", "--json"],
        b"",
    );
    assert!(!out.status.success(), "{out:?}");
    let pending_token = stored_start(&stored_starts(&home.path()), "scribe-lt")
        .token
        .clone()
        .unwrap();
    std::fs::remove_file(&codex_bin).unwrap();

    let missing = home.start_as(None, &["--seat", "scribe-lt"]);
    let uncertain = pickup(&missing, "scribe-lt");
    assert_eq!(uncertain["outcome"], "uncertain", "{uncertain}");
    assert_eq!(uncertain["start"], "starting", "{uncertain}");
    assert_eq!(uncertain["reason"], "host_adapter_missing", "{uncertain}");
    assert_eq!(missing["uncertain"], 1);
    assert_eq!(missing["pending_manual"], 0);
    let action = uncertain["action"].as_str().unwrap();
    assert!(action.contains("formation-host-codex"), "{action}");
    assert!(
        action.contains("formation group start g-23 --seat scribe-lt"),
        "{action}"
    );
    assert!(!action.contains("mail join"), "{action}");
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "scribe-lt")
            .token
            .as_deref(),
        Some(pending_token.as_str())
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "scribe-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    restore_codex();
    let reconciled = home.start_as(None, &["--seat", "scribe-lt"]);
    let entry = pickup(&reconciled, "scribe-lt");
    assert_eq!(entry["outcome"], "reconciled", "{entry}");
    assert_eq!(entry["session_id"], "codex-scribe-lt-1");
    assert_eq!(home.requests("start", "scribe-lt").len(), 1);

    // 3. After an uncertain replacement of a bound seat, removing the adapter keeps both
    // pickup (previously `joined`) and `--replace` (previously `manual`) explicitly uncertain
    // with the pending token intact.
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&started, "orbit-lt")["outcome"], "launched");
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&failed, "orbit-lt")["outcome"], "uncertain");
    let replace_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    std::fs::remove_file(&codex_bin).unwrap();

    for (extra, expected_cmd) in [
        (
            vec!["--seat", "orbit-lt"],
            "formation group start g-23 --seat orbit-lt",
        ),
        (
            vec!["--seat", "orbit-lt", "--replace", "--generation", "1"],
            "formation group start g-23 --seat orbit-lt --replace \
             --generation 1",
        ),
    ] {
        let retry = home.start_as(None, &extra);
        let entry = pickup(&retry, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{extra:?}: {entry}");
        assert_eq!(entry["start"], "starting", "{extra:?}: {entry}");
        assert_eq!(
            entry["reason"], "host_adapter_missing",
            "{extra:?}: {entry}"
        );
        assert_eq!(retry["uncertain"], 1, "{extra:?}");
        assert_eq!(retry["pending_manual"], 0, "{extra:?}");
        let action = entry["action"].as_str().unwrap();
        assert!(action.contains("formation-host-codex"), "{action}");
        assert!(action.contains(expected_cmd), "{action}");
        assert!(!action.contains("mail join"), "{action}");
        assert_eq!(
            stored_start(&stored_starts(&home.path()), "orbit-lt")
                .token
                .as_deref(),
            Some(replace_token.as_str()),
            "{extra:?}"
        );
    }
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    restore_codex();
    let before = home.ledger().len();
    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let entry = pickup(&replaced, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["generation"], 2);
    assert_eq!(entry["replaced_session"], "codex-orbit-lt-1");
    let ledger = home.ledger();
    let ops: Vec<&str> = ledger[before..]
        .iter()
        .map(|line| line.split('|').next().unwrap())
        .filter(|op| matches!(*op, "status" | "start"))
        .collect();
    assert_eq!(ops, ["status", "start"]);
}

#[test]
fn wrong_providers_unavailable_models_and_unverified_sessions_never_claim_an_online_seat() {
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"claude-orbit","provider":"claude","model":"sol","effort":"high"}"#,
    );
    home.steer(
        "formation-lt.reply",
        r#"{"refused":"model_unavailable","message":"opus is not enabled"}"#,
    );
    home.steer(
        "scribe-lt.reply",
        r#"{"session_id":"codex-scribe","provider":"codex","model":"terra","effort":"medium"}"#,
    );
    home.steer(
        "canon-lt.reply",
        r#"{"session_id":"not a session id","provider":"claude","model":"sonnet"}"#,
    );
    home.steer(
        "orbit-sgt-1.reply",
        &format!(r#"{{"session_id":"{OPENING}","provider":"codex"}}"#),
    );
    home.steer("0-maj-architecture.fail", "");

    let report = home.start();
    for (seat, reason) in [
        ("orbit-lt", "provider_mismatch"),
        ("formation-lt", "model_unavailable"),
        ("scribe-lt", "model_mismatch"),
        ("canon-lt", "unverified_session"),
        ("orbit-sgt-1", "session_conflict"),
    ] {
        let entry = pickup(&report, seat);
        assert_eq!(entry["outcome"], "failed", "{seat}: {entry}");
        assert_eq!(entry["start"], "failed", "{seat}");
        assert_eq!(entry["reason"], reason, "{seat}");
        assert_eq!(entry["session_id"], Value::Null, "{seat}");
        assert!(entry["action"].as_str().unwrap().contains(seat), "{seat}");
    }
    for seat in ["orbit-lt", "formation-lt", "scribe-lt"] {
        let action = pickup(&report, seat)["action"].as_str().unwrap().to_owned();
        assert!(action.contains("never substitutes"), "{seat}: {action}");
    }
    let uncertain = pickup(&report, "0-maj-architecture");
    assert_eq!(uncertain["outcome"], "uncertain");
    assert_eq!(uncertain["start"], "starting");
    assert_eq!(report["online"], 2);
    assert_eq!(report["failed"], 5);
    assert_eq!(report["uncertain"], 1);
    // The colonel keeps its own seat although a host named its session for another one.
    assert_eq!(pickup(&report, "0-colonel")["session_id"], OPENING);
    // Formation asked only for the planned models, and no failed seat holds a session.
    for line in home.requests("start", "formation-lt") {
        assert!(line.contains("|model=opus|"), "{line}");
    }
    let store = HomeStore::open(&home.path()).unwrap();
    let snapshot = store.read().unwrap();
    let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
    for seat in [
        "orbit-lt",
        "formation-lt",
        "scribe-lt",
        "canon-lt",
        "orbit-sgt-1",
    ] {
        assert_eq!(group.seats().get(seat).unwrap(), None, "{seat}");
    }
    drop(group);
    drop(snapshot);

    // An unverified session can join a failed seat by hand, but the host does not recognize it,
    // so it never becomes the online occupant.
    home.join("orbit-lt", "intruder");
    let rechecked = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&rechecked, "orbit-lt");
    assert_eq!(entry["outcome"], "failed");
    assert_eq!(entry["reason"], "unverified_session");
    assert_eq!(entry["session_id"], Value::Null);
    assert_eq!(
        seat_json(&home.open("opening-1", &staffed_plan()), "orbit-lt")["start"],
        "joined"
    );

    // With the host fixed, a retry reconciles the uncertain major by its token before
    // relaunching it, and starts only the seats that failed.
    for name in [
        "orbit-lt.reply",
        "formation-lt.reply",
        "scribe-lt.reply",
        "canon-lt.reply",
        "orbit-sgt-1.reply",
    ] {
        home.unsteer(name);
    }
    let before = home.ledger().len();
    let fixed = home.start_as(None, &["--seat", "0-maj-architecture"]);
    assert_eq!(pickup(&fixed, "0-maj-architecture")["outcome"], "launched");
    let tail: Vec<&str> = home.ledger()[before..]
        .iter()
        .map(|line| line.split('|').next().unwrap())
        .map(|op| match op {
            "status" => "status",
            "start" => "start",
            _ => "other",
        })
        .collect::<Vec<_>>()
        .into_iter()
        .filter(|op| *op != "other")
        .collect();
    assert_eq!(tail, ["status", "start"]);
    let healed = home.start();
    assert_eq!(healed["online"], 7);
    // The hand-joined intruder still holds orbit-lt; only a handoff replaces it.
    assert_eq!(pickup(&healed, "orbit-lt")["outcome"], "failed");
    for seat in ["formation-lt", "scribe-lt", "canon-lt", "orbit-sgt-1"] {
        let entry = pickup(&healed, seat);
        assert_eq!(entry["outcome"], "launched", "{seat}: {entry}");
        assert_eq!(
            entry["host_model"],
            pickup(&healed, seat)["model"],
            "{seat}"
        );
    }
}

#[test]
fn an_authenticated_handoff_replaces_the_colonel_and_fences_stale_writers_launches_and_hooks() {
    let home = Home::new();
    home.open_staffed();
    home.steer("codex.rename-unsupported", "");
    home.steer("0-maj-architecture.headless", "");
    let opened = home.start();
    assert_eq!(opened["online"], 8);
    // Each codex seat's unavailable rename is reported once; the headless major needs no title.
    let notices = opened["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 3, "{notices:?}");
    for seat in ["orbit-lt", "orbit-sgt-1", "scribe-lt"] {
        assert_eq!(
            pickup(&opened, seat)["title_state"],
            "unavailable",
            "{seat}"
        );
        assert!(
            notices
                .iter()
                .any(|notice| notice.as_str().unwrap().contains(seat))
        );
    }
    let major = pickup(&opened, "0-maj-architecture");
    assert_eq!(major["headless"], true);
    assert_eq!(major["title"], Value::Null);
    assert!(home.requests("rename", "0-maj-architecture").is_empty());
    let colonel = pickup(&opened, "0-colonel");
    assert_eq!(colonel["title_state"], "renamed");
    assert_eq!(colonel["title"], "[g-23] 0-colonel: hq");

    // A refreshed brief title keeps exactly one group prefix, and no notice repeats.
    home.ok(
        &[
            "roster",
            "update",
            "0-colonel",
            "--group",
            "g-23",
            "--title",
            "[g-23] [g-23] 0-colonel: orbit, formation, scribe, canon",
            "--json",
        ],
        b"",
    );
    let refreshed = home.start();
    assert_eq!(refreshed["notices"], json!([]));
    let title = "[g-23] 0-colonel: orbit, formation, scribe, canon";
    assert_eq!(pickup(&refreshed, "0-colonel")["title"], title);
    assert_eq!(home.requests("rename", "orbit-lt").len(), 1);
    let renames = home.requests("rename", "0-colonel");
    assert_eq!(renames.len(), 2);
    assert!(
        renames[1].ends_with(&format!("|title={title}")),
        "{renames:?}"
    );

    // Only the seat's own session, the colonel or the general hands a seat off.
    home.refused_as(
        Some("codex-orbit-lt-1"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "1",
        ],
        b"",
        "handoff_unauthorized",
    );
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "2",
        ],
        b"",
        "stale_seat_generation",
    );
    let replaced = home.start_as(
        Some(OPENING),
        &["--seat", "0-colonel", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "0-colonel");
    assert_eq!(successor["outcome"], "launched");
    assert_eq!(successor["session_id"], "claude-0-colonel-1");
    assert_eq!(successor["replaced_session"], OPENING);
    assert_eq!(successor["generation"], 2);
    assert_eq!(successor["title"], title);
    assert_eq!(home.requests("rename", "0-colonel").len(), 3);

    // The replaced session can no longer write, deliver or take the seat back.
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "1",
            "--title",
            "stale",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    let out = home.run_as(
        Some(OPENING),
        &[
            "mail", "send", "orbit-lt", "--id", "stale-1", "--body", "hi", "--json",
        ],
        b"",
    );
    assert!(!out.status.success(), "{out:?}");
    home.refused_as(
        Some(OPENING),
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.ok_as(
        Some("codex-orbit-lt-1"),
        &[
            "mail",
            "send",
            "0-colonel",
            "--id",
            "after-1",
            "--body",
            "status?",
            "--json",
        ],
        b"",
    );
    assert!(!home.hook_delivers(OPENING));
    assert!(home.hook_delivers("claude-0-colonel-1"));

    // The seat and its history remain.
    let store = HomeStore::open(&home.path()).unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&GroupId::try_new("g-23").unwrap()).unwrap();
        let history = group.seats().history("0-colonel").unwrap();
        let occupants: Vec<Option<&str>> = history
            .iter()
            .map(|entry| entry.session_id.as_ref().map(SessionId::as_str))
            .collect();
        assert_eq!(occupants, [Some(OPENING), Some("claude-0-colonel-1")]);
        assert!(
            group
                .roster()
                .seats()
                .unwrap()
                .iter()
                .any(|seat| seat.name == "0-colonel")
        );
    }
    // A lieutenant handoff by the general keeps the same worktree. Its first launch fails before
    // any session exists; the retry reconciles that start by its token and relaunches.
    home.steer("orbit-lt.fail", "");
    let failed = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&failed, "orbit-lt")["outcome"], "uncertain");
    let stale_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    // The next launch reaches the host, which starts a session, and then Formation dies.
    home.steer("orbit-lt.kill", "");
    let replace = [
        "group",
        "start",
        "g-23",
        "--seat",
        "orbit-lt",
        "--replace",
        "--generation",
        "1",
    ];
    let out = home.run(&replace, b"");
    assert!(!out.status.success(), "{out:?}");
    // Repeating the handoff reconciles the interrupted launch instead of starting another.
    let lieutenant = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let entry = pickup(&lieutenant, "orbit-lt");
    assert_eq!(entry["outcome"], "reconciled");
    assert_eq!(entry["session_id"], "codex-orbit-lt-3");
    assert_eq!(entry["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(entry["generation"], 2);
    let launches = home.requests("start", "orbit-lt");
    assert_eq!(launches.len(), 3, "{launches:#?}");
    for line in launches {
        assert!(line.contains("|workspace=orbit|"), "{line}");
    }
    // A late reply to the superseded first launch cannot take the seat from the successor.
    let id = GroupId::try_new("g-23").unwrap();
    let late = SessionId::try_new("codex-orbit-lt-9").unwrap();
    let error = store
        .write_group(&id, |tx| {
            tx.confirm_start(&ConfirmSeatStart {
                seat: "orbit-lt",
                token: &stale_token,
                session: &late,
                provider: "codex",
                model: Some("sol"),
                effort: Some("high"),
                headless: false,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(error.code(), "stale_seat_start");
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        let holder = seat.session_id.as_ref().map(SessionId::as_str);
        assert_eq!(holder, Some("codex-orbit-lt-3"));
        assert_eq!(seat.generation, 2);
    }
    home.refused_as(
        Some("codex-orbit-lt-1"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    assert!(!home.hook_delivers("codex-orbit-lt-1"));
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn a_title_changed_during_its_rename_stays_pending_until_a_later_rename_acknowledges_it() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    // The rename hook edits the live title while the rename request is in flight; the host
    // then acknowledges that request, which carried the previous title.
    let rename_hook = format!(
        "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --title '[g-23] orbit-lt: renamed' --json >/dev/null\n"
    );
    home.steer("orbit-lt.rename-hook", &rename_hook);
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&started, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["title_state"], "renamed", "{entry}");
    let renames = home.requests("rename", "orbit-lt");
    assert_eq!(renames.len(), 1, "{renames:?}");
    let sent = renames[0].rsplit("|title=").next().unwrap();
    assert_ne!(sent, "[g-23] orbit-lt: renamed", "{renames:?}");
    // The acknowledgement records the title actually sent, not the later live title.
    assert_eq!(entry["title"], sent, "{entry}");

    // The next run still owes the current title a rename; the run after that owes none.
    let refreshed = home.start_as(None, &["--seat", "orbit-lt"]);
    let refreshed_entry = pickup(&refreshed, "orbit-lt");
    assert_eq!(refreshed_entry["outcome"], "online", "{refreshed_entry}");
    assert_eq!(
        refreshed_entry["title"], "[g-23] orbit-lt: renamed",
        "{refreshed_entry}"
    );
    let renames = home.requests("rename", "orbit-lt");
    assert_eq!(renames.len(), 2, "{renames:?}");
    assert!(
        renames[1].ends_with("|title=[g-23] orbit-lt: renamed"),
        "{renames:?}"
    );
    home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(home.requests("rename", "orbit-lt").len(), 2);
    // An unsupported reply instead owes the user the current title, exactly once.
    let home = Home::new();
    home.open_staffed();
    home.steer("orbit-lt.rename-hook", &rename_hook);
    home.steer("codex.rename-unsupported", "");
    let unsupported = home.start_as(None, &["--seat", "orbit-lt"]);
    let notices = unsupported["notices"].as_array().unwrap();
    assert_eq!(notices.len(), 1);
    assert!(
        notices[0]
            .as_str()
            .unwrap()
            .contains("[g-23] orbit-lt: renamed"),
        "{notices:?}"
    );
    let retry = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(retry["notices"], json!([]));
}

#[test]
fn pickup_and_replacement_read_identity_and_generation_from_the_database_not_from_paths() {
    let home = Home::new();
    home.open_staffed();
    home.start();
    home.assert_no_pointer_or_lock_files();
    // Decoy seat folders and a session pointer name an intruder as the colonel.
    let seats = home
        .path()
        .join("groups")
        .join("g-23")
        .join("seats")
        .join("0-colonel");
    std::fs::create_dir_all(&seats).unwrap();
    std::fs::write(seats.join("session"), "intruder\n").unwrap();
    std::fs::write(seats.join("generation"), "7\n").unwrap();
    let pointers = home.path().join("sessions");
    std::fs::create_dir_all(&pointers).unwrap();
    std::fs::set_permissions(&pointers, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(pointers.join("intruder"), "g-23\n").unwrap();
    std::fs::set_permissions(
        pointers.join("intruder"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();

    home.refused_as(
        Some("intruder"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-colonel",
            "--replace",
            "--generation",
            "7",
        ],
        b"",
        "unauthorized_session",
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "0-colonel", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    let report = home.start_as(Some(OPENING), &["--seat", "0-colonel"]);
    assert_eq!(pickup(&report, "0-colonel")["outcome"], "online");
    assert_eq!(pickup(&report, "0-colonel")["generation"], 1);
    // With the decoys removed the replacement still needs nothing on disk.
    std::fs::remove_dir_all(home.path().join("groups")).unwrap();
    std::fs::remove_dir_all(&pointers).unwrap();
    let replaced = home.start_as(
        Some(OPENING),
        &["--seat", "0-colonel", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&replaced, "0-colonel")["generation"], 2);
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn case_distinct_start_locks_remain_independent_after_filesystem_case_folding() {
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let group = GroupId::try_new("g-23").unwrap();
    let other = GroupId::try_new("G-23").unwrap();
    store
        .hold_seat_start(&group, "orbit-lt", || {
            store.hold_seat_start(&other, "orbit-lt", || Ok(()))?;
            store.hold_seat_start(&group, "Orbit-lt", || Ok(()))?;
            let overlap = home.start_as(None, &["--seat", "orbit-lt"]);
            assert_eq!(pickup(&overlap, "orbit-lt")["reason"], "start_in_flight");
            Ok(())
        })
        .unwrap();
    // Check folded names on case-sensitive CI too.
    let starts = home.path().join("starts");
    let mut paths = std::collections::BTreeSet::new();
    for group in std::fs::read_dir(starts).unwrap() {
        for seat in std::fs::read_dir(group.unwrap().path()).unwrap() {
            paths.insert(seat.unwrap().path().to_string_lossy().to_ascii_lowercase());
        }
    }
    assert_eq!(paths.len(), 3, "{paths:?}");
}

#[test]
fn overlapping_runs_send_one_launch_per_seat_and_keep_the_in_flight_token() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    // While the first run's launch of orbit-lt is in flight, other runs pick up and replace the
    // same seat and pick up another one.
    let out = home.root.path();
    for (phase, generation, pickup_file, replace_file) in [
        ("hook", 0, "pickup", "replace"),
        ("rename-hook", 1, "online", "handoff"),
    ] {
        let mut hook = String::from(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n",
        );
        let replacement = format!("--seat orbit-lt --replace --generation {generation}");
        let mut requests = vec![
            (pickup_file, "--seat orbit-lt"),
            (replace_file, replacement.as_str()),
        ];
        if phase == "hook" {
            requests.push(("other", "--seat formation-lt"));
        }
        for (name, args) in requests {
            hook.push_str(&format!(
                "'{bin}' group start g-23 {args} --json > '{}/{name}.json'\n",
                out.display()
            ));
        }
        home.steer(&format!("orbit-lt.{phase}"), &hook);
    }
    let first = home.start_as(None, &["--seat", "orbit-lt"]);
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(out.join(name)).unwrap()).unwrap()
    };
    for (name, overlapping) in [
        ("pickup.json", read("pickup.json")),
        ("replace.json", read("replace.json")),
    ] {
        let entry = pickup(&overlapping, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{name}: {entry}");
        assert_eq!(entry["start"], "starting", "{name}: {entry}");
        assert_eq!(entry["reason"], "start_in_flight", "{name}: {entry}");
        let action = entry["action"].as_str().unwrap();
        assert!(action.contains("orbit-lt.lock"), "{name}: {action}");
        assert!(
            action.contains("group start g-23 --seat orbit-lt"),
            "{name}: {action}"
        );
        assert_eq!(overlapping["uncertain"], 1, "{name}");
    }
    assert_eq!(
        pickup(&read("other.json"), "formation-lt")["outcome"],
        "launched"
    );
    // Rename runs after binding, while the original start lock is still held.
    let online = read("online.json");
    let ordinary = pickup(&online, "orbit-lt");
    assert_eq!(ordinary["outcome"], "online");
    assert!(ordinary["reason"].is_null() && ordinary["action"].is_null());
    let handoff = read("handoff.json");
    let replacement = pickup(&handoff, "orbit-lt");
    assert_eq!(replacement["outcome"], "uncertain");
    assert_eq!(replacement["reason"], "start_in_flight");
    let advice = replacement["action"].as_str().unwrap();
    assert!(
        advice.contains("recheck the occupant generation"),
        "{advice}"
    );
    assert!(
        advice.contains("--seat orbit-lt --replace --generation <n>"),
        "{advice}"
    );
    // The first run's request kept its token, so its reply bound the seat.
    let entry = pickup(&first, "orbit-lt");
    assert_eq!(entry["outcome"], "launched", "{entry}");
    assert_eq!(entry["session_id"], "codex-orbit-lt-1");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();
    assert!(home.fake_dir().join("sessions").join(token).is_file());
    let again = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&again, "orbit-lt")["outcome"], "online");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // At the store, a new request supersedes an uncertain start only by naming its token.
    home.steer("scribe-lt.fail", "");
    let failed = home.start_as(None, &["--seat", "scribe-lt"]);
    assert_eq!(pickup(&failed, "scribe-lt")["start"], "starting");
    let pending = stored_start(&stored_starts(&home.path()), "scribe-lt")
        .token
        .clone()
        .unwrap();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let begin = |supersedes: Option<&str>| {
        store.write_group(&id, |tx| {
            tx.begin_start(&BeginSeatStart {
                seat: "scribe-lt",
                token: "overlapping",
                expected_generation: 0,
                replace: false,
                supersedes,
                at: 0,
            })
        })
    };
    for supersedes in [None, Some("another")] {
        let error = begin(supersedes).unwrap_err();
        assert_eq!(error.code(), "stale_seat_start", "{supersedes:?}");
    }
    let stored = stored_start(&stored_starts(&home.path()), "scribe-lt").clone();
    assert_eq!(stored.token.as_deref(), Some(pending.as_str()));
    let superseded = begin(Some(&pending)).unwrap();
    assert_eq!(superseded.token.as_deref(), Some("overlapping"));
    home.assert_no_pointer_or_lock_files();
}

#[test]
fn overlapping_assignment_changes_fence_host_confirmations_without_blocking_unrelated_edits() {
    let bin = env!("CARGO_BIN_EXE_formation");

    // Helper: write a shell hook that runs inside the fake adapter's in-flight `start` request.
    let write_hook = |home: &Home, seat: &str, script: String| {
        home.steer(&format!("{seat}.hook"), &script);
    };

    // 1. Overlapping provider-only plan apply (`codex -> claude`) must not bind the Codex reply.
    let home = Home::new();
    home.open_staffed();
    let claude_plan = home.root.path().join("orbit-claude.json");
    std::fs::write(
        &claude_plan,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[1]["provider"] = json!("claude");
            units[1]["model"] = json!("sonnet");
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n",
            claude_plan.display()
        ),
    );
    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&report, "orbit-lt");
    assert_eq!(entry["outcome"], "failed", "{entry}");
    assert_eq!(entry["start"], "failed", "{entry}");
    assert_eq!(entry["reason"], "assignment_changed", "{entry}");
    assert_eq!(entry["session_id"], Value::Null, "{entry}");
    assert_eq!(entry["host_provider"], Value::Null, "{entry}");
    let shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(shown["provider"], "claude");
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Failed);
        assert_eq!(start.session_id, None);
        assert_eq!(start.host_provider, None);
    }
    // Follow-up pickup starts the new provider cleanly instead of staying stuck.
    let healed = home.start_as(None, &["--seat", "orbit-lt"]);
    let healed_entry = pickup(&healed, "orbit-lt");
    assert_eq!(healed_entry["outcome"], "launched", "{healed_entry}");
    assert_eq!(healed_entry["host_provider"], "claude");
    assert_eq!(healed_entry["host_model"], "sonnet");

    // 2. Overlapping ABA provider change (`codex -> claude -> codex`) also fences the old reply.
    let home = Home::new();
    home.open_staffed();
    let plan_claude = home.root.path().join("aba-claude.json");
    let plan_codex = home.root.path().join("aba-codex.json");
    let make_plan = |provider: &str| {
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[1]["provider"] = json!(provider);
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        })
    };
    std::fs::write(&plan_claude, make_plan("claude")).unwrap();
    std::fs::write(&plan_codex, make_plan("codex")).unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n\
             '{bin}' group apply g-23 --revision 2 --confirm --json \
               < '{}' >/dev/null\n",
            plan_claude.display(),
            plan_codex.display()
        ),
    );
    let aba = home.start_as(None, &["--seat", "orbit-lt"]);
    let aba_entry = pickup(&aba, "orbit-lt");
    assert_eq!(aba_entry["outcome"], "failed", "{aba_entry}");
    assert_eq!(aba_entry["reason"], "assignment_changed", "{aba_entry}");
    assert_eq!(aba_entry["session_id"], Value::Null, "{aba_entry}");
    let aba_retry = home.start_as(None, &["--seat", "orbit-lt"]);
    let aba_retry_entry = pickup(&aba_retry, "orbit-lt");
    assert_eq!(aba_retry_entry["outcome"], "launched", "{aba_retry_entry}");
    assert_eq!(aba_retry_entry["host_provider"], "codex");

    // 3. Overlapping removal of an unbound seat during its start request cannot bind it.
    let home = Home::new();
    home.open_staffed();
    let without_squad = home.root.path().join("without-orbit-squad.json");
    std::fs::write(
        &without_squad,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units.remove(1);
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-sgt-1",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n",
            without_squad.display()
        ),
    );
    let removed = home.start_as(None, &["--seat", "orbit-sgt-1"]);
    let removed_entry = pickup(&removed, "orbit-sgt-1");
    assert_eq!(removed_entry["outcome"], "failed", "{removed_entry}");
    assert_eq!(
        removed_entry["reason"], "assignment_changed",
        "{removed_entry}"
    );
    assert_eq!(removed_entry["session_id"], Value::Null, "{removed_entry}");
    let store = HomeStore::open(&home.path()).unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-sgt-1").unwrap(), None);
        assert_eq!(
            stored_start(&group.seat_starts().unwrap(), "orbit-sgt-1").state,
            SeatStartState::Failed
        );
    }

    // 4. Unrelated overlapping edits (another seat changed, group title, own seat title) do not
    // invalidate the in-flight request.
    let home = Home::new();
    home.open_staffed();
    let unrelated_plan = home.root.path().join("scribe-changed.json");
    std::fs::write(
        &unrelated_plan,
        edited(|plan| {
            let units = plan["units"].as_array_mut().unwrap();
            units[0]["provider"] = json!("claude");
            units[0]["model"] = json!("opus");
            units[0]["effort"] = json!("high");
            for (index, model, effort) in [
                (1, "sol", "high"),
                (2, "opus", "high"),
                (3, "sol", "medium"),
                (4, "sonnet", "medium"),
            ] {
                units[index]["model"] = json!(model);
                units[index]["effort"] = json!(effort);
            }
            units[3]["provider"] = json!("claude");
            let advisor = &mut plan["advisors"][0];
            advisor["provider"] = json!("claude");
            advisor["model"] = json!("opus");
            advisor["effort"] = json!("high");
        }),
    )
    .unwrap();
    write_hook(
        &home,
        "orbit-lt",
        format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group apply g-23 --revision 1 --confirm --json \
               < '{}' >/dev/null\n\
             '{bin}' group update g-23 --revision 2 --title 'renamed' --json \
               >/dev/null\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --title '[g-23] orbit-lt: renamed' --json >/dev/null\n",
            unrelated_plan.display()
        ),
    );
    let unrelated = home.start_as(None, &["--seat", "orbit-lt"]);
    let ok_entry = pickup(&unrelated, "orbit-lt");
    assert_eq!(ok_entry["outcome"], "launched", "{ok_entry}");
    assert_eq!(ok_entry["host_provider"], "codex");
    assert_eq!(ok_entry["session_id"], "codex-orbit-lt-1");
}

#[test]
fn failed_host_handoff_keeps_verified_occupant_fenced_against_other_joins() {
    let home = Home::new();
    home.open_staffed();
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let online = pickup(&started, "orbit-lt");
    assert_eq!(online["outcome"], "launched", "{online}");
    assert_eq!(online["session_id"], "codex-orbit-lt-1");
    assert_eq!(online["generation"], 1);

    // The host refuses an authorized replacement, leaving the verified session bound.
    home.steer(
        "orbit-lt.reply",
        r#"{"refused":"capacity","message":"full"}"#,
    );
    let refused = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let failed = pickup(&refused, "orbit-lt");
    assert_eq!(failed["outcome"], "failed", "{failed}");
    assert_eq!(failed["start"], "failed", "{failed}");
    assert_eq!(failed["reason"], "capacity", "{failed}");
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Failed);
        assert_eq!(
            start.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(start.generation, Some(1));
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // Another session or an unbound join cannot take the seat outside replacement.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.refused_as(
        None,
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );
    home.ok_as(
        Some(OPENING),
        &[
            "mail",
            "send",
            "orbit-lt",
            "--id",
            "check-1",
            "--body",
            "still there?",
            "--json",
        ],
        b"",
    );
    assert!(home.hook_delivers("codex-orbit-lt-1"));
    assert!(!home.hook_delivers("intruder"));

    // The current verified occupant can still re-join idempotently without bumping generation.
    let rejoined = home.ok_as(
        Some("codex-orbit-lt-1"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(rejoined["generation"], 1);
    assert_eq!(rejoined["replaced_session"], Value::Null);
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // Actually unoccupied seats remain joinable, both planned and after a failed initial start.
    home.steer(
        "canon-lt.reply",
        r#"{"refused":"capacity","message":"full"}"#,
    );
    let canon_failed = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(pickup(&canon_failed, "canon-lt")["start"], "failed");
    assert_eq!(pickup(&canon_failed, "canon-lt")["session_id"], Value::Null);
    let canon_joined = home.ok_as(
        Some("manual-canon"),
        &["mail", "join", "canon-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(canon_joined["generation"], 1);
    let formation_joined = home.ok_as(
        Some("manual-formation"),
        &["mail", "join", "formation-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(formation_joined["generation"], 1);

    // An explicit authenticated manual handoff still releases the seat for a replacement join.
    std::fs::remove_file(home.root.bin().join("formation-host-codex")).unwrap();
    // Until then the refused handoff over the verified occupant is still reported as failed.
    let absent = home.start_as(None, &["--seat", "orbit-lt"]);
    let still_failed = pickup(&absent, "orbit-lt");
    assert_eq!(still_failed["outcome"], "failed", "{still_failed}");
    assert_eq!(still_failed["reason"], "capacity", "{still_failed}");
    let manual = home.start_as(
        Some(OPENING),
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let released = pickup(&manual, "orbit-lt");
    assert_eq!(released["outcome"], "manual", "{released}");
    assert_eq!(released["start"], "planned", "{released}");
    let replaced = home.ok_as(
        Some("manual-replacement"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(replaced["generation"], 2);
    assert_eq!(replaced["replaced_session"], "codex-orbit-lt-1");
    home.ok_as(
        Some(OPENING),
        &[
            "mail", "send", "orbit-lt", "--id", "check-2", "--body", "welcome", "--json",
        ],
        b"",
    );
    assert!(!home.hook_delivers("codex-orbit-lt-1"));
    assert!(home.hook_delivers("manual-replacement"));
}

#[test]
fn pickup_and_replacement_honor_effective_roster_assignment_and_refuse_unusable_edits() {
    let home = Home::new();
    home.open_staffed();

    // Edit model, effort and workspace on a planned seat and confirm via `roster show`.
    home.ok(
        &[
            "roster",
            "update",
            "orbit-lt",
            "--group",
            "g-23",
            "--model",
            "terra",
            "--effort",
            "low",
            "--workspace",
            "dashboard",
            "--json",
        ],
        b"",
    );
    let shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(shown["model"], "terra");
    assert_eq!(shown["effort"], "low");
    assert_eq!(shown["workspace"], "dashboard");
    assert_eq!(shown["workspaces"], json!(["dashboard"]));

    // Pickup honors the edited model, effort and workspace.
    let started = home.start_as(None, &["--seat", "orbit-lt"]);
    let launched = pickup(&started, "orbit-lt");
    assert_eq!(launched["outcome"], "launched", "{launched}");
    assert_eq!(launched["model"], "terra");
    assert_eq!(launched["effort"], "low");
    assert_eq!(launched["host_model"], "terra");
    assert_eq!(launched["host_effort"], "low");
    assert_eq!(launched["generation"], 1);
    let first_start = home.requests("start", "orbit-lt");
    assert_eq!(first_start.len(), 1, "{first_start:?}");
    assert!(
        first_start[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{first_start:?}"
    );

    // A reply matching only the stale opening plan model is refused.
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"codex-old","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let mismatched = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let mismatch = pickup(&mismatched, "orbit-lt");
    assert_eq!(mismatch["outcome"], "failed", "{mismatch}");
    assert_eq!(mismatch["reason"], "model_mismatch", "{mismatch}");
    let action = mismatch["action"].as_str().unwrap();
    assert!(action.contains("terra"), "{mismatch}");
    assert!(
        action.contains("roster update orbit-lt --group g-23 --model"),
        "{mismatch}"
    );
    home.unsteer("orbit-lt.reply");

    // A replacement must fail when its verified reply is still the current occupant.
    home.steer(
        "orbit-lt.reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"terra","effort":"low"}"#,
    );
    let unchanged = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let not_replaced = pickup(&unchanged, "orbit-lt");
    assert_eq!(not_replaced["outcome"], "failed", "{not_replaced}");
    assert_eq!(not_replaced["reason"], "replacement_not_distinct");
    assert_eq!(not_replaced["replaced_session"], Value::Null);
    assert!(
        not_replaced["action"]
            .as_str()
            .unwrap()
            .contains("distinct verified successor session"),
        "{not_replaced}"
    );
    let id = GroupId::try_new("g-23").unwrap();
    let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
    let unchanged_seat = snapshot
        .group(&id)
        .unwrap()
        .seats()
        .get("orbit-lt")
        .unwrap()
        .unwrap();
    assert_eq!(
        unchanged_seat.session_id.as_ref().map(SessionId::as_str),
        Some("codex-orbit-lt-1")
    );
    assert_eq!(unchanged_seat.generation, 1);
    home.unsteer("orbit-lt.reply");

    // Edit again with multiple workspaces and verify replacement honors the primary workspace.
    home.ok(
        &[
            "roster",
            "update",
            "orbit-lt",
            "--group",
            "g-23",
            "--model",
            "nebula",
            "--effort",
            "max",
            "--workspace",
            "canon",
            "--workspace",
            "dashboard",
            "--json",
        ],
        b"",
    );
    let replaced_shown = home.ok(
        &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(replaced_shown["model"], "nebula");
    assert_eq!(replaced_shown["effort"], "max");
    assert_eq!(replaced_shown["workspace"], "canon");
    assert_eq!(replaced_shown["workspaces"], json!(["canon", "dashboard"]));

    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "orbit-lt");
    assert_eq!(successor["outcome"], "launched", "{successor}");
    assert_eq!(successor["model"], "nebula");
    assert_eq!(successor["effort"], "max");
    assert_eq!(successor["host_model"], "nebula");
    assert_eq!(successor["host_effort"], "max");
    assert_eq!(successor["generation"], 2);
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    let orbit_starts = home.requests("start", "orbit-lt");
    assert_eq!(orbit_starts.len(), 4, "{orbit_starts:?}");
    assert!(
        orbit_starts[3].contains("|model=nebula|effort=max|workspace=canon|"),
        "{orbit_starts:?}"
    );

    // Clearing model, effort and workspace omits those flags and drops the old plan constraints.
    home.ok(
        &[
            "roster",
            "update",
            "scribe-lt",
            "--group",
            "g-23",
            "--clear-model",
            "--clear-effort",
            "--clear-workspace",
            "--json",
        ],
        b"",
    );
    let cleared_shown = home.ok(
        &["roster", "show", "scribe-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(cleared_shown["model"], Value::Null);
    assert_eq!(cleared_shown["effort"], Value::Null);
    assert_eq!(cleared_shown["workspace"], Value::Null);
    assert_eq!(cleared_shown["workspaces"], json!([]));

    let cleared = home.start_as(None, &["--seat", "scribe-lt"]);
    let cleared_entry = pickup(&cleared, "scribe-lt");
    assert_eq!(cleared_entry["outcome"], "launched", "{cleared_entry}");
    assert_eq!(cleared_entry["model"], Value::Null);
    assert_eq!(cleared_entry["effort"], Value::Null);
    let scribe_starts = home.requests("start", "scribe-lt");
    assert_eq!(scribe_starts.len(), 1, "{scribe_starts:?}");
    assert!(
        scribe_starts[0].contains("|model=|effort=|workspace=|"),
        "{scribe_starts:?}"
    );

    // Unusable roster assignments refuse before invoking the host adapter.
    let assert_refused_actionable = |args: &[&str], expected_fragment: &str| {
        let out = home.run(args, b"");
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        let err: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(err["code"], "invalid_seat_assignment", "{args:?}: {err}");
        let message = err["error"].as_str().unwrap();
        assert!(
            message.contains(expected_fragment),
            "{args:?}: expected {expected_fragment:?} in {message:?}"
        );
    };

    home.sql(
        "UPDATE group_roster_seat SET model = '   '
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "roster update formation-lt",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "UPDATE group_roster_seat SET model = 'opus', workspace = 'bad workspace'
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "workspace",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "UPDATE group_roster_seat SET workspace = 'formation', role = 'sergeant'
          WHERE group_id = 'g-23' AND name = 'formation-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "formation-lt", "--json"],
        "plan rank `lieutenant`",
    );
    assert!(home.requests("start", "formation-lt").is_empty());

    home.sql(
        "DELETE FROM group_roster_seat_workspace
          WHERE group_id = 'g-23' AND seat = 'canon-lt';
         DELETE FROM group_roster_seat
          WHERE group_id = 'g-23' AND name = 'canon-lt';",
    );
    assert_refused_actionable(
        &["group", "start", "g-23", "--seat", "canon-lt", "--json"],
        "roster show canon-lt",
    );
    assert!(home.requests("start", "canon-lt").is_empty());

    // Replacement also refuses when the current roster assignment is unusable.
    home.sql(
        "UPDATE group_roster_seat SET effort = 'bad' || char(10) || 'effort'
          WHERE group_id = 'g-23' AND name = 'orbit-lt';",
    );
    assert_refused_actionable(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "2",
            "--json",
        ],
        "effort",
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), 4);
}

#[test]
fn joined_seat_reconciliation_accepts_its_current_session() {
    let home = Home::new();
    home.open_staffed();
    home.join("orbit-lt", "joined-orbit-lt");
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"joined-orbit-lt","provider":"codex","model":"sol","effort":"high"}"#,
    );

    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let reconciled = pickup(&report, "orbit-lt");
    assert_eq!(reconciled["outcome"], "reconciled", "{reconciled}");
    assert_eq!(reconciled["session_id"], "joined-orbit-lt");
    assert_eq!(reconciled["generation"], 1);
    assert_eq!(reconciled["start"], "online");
    assert!(home.requests("start", "orbit-lt").is_empty());
}

#[test]
fn a_hand_joined_seat_with_an_unknown_adapter_reply_stays_planned_and_matches_the_guide() {
    let home = Home::new();
    home.open_staffed();
    home.join("orbit-lt", "joined-orbit-lt");
    home.steer("orbit-lt.status-reply", r#"{"status":"unknown"}"#);

    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let joined = pickup(&report, "orbit-lt");
    assert_eq!(joined["outcome"], "joined", "{joined}");
    assert_eq!(joined["start"], "planned", "{joined}");
    assert_eq!(
        joined["action"], "already joined (unverified by a host adapter); no join command needed",
        "{joined}"
    );
    let starts = stored_starts(&home.path());
    let start = stored_start(&starts, "orbit-lt");
    assert_eq!(start.state, SeatStartState::Planned);
    assert!(home.requests("start", "orbit-lt").is_empty());

    let usage = include_str!("../../../docs/usage.md");
    for claim in [
        "an installed adapter that refuses the status request, does not support it, or returns an unreadable or unrecognized reply leaves the start `planned`.",
        "`outcome: joined` with the action `already joined (unverified by a host adapter); no join command needed`.",
        "A definitive no-session reply or a different session ID fails with `reason: unverified_session`",
        "When an interrupted check has left the seat `starting`, a missing adapter or one that cannot answer instead leaves the outcome `uncertain` and keeps the pending token",
    ] {
        assert!(
            usage.contains(claim),
            "docs/usage.md must preserve the hand-joined adapter contract: {claim}"
        );
    }
}

#[test]
fn a_failed_check_of_a_hand_joined_seat_stays_failed_without_its_adapter() {
    let home = Home::new();
    home.open_staffed();
    home.join("orbit-lt", "hand-joined");
    let args = ["--seat", "orbit-lt"];
    let checked = home.start_as(None, &args);
    assert_eq!(pickup(&checked, "orbit-lt")["outcome"], "failed");

    std::fs::remove_file(home.root.bin().join("formation-host-codex")).unwrap();
    let report = home.start_as(None, &args);
    let entry = pickup(&report, "orbit-lt");
    assert_eq!(entry["outcome"], "failed", "{entry}");
    assert_eq!(entry["start"], "failed", "{entry}");
    assert_eq!(entry["reason"], "unverified_session", "{entry}");
    assert_eq!(report["failed"], 1, "{report}");
    assert_eq!(report["pending_manual"], 0, "{report}");
    let action = entry["action"].as_str().unwrap();
    assert!(!action.contains("no join command needed"), "{action}");
    for part in [
        "failed (unverified_session)",
        "`formation-host-codex` was not found on PATH",
        "`formation group start g-23 --seat orbit-lt --replace --generation 1`",
    ] {
        assert!(action.contains(part), "{action}");
    }

    // The named handoff completes with no adapter.
    let handoff = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&handoff, "orbit-lt")["outcome"], "manual");
    let successor = home.ok_as(
        Some("successor"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
    );
    assert_eq!(successor["generation"], 2);
    assert_eq!(successor["replaced_session"], "hand-joined");
}

#[test]
fn a_failure_from_before_a_hand_join_does_not_fail_the_joined_session() {
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "orbit-lt.reply",
        r#"{"refused":"capacity","message":"full"}"#,
    );
    let refused = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&refused, "orbit-lt")["outcome"], "failed");
    home.join("orbit-lt", "hand-joined");

    std::fs::remove_file(home.root.bin().join("formation-host-codex")).unwrap();
    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(pickup(&report, "orbit-lt")["outcome"], "joined", "{report}");
}

#[test]
fn an_interrupted_check_of_a_hand_joined_seat_never_starts_a_second_session() {
    for recognized in [true, false] {
        let home = Home::new();
        home.open_staffed();
        home.join("orbit-lt", "hand-joined");
        if recognized {
            // The host knows this session by its ID only: it started nothing under any token.
            std::fs::write(
                home.fake_dir().join("sessions/hand-joined"),
                r#"{"session_id":"hand-joined","provider":"codex","model":"sol","effort":"high"}"#,
            )
            .unwrap();
        }
        // Formation dies inside the status check, before it can record the reply.
        home.steer("orbit-lt.status-kill", "");
        let out = home.run(
            &["group", "start", "g-23", "--seat", "orbit-lt", "--json"],
            b"",
        );
        assert!(!out.status.success(), "{out:?}");
        let starts = stored_starts(&home.path());
        assert_eq!(
            stored_start(&starts, "orbit-lt").state,
            SeatStartState::Starting
        );

        let retried = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retried, "orbit-lt");
        let (outcome, reason) = if recognized {
            ("reconciled", Value::Null)
        } else {
            ("failed", json!("unverified_session"))
        };
        assert_eq!(entry["outcome"], outcome, "{entry}");
        assert_eq!(entry["reason"], reason, "{entry}");
        assert_eq!(entry["replaced_session"], Value::Null, "{entry}");
        assert!(home.requests("start", "orbit-lt").is_empty());
        let bound = HomeStore::open(&home.path())
            .unwrap()
            .read()
            .unwrap()
            .group(&GroupId::try_new("g-23").unwrap())
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            bound.session_id.as_ref().map(SessionId::as_str),
            Some("hand-joined")
        );
        assert_eq!(bound.generation, 1);

        // An authorized handoff still replaces the joined session.
        let replaced = home.start_as(
            None,
            &["--seat", "orbit-lt", "--replace", "--generation", "1"],
        );
        let entry = pickup(&replaced, "orbit-lt");
        assert_eq!(entry["outcome"], "launched", "{entry}");
        assert_eq!(entry["replaced_session"], "hand-joined", "{entry}");
        assert_eq!(entry["generation"], 2, "{entry}");
    }
}

#[test]
fn plain_pickup_resuming_saved_replacement_requires_distinct_successor() {
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();

    // Launch the incumbent at generation 1.
    let initial = home.start_as(None, &["--seat", "orbit-lt"]);
    let launched = pickup(&initial, "orbit-lt");
    assert_eq!(launched["outcome"], "launched", "{launched}");
    assert_eq!(launched["session_id"], "codex-orbit-lt-1");
    assert_eq!(launched["generation"], 1);

    // 1. An uncertain replacement resumed by plain `group start` rejects a status reply naming
    // the incumbent without completing the handoff or changing occupant/generation.
    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    assert!(stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);

    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let plain_incumbent = home.start_as(None, &["--seat", "orbit-lt"]);
    let rejected = pickup(&plain_incumbent, "orbit-lt");
    assert_eq!(rejected["outcome"], "failed", "{rejected}");
    assert_eq!(rejected["start"], "failed", "{rejected}");
    assert_eq!(rejected["reason"], "replacement_not_distinct", "{rejected}");
    assert_eq!(rejected["replaced_session"], Value::Null, "{rejected}");
    assert_eq!(rejected["session_id"], Value::Null, "{rejected}");
    assert!(
        rejected["action"]
            .as_str()
            .unwrap()
            .contains("distinct verified successor session"),
        "{rejected}"
    );
    assert!(!stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }
    // The incumbent remains protected against an unauthorized join after the failed replacement.
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "seat_occupied",
    );

    // 2. A saved replacement resumed by plain `group start` completes when status reports a
    // distinct verified successor, without launching another start.
    home.unsteer("orbit-lt.status-reply");
    home.steer("orbit-lt.fail", "");
    let uncertain_distinct = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(
        pickup(&uncertain_distinct, "orbit-lt")["outcome"],
        "uncertain"
    );
    assert!(stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);
    let starts_before = home.requests("start", "orbit-lt").len();

    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let plain_distinct = home.start_as(None, &["--seat", "orbit-lt"]);
    let completed = pickup(&plain_distinct, "orbit-lt");
    assert_eq!(completed["outcome"], "reconciled", "{completed}");
    assert_eq!(completed["start"], "online", "{completed}");
    assert_eq!(completed["session_id"], "codex-orbit-lt-successor");
    assert_eq!(completed["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(completed["generation"], 2);
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before);
    assert!(!stored_start(&stored_starts(&home.path()), "orbit-lt").replacing);

    // 3. A saved replacement whose status reports no session fails cleanly under plain
    // `group start` instead of downgrading to a non-replacement launch.
    home.unsteer("orbit-lt.status-reply");
    home.steer("orbit-lt.fail", "");
    let uncertain_none = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "2"],
    );
    assert_eq!(pickup(&uncertain_none, "orbit-lt")["outcome"], "uncertain");
    let starts_before_none = home.requests("start", "orbit-lt").len();

    home.steer("orbit-lt.status-reply", r#"{"session_id":null}"#);
    let plain_none = home.start_as(None, &["--seat", "orbit-lt"]);
    let not_started = pickup(&plain_none, "orbit-lt");
    assert_eq!(not_started["outcome"], "failed", "{not_started}");
    assert_eq!(not_started["start"], "failed", "{not_started}");
    assert_eq!(
        not_started["reason"], "replacement_not_started",
        "{not_started}"
    );
    assert_eq!(not_started["replaced_session"], Value::Null);
    assert!(
        not_started["action"]
            .as_str()
            .unwrap()
            .contains("--replace --generation 2"),
        "{not_started}"
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before_none);
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-successor")
        );
        assert_eq!(seat.generation, 2);
    }

    // 4. Ordinary verification after the failed replacement still accepts the current incumbent.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let re_verified = home.start_as(None, &["--seat", "orbit-lt"]);
    let ok = pickup(&re_verified, "orbit-lt");
    assert_eq!(ok["outcome"], "reconciled", "{ok}");
    assert_eq!(ok["start"], "online", "{ok}");
    assert_eq!(ok["session_id"], "codex-orbit-lt-successor");
    assert_eq!(ok["generation"], 2);
    assert_eq!(ok["replaced_session"], Value::Null);
}

#[test]
fn schema_9_pending_replacement_preserves_incumbent_and_recovers_conservatively() {
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Simulate a schema-9 pending replacement for an online seat: drop `replacing` and
    // rewind `user_version` to 9 while keeping the pending token and expected generation intact.
    let home = Home::new();
    home.open_staffed();
    let initial = home.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(
        pickup(&initial, "orbit-lt")["session_id"],
        "codex-orbit-lt-1"
    );
    assert_eq!(pickup(&initial, "orbit-lt")["generation"], 1);

    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    let pending_token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone()
        .unwrap();

    home.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         PRAGMA user_version = 9;",
    );
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        assert_eq!(snapshot.info().unwrap().schema_version, 9);
        let start = snapshot
            .group(&id)
            .unwrap()
            .seat_starts()
            .unwrap()
            .into_iter()
            .find(|start| start.seat == "orbit-lt")
            .unwrap();
        assert_eq!(start.state, SeatStartState::Starting);
        assert!(start.replacing);
        assert_eq!(start.reason.as_deref(), Some("replacement_intent_unknown"));
    }

    // Plain `group start` receiving the incumbent upgrades to v11 without reporting a handoff,
    // clearing the pending request, or changing the incumbent/generation.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let first_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let first = pickup(&first_plain, "orbit-lt");
    assert_eq!(first["outcome"], "uncertain", "{first}");
    assert_eq!(first["start"], "starting", "{first}");
    assert_eq!(first["reason"], "replacement_intent_unknown", "{first}");
    assert_eq!(first["replaced_session"], Value::Null, "{first}");
    assert_eq!(first["session_id"], Value::Null, "{first}");
    assert_eq!(first["generation"], Value::Null, "{first}");
    let action = first["action"].as_str().unwrap();
    assert!(action.contains("ambiguous legacy state"), "{action}");
    assert!(action.contains("--replace --generation 1"), "{action}");
    {
        let snapshot = HomeStore::open(&home.path()).unwrap().read().unwrap();
        assert_eq!(snapshot.info().unwrap().schema_version, 17);
        let start = snapshot
            .group(&id)
            .unwrap()
            .seat_starts()
            .unwrap()
            .into_iter()
            .find(|start| start.seat == "orbit-lt")
            .unwrap();
        assert_eq!(start.state, SeatStartState::Starting);
        assert_eq!(start.token.as_deref(), Some(pending_token.as_str()));
        assert!(start.replacing);
        assert_eq!(start.reason.as_deref(), Some("replacement_intent_unknown"));
        let seat = snapshot
            .group(&id)
            .unwrap()
            .seats()
            .get("orbit-lt")
            .unwrap()
            .unwrap();
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        assert_eq!(seat.generation, 1);
    }

    // A repeated plain `group start` still refuses to reconcile the incumbent silently.
    let second_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let second = pickup(&second_plain, "orbit-lt");
    assert_eq!(second["outcome"], "uncertain", "{second}");
    assert_eq!(second["reason"], "replacement_intent_unknown", "{second}");
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // `NoSession` under plain `group start` stays uncertain instead of downgrading to launch.
    let starts_before = home.requests("start", "orbit-lt").len();
    home.steer("orbit-lt.status-reply", r#"{"session_id":null}"#);
    let no_session_plain = home.start_as(None, &["--seat", "orbit-lt"]);
    let no_session = pickup(&no_session_plain, "orbit-lt");
    assert_eq!(no_session["outcome"], "uncertain", "{no_session}");
    assert_eq!(no_session["start"], "starting", "{no_session}");
    assert_eq!(
        no_session["reason"], "replacement_intent_unknown",
        "{no_session}"
    );
    assert!(
        no_session["action"]
            .as_str()
            .unwrap()
            .contains("--replace --generation 1"),
        "{no_session}"
    );
    assert_eq!(home.requests("start", "orbit-lt").len(), starts_before);

    // Following the recovery instruction with `--replace --generation 1` rejects the incumbent,
    // clears the ambiguous marker, and lets a later plain `group start` reconcile it if intended.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let explicit = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let rejected = pickup(&explicit, "orbit-lt");
    assert_eq!(rejected["outcome"], "failed", "{rejected}");
    assert_eq!(rejected["reason"], "replacement_not_distinct", "{rejected}");
    let starts = stored_starts(&home.path());
    let cleared = stored_start(&starts, "orbit-lt");
    assert!(!cleared.replacing);
    assert_eq!(cleared.reason.as_deref(), Some("replacement_not_distinct"));
    let reconciled_after_reject = home.start_as(None, &["--seat", "orbit-lt"]);
    let back_online = pickup(&reconciled_after_reject, "orbit-lt");
    assert_eq!(back_online["outcome"], "reconciled", "{back_online}");
    assert_eq!(back_online["session_id"], "codex-orbit-lt-1");
    assert_eq!(back_online["generation"], 1);

    // 2. A distinct verified successor still reconciles from a schema-9 pending replacement, and
    // an ordinary non-replacement schema-9 pending start (expected_generation = 0) still
    // reconciles cleanly after upgrade.
    let home2 = Home::new();
    home2.open_staffed();
    let initial2 = home2.start_as(None, &["--seat", "orbit-lt"]);
    assert_eq!(
        pickup(&initial2, "orbit-lt")["session_id"],
        "codex-orbit-lt-1"
    );
    home2.steer("orbit-lt.fail", "");
    assert_eq!(
        pickup(
            &home2.start_as(
                None,
                &["--seat", "orbit-lt", "--replace", "--generation", "1"]
            ),
            "orbit-lt"
        )["outcome"],
        "uncertain"
    );
    home2.steer("scribe-lt.fail", "");
    assert_eq!(
        pickup(&home2.start_as(None, &["--seat", "scribe-lt"]), "scribe-lt")["outcome"],
        "uncertain"
    );
    home2.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         ALTER TABLE group_seat_start DROP COLUMN replacing;
         PRAGMA user_version = 9;",
    );

    home2.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-orbit-lt-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    home2.steer(
        "scribe-lt.status-reply",
        r#"{"session_id":"codex-scribe-lt-1","provider":"codex","model":"sol","effort":"medium"}"#,
    );
    let resumed = home2.start_as(None, &["--seat", "orbit-lt", "--seat", "scribe-lt"]);
    let lt = pickup(&resumed, "orbit-lt");
    assert_eq!(lt["outcome"], "reconciled", "{lt}");
    assert_eq!(lt["start"], "online", "{lt}");
    assert_eq!(lt["session_id"], "codex-orbit-lt-successor");
    assert_eq!(lt["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(lt["generation"], 2);
    let scribe = pickup(&resumed, "scribe-lt");
    assert_eq!(scribe["outcome"], "reconciled", "{scribe}");
    assert_eq!(scribe["start"], "online", "{scribe}");
    assert_eq!(scribe["session_id"], "codex-scribe-lt-1");
    assert_eq!(scribe["generation"], 1);
    assert!(!stored_start(&stored_starts(&home2.path()), "orbit-lt").replacing);
    assert!(!stored_start(&stored_starts(&home2.path()), "scribe-lt").replacing);
}

#[test]
fn a_home_that_ran_the_first_schema_10_step_still_protects_a_pending_replacement() {
    let home = Home::new();
    home.open_staffed();
    for seat in ["orbit-lt", "formation-lt"] {
        let started = home.start_as(None, &["--seat", seat]);
        assert_eq!(pickup(&started, seat)["outcome"], "launched", "{started}");
        home.steer(&format!("{seat}.fail"), "");
        let args = ["--seat", seat, "--replace", "--generation", "1"];
        let pending = home.start_as(None, &args);
        assert_eq!(pickup(&pending, seat)["outcome"], "uncertain", "{pending}");
    }
    home.steer("scribe-lt.fail", "");
    let ordinary = home.start_as(None, &["--seat", "scribe-lt"]);
    assert_eq!(pickup(&ordinary, "scribe-lt")["outcome"], "uncertain");
    let token = stored_start(&stored_starts(&home.path()), "orbit-lt")
        .token
        .clone();

    // The first schema-10 step added `replacing` without marking orbit-lt's older request.
    // formation-lt's replacement was recorded afterwards, with explicit intent.
    home.sql(
        "ALTER TABLE group_seat_history DROP COLUMN prior_seen;
         DROP TABLE group_predecessor;
         DROP TABLE group_handoff_archive;
         DROP TABLE group_handoff_draft;
         DROP TABLE group_import;
         DROP TABLE group_mode;
         DROP TABLE group_duty_event;
         UPDATE group_seat_start SET replacing = 0, reason = NULL WHERE seat = 'orbit-lt';
         PRAGMA user_version = 10;",
    );
    let unmigrated = stored_starts(&home.path());
    assert!(stored_start(&unmigrated, "orbit-lt").replacing);
    assert_eq!(stored_start(&unmigrated, "formation-lt").reason, None);
    assert!(!stored_start(&unmigrated, "scribe-lt").replacing);

    // Plain retries reporting the incumbent keep the request and the occupant, before and after
    // the write that upgrades the home.
    let incumbent =
        r#"{"session_id":"codex-orbit-lt-1","provider":"codex","model":"sol","effort":"high"}"#;
    home.steer("orbit-lt.status-reply", incumbent);
    for _ in 0..2 {
        let retry = home.start_as(None, &["--seat", "orbit-lt"]);
        let entry = pickup(&retry, "orbit-lt");
        assert_eq!(entry["outcome"], "uncertain", "{entry}");
        assert_eq!(entry["reason"], "replacement_intent_unknown", "{entry}");
        assert_eq!(entry["replaced_session"], Value::Null, "{entry}");
        let starts = stored_starts(&home.path());
        assert_eq!(stored_start(&starts, "orbit-lt").token, token);
        let shown = home.ok(
            &["roster", "show", "orbit-lt", "--group", "g-23", "--json"],
            b"",
        );
        assert_eq!(shown["generation"], 1, "{shown}");
    }

    // Explicit intent and an ordinary first pickup behave as recorded.
    let others = home.start_as(None, &["--seat", "formation-lt", "--seat", "scribe-lt"]);
    let explicit = pickup(&others, "formation-lt");
    assert_eq!(explicit["reason"], "replacement_not_started", "{explicit}");
    assert_eq!(pickup(&others, "scribe-lt")["outcome"], "launched");

    // A distinct successor still completes the older request.
    home.steer(
        "orbit-lt.status-reply",
        r#"{"session_id":"codex-successor","provider":"codex","model":"sol","effort":"high"}"#,
    );
    let completed = home.start_as(None, &["--seat", "orbit-lt"]);
    let successor = pickup(&completed, "orbit-lt");
    assert_eq!(successor["outcome"], "reconciled", "{successor}");
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(successor["generation"], 2);
}

#[test]
fn overlapping_roster_updates_fence_in_flight_host_confirmations() {
    let bin = env!("CARGO_BIN_EXE_formation");

    // 1. Overlapping `roster update` changing model/effort/workspace fences the old reply.
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    let report = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&report, "orbit-lt");
    assert_eq!(entry["outcome"], "failed", "{entry}");
    assert_eq!(entry["reason"], "assignment_changed", "{entry}");
    assert_eq!(entry["session_id"], Value::Null, "{entry}");
    let retry = home.start_as(None, &["--seat", "orbit-lt"]);
    let retried = pickup(&retry, "orbit-lt");
    assert_eq!(retried["outcome"], "launched", "{retried}");
    assert_eq!(retried["host_model"], "terra");
    assert_eq!(retried["host_effort"], "low");
    assert!(
        home.requests("start", "orbit-lt")[1]
            .contains("|model=terra|effort=low|workspace=dashboard|")
    );

    // 2. Overlapping ABA `roster update` (sol -> terra -> sol) also fences the old reply.
    home.steer(
        "scribe-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update scribe-lt --group g-23 \
               --model terra --json >/dev/null\n\
             '{bin}' roster update scribe-lt --group g-23 \
               --model sol --json >/dev/null\n"
        ),
    );
    let aba = home.start_as(None, &["--seat", "scribe-lt"]);
    let aba_entry = pickup(&aba, "scribe-lt");
    assert_eq!(aba_entry["outcome"], "failed", "{aba_entry}");
    assert_eq!(aba_entry["reason"], "assignment_changed", "{aba_entry}");
    assert_eq!(aba_entry["session_id"], Value::Null, "{aba_entry}");
    let aba_retry = home.start_as(None, &["--seat", "scribe-lt"]);
    let aba_retried = pickup(&aba_retry, "scribe-lt");
    assert_eq!(aba_retried["outcome"], "launched", "{aba_retried}");
    assert_eq!(aba_retried["host_model"], "sol");

    // 3. Unrelated roster edits (record, crew, secondary workspace) do not fence confirmation.
    home.steer(
        "formation-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-lt --group g-23 \
               --record rec-1 --crew blue --workspace formation --workspace canon \
               --json >/dev/null\n"
        ),
    );
    let unrelated = home.start_as(None, &["--seat", "formation-lt"]);
    let ok_entry = pickup(&unrelated, "formation-lt");
    assert_eq!(ok_entry["outcome"], "launched", "{ok_entry}");
    assert_eq!(ok_entry["host_model"], "opus");
}

#[test]
fn first_seat_roster_edit_refreshes_or_refuses_later_seat_before_launch() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let db = home.path().join("formation.sqlite3");

    // 1. First seat edits a later seat's model, effort and primary workspace before returning;
    // out-of-order --seat flags still run and report in hierarchy order with the edited values.
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update orbit-lt --group g-23 \
               --model terra --effort low --workspace dashboard --workspace canon \
               --json >/dev/null\n"
        ),
    );
    let report = home.start_as(
        None,
        &["--seat", "orbit-lt", "--seat", "0-maj-architecture"],
    );
    let seat_order: Vec<&str> = report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert_eq!(seat_order, vec!["0-maj-architecture", "orbit-lt"]);
    assert_eq!(pickup(&report, "0-maj-architecture")["outcome"], "launched");
    let orbit = pickup(&report, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert_eq!(orbit["model"], "terra");
    assert_eq!(orbit["effort"], "low");
    assert_eq!(orbit["host_model"], "terra");
    assert_eq!(orbit["host_effort"], "low");
    let orbit_starts = home.requests("start", "orbit-lt");
    assert_eq!(orbit_starts.len(), 1, "{orbit_starts:?}");
    assert!(
        orbit_starts[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{orbit_starts:?}"
    );

    // 2. First seat edits a later seat's roster into an unusable state before returning; the
    // run refuses before claiming or launching the later seat.
    home.steer(
        "formation-lt.hook",
        &format!(
            "python3 -c \"import sqlite3; \
             c = sqlite3.connect('{}'); \
             c.execute(\\\"UPDATE group_roster_seat SET model = '   ' \
               WHERE group_id = 'g-23' AND name = 'scribe-lt'\\\"); \
             c.commit(); c.close()\"\n",
            db.display()
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "formation-lt",
            "--seat",
            "scribe-lt",
            "--json",
        ],
        b"",
        "invalid_seat_assignment",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "scribe-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "scribe-lt").is_empty());

    // 3. Reconciling a starting seat refreshes its assignment atomically inside begin after a
    // status query commits a roster edit before returning no session.
    home.steer("canon-lt.fail", "");
    let uncertain = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(pickup(&uncertain, "canon-lt")["outcome"], "uncertain");
    home.steer(
        "canon-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update canon-lt --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    home.steer("canon-lt.status-reply", r#"{"session_id":null}"#);
    let retried = home.start_as(None, &["--seat", "canon-lt"]);
    let canon = pickup(&retried, "canon-lt");
    assert_eq!(canon["outcome"], "launched", "{canon}");
    assert_eq!(canon["model"], "terra");
    assert_eq!(canon["effort"], "low");
    assert_eq!(canon["host_model"], "terra");
    assert_eq!(canon["host_effort"], "low");
    let canon_starts = home.requests("start", "canon-lt");
    assert_eq!(canon_starts.len(), 2, "{canon_starts:?}");
    assert!(
        canon_starts[1].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{canon_starts:?}"
    );

    // 4. First seat edits a later seat before claim, and the later seat's own adapter edits it
    // again while in flight: the launch uses the pre-claim edit and confirm still fences it.
    home.steer(
        "orbit-sgt-1.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-sgt-1 --group g-23 \
               --model terra --effort low --workspace dashboard --json >/dev/null\n"
        ),
    );
    home.steer(
        "formation-sgt-1.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster update formation-sgt-1 --group g-23 \
               --model nebula --json >/dev/null\n"
        ),
    );
    let fenced_batch = home.start_as(
        None,
        &["--seat", "formation-sgt-1", "--seat", "orbit-sgt-1"],
    );
    let fenced_order: Vec<&str> = fenced_batch["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert_eq!(fenced_order, vec!["orbit-sgt-1", "formation-sgt-1"]);
    assert_eq!(pickup(&fenced_batch, "orbit-sgt-1")["outcome"], "launched");
    let fenced = pickup(&fenced_batch, "formation-sgt-1");
    assert_eq!(fenced["outcome"], "failed", "{fenced}");
    assert_eq!(fenced["reason"], "assignment_changed", "{fenced}");
    assert_eq!(fenced["session_id"], Value::Null, "{fenced}");
    let fenced_starts = home.requests("start", "formation-sgt-1");
    assert_eq!(fenced_starts.len(), 1, "{fenced_starts:?}");
    assert!(
        fenced_starts[0].contains("|model=terra|effort=low|workspace=dashboard|"),
        "{fenced_starts:?}"
    );
}

#[test]
fn seat_retired_during_earlier_adapter_call_is_refused_before_launch() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Make `canon-lt` fail pickup so its failed start row survives `roster retire`.
    home.steer(
        "canon-lt.reply",
        r#"{"refused":"capacity","message":"busy"}"#,
    );
    let initial = home.start_as(None, &["--seat", "canon-lt"]);
    assert_eq!(
        pickup(&initial, "canon-lt")["outcome"],
        "failed",
        "{initial}"
    );
    assert_eq!(pickup(&initial, "canon-lt")["start"], "failed", "{initial}");
    home.unsteer("canon-lt.reply");
    assert_eq!(home.requests("start", "canon-lt").len(), 1);
    let failed_before = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(failed_before.state, SeatStartState::Failed);
    assert!(failed_before.session_id.is_none());

    // 2. Start `scribe-lt` and `canon-lt` in one batch; `scribe-lt` synchronously retires
    // `canon-lt` before replying. `canon-lt` must send no second start request, create no new
    // pending start and bind no session.
    home.steer(
        "scribe-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire canon-lt --group g-23 --confirm \
               --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "scribe-lt",
            "--seat",
            "canon-lt",
            "--json",
        ],
        b"",
        "seat_retired",
    );
    assert_eq!(home.requests("start", "canon-lt").len(), 1);
    assert_eq!(home.requests("start", "scribe-lt").len(), 1);
    let starts = stored_starts(&home.path());
    let scribe = stored_start(&starts, "scribe-lt");
    assert_eq!(scribe.state, SeatStartState::Online);
    assert!(scribe.session_id.is_some());
    let canon = stored_start(&starts, "canon-lt");
    assert_eq!(canon.state, SeatStartState::Failed);
    assert_eq!(canon.token, failed_before.token);
    assert!(canon.session_id.is_none());
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        let state = group.seats().get("canon-lt").unwrap().unwrap();
        assert!(state.retired_at.is_some());
        assert!(state.session_id.is_none());
    }

    // 3. Direct store-level `begin_start` also refuses the retired seat (plain or replace).
    for replace in [false, true] {
        let error = store
            .write_group(&id, |tx| {
                tx.begin_start(&BeginSeatStart {
                    seat: "canon-lt",
                    token: "retired-begin",
                    expected_generation: 0,
                    replace,
                    supersedes: None,
                    at: 1_700_000_000,
                })
            })
            .unwrap_err();
        assert_eq!(error.code(), "seat_retired", "replace={replace}: {error}");
    }
    let after_begin = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(after_begin.state, SeatStartState::Failed);
    assert_eq!(after_begin.token, failed_before.token);
    assert!(after_begin.session_id.is_none());

    // 4. Retiring a seat from inside its own live run is refused: that run may still launch it.
    home.steer("formation-sgt-1.fail", "");
    let uncertain = home.start_as(None, &["--seat", "formation-sgt-1"]);
    assert_eq!(
        pickup(&uncertain, "formation-sgt-1")["outcome"],
        "uncertain",
        "{uncertain}"
    );
    let refusal = home.fake_dir().join("retire-refusal");
    home.steer(
        "formation-sgt-1.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire formation-sgt-1 --group g-23 --confirm \
               --json >/dev/null 2>'{}' || true\n",
            refusal.display()
        ),
    );
    home.steer("formation-sgt-1.status-reply", r#"{"session_id":null}"#);
    let continued = home.start_as(None, &["--seat", "formation-sgt-1"]);
    let error: Value = serde_json::from_slice(&std::fs::read(&refusal).unwrap()).unwrap();
    assert_eq!(error["code"], "start_in_flight", "{error}");
    assert_eq!(
        pickup(&continued, "formation-sgt-1")["outcome"],
        "launched",
        "{continued}"
    );

    // 5. An active target remains startable.
    let active = home.start_as(None, &["--seat", "orbit-lt"]);
    let orbit = pickup(&active, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert!(orbit["session_id"].as_str().is_some(), "{orbit}");
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);
}

#[test]
fn a_seat_retired_mid_batch_is_skipped_and_later_seats_still_start() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' roster retire orbit-sgt-1 --group g-23 --confirm \
               --json >/dev/null\n"
        ),
    );
    let report = home.start();
    let seats: Vec<&str> = report["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["seat"].as_str().unwrap())
        .collect();
    assert!(!seats.contains(&"orbit-sgt-1"), "{seats:?}");
    assert!(home.requests("start", "orbit-sgt-1").is_empty());
    assert_eq!(
        report["notices"],
        json!(["seat orbit-sgt-1 retired during this run and was skipped"])
    );
    // Seats after the retired one in hierarchy order are still picked up.
    for seat in ["formation-lt", "scribe-lt", "canon-lt", "formation-sgt-1"] {
        assert_eq!(pickup(&report, seat)["outcome"], "launched", "{report}");
    }
}

#[test]
fn a_reserved_host_start_blocks_retirement_until_its_run_ends() {
    let home = Home::new();
    home.open_staffed();
    let store = HomeStore::open(&home.path()).unwrap();
    let id = GroupId::try_new("g-23").unwrap();
    let retire_seat = [
        "roster",
        "retire",
        "canon-lt",
        "--group",
        "g-23",
        "--confirm",
        "--json",
    ];
    let retire_unit = [
        "unit",
        "retire",
        "platoon",
        "canon",
        "--confirm",
        "--claims",
        "none",
        "--evidence",
        "verified-handoff",
        "--worktree",
        "none",
        "--helper-results",
        "none",
        "--group",
        "g-23",
        "--json",
    ];

    // Stand where a run stands after it commits the reservation and before it calls the host.
    store
        .hold_seat_start(&id, "canon-lt", || {
            store.write_group(&id, |tx| {
                tx.begin_start(&BeginSeatStart {
                    seat: "canon-lt",
                    token: "reserved",
                    expected_generation: 0,
                    replace: false,
                    supersedes: None,
                    at: 1_700_000_000,
                })
            })?;
            home.refused(&retire_seat, b"", "start_in_flight");
            home.refused(&retire_unit, b"", "start_in_flight");
            Ok(())
        })
        .unwrap();
    let reserved = stored_start(&stored_starts(&home.path()), "canon-lt").clone();
    assert_eq!(reserved.state, SeatStartState::Starting);
    assert_eq!(reserved.token.as_deref(), Some("reserved"));

    // The run is gone, so its leftover reservation no longer blocks retirement, and no later run
    // launches the retired seat.
    home.ok(&retire_seat, b"");
    let late_confirmation = store
        .write_group(&id, |tx| {
            tx.confirm_start(&ConfirmSeatStart {
                seat: "canon-lt",
                token: "reserved",
                session: &SessionId::try_new("late-canon-lt").unwrap(),
                provider: "codex",
                model: None,
                effort: None,
                headless: false,
                at: 1_700_000_001,
            })
        })
        .unwrap_err();
    assert_eq!(late_confirmation.code(), "stale_seat_start");
    assert!(
        late_confirmation
            .to_string()
            .contains("the seat assignment changed after the host request"),
        "{late_confirmation}"
    );
    let report = home.start();
    assert_eq!(pickup(&report, "orbit-lt")["outcome"], "launched");
    assert!(home.requests("start", "canon-lt").is_empty());
    assert!(home.requests("status", "canon-lt").is_empty());
}

#[test]
fn suspension_during_host_pickup_or_replacement_blocks_binding_and_recovers_on_resume() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();

    // 1. Suspension while an initial host start is in flight refuses binding and keeps the
    // starting token so resuming reconciles the already-launched session with no duplicate.
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 1 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &["group", "start", "g-23", "--seat", "orbit-lt", "--json"],
        b"",
        "group_state",
    );
    let store = HomeStore::open(&home.path()).unwrap();
    let pending_token = {
        let snapshot = store.read().unwrap();
        let launched = SessionId::try_new("codex-orbit-lt-1").unwrap();
        assert_eq!(snapshot.session_route(&launched).unwrap(), None);
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Starting);
        assert_eq!(start.session_id, None);
        assert!(start.token.is_some());
        start.token.unwrap()
    };
    // Direct store-level pickup mutations also refuse a suspended group.
    let begin_err = store
        .write_group(&id, |tx| {
            tx.begin_start(&BeginSeatStart {
                seat: "formation-lt",
                token: "suspended-begin",
                expected_generation: 0,
                replace: false,
                supersedes: None,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(begin_err.code(), "group_state");
    let confirm_err = store
        .write_group(&id, |tx| {
            let session = SessionId::try_new("codex-orbit-lt-1").unwrap();
            tx.confirm_start(&ConfirmSeatStart {
                seat: "orbit-lt",
                token: &pending_token,
                session: &session,
                provider: "codex",
                model: Some("sol"),
                effort: Some("high"),
                headless: false,
                at: 0,
            })
        })
        .unwrap_err();
    assert_eq!(confirm_err.code(), "group_state");

    // Resuming and rerunning reconciles the external session without starting a second one.
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "2",
            "--resume",
            "--json",
        ],
        b"",
    );
    let recovered = home.start_as(None, &["--seat", "orbit-lt"]);
    let entry = pickup(&recovered, "orbit-lt");
    assert_eq!(entry["outcome"], "reconciled", "{entry}");
    assert_eq!(entry["session_id"], "codex-orbit-lt-1");
    assert_eq!(entry["generation"], 1);
    assert_eq!(home.requests("start", "orbit-lt").len(), 1);

    // 2. Suspension while a replacement host start is in flight keeps the prior occupant bound
    // and preserves the replacement token for recovery after resume.
    home.steer(
        "orbit-lt.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 3 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "group_state",
    );
    {
        let snapshot = store.read().unwrap();
        let successor = SessionId::try_new("codex-orbit-lt-2").unwrap();
        assert_eq!(snapshot.session_route(&successor).unwrap(), None);
        let group = snapshot.group(&id).unwrap();
        let seat = group.seats().get("orbit-lt").unwrap().unwrap();
        assert_eq!(seat.generation, 1);
        assert_eq!(
            seat.session_id.as_ref().map(SessionId::as_str),
            Some("codex-orbit-lt-1")
        );
        let start = stored_start(&group.seat_starts().unwrap(), "orbit-lt").clone();
        assert_eq!(start.state, SeatStartState::Starting);
        assert!(start.token.is_some());
        assert_eq!(start.expected_generation, Some(1));
    }
    home.ok(
        &[
            "group",
            "update",
            "g-23",
            "--revision",
            "4",
            "--resume",
            "--json",
        ],
        b"",
    );
    let replaced = home.start_as(
        None,
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    let successor = pickup(&replaced, "orbit-lt");
    assert_eq!(successor["outcome"], "reconciled", "{successor}");
    assert_eq!(successor["session_id"], "codex-orbit-lt-2");
    assert_eq!(successor["replaced_session"], "codex-orbit-lt-1");
    assert_eq!(successor["generation"], 2);
    assert_eq!(home.requests("start", "orbit-lt").len(), 2);

    // 3. Suspension between seats in a multi-seat run stops later seats before admission.
    home.steer(
        "0-maj-architecture.rename-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group update g-23 --revision 5 --suspend --json >/dev/null\n"
        ),
    );
    home.refused(
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-maj-architecture",
            "--seat",
            "formation-lt",
            "--json",
        ],
        b"",
        "group_state",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "0-maj-architecture").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "formation-lt").is_empty());
}

#[test]
fn caller_authority_and_lifecycle_revalidate_across_multi_seat_runs_and_manual_replacement() {
    let bin = env!("CARGO_BIN_EXE_formation");
    let home = Home::new();
    home.open_staffed();
    let id = GroupId::try_new("g-23").unwrap();
    let store = HomeStore::open(&home.path()).unwrap();

    // 1. Replacing the calling colonel mid-request refuses confirmation without binding the
    // seat, keeps the external start recoverable and never starts later seats in the run.
    home.steer(
        "0-maj-architecture.hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 1 --json >/dev/null\n"
        ),
    );
    home.refused_as(
        Some(OPENING),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "0-maj-architecture",
            "--seat",
            "orbit-lt",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    {
        let snapshot = store.read().unwrap();
        let group = snapshot.group(&id).unwrap();
        assert_eq!(group.seats().get("0-maj-architecture").unwrap(), None);
        assert_eq!(group.seats().get("orbit-lt").unwrap(), None);
        let starts = group.seat_starts().unwrap();
        let major = stored_start(&starts, "0-maj-architecture");
        assert_eq!(major.state, SeatStartState::Starting);
        assert!(major.token.is_some());
        assert_eq!(
            stored_start(&starts, "orbit-lt").state,
            SeatStartState::Planned
        );
    }
    assert!(home.requests("start", "orbit-lt").is_empty());

    // The new colonel reconciles the interrupted seat without relaunching it and starts the rest.
    let resumed = home.start_as(
        Some("claude-0-colonel-1"),
        &["--seat", "0-maj-architecture", "--seat", "orbit-lt"],
    );
    let major = pickup(&resumed, "0-maj-architecture");
    assert_eq!(major["outcome"], "reconciled", "{major}");
    assert_eq!(major["session_id"], "claude-0-maj-architecture-1");
    assert_eq!(home.requests("start", "0-maj-architecture").len(), 1);
    let orbit = pickup(&resumed, "orbit-lt");
    assert_eq!(orbit["outcome"], "launched", "{orbit}");
    assert_eq!(orbit["session_id"], "codex-orbit-lt-1");

    // 2. Replacing the calling colonel between seats in a multi-seat run stops the next seat
    // before admission.
    home.steer(
        "formation-lt.rename-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 2 --json >/dev/null\n"
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-1"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "formation-lt",
            "--seat",
            "scribe-lt",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    let starts = stored_starts(&home.path());
    assert_eq!(
        stored_start(&starts, "formation-lt").state,
        SeatStartState::Online
    );
    assert_eq!(
        stored_start(&starts, "scribe-lt").state,
        SeatStartState::Planned
    );
    assert!(home.requests("start", "scribe-lt").is_empty());

    // 3. Manual replacement revalidates both caller authority and active lifecycle in its write
    // transaction rather than releasing a verified occupant after state has moved on.
    home.steer("orbit-lt.fail", "");
    let uncertain = home.start_as(
        Some("claude-0-colonel-2"),
        &["--seat", "orbit-lt", "--replace", "--generation", "1"],
    );
    assert_eq!(pickup(&uncertain, "orbit-lt")["outcome"], "uncertain");
    let codex_bin = home.root.bin().join("formation-host-codex");
    let saved_codex = std::fs::read(&codex_bin).unwrap();

    // 3a. Caller loses colonel route before manual replacement commits.
    home.steer(
        "orbit-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             rm -f '{}'\n\
             '{bin}' group start g-23 --seat 0-colonel --replace \
               --generation 3 --json >/dev/null\n",
            codex_bin.display()
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-2"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "unauthorized_session",
    );
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "orbit-lt").state,
        SeatStartState::Starting
    );
    home.refused_as(
        Some("intruder"),
        &["mail", "join", "orbit-lt", "--group", "g-23", "--json"],
        b"",
        "start_pending",
    );

    // 3b. Group is suspended before manual replacement commits.
    std::fs::write(&codex_bin, &saved_codex).unwrap();
    std::fs::set_permissions(&codex_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    home.steer(
        "orbit-lt.status-hook",
        &format!(
            "unset CODEX_THREAD_ID CLAUDE_CODE_SESSION_ID ANTIGRAVITY_CONVERSATION_ID\n\
             rm -f '{}'\n\
             '{bin}' group update g-23 --revision 1 --suspend --json >/dev/null\n",
            codex_bin.display()
        ),
    );
    home.refused_as(
        Some("claude-0-colonel-3"),
        &[
            "group",
            "start",
            "g-23",
            "--seat",
            "orbit-lt",
            "--replace",
            "--generation",
            "1",
            "--json",
        ],
        b"",
        "group_state",
    );
    assert_eq!(
        stored_start(&stored_starts(&home.path()), "orbit-lt").state,
        SeatStartState::Starting
    );
}
