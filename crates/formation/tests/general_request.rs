//! General integration tests.
#![cfg(unix)]
#![allow(clippy::unwrap_used, reason = "fixture failures should panic")]
#![allow(
    clippy::disallowed_methods,
    reason = "test fixtures run the built binary"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use serde_json::{Value, json};

use support::bare_group;
use support::general::{
    COLONEL, Home, LIEUTENANT, OPEN_REQUEST, code, json_of, refused, terminal_refused,
};

#[test]
fn a_passed_request_lands_in_the_generals_mailbox_and_terminal_settlement_clears_both() {
    let home = Home::new();
    home.apply_roster("trial");

    // Plain colonel mail stays unacknowledged when a passed request is settled.
    home.ok(
        COLONEL,
        &[
            "send",
            "general",
            "--id",
            "plain-1",
            "--body",
            "Shift update.",
        ],
    );

    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["holder"], "colonel");

    let passed = home.request_ok(COLONEL, &["pass", id, "--recommend", "a"]);
    assert_eq!(passed["holder"], "general");
    assert_eq!(passed["holder_kind"], "general");

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let messages = inbox["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "{messages:?}");
    let req_mail: Vec<_> = messages
        .iter()
        .filter(|message| message["body"].as_str().unwrap().contains(id))
        .collect();
    assert_eq!(req_mail.len(), 1, "{messages:?}");
    assert_eq!(req_mail[0]["sender"], "colonel");

    let waiting = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--group",
            "trial",
            "--json",
            "list",
            "--waiting",
            "general",
        ],
    ));
    let waiting_rows = waiting.as_array().unwrap();
    assert_eq!(waiting_rows.len(), 1);
    assert_eq!(waiting_rows[0]["id"], id);

    // Advising an general-held request from a non-colonel seat succeeds without mailing general.
    home.request_ok(
        LIEUTENANT,
        &["advise", id, "--recommend", "b", "--note", "Extra context"],
    );
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Settling from the terminal needs no grant and no `--source`.
    let settled = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--group", "trial", "--json", "settle", id, "--option", "a",
        ],
    ));
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "general");
    assert_eq!(settled["settlement"]["option"], "a");
    assert_eq!(settled["settlement"]["grant_id"], Value::Null);
    assert_eq!(settled["settlement"]["terminal"], true);
    assert!(settled["settlement"].get("source").is_none());
    assert!(settled["settlement"].get("entered_by").is_none());
    assert!(settled["settlement"].get("relayed_by").is_none());
    assert!(settled["settlement"].get("self_entered").is_none());

    let shown_json =
        json_of(&home.terminal_cmd(None, &["request", "--group", "trial", "--json", "show", id]));
    assert_eq!(shown_json["settlement"]["seat"], "general");
    assert_eq!(shown_json["settlement"]["terminal"], true);

    let shown_text = home.terminal_cmd(None, &["request", "--group", "trial", "show", id]);
    assert!(shown_text.status.success(), "{}", shown_text.stderr);
    assert!(
        shown_text
            .stdout
            .contains("settled   a, by general (from a terminal) at "),
        "{}",
        shown_text.stdout
    );
    assert!(
        shown_text.stdout.contains("(grant general)"),
        "{}",
        shown_text.stdout
    );

    // The request's envelope is gone from the general's inbox; plain mail stays.
    let inbox_after = json_of(&home.terminal(None, &["inbox"]));
    let after_messages = inbox_after["messages"].as_array().unwrap();
    assert_eq!(after_messages.len(), 1, "{after_messages:?}");
    assert_eq!(after_messages[0]["id"], "plain-1");

    let log = json_of(&home.terminal(None, &["log"]));
    let messages = log["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 5);
    assert!(
        messages[..4]
            .iter()
            .all(|message| message["request_id"] == id)
    );
    assert_eq!(messages[4]["request_id"], Value::Null);
    let threads = json_of(&home.terminal(None, &["log", "--threads"]));
    assert_eq!(threads["total"], 2);
    assert_eq!(threads["threads"][0]["count"], 4);
    assert_eq!(threads["threads"][1]["count"], 1);

    let waiting_after = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--group",
            "trial",
            "--json",
            "list",
            "--waiting",
            "general",
        ],
    ));
    assert_eq!(waiting_after, json!([]));

    // The asker (and bound lieutenant) and the colonel each receive one terminal-marked
    // envelope from the general.
    for seat in [LIEUTENANT, COLONEL] {
        let inbox = home.ok(seat, &["inbox"]);
        let notices: Vec<_> = inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| {
                message["sender"] == "general" && message["body"].as_str().unwrap().contains(id)
            })
            .collect();
        assert_eq!(notices.len(), 1, "{seat}: {inbox}");
        assert_eq!(notices[0]["request_id"], id);
        assert_eq!(notices[0]["terminal"], true);
    }

    let settle_event = home
        .audit()
        .into_iter()
        .rev()
        .find(|event| event["command"] == "request settle")
        .unwrap();
    assert_eq!(settle_event["caller"], "general");
    assert_eq!(settle_event["terminal"], true);
    assert_eq!(settle_event["target"], id);
}

#[test]
fn request_and_grant_terminal_commands_use_the_only_active_group() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(COLONEL, &["pass", id]);

    let waiting = home.terminal_cmd(None, &["request", "--json", "list", "--waiting", "general"]);
    assert!(waiting.status.success(), "{}", waiting.stderr);
    let requests: Value = serde_json::from_str(&waiting.stdout).unwrap();
    assert_eq!(requests.as_array().unwrap().len(), 1, "{requests}");
    assert_eq!(requests[0]["id"], id);

    let grant = home.terminal_cmd(
        None,
        &[
            "grant",
            "add",
            "--to",
            "colonel",
            "--class",
            "direction",
            "--workspace",
            "all",
            "--json",
        ],
    );
    assert!(grant.status.success(), "{}", grant.stderr);
    let grant: Value = serde_json::from_str(&grant.stdout).unwrap();
    assert_eq!(grant["source"], "general");
}

#[test]
fn a_non_colonel_request_without_a_parent_is_refused_and_retries_once_a_parent_is_set() {
    let home = Home::new();
    let worker = home.piped(
        Some("worker-session"),
        &["join", "worker", "--group", "trial"],
    );
    assert!(worker.status.success(), "{worker:?}");
    let roster = |worker: Value| {
        json!({
            "version": 2,
            "seats": [
                {"name": "colonel", "role": "colonel", "host": "claude-desktop"},
                {"name": "lieutenant", "role": "lieutenant", "host": "claude-desktop",
                 "workspace": "app", "reports_to": "colonel"},
                worker
            ],
            "routes": []
        })
    };
    home.apply_roster_value(
        "trial",
        &roster(json!({"name": "worker", "role": "sergeant", "host": "headless"})),
    );

    let out = home
        .command(Some("worker-session"))
        .args(["request", "--group", "trial", "--json"])
        .args(OPEN_REQUEST)
        .output()
        .unwrap();
    refused(&out, "request_parent_required");
    let message = String::from_utf8_lossy(&out.stderr);
    assert!(message.contains("reports_to"), "{message}");
    assert_eq!(home.request_ok(COLONEL, &["list"]), json!([]));
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(home.ok(LIEUTENANT, &["inbox"])["messages"], json!([]));

    // A parentless worker with its own authority can still open and settle in one step.
    // `--settle` is not routed, so it is not refused for want of a parent.
    let settled = home
        .command(Some("worker-session"))
        .args(["request", "--group", "trial", "--json"])
        .args(OPEN_REQUEST)
        .args(["--settle", "a"])
        .output()
        .unwrap();
    assert_ne!(
        code(&settled.stderr),
        "request_parent_required",
        "{settled:?}"
    );

    home.apply_roster_value(
        "trial",
        &roster(json!({
            "name": "worker", "role": "sergeant", "host": "headless", "reports_to": "lieutenant"
        })),
    );
    let opened = home.request_ok("worker-session", OPEN_REQUEST);
    assert_eq!(opened["state"], "open");
    assert_eq!(opened["holder"], "lieutenant");
    let inbox = home.ok(LIEUTENANT, &["inbox"]);
    assert_eq!(inbox["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
}

#[test]
fn terminal_settlement_refuses_chat_only_general_source_flags() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(COLONEL, &["pass", id]);

    terminal_refused(
        &home.terminal_cmd(
            None,
            &[
                "request",
                "--group",
                "trial",
                "--json",
                "settle",
                id,
                "--option",
                "a",
                "--general",
                "--source",
                "colonel chat 12:00",
            ],
        ),
        "source_from_terminal",
    );

    let still_open = home.request_ok(COLONEL, &["show", id]);
    assert_eq!(still_open["state"], "open");
    assert_eq!(still_open["holder"], "general");
    let inbox = json_of(&home.terminal(None, &["inbox"]));
    assert_eq!(inbox["messages"].as_array().unwrap().len(), 1);
}

#[test]
fn chat_settlement_from_a_joined_seat_keeps_source_and_clears_the_generals_inbox() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(COLONEL, &["pass", id]);
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let settled = home.request_ok(
        COLONEL,
        &[
            "settle",
            id,
            "--option",
            "b",
            "--general",
            "--source",
            "colonel chat 14:00",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "general");
    assert_eq!(settled["settlement"]["source"], "colonel chat 14:00");
    assert_eq!(settled["settlement"]["entered_by"], "colonel");
    assert_eq!(settled["settlement"]["relayed_by"], "colonel");
    assert_eq!(settled["settlement"]["self_entered"], false);
    assert!(settled["settlement"].get("terminal").is_none());

    let shown = home.terminal_cmd(None, &["request", "--group", "trial", "show", id]);
    assert!(shown.status.success(), "{}", shown.stderr);
    assert!(
        shown
            .stdout
            .contains("settled   b, by general, relayed by colonel at "),
        "{}",
        shown.stdout
    );
    assert!(!shown.stdout.contains("(grant general)"));
    assert!(!shown.stdout.contains("self-entered"));
    assert!(shown.stdout.contains("source    colonel chat 14:00"));
    assert!(shown.stdout.contains("entered   colonel"));
    assert!(!shown.stdout.contains("from a terminal"));

    // Settling through chat also clears the general's inbox envelope and waiting queue.
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(
        home.request_ok(COLONEL, &["list", "--waiting", "general"]),
        json!([])
    );

    let lieutenant_inbox = home.ok(LIEUTENANT, &["inbox"]);
    let notice = &lieutenant_inbox["messages"][0];
    assert_eq!(notice["sender"], "colonel");
    assert!(
        notice["body"]
            .as_str()
            .unwrap()
            .contains("settled with the general's answer, relayed by colonel."),
        "{notice}"
    );
    assert!(notice.get("terminal").is_none());
}

#[test]
fn the_general_lists_every_answer_a_seat_recorded_and_can_reopen_one() {
    let home = Home::new();
    home.apply_roster("trial");
    let open = |reference: &str| {
        let mut args = OPEN_REQUEST.to_vec();
        let at = args.iter().position(|arg| *arg == "--record").unwrap() + 1;
        args[at] = reference;
        let opened = home.request_ok(LIEUTENANT, &args);
        opened["id"].as_str().unwrap().to_owned()
    };
    let settle = |session: &str, id: &str, words: &str| {
        let args = ["settle", id, "--option", "a", "--general", "--source"];
        home.request_ok(session, &[&args[..], &[words]].concat())
    };
    let terminal =
        |args: &[&str]| home.terminal_cmd(None, &[&["request", "--group", "trial"], args].concat());
    let ids = |args: &[&str]| -> Vec<String> {
        let listed = json_of(&terminal(&[&["--json", "list"], args].concat()));
        let mut ids: Vec<String> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|request| request["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };

    // One answer the colonel relayed, one the asker relayed, one from the terminal, one open.
    let by_colonel = open("ref-colonel");
    settle(COLONEL, &by_colonel, "colonel chat");
    let by_asker = open("ref-asker");
    let own = settle(LIEUTENANT, &by_asker, "lieutenant chat");
    assert_eq!(own["settlement"]["relayed_by"], "lieutenant");
    assert_eq!(own["settlement"]["self_entered"], true);
    let from_terminal = open("ref-terminal");
    json_of(&terminal(&[
        "--json",
        "settle",
        &from_terminal,
        "--option",
        "a",
    ]));
    open("ref-open");

    let shown = terminal(&["show", &by_asker]);
    assert!(
        shown
            .stdout
            .contains("a, by general, relayed by lieutenant (self-entered) at "),
        "{}",
        shown.stdout
    );
    let mail = home.ok(COLONEL, &["inbox"]);
    assert!(
        mail["messages"].as_array().unwrap().iter().any(|message| {
            message["sender"] == "lieutenant"
                && message["body"]
                    .as_str()
                    .unwrap()
                    .contains("relayed by lieutenant (self-entered).")
        }),
        "{mail}"
    );

    let mut relayed = vec![by_colonel.clone(), by_asker];
    relayed.sort();
    assert_eq!(ids(&["--relayed"]), relayed);
    assert_eq!(ids(&["--settled-by", "general"]).len(), 3);
    assert_eq!(
        ids(&["--relayed", "--since", "2100-01-01T00:00:00Z"]),
        Vec::<String>::new()
    );
    // At 120 columns the decider is cut so that `CHOICE` stays (see
    // `request_list_keeps_who_decided_and_the_choice_for_a_relayed_answer` in golden.rs); 200
    // columns is wide enough to print each decider whole.
    let mut wide = home.command(None);
    wide.args(["request", "--group", "trial", "list", "--relayed"]);
    let table = support::on_terminal_sized(wide, 200);
    for decider in ["relayed by colonel", "relayed by lieutenant (self-entered)"] {
        assert!(table.stdout.contains(decider), "{}", table.stdout);
    }

    // An overturned answer stays in the list, still with the seat that relayed it.
    let reopened = json_of(&terminal(&["--json", "reopen", &by_colonel]));
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["overturned"][0]["relayed_by"], "colonel");
    assert_eq!(reopened["overturned"][0]["reopened_terminal"], true);
    assert!(reopened["overturned"][0].get("reopened_by").is_none());
    assert!(reopened["overturned"][0].get("reopen_relayed_by").is_none());
    assert!(reopened["overturned"][0]["reopened_at"].is_string());
    // The seat whose relay is overturned hears of it, though it did not ask.
    let told = home.ok(COLONEL, &["inbox"]);
    assert!(
        told["messages"].as_array().unwrap().iter().any(|message| {
            message["sender"] == "general"
                && message["request_id"] == by_colonel.as_str()
                && message["body"].as_str().unwrap().contains("reopened")
        }),
        "{told}"
    );
    assert_eq!(ids(&["--relayed"]), relayed);
    let shown = terminal(&["show", &by_colonel]);
    assert!(
        shown
            .stdout
            .contains("overturned a, by general, relayed by colonel at "),
        "{}",
        shown.stdout
    );
    assert!(
        shown
            .stdout
            .contains("reopened  general (from a terminal) at "),
        "{}",
        shown.stdout
    );
}

#[test]
fn seat_reopening_a_terminal_settlement_names_the_seat_and_is_listed_as_relayed() {
    let home = Home::new();
    home.apply_roster("trial");
    let open = |reference: &str| {
        let mut args = OPEN_REQUEST.to_vec();
        let at = args.iter().position(|arg| *arg == "--record").unwrap() + 1;
        args[at] = reference;
        let opened = home.request_ok(LIEUTENANT, &args);
        opened["id"].as_str().unwrap().to_owned()
    };
    let terminal =
        |args: &[&str]| home.terminal_cmd(None, &[&["request", "--group", "trial"], args].concat());
    let ids = |args: &[&str]| -> Vec<String> {
        let listed = json_of(&terminal(&[&["--json", "list"], args].concat()));
        let mut ids: Vec<String> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|request| request["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };

    let self_reopen = open("ref-self-reopen");
    let relayed_reopen = open("ref-relayed-reopen");
    let terminal_reopen = open("ref-terminal-reopen");
    for id in [&self_reopen, &relayed_reopen, &terminal_reopen] {
        json_of(&terminal(&["--json", "settle", id, "--option", "b"]));
    }

    let by_asker = home.request_ok(LIEUTENANT, &["reopen", &self_reopen, "--general"]);
    assert_eq!(by_asker["overturned"][0]["reopened_by"], "lieutenant");
    assert_eq!(by_asker["overturned"][0]["reopen_relayed_by"], "lieutenant");
    assert_eq!(by_asker["overturned"][0]["reopen_self_entered"], true);
    assert!(by_asker["overturned"][0].get("reopened_terminal").is_none());
    let self_reopened_at = by_asker["overturned"][0]["reopened_at"]
        .as_str()
        .unwrap()
        .to_owned();

    let by_colonel = home.request_ok(COLONEL, &["reopen", &relayed_reopen, "--general"]);
    assert_eq!(by_colonel["overturned"][0]["reopened_by"], "colonel");
    assert_eq!(by_colonel["overturned"][0]["reopen_relayed_by"], "colonel");
    assert_eq!(by_colonel["overturned"][0]["reopen_self_entered"], false);
    assert!(
        by_colonel["overturned"][0]
            .get("reopened_terminal")
            .is_none()
    );

    let by_general = json_of(&terminal(&["--json", "reopen", &terminal_reopen]));
    assert_eq!(by_general["overturned"][0]["reopened_terminal"], true);
    assert!(by_general["overturned"][0].get("reopened_by").is_none());
    assert!(
        by_general["overturned"][0]
            .get("reopen_relayed_by")
            .is_none()
    );
    assert!(
        by_general["overturned"][0]
            .get("reopen_self_entered")
            .is_none()
    );
    assert!(by_general["overturned"][0]["reopened_at"].is_string());

    let shown_self = terminal(&["show", &self_reopen]);
    assert!(
        shown_self
            .stdout
            .contains("overturned b, by general (from a terminal) at "),
        "{}",
        shown_self.stdout
    );
    assert!(
        shown_self
            .stdout
            .contains("reopened  general, relayed by lieutenant (self-entered) at "),
        "{}",
        shown_self.stdout
    );
    let shown_self_json = json_of(&terminal(&["--json", "show", &self_reopen]));
    assert_eq!(
        shown_self_json["overturned"][0]["reopen_relayed_by"],
        "lieutenant"
    );
    assert_eq!(
        shown_self_json["overturned"][0]["reopen_self_entered"],
        true
    );

    let shown_colonel = terminal(&["show", &relayed_reopen]);
    assert!(
        shown_colonel
            .stdout
            .contains("reopened  general, relayed by colonel at "),
        "{}",
        shown_colonel.stdout
    );
    assert!(!shown_colonel.stdout.contains("self-entered"));

    let shown_general = terminal(&["show", &terminal_reopen]);
    assert!(
        shown_general
            .stdout
            .contains("reopened  general (from a terminal) at "),
        "{}",
        shown_general.stdout
    );

    let args = ["request", "--group", "trial", "list", "--relayed"];
    let piped = support::SpawnedChild::spawn(home.command(Some(COLONEL)).args(args))
        .wait_within(std::time::Duration::from_secs(10));
    assert!(piped.status.success(), "{piped:?}");
    let mut wide = home.command(None);
    wide.args(args);
    let table = support::on_terminal_sized(wide, 240);
    for text in [String::from_utf8(piped.stdout).unwrap(), table.stdout] {
        for (id, seat) in [
            (&self_reopen, "lieutenant (self-entered)"),
            (&relayed_reopen, "colonel"),
        ] {
            let attribution = format!("general, reopened by general, relayed by {seat}");
            assert!(
                text.lines()
                    .any(|line| line.contains(id) && line.contains(&attribution)),
                "{text}"
            );
        }
        assert!(!text.contains(&terminal_reopen), "{text}");
    }

    let mut expected = vec![self_reopen, relayed_reopen];
    expected.sort();
    assert_eq!(ids(&["--relayed"]), expected);
    assert_eq!(ids(&["--relayed", "--since", &self_reopened_at]), expected);
    assert_eq!(
        ids(&["--relayed", "--since", "2100-01-01T00:00:00Z"]),
        Vec::<String>::new()
    );
}

#[test]
fn a_reopen_in_the_list_names_the_choice_it_overturned_after_a_new_settlement() {
    let home = Home::new();
    home.apply_roster("trial");
    let open = |reference: &str| {
        let mut args = OPEN_REQUEST.to_vec();
        let at = args.iter().position(|arg| *arg == "--record").unwrap() + 1;
        args[at] = reference;
        let opened = home.request_ok(LIEUTENANT, &args);
        opened["id"].as_str().unwrap().to_owned()
    };
    let terminal =
        |args: &[&str]| home.terminal_cmd(None, &[&["request", "--group", "trial"], args].concat());
    let settle_terminal = |id: &str, option: &str| {
        json_of(&terminal(&["--json", "settle", id, "--option", option]));
    };
    let ids = |args: &[&str]| -> Vec<String> {
        let listed = json_of(&terminal(&[&["--json", "list"], args].concat()));
        listed
            .as_array()
            .unwrap()
            .iter()
            .map(|request| request["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let list_texts = || {
        let args = ["request", "--group", "trial", "list", "--relayed"];
        let piped = support::SpawnedChild::spawn(home.command(Some(COLONEL)).args(args))
            .wait_within(std::time::Duration::from_secs(10));
        assert!(piped.status.success(), "{piped:?}");
        let mut wide = home.command(None);
        wide.args(args);
        let table = support::on_terminal_sized(wide, 400);
        [String::from_utf8(piped.stdout).unwrap(), table.stdout]
    };
    let piped_row = |text: &str, id: &str| -> Vec<String> {
        text.lines()
            .find(|line| line.contains(id))
            .unwrap()
            .split('\t')
            .map(str::to_owned)
            .collect()
    };

    // One overturned choice: `a` reopened by the colonel, then `b` settled.
    let one = open("ref-reopened-then-settled");
    settle_terminal(&one, "a");
    home.request_ok(COLONEL, &["reopen", &one, "--general"]);
    settle_terminal(&one, "b");

    // Two overturned choices: `a` by the colonel, then `b` by the asker, then `a` again.
    let two = open("ref-twice-reopened");
    settle_terminal(&two, "a");
    home.request_ok(COLONEL, &["reopen", &two, "--general"]);
    settle_terminal(&two, "b");
    home.request_ok(LIEUTENANT, &["reopen", &two, "--general"]);
    settle_terminal(&two, "a");

    // A relayed reopen still matches after a later settlement, for both requests.
    let relayed = ids(&["--relayed"]);
    assert!(relayed.contains(&one), "{relayed:?}");
    assert!(relayed.contains(&two), "{relayed:?}");

    let texts = list_texts();
    let row = piped_row(&texts[0], &one);
    assert_eq!(
        row[7], "general, reopened by general, relayed by colonel (a)",
        "{row:?}"
    );
    assert_eq!(row[8], "b", "{row:?}");
    let row = piped_row(&texts[0], &two);
    assert_eq!(
        row[7],
        "general, reopened by general, relayed by lieutenant (self-entered) (b), \
         reopened by general, relayed by colonel (a)",
        "{row:?}"
    );
    assert_eq!(row[8], "a", "{row:?}");

    // The terminal table pairs each reopen with its own choice as well.
    for (id, attribution) in [
        (&one, "reopened by general, relayed by colonel (a)"),
        (
            &two,
            "reopened by general, relayed by lieutenant (self-entered) (b)",
        ),
        (&two, "reopened by general, relayed by colonel (a)"),
    ] {
        assert!(
            texts[1]
                .lines()
                .any(|line| line.contains(id) && line.contains(attribution)),
            "{}",
            texts[1]
        );
    }
}

#[test]
fn terminal_reopen_overturns_a_seats_settlement_and_mails_both_seats() {
    let home = Home::new();
    home.apply_roster("trial");

    // The reopen mail's next receipt would be 4, so this prior general delivery
    // forces the collision-safe allocator to choose a later ID.
    json_of(&home.terminal(
        None,
        &[
            "send",
            "lieutenant",
            "--id",
            "request-4",
            "--body",
            "Existing request ID.",
        ],
    ));

    // Grant design to colonel from the terminal, then let colonel settle lieutenant's request.
    json_of(&home.terminal_cmd(
        None,
        &[
            "grant",
            "add",
            "--group",
            "trial",
            "--to",
            "colonel",
            "--class",
            "design",
            "--workspace",
            "all",
            "--json",
        ],
    ));
    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    home.request_ok(COLONEL, &["settle", id, "--option", "a"]);

    let reopened = json_of(&home.terminal_cmd(
        None,
        &["request", "--group", "trial", "--json", "reopen", id],
    ));
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["overturned"][0]["seat"], "colonel");
    assert_eq!(reopened["overturned"][0]["option"], "a");
    assert_eq!(reopened["overturned"][0]["reopened_terminal"], true);
    assert!(reopened["overturned"][0].get("reopened_by").is_none());

    let waiting = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--group",
            "trial",
            "--json",
            "list",
            "--waiting",
            "general",
        ],
    ));
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting[0]["id"], id);

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let request_mail: Vec<_> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["request_id"] == id)
        .collect();
    assert_eq!(request_mail.len(), 1, "{inbox}");
    assert_eq!(request_mail[0]["sender"], "general");
    assert_eq!(request_mail[0]["terminal"], true);
    assert_ne!(request_mail[0]["id"], "request-4");

    for seat_session in [LIEUTENANT, COLONEL] {
        let inbox = home.ok(seat_session, &["inbox"]);
        let reopened_mail: Vec<_> = inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| {
                message["sender"] == "general"
                    && message["body"].as_str().unwrap().contains("reopened")
                    && message["body"].as_str().unwrap().contains(id)
            })
            .collect();
        assert_eq!(reopened_mail.len(), 1, "{seat_session}: {inbox}");
        assert_eq!(reopened_mail[0]["terminal"], true);
    }

    let settled_again = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--group", "trial", "--json", "settle", id, "--option", "b",
        ],
    ));
    assert_eq!(settled_again["state"], "settled");
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    let waiting_after = json_of(&home.terminal_cmd(
        None,
        &[
            "request",
            "--group",
            "trial",
            "--json",
            "list",
            "--waiting",
            "general",
        ],
    ));
    assert_eq!(waiting_after, json!([]));

    let reopen_event = home
        .audit()
        .into_iter()
        .rev()
        .find(|event| event["command"] == "request reopen")
        .unwrap();
    assert_eq!(reopen_event["caller"], "general");
    assert_eq!(reopen_event["terminal"], true);
    assert_eq!(reopen_event["target"], id);
}

#[test]
fn joined_seat_reopen_returns_the_request_to_the_general_inbox() {
    let home = Home::new();
    home.apply_roster("trial");

    let opened = home.request_ok(LIEUTENANT, OPEN_REQUEST);
    let id = opened["id"].as_str().unwrap();
    let settled = home.request_ok(
        COLONEL,
        &[
            "settle",
            id,
            "--option",
            "a",
            "--general",
            "--source",
            "colonel chat",
        ],
    );
    assert_eq!(settled["settlement"]["source"], "colonel chat");

    let reopened = home.request_ok(COLONEL, &["reopen", id, "--general"]);
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["overturned"].as_array().unwrap().len(), 1);
    assert_eq!(reopened["overturned"][0]["source"], "colonel chat");
    assert_eq!(reopened["overturned"][0]["entered_by"], "colonel");
    assert_eq!(reopened["overturned"][0]["reopened_by"], "colonel");
    assert_eq!(reopened["overturned"][0]["reopen_relayed_by"], "colonel");
    assert_eq!(reopened["overturned"][0]["reopen_self_entered"], false);
    assert!(reopened["overturned"][0].get("reopened_terminal").is_none());

    let inbox = json_of(&home.terminal(None, &["inbox"]));
    let request_mail: Vec<_> = inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["request_id"] == id)
        .collect();
    assert_eq!(request_mail.len(), 1, "{inbox}");
    assert_eq!(request_mail[0]["sender"], "colonel");
    assert!(request_mail[0].get("terminal").is_none());

    let waiting = home.request_ok(COLONEL, &["list", "--waiting", "general"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1, "{waiting}");
    assert_eq!(waiting[0]["id"], id);

    let asker_inbox = home.ok(LIEUTENANT, &["inbox"]);
    let reopened_mail: Vec<_> = asker_inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| {
            message["sender"] == "colonel"
                && message["body"]
                    .as_str()
                    .unwrap()
                    .contains("reopened for the general, relayed by colonel.")
                && message["body"].as_str().unwrap().contains(id)
        })
        .collect();
    assert_eq!(reopened_mail.len(), 1, "{asker_inbox}");
    assert!(reopened_mail[0].get("terminal").is_none());

    let settled_again = json_of(&home.terminal_cmd(
        None,
        &[
            "request", "--group", "trial", "--json", "settle", id, "--option", "b",
        ],
    ));
    assert_eq!(settled_again["state"], "settled");
    assert_eq!(
        json_of(&home.terminal(None, &["inbox"]))["messages"],
        json!([])
    );
    assert_eq!(
        home.request_ok(COLONEL, &["list", "--waiting", "general"]),
        json!([])
    );
}

#[test]
fn the_general_settles_reopens_and_clears_general_mailbox() {
    use cw_testkit::TempRoot;
    use formation_store::{GroupId, HomeStore, RosterSeat};

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.path().join("formation-home");
    let group = "g-op";

    let cmd_base = |session: Option<&str>| {
        let mut cmd = root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &home)
            .env_remove("FORMATION_GROUP")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        cmd
    };

    let seats = [
        RosterSeat {
            name: "0-colonel".to_owned(),
            role: "colonel".to_owned(),
            workspace: None,
            workspaces: Vec::new(),
            reports_to: Some("general".to_owned()),
            model: None,
            effort: None,
            record: None,
        },
        RosterSeat {
            name: "orbit-lt".to_owned(),
            role: "lieutenant".to_owned(),
            workspace: Some("orbit".to_owned()),
            workspaces: Vec::new(),
            reports_to: Some("0-colonel".to_owned()),
            model: None,
            effort: None,
            record: None,
        },
    ];
    let run_bounded = |cmd: &mut std::process::Command| {
        support::SpawnedChild::spawn(cmd).wait_within(std::time::Duration::from_secs(30))
    };

    bare_group::open(&home, group);
    for entry in &seats {
        let mut cmd = cmd_base(Some(&format!("sess-{}", entry.name)));
        cmd.args(["mail", "join", &entry.name, "--group", group]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
    }
    let gid = GroupId::try_new(group).unwrap();
    HomeStore::open(&home)
        .unwrap()
        .write_group(&gid, |tx| {
            tx.roster()
                .apply_seats(&seats, 1, Some("0-colonel"), Some(2))
        })
        .unwrap();

    // Lieutenant opens a request; colonel passes it to `general`.
    let opened: Value = {
        let mut cmd = cmd_base(Some("sess-orbit-lt"));
        cmd.args(["request", "--group", group, "--json"])
            .args(OPEN_REQUEST);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let id = opened["id"].as_str().unwrap().to_owned();
    let passed: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "pass",
            &id,
            "--recommend",
            "a",
        ]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(passed["holder"], "general");
    assert_eq!(passed["holder_kind"], "general");

    // Waiting list and general inbox both show the escalated request.
    let waiting = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "list",
            "--waiting",
            "general",
        ]);
        cmd
    }));
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], id);

    let inbox_before = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        cmd
    }));
    assert_eq!(inbox_before["messages"].as_array().unwrap().len(), 1);

    // Colonel records an operator decision using `--general` alias, clearing general's inbox.
    let settled: Value = {
        let mut cmd = cmd_base(Some("sess-0-colonel"));
        cmd.args([
            "request",
            "--group",
            group,
            "--json",
            "settle",
            &id,
            "--option",
            "a",
            "--general",
            "--source",
            "operator chat",
        ]);
        let out = run_bounded(&mut cmd);
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "general");
    assert_eq!(settled["settlement"]["entered_by"], "0-colonel");
    assert_eq!(settled["settlement"]["source"], "operator chat");

    let inbox_after_settle = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        cmd
    }));
    assert_eq!(inbox_after_settle["messages"], json!([]));

    // General reopens from a terminal, returning the request to `general`.
    let reopened = json_of(&support::on_terminal({
        let mut cmd = cmd_base(None);
        cmd.args(["request", "--group", group, "--json", "reopen", &id]);
        cmd
    }));
    assert_eq!(reopened["state"], "open");
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["holder_kind"], "general");
}
