//! Cross-group request carry behavior through the shipped CLI.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "unrecoverable integration fixture errors"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::{Value, json};

use support::bare_group;
use support::request::{
    ADVISOR, COLONEL, Group, LIEUTENANT, OPEN, WEB_LIEUTENANT, WORKER, general_mail, open_on,
    parse, run, success, two_workspace_roster,
};
use support::staffed;

#[test]
fn carry_requires_a_destination_roster_and_leaves_both_groups_unchanged() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let source = group.json(Some(LIEUTENANT), OPEN);
    let source_id = source["id"].as_str().unwrap();
    let source_before = group.request_debug("trial", source_id);

    bare_group::open(&group.home(), "tomorrow");
    let mut join = group.command();
    join.env(
        "CLAUDE_CODE_SESSION_ID",
        format!("session-{LIEUTENANT}-tomorrow"),
    )
    .args(["mail", "join", LIEUTENANT, "--group", "tomorrow"]);
    success(run(&mut join));

    assert_eq!(group.request_count("tomorrow"), 0);

    let mut carry = group.command();
    carry
        .env(
            "CLAUDE_CODE_SESSION_ID",
            format!("session-{LIEUTENANT}-tomorrow"),
        )
        .args([
            "request", "carry", "--group", "tomorrow", "--from", "trial", "--json",
        ]);
    let out = run(&mut carry);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty());
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "no_roster", "{error}");

    assert_eq!(group.request_count("tomorrow"), 0);
    assert_eq!(group.request_debug("trial", source_id), source_before);
}

#[test]
fn carry_takes_a_closed_groups_open_requests_and_refuses_a_closed_destination() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let pending = group.json(Some(LIEUTENANT), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    group.close("trial");
    let source_before = group.request_debug("trial", pending_id);

    // A closed source carries its open request into an open destination, and stays unchanged.
    group.join_in(COLONEL, "tomorrow");
    group.apply_in("tomorrow", &group.default_roster());
    let carried = group.carry_as_general("tomorrow");
    assert_eq!(carried.as_array().unwrap().len(), 1, "{carried}");
    assert_eq!(carried[0]["id"], pending_id);
    assert_eq!(group.request_debug("trial", pending_id), source_before);

    // A closed destination refuses the carry, even with an open source, and stores nothing.
    group.join_in(COLONEL, "later");
    group.apply_in("later", &group.default_roster());
    group.close("later");
    let mut carry = group.command();
    carry.args([
        "request", "carry", "--group", "later", "--from", "trial", "--json",
    ]);
    let out = support::on_terminal(carry);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], "group_state", "{error}");
    assert_eq!(group.request_count("later"), 0);
    assert_eq!(group.request_debug("trial", pending_id), source_before);
}

#[test]
fn carry_preserves_open_history_and_maps_missing_holders() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply_roster();
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(
        Some(LIEUTENANT),
        &["advise", id, "--recommend", "b", "--note", "context"],
    );
    let closed = group.json(Some(LIEUTENANT), OPEN);
    let closed_id = closed["id"].as_str().unwrap();
    group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            closed_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    group.join_in(COLONEL, "tomorrow");
    let roster = json!({
        "version": 2,
        "seats": [{"name": COLONEL, "role": "colonel", "host": "claude-desktop"}],
        "routes": []
    });
    group.apply_in("tomorrow", &roster);
    let carry = || {
        let mut cmd = group.command();
        cmd.args([
            "request", "carry", "--group", "tomorrow", "--from", "trial", "--as", COLONEL, "--json",
        ]);
        parse(run(&mut cmd))
    };
    let carried = carry();
    assert_eq!(carried.as_array().unwrap().len(), 1);
    assert_eq!(carried[0]["id"], id);
    assert_eq!(carried[0]["holder"], "general");
    assert_eq!(carried[0]["holder_kind"], "general");
    assert_eq!(carried[0]["advice"][0]["note"], "context");
    assert_eq!(general_mail(&group, "tomorrow", id).len(), 1);
    assert_eq!(carry(), json!([]));
}

#[test]
fn carry_restores_the_general_inbox_entry_and_settling_clears_only_the_destination() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(COLONEL), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], "general");
    assert_eq!(general_mail(&group, "trial", id).len(), 1);

    group.join_in(COLONEL, "tomorrow");
    let roster = json!({
        "version": 2,
        "seats": [{"name": COLONEL, "role": "colonel", "host": "claude-desktop"}],
        "routes": []
    });
    group.apply_in("tomorrow", &roster);
    let carry = || {
        let mut cmd = group.command();
        cmd.args([
            "request", "carry", "--group", "tomorrow", "--from", "trial", "--as", COLONEL, "--json",
        ]);
        parse(run(&mut cmd))
    };
    assert_eq!(carry()[0]["id"], id);
    assert_eq!(carry(), json!([]));

    let mut waiting_cmd = group.command();
    waiting_cmd.args([
        "request",
        "list",
        "--group",
        "tomorrow",
        "--waiting",
        "general",
        "--json",
    ]);
    let waiting = parse(run(&mut waiting_cmd));
    assert_eq!(waiting[0]["id"], id);
    let destination = general_mail(&group, "tomorrow", id);
    assert_eq!(destination.len(), 1, "{destination:?}");
    assert_carried_sender(&group, id);

    let mut settle_cmd = group.command();
    settle_cmd
        .env(
            "CLAUDE_CODE_SESSION_ID",
            Group::session("tomorrow", COLONEL),
        )
        .args([
            "request",
            "settle",
            id,
            "--group",
            "tomorrow",
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ]);
    success(run(&mut settle_cmd));
    assert!(general_mail(&group, "tomorrow", id).is_empty());
    assert_eq!(general_mail(&group, "trial", id).len(), 1);
}

/// The carried envelope names the operator's seat, never the roster's colonel who took no part.
fn assert_carried_sender(group: &Group, id: &str) {
    let mail = |args: &[&str]| {
        let mut command = group.command();
        command.args(["mail", "--group", "tomorrow"]).args(args);
        support::on_terminal(command)
    };
    let senders = |args: &[&str]| {
        let out = mail(args);
        assert!(out.status.success(), "{}", out.stderr);
        let doc: Value = serde_json::from_str(&out.stdout).unwrap();
        doc["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["body"].as_str().unwrap().contains(id))
            .map(|message| message["sender"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(senders(&["log", "--json"]), ["general"]);
    assert_eq!(senders(&["inbox", "--json"]), ["general"]);
    let text = mail(&["inbox"]);
    assert!(text.status.success(), "{}", text.stderr);
    assert!(
        text.stdout.contains(id) && !text.stdout.contains(COLONEL),
        "{}",
        text.stdout
    );
}

fn request_mail(group: &Group, group_name: &str, seat: &str, id: &str, verb: &str) -> usize {
    group
        .read(group_name, |group| group.messages().unread(seat))
        .iter()
        .filter(|message| message.request_id.as_deref() == Some(id) && message.body.contains(verb))
        .count()
}

#[test]
fn carried_requests_skip_unjoined_asker_and_prior_settler() {
    use formation_store::contract::RequestState;

    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    let mut roster = group.default_roster();
    roster["seats"].as_array_mut().unwrap().push(json!({
        "name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
        "workspace": "web", "reports_to": COLONEL
    }));
    group.apply(&roster);
    let delegated = group.json(
        Some(WORKER),
        &open_on("delegated", &["--binds", "app", "--binds", "web"]),
    );
    let general = group.json(
        Some(WORKER),
        &open_on("general", &["--binds", "app", "--binds", "web"]),
    );
    let delegated_id = delegated["id"].as_str().unwrap();
    let general_id = general["id"].as_str().unwrap();

    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        group.join_in(seat, "tomorrow");
    }
    group.apply_in("tomorrow", &two_workspace_roster());
    parse(group.request_in(
        "tomorrow",
        None,
        &["carry", "--from", "trial", "--as", COLONEL, "--json"],
    ));
    let mut grant = group.command();
    grant.args([
        "grant",
        "add",
        "--group",
        "tomorrow",
        "--json",
        "--to",
        COLONEL,
        "--class",
        "design",
        "--workspace",
        "all",
        "--limit",
        "reversible settings",
        "--source",
        "operator chat",
    ]);
    support::general::json_of(&support::on_terminal(grant));

    let settled = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["settle", delegated_id, "--option", "a", "--json"],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, delegated_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", WORKER, delegated_id, "settled"),
        0
    );

    let settled = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &[
            "settle",
            general_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
            "--json",
        ],
    ));
    assert_eq!(settled["state"], "settled");
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, general_id, "settled"),
            1
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", WORKER, general_id, "settled"),
        0
    );

    // Model a historical settlement by a seat absent from this group.
    staffed::write(&group.home(), "tomorrow", |tx| {
        let mut request = tx.requests().get(general_id)?.unwrap();
        if let RequestState::Settled(settlement) = &mut request.state {
            settlement.seat = ADVISOR.to_owned();
        } else {
            panic!("expected settlement");
        }
        tx.requests().update(&request)
    });
    let reopened = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["reopen", general_id, "--general", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, ADVISOR] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, general_id, "reopened"),
            0
        );
    }
    assert_eq!(
        request_mail(&group, "tomorrow", "general", general_id, "reopened"),
        1
    );

    // Joined asker and prior settler still receive their reopen envelopes.
    group.join_in(WORKER, "tomorrow");
    let reopened = parse(group.request_in(
        "tomorrow",
        Some(COLONEL),
        &["reopen", delegated_id, "--general", "--json"],
    ));
    assert_eq!(reopened["state"], "open");
    for seat in [WORKER, COLONEL, "general"] {
        assert_eq!(
            request_mail(&group, "tomorrow", seat, delegated_id, "reopened"),
            1
        );
    }
}
