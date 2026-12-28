//! Host routing, shipped hooks and seat activity through the built CLI.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[cfg(unix)]
#[path = "support/legacy_room.rs"]
mod legacy_room;
mod support;

#[cfg(unix)]
use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::process::Output;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use support::SpawnedChild;
#[cfg(unix)]
use support::bare_group;
use support::hook::*;

#[test]
fn antigravity_prompt_injects_mail_and_stop_continues_without_a_wake() {
    let group = Group::new();
    let input = antigravity_input("receiver");
    let empty = group.hook("antigravity", "user-prompt", &input);
    assert_eq!(empty.status.code(), Some(0), "{empty:?}");
    assert!(empty.stderr.is_empty(), "{empty:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&empty.stdout).unwrap(),
        json!({})
    );

    let sent = group.send("notice", "Check the build.");
    let prompt = group.hook("antigravity", "user-prompt", &input);
    let inbox = group.mail("receiver", &["inbox"]);
    assert_delivery(
        &rendered("antigravity", "user-prompt", &prompt),
        &inbox["messages"][0],
        "Check the build.",
    );
    assert_eq!(inbox["messages"][0]["receipt"], sent["receipt"]);
    let again = group.hook("antigravity", "user-prompt", &input);
    assert_eq!(
        serde_json::from_slice::<Value>(&again.stdout).unwrap(),
        json!({})
    );

    group.send("later", "Still here.");
    let stop = group.hook("antigravity", "stop", &input);
    let inbox = group.mail("receiver", &["inbox"]);
    let later = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["id"] == "later")
        .unwrap();
    assert!(
        rendered("antigravity", "stop", &stop).contains("Still here."),
        "{stop:?}"
    );
    assert!(later["delivered"].is_string());
    let idle = group.hook("antigravity", "stop", &input);
    assert_eq!(
        serde_json::from_slice::<Value>(&idle.stdout).unwrap(),
        json!({})
    );
}

#[test]
fn antigravity_rejects_a_missing_or_non_string_conversation_id() {
    let group = Group::new();
    let check = |input: &[u8]| {
        let mut cmd = group.command();
        cmd.args(["hook", "--provider", "antigravity", "--event", "stop"]);
        let out = support::output_with_input(&mut cmd, group.root.path(), input);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "hook_input");
    };
    check(b"{}");
    check(br#"{"session_id":"receiver"}"#);
    check(br#"{"conversationId":7}"#);
    check(br#"{"conversationId":null}"#);
    check(b"not-json");
    check(b"[]");

    let mut cmd = group.command();
    cmd.args([
        "hook",
        "--provider",
        "antigravity",
        "--event",
        "user-prompt",
        "--hold",
        "1",
    ]);
    let held = SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10));
    assert_eq!(held.status.code(), Some(1), "{held:?}");
    let error: Value = serde_json::from_slice(&held.stderr).unwrap();
    assert_eq!(error["code"], "hook_usage");

    let empty_id = group.hook("antigravity", "stop", &json!({"conversationId": ""}));
    assert_eq!(empty_id.status.code(), Some(1), "{empty_id:?}");
    let error: Value = serde_json::from_slice(&empty_id.stderr).unwrap();
    assert_eq!(error["code"], "invalid_session_id");
}

#[cfg(unix)]
#[test]
fn antigravity_idle_stop_does_not_queue_a_codex_wake() {
    let group = Group::new();
    stub_queue(&group, "exit 0");
    let input = antigravity_input("receiver");
    let idle = group.hook("antigravity", "stop", &input);
    assert_eq!(
        serde_json::from_slice::<Value>(&idle.stdout).unwrap(),
        json!({})
    );

    let mut command = group.send_command("notice", "No wake.");
    command.env("PATH", group.root.bin());
    let send = SpawnedChild::spawn(&mut command).wait_within(Duration::from_secs(10));
    assert!(send.status.success(), "{send:?}");
    assert_no_wake(&group);

    let prompt = group.hook("antigravity", "user-prompt", &input);
    assert!(rendered("antigravity", "user-prompt", &prompt).contains("No wake."));
}

#[cfg(unix)]
#[test]
fn hooks_deliver_by_indexed_route_and_never_when_stale() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};
    use formation_store::{GroupId, HomeStore, SessionId};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    for group in ["g-23", "g-24"] {
        bare_group::open(&home, group);
    }

    let run_cli = |session: Option<&str>, args: &[&str], stdin_bytes: &[u8]| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &home)
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd.args(args);
        support::output_with_input(&mut cmd, root.path(), stdin_bytes)
    };

    // 1. Join seats purely in formation.sqlite3 (no rooms/, seats/, or sessions/ files).
    for (sess, seat) in [("chief", "chief"), ("cap-1", "captain")] {
        let out = run_cli(Some(sess), &["mail", "join", seat, "--group", "g-23"], b"");
        assert!(out.status.success(), "{out:?}");
    }
    assert!(home.join("formation.sqlite3").is_file());
    assert!(!home.join("sessions").exists());
    assert!(!home.join("rooms").exists());

    // Queue mail in g-23 for captain and deliver via Codex user-prompt hook.
    let g23 = GroupId::try_new("g-23").unwrap();
    HomeStore::open(&home)
        .unwrap()
        .write_group(&g23, |tx| {
            let _ = tx.messages().insert(
                "chief",
                "captain",
                "m1",
                "Indexed delivery.",
                1_700_000_000,
            )?;
            Ok(())
        })
        .unwrap();

    let prompt_in = serde_json::to_vec(&fixture("user-prompt", "cap-1")).unwrap();
    let delivered = run_cli(
        None,
        &["hook", "--provider", "codex", "--event", "user-prompt"],
        &prompt_in,
    );
    let text = rendered("codex", "user-prompt", &delivered);
    assert!(text.contains("Indexed delivery."), "{text}");
    assert!(!home.join("sessions").exists());
    assert!(!home.join("rooms").exists());
    // Second hook call is silent once delivered.
    silent(&run_cli(
        None,
        &["hook", "--provider", "codex", "--event", "user-prompt"],
        &prompt_in,
    ));

    // 2. Stale Claude Stop waiter resumes after seat rebind (generation 1 -> 2): never delivers.
    let mut stop_cmd = root.command(env!("CARGO_BIN_EXE_formation"));
    stop_cmd.env("FORMATION_HOME", &home).args([
        "hook",
        "--provider",
        "claude",
        "--event",
        "stop",
        "--hold",
        "30",
    ]);
    let mut stale_waiter =
        HookProcess::spawn_command(&mut stop_cmd, root.path(), &fixture("stop", "cap-1"));
    let sess_cap_1 = SessionId::try_new("cap-1").unwrap();
    stale_waiter.until(
        "claude waiter claims generation-1 lease",
        Duration::from_secs(5),
        || {
            let snap = HomeStore::open(&home).ok()?.read().ok()?;
            let group = snap.group(&g23).ok()?;
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            group
                .hook_waiter()
                .holds_lease_for_generation("captain", 1, 1, &sess_cap_1, now)
                .ok()?
                .then_some(())
        },
    );
    stale_waiter.freeze(&home.join("formation.sqlite3"));

    // Rebind captain to cap-2 (generation 2) and queue new mail.
    let rebound = run_cli(
        Some("cap-2"),
        &["mail", "join", "captain", "--group", "g-23"],
        b"",
    );
    assert!(rebound.status.success(), "{rebound:?}");
    HomeStore::open(&home)
        .unwrap()
        .write_group(&g23, |tx| {
            let _ = tx.messages().insert(
                "chief",
                "captain",
                "m2",
                "For generation 2 only.",
                1_700_000_010,
            )?;
            Ok(())
        })
        .unwrap();

    // Resumed stale waiter exits silently and leaves the message undelivered for generation 2.
    stale_waiter.signal(libc::SIGCONT);
    silent(&stale_waiter.wait_within("stale waiter exits silently", Duration::from_secs(5)));
    assert!(
        HomeStore::open(&home)
            .unwrap()
            .read()
            .unwrap()
            .group(&g23)
            .unwrap()
            .messages()
            .has_undelivered("captain")
            .unwrap()
    );
    let gen2_stop = run_cli(
        None,
        &["hook", "--provider", "codex", "--event", "stop"],
        &serde_json::to_vec(&fixture("stop", "cap-2")).unwrap(),
    );
    assert!(rendered("codex", "stop", &gen2_stop).contains("For generation 2 only."));

    // 3. Retired seat and closed group hooks never deliver.
    HomeStore::open(&home)
        .unwrap()
        .write_group(&g23, |tx| {
            let _ =
                tx.messages()
                    .insert("chief", "captain", "m3", "After retire.", 1_700_000_020)?;
            let _ = tx.seats().retire("captain", 2, 1_700_000_021)?;
            Ok(())
        })
        .unwrap();
    silent(&run_cli(
        None,
        &["hook", "--provider", "codex", "--event", "user-prompt"],
        &serde_json::to_vec(&fixture("user-prompt", "cap-2")).unwrap(),
    ));
    assert!(
        HomeStore::open(&home)
            .unwrap()
            .read()
            .unwrap()
            .group(&g23)
            .unwrap()
            .messages()
            .has_undelivered("captain")
            .unwrap()
    );

    // Close g-23 while chief still has undelivered mail -> chief hook is silent, mail undelivered.
    HomeStore::open(&home)
        .unwrap()
        .write(|tx| {
            let _ = tx.group(&g23)?.messages().insert(
                "captain",
                "chief",
                "m4",
                "After close.",
                1_700_000_025,
            )?;
            let rev = tx.groups().get(&g23)?.unwrap().revision;
            let _ = tx.groups().close(
                &g23,
                &CloseGroup {
                    expected_revision: rev,
                    kind: GroupCloseKind::Verified,
                    actor: Some("chief"),
                    reason: "done",
                    at: 1_700_000_030,
                    affected_ids: &[],
                    evidence_refs: &[],
                    successors: &[],
                },
            )?;
            Ok(())
        })
        .unwrap();
    silent(&run_cli(
        None,
        &["hook", "--provider", "codex", "--event", "user-prompt"],
        &serde_json::to_vec(&fixture("user-prompt", "chief")).unwrap(),
    ));
    assert!(
        HomeStore::open(&home)
            .unwrap()
            .read()
            .unwrap()
            .group(&g23)
            .unwrap()
            .messages()
            .has_undelivered("chief")
            .unwrap()
    );
}

/// Every shipped hook command as `(provider, event, command)`, read from the plugin templates
/// `formation init` embeds: Claude Code and Codex groups, and the Antigravity plugin's handlers.
#[cfg(unix)]
fn shipped_commands() -> Vec<(&'static str, &'static str, String)> {
    let claude: Value =
        serde_json::from_str(include_str!("../../../plugin/hooks/claude.json")).unwrap();
    let codex: Value =
        serde_json::from_str(include_str!("../../../plugin/hooks/codex.json")).unwrap();
    let antigravity: Value =
        serde_json::from_str(include_str!("../../../plugin/hooks.json")).unwrap();
    let grouped = |config: &Value, event: &str| {
        config["hooks"][event][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let handler = |event: &str| {
        antigravity["formation"][event][0]["command"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    vec![
        (
            "claude",
            "user-prompt",
            grouped(&claude, "UserPromptSubmit"),
        ),
        ("claude", "stop", grouped(&claude, "Stop")),
        ("codex", "user-prompt", grouped(&codex, "UserPromptSubmit")),
        ("codex", "stop", grouped(&codex, "Stop")),
        ("antigravity", "user-prompt", handler("PreInvocation")),
        ("antigravity", "stop", handler("Stop")),
    ]
}

/// Run one shipped hook command through `sh` against `home`. The environment names a bound
/// session that is not the input's, so only the host input can identify the recipient.
#[cfg(unix)]
fn run_shipped(root: &TempRoot, home: &std::path::Path, command: &str, input: &Value) -> Output {
    let mut cmd = root.command("sh");
    cmd.env("FORMATION_HOME", home)
        .env("CODEX_THREAD_ID", "sender")
        .args(["-c", command]);
    support::output_with_input(&mut cmd, root.path(), &serde_json::to_vec(input).unwrap())
}

/// A hook that found nothing to deliver: no output, or `{}` for Antigravity.
fn quiet(provider: &str, out: &Output) {
    if provider == "antigravity" {
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
            json!({})
        );
    } else {
        silent(out);
    }
}

/// A shipped hook names only its provider and event; each session's own binding selects its group.
#[cfg(unix)]
#[test]
fn shipped_hooks_name_no_group_and_deliver_on_each_sessions_own_binding() {
    let group = Group::new();
    link_formation(&group);
    group.join_in("chief", "chief", "g-23");
    group.join_in("captain", "captain", "g-23");

    for (provider, event, command) in shipped_commands() {
        assert!(
            command.contains(&format!(
                "exec formation hook --provider {provider} --event {event}"
            )),
            "{command}"
        );
        for selector in ["--group", "--as", "FORMATION_"] {
            assert!(!command.contains(selector), "{command}");
        }
        let trial_body = format!("Trial {provider} {event}.");
        let group_body = format!("Group {provider} {event}.");
        group.send(&format!("trial-{provider}-{event}"), &trial_body);
        group.send_from(
            "chief",
            "captain",
            &format!("group-{provider}-{event}"),
            &group_body,
        );

        let trial = run_shipped(
            &group.root,
            group.root.path(),
            &command,
            &host_input(provider, event, "receiver"),
        );
        let trial = rendered(provider, event, &trial);
        assert!(trial.contains(&trial_body), "{trial}");
        assert!(!trial.contains(&group_body), "{trial}");

        let group = run_shipped(
            &group.root,
            group.root.path(),
            &command,
            &host_input(provider, event, "captain"),
        );
        let group = rendered(provider, event, &group);
        assert!(group.contains(&group_body), "{group}");
        assert!(!group.contains(&trial_body), "{group}");
    }
}

/// A home database error refuses every hook, send and wake, even beside an old session pointer.
#[cfg(unix)]
#[test]
fn a_home_database_error_refuses_every_hook_send_and_wake() {
    use formation_store::SessionId;
    use std::os::unix::fs::PermissionsExt;

    let group = Group::new();
    stub_queue(&group, "exit 0");
    silent(&group.hook("codex", "stop", &fixture("stop", "receiver")));
    let session = SessionId::try_new("receiver").unwrap();
    let old = legacy_room::seed_sql(
        &group.root.path().join("rooms/old"),
        "INSERT INTO seats (name, session_id, seen) VALUES ('captain', 'receiver', 0);
         INSERT INTO messages (sender, recipient, id, body, sent)
         VALUES ('chief', 'captain', 'old', 'Old mail.', 1);",
    );
    let sessions = group.root.path().join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join(session.as_str()), "old").unwrap();

    let db = group.db();
    for suffix in ["-wal", "-shm", ""] {
        let path = group.root.path().join(format!("formation.sqlite3{suffix}"));
        if path.exists() {
            std::fs::remove_file(path).unwrap();
        }
    }
    std::fs::write(&db, vec![0x5a_u8; 4096]).unwrap();
    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    for (provider, event) in [
        ("claude", "stop"),
        ("codex", "user-prompt"),
        ("codex", "stop"),
        ("antigravity", "user-prompt"),
    ] {
        let out = group.hook(provider, event, &host_input(provider, event, "receiver"));
        assert_eq!(out.status.code(), Some(1), "{provider} {event}: {out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "mail_database", "{error}");
    }
    let send = SpawnedChild::spawn(&mut group.send_command("error-send", "No fallback send."))
        .wait_within(Duration::from_secs(10));
    assert_eq!(send.status.code(), Some(1), "{send:?}");
    let error: Value = serde_json::from_slice(&send.stderr).unwrap();
    assert_eq!(error["code"], "mail_database", "{error}");
    assert_no_wake(&group);
    assert!(
        old.read_compat()
            .unwrap()
            .messages()
            .unread("captain")
            .unwrap()
            .iter()
            .any(|msg| msg.id == "old" && msg.delivered.is_none())
    );

    // Without a home database the session is bound nowhere: the old pointer routes nothing.
    std::fs::remove_file(&db).unwrap();
    silent(&group.hook("codex", "user-prompt", &fixture("user-prompt", "receiver")));
}

/// Each supported provider either qualifies pickup of group mail or reports its gap:
/// Claude's Stop hold rewakes on a send, Codex queues one wake for its idle binding, and
/// Antigravity has no idle wake, so its mail waits for the next turn. No provider stands in
/// for another.
#[cfg(unix)]
#[test]
fn hooks_qualify_pickup_per_provider_or_report_the_capability_gap() {
    let home = Home::new();
    home.record_queue();
    home.join("c23", "chief", "g-23");
    for (session, seat) in [("s-claude", "cl"), ("s-codex", "cx"), ("s-agy", "ag")] {
        home.join(session, seat, "g-23");
    }

    // Claude: the shipped Stop hold claims its lease, then wakes the chat with a later send.
    let mut cmd = home.hook_command("claude", "stop", 30);
    let mut waiter =
        HookProcess::spawn_command(&mut cmd, &home.dir(), &fixture("stop", "s-claude"));
    waiter.until("claude waiter holds", Duration::from_secs(10), || {
        let seat = home.seat("g-23", "cl");
        (seat.hook_provider == Some(formation_store::contract::HookProvider::Claude)
            && seat.hook_busy == Some(false))
        .then_some(())
    });
    home.sent("c23", "cl", "to-claude", "Claude pickup.");
    let out = waiter.wait_within("claude waiter delivers", Duration::from_secs(10));
    assert!(rendered("claude", "stop", &out).contains("Claude pickup."));
    assert!(home.take_wakes().is_empty());

    // Codex: an idle binding gets one queued wake; its next prompt carries the envelope.
    silent(&home.hook("codex", "user-prompt", "s-codex"));
    silent(&home.hook("codex", "stop", "s-codex"));
    home.sent("c23", "cx", "to-codex", "Codex pickup.");
    assert_eq!(home.take_wakes(), ["s-codex"]);
    assert!(
        home.delivered("codex", "user-prompt", "s-codex")
            .contains("Codex pickup.")
    );

    // Antigravity: an idle Stop queues nothing; the next turn's prompt hook hands it over.
    quiet("antigravity", &home.hook("antigravity", "stop", "s-agy"));
    home.sent("c23", "ag", "to-agy", "Antigravity next turn.");
    assert!(home.take_wakes().is_empty());
    assert!(home.undelivered("g-23", "ag"));
    assert!(
        home.delivered("antigravity", "user-prompt", "s-agy")
            .contains("Antigravity next turn.")
    );

    // A Claude seat idle after its own hook is never woken through Codex's queue.
    quiet("claude", &home.hook("claude", "stop", "s-claude"));
    home.sent("c23", "cl", "claude-idle", "No Codex wake for Claude.");
    assert!(home.take_wakes().is_empty());
    assert!(
        home.delivered("claude", "user-prompt", "s-claude")
            .contains("No Codex wake for Claude.")
    );
    home.assert_database_only();
}

/// Hooks and wakes follow only the current binding of one group: two groups with the same seat
/// IDs stay isolated, a conflicting join changes nothing, a superseded or retired binding and a
/// missing one deliver nothing, and watch state resolves from the group's own records with no
/// seat folder or group directory. A hook never records a binding or creates the home.
#[cfg(unix)]
#[test]
fn hooks_and_wakes_stay_on_the_current_binding_of_one_group() {
    use formation_store::SessionId;
    use formation_store::contract::NewWatch;

    let home = Home::new();
    for provider in ["claude", "codex", "antigravity"] {
        for event in EVENTS {
            quiet(provider, &home.hook(provider, event, "nobody"));
        }
    }
    assert!(!home.dir().exists());

    home.record_queue();
    for (session, seat, group) in [
        ("c23", "chief", "g-23"),
        ("k23", "captain", "g-23"),
        ("c24", "chief", "g-24"),
        ("k24", "captain", "g-24"),
    ] {
        home.join(session, seat, group);
    }
    for session in ["k23", "k24"] {
        silent(&home.hook("codex", "user-prompt", session));
        silent(&home.hook("codex", "stop", session));
    }

    // Same seat ID in two groups: each send wakes and reaches only its own group's occupant.
    home.sent("c24", "captain", "for-24", "For g-24.");
    assert_eq!(home.take_wakes(), ["k24"]);
    silent(&home.hook("codex", "stop", "k23"));
    assert!(
        home.delivered("codex", "user-prompt", "k24")
            .contains("For g-24.")
    );
    home.sent("c23", "captain", "for-23", "For g-23.");
    assert_eq!(home.take_wakes(), ["k23"]);
    silent(&home.hook("codex", "stop", "k24"));
    let text = home.delivered("codex", "user-prompt", "k23");
    assert!(
        text.contains("For g-23.") && !text.contains("For g-24."),
        "{text}"
    );

    // A conflicting join leaves both bindings as they were.
    let conflict = home.run("k23", &["mail", "join", "captain", "--group", "g-24"]);
    assert_eq!(conflict.status.code(), Some(1), "{conflict:?}");
    let error: Value = serde_json::from_slice(&conflict.stderr).unwrap();
    assert_eq!(error["code"], "cross_group_conflict");
    silent(&home.hook("codex", "stop", "k23"));
    home.sent("c24", "captain", "still-24", "Still g-24.");
    assert_eq!(home.take_wakes(), ["k24"]);
    silent(&home.hook("codex", "stop", "k23"));
    assert!(
        home.delivered("codex", "user-prompt", "k24")
            .contains("Still g-24.")
    );

    // Watch state is the group's own: a stopped reader in g-23 notifies only g-23's captain.
    home.store()
        .write_group(&home.group("g-23"), |tx| {
            let _ = tx.watch().put(&NewWatch {
                recipient: "captain",
                name: "ci",
                command: "true",
                cwd: "/project",
                every: 60,
                added_by: "chief",
                added_at: 1,
            })?;
            let _ = tx.watch_reader().register("chief", 1, 1, 2)?;
            Ok(())
        })
        .unwrap();
    silent(&home.hook("codex", "stop", "k24"));
    let notice = home.delivered("codex", "stop", "k23");
    assert!(notice.contains("Start a reader"), "{notice}");
    silent(&home.hook("codex", "stop", "k24"));
    silent(&home.hook("codex", "stop", "k23"));

    // A superseded binding delivers nothing and is never woken; its successor is.
    let successor = SessionId::try_new("k23b").unwrap();
    home.store()
        .write_group(&home.group("g-23"), |tx| {
            let _ = tx.seats().bind("captain", Some(&successor))?;
            Ok(())
        })
        .unwrap();
    assert_eq!(home.seat("g-23", "captain").generation, 2);
    home.sent("c23", "captain", "for-successor", "For the successor.");
    assert!(home.take_wakes().is_empty());
    for provider in ["claude", "codex", "antigravity"] {
        quiet(provider, &home.hook(provider, "user-prompt", "k23"));
    }
    assert!(home.undelivered("g-23", "captain"));
    assert!(
        home.delivered("codex", "user-prompt", "k23b")
            .contains("For the successor.")
    );
    silent(&home.hook("codex", "stop", "k23b"));
    home.sent("c23", "captain", "wake-successor", "Wake the successor.");
    assert_eq!(home.take_wakes(), ["k23b"]);
    silent(&home.hook("codex", "stop", "k23"));
    assert!(
        home.delivered("codex", "user-prompt", "k23b")
            .contains("Wake the successor.")
    );

    // A retired seat keeps its undelivered mail out of every hook and every wake.
    silent(&home.hook("codex", "stop", "k24"));
    let generation = home.seat("g-24", "captain").generation;
    home.store()
        .write_group(&home.group("g-24"), |tx| {
            let _ = tx.messages().insert(
                "chief",
                "captain",
                "retired",
                "After retire.",
                1_700_000_000,
            )?;
            let _ = tx.seats().retire("captain", generation, 1_700_000_001)?;
            Ok(())
        })
        .unwrap();
    let refused = home.send("c24", "captain", "to-retired", "Refused.");
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(home.take_wakes().is_empty());
    for provider in ["claude", "codex", "antigravity"] {
        for event in EVENTS {
            quiet(provider, &home.hook(provider, event, "k24"));
            quiet(provider, &home.hook(provider, event, "nobody"));
        }
    }
    assert!(home.undelivered("g-24", "captain"));
    home.assert_database_only();
}

/// `mail who` `seen` and `mail send` `recipient_seen` name the same recent activity.
fn assert_hook_activity(group: &Group, id: &str, state: &str) {
    let who = group.mail("sender", &["who"]);
    let captain = who["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "captain")
        .unwrap();
    assert_eq!(captain["recipient_state"], state, "{captain}");
    let seen = captain["seen"].clone();
    let stamp = seen
        .as_str()
        .unwrap_or_else(|| panic!("captain seen was not refreshed: {captain}"));
    assert!(recent_activity(stamp), "{stamp}");
    let sent = group.send(id, "After the hook.");
    assert_eq!(sent["recipient_state"], state, "{sent}");
    assert_eq!(sent["recipient_seen"], seen, "{sent}");
}

fn recent_activity(stamp: &str) -> bool {
    let Ok(seen) =
        time::OffsetDateTime::parse(stamp, &time::format_description::well_known::Rfc3339)
    else {
        return false;
    };
    let age = time::OffsetDateTime::now_utc() - seen;
    age >= time::Duration::ZERO && age < time::Duration::minutes(2)
}

#[test]
fn hook_turn_starts_and_codex_stop_refresh_seat_activity() {
    for provider in ["claude", "codex", "antigravity"] {
        let group = Group::new();
        let input = if provider == "antigravity" {
            antigravity_input("receiver")
        } else {
            fixture("user-prompt", "receiver")
        };
        let out = group.hook(provider, "user-prompt", &input);
        assert!(out.status.success(), "{provider}: {out:?}");
        assert_hook_activity(&group, &format!("after-{provider}"), "working");
    }

    let group = Group::new();
    silent(&group.hook("codex", "stop", &fixture("stop", "receiver")));
    assert_hook_activity(&group, "after-codex-stop", "listening");
}

#[cfg(unix)]
#[test]
fn claude_stop_immediate_delivery_refreshes_seat_activity() {
    let group = Group::new();
    group.send("waiting", "Deliver now.");
    let started = Instant::now();
    let stop = HookProcess::spawn(&group, "claude", "stop", 30, &fixture("stop", "receiver"));
    let out = stop.wait_within("claude stop delivers at once", Duration::from_secs(5));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "immediate delivery waited {:?}",
        started.elapsed()
    );
    assert!(rendered("claude", "stop", &out).contains("Deliver now."));
    assert_hook_activity(&group, "after-claude-stop", "working");
}

#[test]
fn antigravity_stop_delivery_refreshes_seat_activity() {
    let group = Group::new();
    group.send("waiting", "Deliver on stop.");
    let stop = group.hook("antigravity", "stop", &antigravity_input("receiver"));
    assert!(
        rendered("antigravity", "stop", &stop).contains("Deliver on stop."),
        "{stop:?}"
    );
    assert_hook_activity(&group, "after-antigravity-stop", "working");
}

#[test]
fn antigravity_idle_stop_stays_away_without_inbox_polling() {
    let group = Group::new();
    let idle = group.hook("antigravity", "stop", &antigravity_input("receiver"));
    assert_eq!(idle.status.code(), Some(0), "{idle:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&idle.stdout).unwrap(),
        json!({})
    );

    let sent = group.send("after-stop", "Still idle.");
    assert_eq!(sent["recipient_state"], "away", "{sent}");
    assert_eq!(sent["recipient_seen"], Value::Null, "{sent}");
    let who = group.mail("sender", &["who"]);
    let captain = who["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["name"] == "captain")
        .unwrap();
    assert_eq!(captain["recipient_state"], "away", "{captain}");
    assert_eq!(captain["seen"], Value::Null, "{captain}");
}
