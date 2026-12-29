//! Request behavior through the shipped CLI, joined sessions and ordinary mail.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "unrecoverable integration fixture errors"
)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test runs the built binary; production code may not"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use cw_testkit::Goldens;
use serde_json::{Value, json};
use std::process::Output;
use std::time::Duration;

use support::request::{
    ADVISOR, COLONEL, Group, LIEUTENANT, OPEN, WEB_LIEUTENANT, WORKER, general_mail, open_on,
    parse, roster, run_with_input, seat, success, two_workspace_roster,
};
use support::staffed;

/// ESC with CSI, OSC closed by BEL, a lone CR, DEL and U+009B.
const CONTROLS: &str = "a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je";

/// `CONTROLS` as a person reads it, every control written out.
const CONTROLS_SHOWN: &str = "a\\u{1b}[31mred\\u{1b}]0;title\\u{7}b\\rc\\u{7f}d\\u{9b}2Je";

#[test]
fn open_reports_the_parent_and_delivers_through_the_hook() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    assert!(id.starts_with("req-trial-"), "{id}");
    assert_eq!(opened["holder"], COLONEL);
    assert_eq!(opened["workspace"], "app");
    assert_eq!(opened["record"], "task-ref");
    assert_eq!(opened["blocking"], true);

    let mut command = group.command();
    command.args(["hook", "--provider", "claude", "--event", "user-prompt"]);
    let hook = parse(run_with_input(
        &mut command,
        group.root_path(),
        &json!({"session_id": Group::session("trial", COLONEL), "prompt": "Check requests"}),
    ));
    let context = hook["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains(&format!("\nRequest {id}\n")), "{context}");

    let mut args = OPEN.to_vec();
    args[2] = "credentials";
    let opened_text = success(
        group
            .command()
            .args(["request", "--group", "trial", "--as", LIEUTENANT])
            .args(args)
            .output()
            .unwrap(),
    );
    assert!(opened_text.contains("request   req-trial-"));
    assert!(opened_text.contains(&format!("holder    {COLONEL}")));
}

fn colonel_mail(group: &Group, id: &str) -> usize {
    group
        .inbox(COLONEL)
        .iter()
        .filter(|message| message["body"].as_str().unwrap().contains(id))
        .count()
}

#[test]
fn lieutenant_and_major_requests_are_held_by_the_colonel() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR]);
    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", Some(COLONEL)),
        seat(ADVISOR, "major", Some(COLONEL)),
    ]));
    for asker in [LIEUTENANT, ADVISOR] {
        let opened = group.json(Some(asker), OPEN);
        let id = opened["id"].as_str().unwrap();
        assert_eq!(opened["holder"], COLONEL, "{asker}");
        assert_eq!(colonel_mail(&group, id), 1, "{asker}");
        group.assert_mail(COLONEL, asker, id);
        let shown = group.json(None, &["show", id]);
        assert_eq!(shown["holder"], COLONEL);
    }
    let waiting = group.json(None, &["list", "--waiting", COLONEL]);
    assert_eq!(waiting.as_array().unwrap().len(), 2);
}

#[test]
fn subordinates_keep_their_parent_and_a_colonel_request_escalates_to_the_general() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply_roster();
    let opened = group.json(Some(WORKER), OPEN);
    assert_eq!(opened["holder"], LIEUTENANT);
    group.assert_mail(LIEUTENANT, WORKER, opened["id"].as_str().unwrap());

    let own = group.json(Some(COLONEL), OPEN);
    assert_eq!(own["holder"], "general");
    let waiting = group.json(None, &["list", "--waiting", "general"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
}

/// A request's text and notes cannot hold a control character, but a grant's limit is free text
/// that a settlement carries, so it is what reaches the screen. It is one field, so a line
/// break in it is shown as `\n` and cannot start a row of its own.
#[test]
fn request_text_shows_control_characters_as_escapes_and_json_keeps_them() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let limit = format!("{CONTROLS}\nsecond line\tafter a tab");
    group.grant_with_limit("add", COLONEL, "app", &limit);
    let notice = group.inbox(COLONEL);
    let body = notice.last().unwrap()["body"].as_str().unwrap();
    let limit_lines: Vec<&str> = body
        .lines()
        .filter(|line| line.contains("second line"))
        .collect();
    assert_eq!(
        limit_lines,
        [r"Limit: a\u{1b}[31mred\u{1b}]0;title\u{7}b\rc\u{7f}d\u{9b}2Je\nsecond line\tafter a tab"],
        "{body:?}"
    );
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    let shown = group.text(None, &["show", id]);
    assert!(
        shown.contains(&format!(
            "limit     {CONTROLS_SHOWN}\\nsecond line\\tafter a tab\n"
        )),
        "{shown:?}"
    );
    assert!(!shown.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));
    // Ordinary text is unchanged.
    assert!(
        shown.contains("ask       Which design fits?\n"),
        "{shown:?}"
    );
    assert!(shown.contains("  a  Keep it local\n"), "{shown:?}");

    // A piped row stays one line of tab-separated columns, with the same escapes.
    let rows = group.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(
        rows.trim_end()
            .ends_with(&format!("{CONTROLS_SHOWN}\\nsecond line\\tafter a tab")),
        "{rows:?}"
    );
    assert!(!rows.contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}']));

    // A terminal's table shows the escapes too.
    let mut command = group.command();
    command.args(["request", "--group", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains("\\u{1b}"), "{}", table.stdout);
    assert!(
        !table
            .stdout
            .contains(['\u{1b}', '\u{7}', '\r', '\u{7f}', '\u{9b}'])
    );

    // JSON output and the stored record keep the characters.
    let record = group.json(None, &["show", id]);
    assert_eq!(record["settlement"]["limit"], limit.as_str());
}

/// U+2028, U+2029 and U+202E are not control characters, so `rule::text` accepts them in an
/// ask and an option body. Human list output must still show them as escapes on one row,
/// piped and on a terminal; JSON keeps the stored text.
#[test]
fn request_list_shows_line_separators_and_bidi_marks_as_escapes() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let ask = "Which\u{2028}design\u{2029}fits\u{202e}?";
    let option = "a: Keep\u{2028}it\u{2029}local\u{202e}";
    let reference = "task\u{202e}-ref";
    let opened = group.json(
        Some(LIEUTENANT),
        &[
            "open",
            "--class",
            "design",
            "--record",
            reference,
            "--ask",
            ask,
            "--option",
            option,
            "--option",
            "b: Share the service",
            "--recommend",
            "a",
            "--blocking",
        ],
    );
    assert_eq!(opened["ask"], ask);
    let shown_ask = r"Which\u{2028}design\u{2029}fits\u{202e}?";
    let shown_option = r"a: Keep\u{2028}it\u{2029}local\u{202e}";

    let rows = group.text(None, &["list"]);
    assert_eq!(rows.lines().count(), 1, "{rows:?}");
    assert!(rows.contains(shown_ask), "{rows:?}");
    assert!(rows.contains(shown_option), "{rows:?}");
    assert!(!rows.contains(['\u{2028}', '\u{2029}', '\u{202e}']));

    let mut command = group.command();
    command.args(["request", "--group", "trial", "list"]);
    let table = support::on_terminal_sized(command, 300);
    assert!(table.status.success(), "{}", table.stderr);
    assert!(table.stdout.contains(shown_ask), "{}", table.stdout);
    assert!(table.stdout.contains(shown_option), "{}", table.stdout);
    assert!(
        !table.stdout.contains(['\u{2028}', '\u{2029}', '\u{202e}']),
        "{}",
        table.stdout
    );

    let show = ["show", opened["id"].as_str().unwrap()];
    let shown = group.text(None, &show);
    assert!(shown.contains("record    task\\u{202e}-ref\n"), "{shown:?}");
    assert!(!shown.contains('\u{202e}'), "{shown:?}");
    let record = group.json(None, &show);
    assert_eq!(record["record"], reference);
    assert_eq!(record["ask"], ask);
    assert_eq!(
        record["options"][0]["text"],
        "Keep\u{2028}it\u{2029}local\u{202e}"
    );
}

#[test]
fn advice_pass_and_settlement_track_authority_and_send_mail() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR, WORKER]);
    group.apply_roster();

    let first = group.json(Some(LIEUTENANT), OPEN);
    let second = group.json(Some(LIEUTENANT), OPEN);
    let third = group.json(Some(WORKER), OPEN);
    let first_id = first["id"].as_str().unwrap();
    let second_id = second["id"].as_str().unwrap();
    let third_id = third["id"].as_str().unwrap();

    group.grant("add", ADVISOR, "app");
    let denied = group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    assert!(denied["error"].as_str().unwrap().contains(ADVISOR));
    assert_eq!(group.json(None, &["show", first_id]), first);
    assert!(
        group
            .inbox(LIEUTENANT)
            .iter()
            .all(|message| { !message["body"].as_str().unwrap().contains(first_id) })
    );

    let advice = group.json(
        Some(ADVISOR),
        &[
            "advise",
            first_id,
            "--recommend",
            "b",
            "--note",
            "A second view",
        ],
    );
    assert_eq!(advice["advice"][0]["seat"], ADVISOR);
    assert_eq!(advice["advice"][0]["option"], "b");
    assert_eq!(advice["advice"][0]["note"], "A second view");
    let mut without_advice = advice.clone();
    without_advice["advice"] = json!([]);
    assert_eq!(without_advice, first);
    assert_eq!(group.json(None, &["show", first_id]), advice);
    group.assert_mail(COLONEL, ADVISOR, first_id);
    let waiting = group.json(None, &["list", "--waiting", COLONEL]);
    assert_eq!(waiting, json!([second, advice]));

    group.refuse(Some(ADVISOR), &["pass", third_id], "request_not_holder");
    let passed = group.json(Some(LIEUTENANT), &["pass", third_id]);
    assert_eq!(passed["holder"], COLONEL);
    group.assert_mail(COLONEL, LIEUTENANT, third_id);
    let passed = group.json(
        Some(COLONEL),
        &[
            "pass",
            third_id,
            "--recommend",
            "b",
            "--note",
            "Needs a decision",
        ],
    );
    assert_eq!(passed["holder"], "general");
    assert_eq!(passed["advice"][0]["note"], "Needs a decision");

    // A grant write for a workspace no seat is staffed in is refused, so no
    // covering grant exists yet and the settlement still fails.
    let mut rejected_cmd = group.command();
    rejected_cmd.args([
        "grant",
        "add",
        "--group",
        "trial",
        "--as",
        COLONEL,
        "--to",
        LIEUTENANT,
        "--class",
        "design",
        "--workspace",
        "other-workspace",
        "--limit",
        "reversible settings",
        "--source",
        "operator chat",
    ]);
    let rejected =
        support::SpawnedChild::spawn(&mut rejected_cmd).wait_within(Duration::from_secs(30));
    assert_eq!(rejected.status.code(), Some(1));
    let rejected: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(rejected["code"], "unknown_workspace");
    group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "not_authorized",
    );
    let grant = group.grant("add", COLONEL, "app");
    let settlement = group.json(
        Some(COLONEL),
        &[
            "settle",
            first_id,
            "--option",
            "a",
            "--note",
            "Keep the smaller scope",
        ],
    );
    assert_eq!(settlement["state"], "settled");
    assert_eq!(settlement["settlement"]["option"], "a");
    assert_eq!(settlement["settlement"]["seat"], COLONEL);
    assert_eq!(settlement["settlement"]["grant_id"], grant["id"]);
    assert_eq!(settlement["settlement"]["limit"], "reversible settings");
    assert_eq!(settlement["settlement"]["note"], "Keep the smaller scope");
    group.refuse(
        Some(COLONEL),
        &["settle", first_id, "--option", "a"],
        "request_settled",
    );
    group.assert_mail(LIEUTENANT, COLONEL, first_id);
    group.json(Some(COLONEL), &["settle", second_id, "--option", "b"]);

    assert_eq!(
        group.json(None, &["list", "--waiting", "general"]),
        json!([passed])
    );
    let settled_by = group.json(None, &["list", "--settled-by", COLONEL]);
    assert_eq!(settled_by.as_array().unwrap().len(), 2);
    for record in settled_by.as_array().unwrap() {
        assert_eq!(record["settlement"]["grant_id"], grant["id"]);
        assert_eq!(record["settlement"]["limit"], "reversible settings");
    }

    let grant_id = grant["id"].to_string();
    let revoked = group
        .command()
        .args([
            "grant", "revoke", &grant_id, "--group", "trial", "--as", COLONEL,
        ])
        .output()
        .unwrap();
    success(revoked);
    assert_eq!(group.json(None, &["show", first_id]), settlement);

    let since = settlement["settlement"]["at"].as_str().unwrap();
    let since = group.json(None, &["list", "--settled-by", COLONEL, "--since", since]);
    assert_eq!(since, settled_by);
    assert_eq!(
        group.json(None, &["list", "--since", "9999-01-01T00:00:00Z"]),
        json!([])
    );
}

#[test]
fn open_and_settle_checks_the_askers_own_effective_authority() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let mut args = OPEN.to_vec();
    args.extend(["--settle", "a"]);
    group.grant("add", COLONEL, "app");
    group.refuse(Some(LIEUTENANT), &args, "not_authorized");
    assert_eq!(group.json(None, &["list"]), json!([]));

    group.grant("add", LIEUTENANT, "app");
    group.grant("withhold", LIEUTENANT, "app");
    group.refuse(Some(LIEUTENANT), &args, "not_authorized");
    assert_eq!(group.json(None, &["list"]), json!([]));

    let grant = group.grant("add", LIEUTENANT, "app");
    let with_grant = group.json(Some(LIEUTENANT), &args);
    assert_eq!(with_grant["settlement"]["grant_id"], grant["id"]);
    assert_eq!(with_grant["settlement"]["limit"], "reversible settings");

    args[2] = "land";
    args[4] = "land-ref";
    let opened = group.json(Some(LIEUTENANT), &args);
    let id = opened["id"].as_str().unwrap();
    assert_eq!(opened["state"], "settled");
    assert_eq!(opened["holder"], Value::Null);
    assert_eq!(opened["settlement"]["seat"], LIEUTENANT);
    assert_eq!(opened["settlement"]["option"], "a");
    assert_eq!(opened["settlement"]["grant_id"], Value::Null);
    assert_eq!(
        settlement_envelopes(&group, COLONEL, LIEUTENANT, id).len(),
        1
    );
    group.assert_mail(LIEUTENANT, LIEUTENANT, id);
}

#[test]
fn every_request_command_requires_an_applied_roster() {
    let group = Group::new(&[LIEUTENANT]);
    for args in [
        OPEN,
        &["advise", "missing", "--recommend", "a", "--note", "why"],
        &["settle", "missing", "--option", "a"],
        &["pass", "missing"],
        &["list"],
        &["show", "missing"],
    ] {
        group.refuse(Some(LIEUTENANT), args, "no_roster");
    }
    group.refuse(None, &["list"], "no_roster");
}

#[test]
fn general_settlement_and_reopen_require_a_roster_and_leave_requests_unchanged() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();

    let reopened = group.json(Some(LIEUTENANT), OPEN);
    let reopened_id = reopened["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            reopened_id,
            "--option",
            "a",
            "--general",
            "--source",
            "operator chat",
        ],
    );

    let mut unsettled_args = OPEN.to_vec();
    unsettled_args[4] = "unsettled-ref";
    let unsettled = group.json(Some(LIEUTENANT), &unsettled_args);
    let unsettled_id = unsettled["id"].as_str().unwrap();
    let reopened_before = group.request_debug("trial", reopened_id);
    let unsettled_before = group.request_debug("trial", unsettled_id);

    group.clear_roster("trial");
    group.refuse(
        Some(COLONEL),
        &["reopen", reopened_id, "--general"],
        "no_roster",
    );
    group.refuse(
        Some(COLONEL),
        &[
            "settle",
            unsettled_id,
            "--option",
            "b",
            "--general",
            "--source",
            "operator chat",
        ],
        "no_roster",
    );

    assert_eq!(group.request_debug("trial", reopened_id), reopened_before);
    assert_eq!(group.request_debug("trial", unsettled_id), unsettled_before);
}

#[test]
fn a_closed_group_refuses_every_request_write_and_still_reads() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let pending = group.json(Some(LIEUTENANT), OPEN);
    let pending_id = pending["id"].as_str().unwrap();
    let settled = group.json(Some(LIEUTENANT), &open_on("settled-ref", &[]));
    let settled_id = settled["id"].as_str().unwrap();
    general_settle(&group, settled_id, "a");

    let listed = group.json(None, &["list"]);
    let shown_pending = group.json(None, &["show", pending_id]);
    let shown_settled = group.json(None, &["show", settled_id]);
    let pending_before = group.request_debug("trial", pending_id);
    let settled_before = group.request_debug("trial", settled_id);
    let mail = || {
        [COLONEL, LIEUTENANT].map(|seat| {
            let unread = group.read("trial", |group| group.messages().unread(seat));
            unread
                .into_iter()
                .map(|message| message.receipt)
                .collect::<Vec<_>>()
        })
    };
    let mail_before = mail();
    group.close("trial");

    // Each write refuses before it stores, settles or mails anything.
    let refusals: Vec<(Option<&str>, Vec<&str>)> = vec![
        (Some(LIEUTENANT), OPEN.to_vec()),
        (
            Some(COLONEL),
            vec!["advise", pending_id, "--recommend", "b", "--note", "why"],
        ),
        // A delegated settlement: the closed-group check runs before any authority check.
        (Some(COLONEL), vec!["settle", pending_id, "--option", "a"]),
        (
            Some(COLONEL),
            vec![
                "settle",
                pending_id,
                "--option",
                "a",
                "--general",
                "--source",
                "operator chat",
            ],
        ),
        (Some(COLONEL), vec!["pass", pending_id]),
        (Some(COLONEL), vec!["reopen", settled_id, "--general"]),
    ];
    for (seat, args) in &refusals {
        group.refuse(*seat, args, "group_state");
    }
    refuse_on_terminal(
        &group,
        &["settle", pending_id, "--option", "a", "--json"],
        "group_state",
    );
    refuse_on_terminal(&group, &["reopen", settled_id, "--json"], "group_state");

    // The readable verbs keep working on the closed group's record, unchanged.
    assert_eq!(group.json(None, &["list"]), listed);
    assert_eq!(group.json(None, &["show", pending_id]), shown_pending);
    assert_eq!(group.json(None, &["show", settled_id]), shown_settled);
    assert_eq!(group.request_debug("trial", pending_id), pending_before);
    assert_eq!(group.request_debug("trial", settled_id), settled_before);
    assert_eq!(mail(), mail_before);
}

#[test]
fn unauthorized_settlement_names_the_default_general_holder() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap();
    let before = group.json(None, &["show", id]);

    let refusal = group.refuse(
        Some(LIEUTENANT),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("default holder: general"),
        "{refusal}"
    );
    assert_eq!(group.json(None, &["show", id]), before);
}

#[test]
fn a_failed_notification_rolls_back_the_request() {
    let group = Group::new(&[LIEUTENANT]);
    group.apply_roster();
    group.refuse(Some(LIEUTENANT), OPEN, "unknown_recipient");
    assert_eq!(group.json(None, &["list"]), json!([]));

    group.join(COLONEL);
    let opened = group.json(Some(LIEUTENANT), OPEN);
    group.assert_mail(COLONEL, LIEUTENANT, opened["id"].as_str().unwrap());
}

#[test]
fn general_answers_and_overturns_delegated_settlements() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let first = group.json(Some(LIEUTENANT), OPEN);
    let id = first["id"].as_str().unwrap();
    let missing = group.request(
        Some(LIEUTENANT),
        &["settle", id, "--option", "a", "--general"],
    );
    assert_eq!(missing.status.code(), Some(2));
    let answer = group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            id,
            "--option",
            "b",
            "--general",
            "--source",
            "lieutenant chat",
        ],
    );
    assert_eq!(answer["settlement"]["seat"], "general");
    assert_eq!(answer["settlement"]["source"], "lieutenant chat");
    assert_eq!(answer["settlement"]["entered_by"], LIEUTENANT);
    group.refuse(Some(COLONEL), &["reopen", id], "admiral_required");
    let reopened = group.json(Some(COLONEL), &["reopen", id, "--general"]);
    assert_eq!(reopened["holder"], "general");
    assert_eq!(reopened["overturned"][0]["source"], "lieutenant chat");
    let second = group.json(Some(LIEUTENANT), OPEN);
    let id2 = second["id"].as_str().unwrap();
    group.grant("add", COLONEL, "app");
    group.json(Some(COLONEL), &["settle", id2, "--option", "a"]);
    let reopened = group.json(Some(COLONEL), &["reopen", id2, "--general"]);
    assert_eq!(reopened["overturned"][0]["seat"], COLONEL);
    let listed = group.json(None, &["list", "--settled-by", COLONEL]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["overturned"][0]["seat"], COLONEL);
    let reopen_mail = |seat: &str| {
        group
            .inbox(seat)
            .into_iter()
            .filter(|message| {
                let body = message["body"].as_str().unwrap();
                message["sender"] == COLONEL && body.contains(id2) && body.contains("reopened for")
            })
            .count()
    };
    assert_eq!([reopen_mail(COLONEL), reopen_mail(LIEUTENANT)], [1, 1]);
    let boundary = reopened["overturned"][0]["at"].as_str().unwrap();
    let at_boundary = group.json(
        None,
        &["list", "--settled-by", COLONEL, "--since", boundary],
    );
    assert_eq!(at_boundary.as_array().unwrap().len(), 1);
    assert_eq!(at_boundary[0]["id"], id2);
    assert_eq!(
        group.json(
            None,
            &["list", "--settled-by", LIEUTENANT, "--since", boundary]
        ),
        json!([])
    );
    assert_eq!(
        group.json(
            None,
            &[
                "list",
                "--settled-by",
                COLONEL,
                "--since",
                "9999-01-01T00:00:00Z"
            ]
        ),
        json!([])
    );
    let settled_again = group.json(
        Some(COLONEL),
        &[
            "settle",
            id2,
            "--option",
            "b",
            "--general",
            "--source",
            "operator chat",
        ],
    );
    let prior = group.json(
        None,
        &["list", "--settled-by", COLONEL, "--since", boundary],
    );
    assert_eq!(prior.as_array().unwrap().len(), 1);
    assert_eq!(prior[0]["id"], id2);
    for seat in [COLONEL, "general"] {
        assert_eq!(
            group.json(
                None,
                &[
                    "list",
                    "--settled-by",
                    seat,
                    "--since",
                    "9999-01-01T00:00:00Z"
                ]
            ),
            json!([])
        );
    }
    let current = settled_again["settlement"]["at"].as_str().unwrap();
    let current_list = group.json(
        None,
        &["list", "--settled-by", "general", "--since", current],
    );
    assert!(
        current_list
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == id2)
    );
    assert_eq!(
        group.json(
            None,
            &["list", "--waiting", "general", "--settled-by", COLONEL]
        ),
        json!([])
    );
}

#[test]
fn list_puts_blocking_requests_first_and_newer_ones_before_older() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let calm: Vec<&str> = OPEN
        .iter()
        .copied()
        .filter(|arg| *arg != "--blocking")
        .collect();
    let open = |args: &[&str]| group.json(Some(LIEUTENANT), args)["id"].clone();
    let blocking_old = open(OPEN);
    let calm_old = open(&calm);
    let blocking_new = open(OPEN);
    let calm_new = open(&calm);

    let listed = group.json(None, &["list"]);
    let ids: Vec<&Value> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|request| &request["id"])
        .collect();
    assert_eq!(ids, [&blocking_new, &blocking_old, &calm_new, &calm_old]);
}

/// An empty list means that nothing waits on a seat, so a name the group does not know refuses.
#[test]
fn list_filters_refuse_a_name_the_group_does_not_know() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let open = group.json(Some(LIEUTENANT), OPEN);
    let list = |filter: &str, name: &str| {
        let mut command = group.command();
        command.args([
            "request", "list", "--group", "trial", "--json", filter, name,
        ]);
        let out = support::output_with_input(&mut command, group.root_path(), b"");
        let text = if out.status.success() {
            &out.stdout
        } else {
            &out.stderr
        };
        (
            out.status.code(),
            serde_json::from_slice::<Value>(text).unwrap(),
        )
    };

    for filter in ["--waiting", "--settled-by"] {
        for unknown in ["admiral", "liuetenant"] {
            let (code, error) = list(filter, unknown);
            assert_eq!(code, Some(1), "{filter} {unknown}: {error}");
            assert_eq!(error["code"], "unknown_seat", "{filter} {unknown}");
        }
        assert_eq!(list(filter, LIEUTENANT), (Some(0), json!([])), "{filter}");
        assert_eq!(list(filter, "general"), (Some(0), json!([])), "{filter}");
    }
    assert_eq!(list("--waiting", COLONEL), (Some(0), json!([open])));

    // A retired seat stays a known name, and so does one that only a request still names.
    staffed::write(&group.home(), "trial", |tx| {
        tx.seats().retire(LIEUTENANT, 1, 1_700_000_000).map(|_| ())
    });
    assert_eq!(list("--waiting", LIEUTENANT), (Some(0), json!([])));
    staffed::write(&group.home(), "trial", |tx| {
        let mut carried = tx.requests().list()?.remove(0);
        carried.id = "old-r1".to_owned();
        carried.asker = "web-capt".to_owned();
        tx.requests().insert(&carried)
    });
    assert_eq!(list("--settled-by", "web-capt"), (Some(0), json!([])));
}

#[test]
fn general_changes_refuse_a_caller_without_a_joined_seat_and_change_nothing() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let open = group.json(Some(LIEUTENANT), OPEN);
    let id = open["id"].as_str().unwrap();
    let settled = group.json(Some(LIEUTENANT), OPEN);
    let settled_id = settled["id"].as_str().unwrap();
    let answer = group.json(
        Some(LIEUTENANT),
        &[
            "settle",
            settled_id,
            "--option",
            "a",
            "--general",
            "--source",
            "lieutenant chat",
        ],
    );
    assert_eq!(answer["settlement"]["entered_by"], LIEUTENANT);
    let before = group.json(None, &["list"]);
    let mail = (group.inbox(COLONEL).len(), group.inbox(LIEUTENANT).len());

    let settle = [
        "settle",
        id,
        "--option",
        "a",
        "--general",
        "--source",
        "chat",
    ];
    let reopen = ["reopen", settled_id, "--general"];
    for args in [&settle[..], &reopen[..]] {
        let mut absent = args.to_vec();
        absent.push("--json");
        let out = group.request(None, &absent);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "seat_required");

        let mut ghost = group.command();
        ghost
            .env("CLAUDE_CODE_SESSION_ID", "session-ghost")
            .args(["request", "--group", "trial"])
            .args(&absent);
        let out = ghost.output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "unauthorized_session");
    }

    assert_eq!(group.json(None, &["list"]), before);
    assert_eq!(group.json(None, &["show", settled_id]), answer);
    assert_eq!(
        mail,
        (group.inbox(COLONEL).len(), group.inbox(LIEUTENANT).len())
    );
}

fn with_workspace<'a>(workspace: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = OPEN.to_vec();
    args.extend(["--workspace", workspace]);
    args.extend(extra);
    args
}

#[test]
fn open_names_a_roster_workspace_and_a_matching_grant_covers_it() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // An advisor with no workspace can name one; the default stays `all`.
    let named = group.json(Some(ADVISOR), &with_workspace("web", &[]));
    assert_eq!(named["workspace"], "web");
    assert_eq!(named["holder"], COLONEL);
    let shown = group.json(None, &["show", named["id"].as_str().unwrap()]);
    assert_eq!(shown["workspace"], "web");
    let text = success(group.request(None, &["show", named["id"].as_str().unwrap()]));
    assert!(text.contains("(web)"), "{text}");
    assert_eq!(group.json(Some(ADVISOR), OPEN)["workspace"], "all");

    // The asker's own workspace is the default; an explicit value overrides it.
    assert_eq!(group.json(Some(LIEUTENANT), OPEN)["workspace"], "app");
    assert_eq!(
        group.json(Some(LIEUTENANT), &with_workspace("web", &[]))["workspace"],
        "web"
    );
    assert_eq!(
        group.json(Some(LIEUTENANT), &with_workspace("all", &[]))["workspace"],
        "all"
    );

    // Grants are evaluated against the named workspace, not the asker's own.
    let settle = ["--settle", "a"];
    group.grant("add", ADVISOR, "app");
    group.refuse(
        Some(ADVISOR),
        &with_workspace("web", &settle),
        "not_authorized",
    );
    let covered = group.json(Some(ADVISOR), &with_workspace("app", &settle));
    assert_eq!(covered["workspace"], "app");
    assert_eq!(covered["state"], "settled");
    assert_eq!(covered["settlement"]["seat"], ADVISOR);
}

#[test]
fn a_colonel_grant_for_all_settles_a_request_from_any_workspace() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT]);
    // The colonel sits in a workspace of its own, as a colonel staffed from a home workspace does.
    group.apply(&json!({
        "version": 2,
        "seats": [
            {"name": COLONEL, "role": "colonel", "host": "claude-desktop", "workspace": "hq"},
            {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "app", "reports_to": COLONEL},
            {"name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "web", "reports_to": COLONEL}
        ],
        "routes": []
    }));
    group.grant("add", COLONEL, "all");

    let opened = group.json(Some(WEB_LIEUTENANT), OPEN);
    assert_eq!(opened["workspace"], "web");
    assert_eq!(opened["holder"], COLONEL);
    let id = opened["id"].as_str().unwrap();

    let settled = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], COLONEL);
}

/// A lieutenant with `workspace` and `workspaces`, and one with `workspaces` alone.
fn multi_workspace_roster() -> Value {
    json!({
        "version": 3,
        "seats": [
            {"name": COLONEL, "role": "colonel", "host": "claude-desktop"},
            {"name": LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspace": "app", "workspaces": ["docs"], "reports_to": COLONEL},
            {"name": WEB_LIEUTENANT, "role": "lieutenant", "host": "claude-desktop",
             "workspaces": ["web", "site"], "reports_to": COLONEL},
            {"name": ADVISOR, "role": "major", "host": "claude-desktop",
             "reports_to": COLONEL}
        ],
        "routes": []
    })
}

#[test]
fn open_and_settle_resolve_every_assigned_workspace_of_a_multi_workspace_seat() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&multi_workspace_roster());

    // A secondary and a `workspaces`-only workspace are known; a stranger still is not.
    group.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &[]),
        "unknown_workspace",
    );
    // The default workspace of an asker with only `workspaces` is its first one.
    assert_eq!(group.json(Some(WEB_LIEUTENANT), OPEN)["workspace"], "web");

    let secondary = group.json(Some(ADVISOR), &with_workspace("docs", &[]));
    assert_eq!(secondary["workspace"], "docs");
    let only = group.json(Some(ADVISOR), &with_workspace("site", &[]));
    assert_eq!(only["workspace"], "site");
    let secondary_id = secondary["id"].as_str().unwrap();
    let only_id = only["id"].as_str().unwrap();

    // Settling mails the lieutenant assigned the workspace, whichever field assigns it.
    group.grant("add", COLONEL, "docs");
    group.json(Some(COLONEL), &["settle", secondary_id, "--option", "a"]);
    group.assert_mail(LIEUTENANT, COLONEL, secondary_id);
    group.grant("add", COLONEL, "site");
    group.json(Some(COLONEL), &["settle", only_id, "--option", "a"]);
    group.assert_mail(WEB_LIEUTENANT, COLONEL, only_id);
    assert!(
        group
            .inbox(LIEUTENANT)
            .iter()
            .all(|message| !message["body"].as_str().unwrap().contains(only_id))
    );
}

#[test]
fn open_refuses_an_unknown_workspace_and_changes_nothing() {
    let group = Group::new(&[COLONEL, LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    let before = group.inbox(COLONEL).len();
    for workspace in ["missing", "App", ""] {
        let error = group.refuse(
            Some(ADVISOR),
            &with_workspace(workspace, &[]),
            "unknown_workspace",
        );
        assert!(error["error"].as_str().unwrap().contains("`app`"));
    }
    group.refuse(
        Some(ADVISOR),
        &with_workspace("missing", &["--settle", "a"]),
        "unknown_workspace",
    );
    assert_eq!(group.json(None, &["list"]), json!([]));
    assert_eq!(group.inbox(COLONEL).len(), before);
}

#[test]
fn parentless_pass_is_refused_and_retries_once_a_parent_is_set() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WORKER]);
    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", None),
        seat(WORKER, "sergeant", Some(LIEUTENANT)),
    ]));
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(opened["holder"], LIEUTENANT);
    let before = group.json(None, &["show", &id]);
    assert_eq!(before["advice"], json!([]));
    let mail_before = (group.inbox(LIEUTENANT).len(), group.inbox(COLONEL).len());
    assert_eq!(general_mail(&group, "trial", &id).len(), 0);

    let error = group.refuse(Some(LIEUTENANT), &["pass", &id], "request_parent_required");
    assert!(
        error["error"].as_str().unwrap().contains("reports_to"),
        "{error}"
    );
    group.refuse(
        Some(LIEUTENANT),
        &["pass", &id, "--recommend", "b", "--note", "context"],
        "request_parent_required",
    );
    assert_eq!(group.json(None, &["show", &id]), before);
    assert_eq!(group.json(None, &["list"]), json!([before]));
    assert_eq!(
        (group.inbox(LIEUTENANT).len(), group.inbox(COLONEL).len()),
        mail_before
    );
    assert_eq!(general_mail(&group, "trial", &id).len(), 0);

    group.apply(&roster(&[
        seat(COLONEL, "colonel", None),
        seat(LIEUTENANT, "lieutenant", Some(COLONEL)),
        seat(WORKER, "sergeant", Some(LIEUTENANT)),
    ]));
    let passed = group.json(Some(LIEUTENANT), &["pass", &id]);
    assert_eq!(passed["holder"], COLONEL);
    group.assert_mail(COLONEL, LIEUTENANT, &id);

    let escalated = group.json(Some(COLONEL), &["pass", &id]);
    assert_eq!(escalated["holder"], "general");
    assert_eq!(general_mail(&group, "trial", &id).len(), 1);
    let waiting = group.json(None, &["list", "--waiting", "general"]);
    assert_eq!(waiting.as_array().unwrap().len(), 1);
    assert_eq!(waiting[0]["id"], id);
}

fn roster_seat(
    name: &str,
    role: &str,
    workspace: Option<&str>,
    reports_to: Option<&str>,
) -> formation_store::RosterSeat {
    formation_store::RosterSeat {
        name: name.to_owned(),
        role: role.to_owned(),
        workspace: workspace.map(str::to_owned),
        workspaces: Vec::new(),
        reports_to: reports_to.map(str::to_owned),
        model: None,
        effort: None,
        record: None,
    }
}

fn holder_or_refusal(
    env: &Group,
    group: &str,
    seat: Option<&str>,
    args: &[&str],
) -> Result<String, String> {
    let mut full = args.to_vec();
    full.push("--json");
    let out = env.request_in(group, seat, &full);
    if out.status.success() {
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        return Ok(payload["holder"].as_str().unwrap().to_owned());
    }
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    Err(error["code"].as_str().unwrap().to_owned())
}

/// One routing row: open as the seat, then pass a request it holds.
fn routing_row(role: &str, parent: Option<&str>) -> String {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    const GROUP: &str = "g-route";
    const SUBJECT: &str = "subject";

    let env = Group::new(&[]);
    let mut seats = Vec::new();
    if role == "colonel" {
        seats.push(roster_seat(SUBJECT, "colonel", None, parent));
        seats.push(roster_seat("captain", "captain", None, Some(SUBJECT)));
        seats.push(roster_seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
    } else {
        seats.push(roster_seat("colonel", "colonel", None, Some("general")));
        seats.push(roster_seat("captain", "captain", None, Some("colonel")));
        seats.push(roster_seat(
            "lieutenant",
            "lieutenant",
            Some("app"),
            Some("captain"),
        ));
        seats.push(roster_seat(
            "sergeant",
            "sergeant",
            Some("app"),
            Some("lieutenant"),
        ));
        if role != "private" {
            let ws = matches!(role, "lieutenant" | "sergeant").then_some("app");
            seats.push(roster_seat(SUBJECT, role, ws, parent));
        }
    }

    for entry in &seats {
        env.join_in(&entry.name, GROUP);
    }
    let applier = if role == "colonel" {
        SUBJECT
    } else {
        "colonel"
    };
    staffed::write(&env.home(), GROUP, |tx| {
        tx.roster().apply_seats(&seats, 1, Some(applier), Some(2))
    });

    let (opened, passed) = if role == "private" {
        let mut open_args = vec!["--as", "private"];
        open_args.extend_from_slice(OPEN);
        let opened = holder_or_refusal(&env, GROUP, None, &open_args);
        let passed = holder_or_refusal(&env, GROUP, None, &["--as", "private", "pass", "r-1"]);
        (opened, passed)
    } else {
        let opened = holder_or_refusal(&env, GROUP, Some(SUBJECT), OPEN);

        // Seed an open request held by `subject` (with `subject` as asker so `pass` exercises
        // the seat's own pass routing even for ranks without subordinate askers).
        let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        staffed::write(&env.home(), GROUP, |tx| {
            tx.requests().insert(&Request {
                id: "g-route-req-pass".to_owned(),
                class: "design".to_owned(),
                record: "pass-ref".to_owned(),
                workspace: "app".to_owned(),
                binds: vec!["app".to_owned()],
                ask: "Which design fits?".to_owned(),
                options: vec![
                    RequestOption {
                        label: "a".to_owned(),
                        text: "Keep it local".to_owned(),
                    },
                    RequestOption {
                        label: "b".to_owned(),
                        text: "Share the service".to_owned(),
                    },
                ],
                recommendation: "a".to_owned(),
                blocking: true,
                asker: SUBJECT.to_owned(),
                state: RequestState::Open {
                    holder: Some(SUBJECT.to_owned()),
                },
                advice: Vec::new(),
                overturned: Vec::new(),
                opened_at: now,
                updated_at: now,
            })
        });
        let passed = holder_or_refusal(&env, GROUP, Some(SUBJECT), &["pass", "g-route-req-pass"]);
        (opened, passed)
    };

    let parent = parent.map_or_else(|| "none".to_owned(), |name| format!("`{name}`"));
    let label = |outcome: Result<String, String>| match outcome {
        Ok(holder) => format!("`{holder}`"),
        Err(code) => format!("refused `{code}`"),
    };
    format!(
        "| {role} | {parent} | {} | {} |\n",
        label(opened),
        label(passed)
    )
}

/// The per-role routing table the delegated-authority design embeds.
///
/// `scripts/check-request-routing-docs.py` compares the design's table with
/// this golden; refresh both with `make goldens UPDATE=1` and `--write`.
#[test]
fn request_routing_golden() {
    let mut table = String::from(
        "| Seat | `reports_to` | `request open` holder | `request pass` holder |\n\
         | --- | --- | --- | --- |\n",
    );
    for (role, parent) in [
        ("colonel", None),
        ("colonel", Some("general")),
        ("major", None),
        ("major", Some("colonel")),
        ("captain", None),
        ("captain", Some("colonel")),
        ("lieutenant", None),
        ("lieutenant", Some("captain")),
        ("lieutenant", Some("colonel")),
        ("sergeant", None),
        ("sergeant", Some("lieutenant")),
        ("sergeant", Some("colonel")),
        ("private", Some("sergeant")),
    ] {
        table.push_str(&routing_row(role, parent));
    }
    Goldens::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/goldens"))
        .check("output/request-routing.txt", &table)
        .unwrap();
}

fn piped_request(group: &Group, seat: Option<&str>, format: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = group.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", Group::session("trial", seat));
    } else {
        cmd.args(["--group", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    cmd.output().unwrap()
}

fn terminal_request(
    group: &Group,
    seat: Option<&str>,
    format: Option<&str>,
    args: &[&str],
) -> support::OnTerminal {
    let mut cmd = group.command();
    cmd.arg("request");
    if let Some(seat) = seat {
        cmd.env("CLAUDE_CODE_SESSION_ID", Group::session("trial", seat));
    } else {
        cmd.args(["--group", "trial"]);
    }
    cmd.args(args);
    if let Some(format) = format {
        cmd.env("FORMATION_FORMAT", format);
    }
    support::on_terminal(cmd)
}

/// Refuse a terminal call with `code`: exit 1, nothing on stdout, the error as JSON on stderr.
fn refuse_on_terminal(group: &Group, args: &[&str], code: &str) {
    let out = terminal_request(group, None, None, args);
    assert_eq!(out.status.code(), Some(1), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    let error: Value = serde_json::from_str(&out.stderr).unwrap();
    assert_eq!(error["code"], code, "{error}");
}

#[test]
fn piped_format_json_selects_the_json_document_and_refusal() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();
    let expected = group.json(None, &["list"]);

    let out = piped_request(&group, None, Some("json"), &["list"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);
    assert_eq!(listed[0]["id"], id);

    let out = piped_request(
        &group,
        Some(LIEUTENANT),
        Some("json"),
        &["settle", &id, "--option", "a"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "not_authorized", "{error}");
    assert!(error["error"].as_str().is_some(), "{error}");
}

#[test]
fn explicit_json_overrides_a_human_preference() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    group.json(Some(LIEUTENANT), OPEN);
    let expected = group.json(None, &["list"]);

    let out = piped_request(&group, None, Some("human"), &["list", "--json"]);
    assert!(out.status.success(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed, expected);

    let terminal = terminal_request(&group, None, Some("human"), &["list", "--json"]);
    assert!(terminal.status.success(), "{}", terminal.stderr);
    let listed: Value = serde_json::from_str(&terminal.stdout).unwrap();
    assert_eq!(listed, expected);

    let human = piped_request(&group, None, Some("human"), &["list"]);
    assert!(human.status.success(), "{human:?}");
    assert!(serde_json::from_slice::<Value>(&human.stdout).is_err());
    assert!(String::from_utf8(human.stdout).unwrap().contains('\t'));
}

#[test]
fn automatic_list_stays_a_table_on_a_terminal_and_rows_in_a_pipe() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let opened = group.json(Some(LIEUTENANT), OPEN);
    let id = opened["id"].as_str().unwrap().to_owned();

    for format in [None, Some("auto"), Some("pretty"), Some("")] {
        let out = piped_request(&group, None, format, &["list"]);
        assert!(out.status.success(), "{format:?} {out:?}");
        assert!(out.stderr.is_empty(), "{format:?} {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(serde_json::from_str::<Value>(&text).is_err());
        let row = text.lines().next().unwrap();
        assert_eq!(row.split('\t').count(), 11, "{format:?} {row}");
        assert!(row.contains(&id), "{format:?} {row}");

        let terminal = terminal_request(&group, None, format, &["list"]);
        assert!(terminal.status.success(), "{format:?} {}", terminal.stderr);
        assert!(terminal.stdout.contains("ID"), "{format:?}");
        assert!(terminal.stdout.contains(&id), "{format:?}");
        assert!(serde_json::from_str::<Value>(&terminal.stdout).is_err());
    }
}

#[test]
fn open_records_bound_workspaces_defaults_to_askers_and_refuses_unknown() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // Without `--binds`, the request binds its own target workspace and text output omits `binds`.
    let single = group.json(Some(LIEUTENANT), OPEN);
    let single_id = single["id"].as_str().unwrap();
    assert_eq!(single["workspace"], "app");
    assert_eq!(single["binds"], json!(["app"]));
    let single_text = success(group.request(None, &["show", single_id]));
    assert!(!single_text.contains("binds     "), "{single_text}");
    assert_eq!(
        group.json(None, &["show", single_id])["binds"],
        json!(["app"])
    );

    // Without `--binds` and with `--workspace`, the request binds that target workspace.
    let targeted = group.json(Some(ADVISOR), &with_workspace("web", &[]));
    let targeted_id = targeted["id"].as_str().unwrap();
    assert_eq!(targeted["workspace"], "web");
    assert_eq!(targeted["binds"], json!(["web"]));
    let targeted_text = success(group.request(None, &["show", targeted_id]));
    assert!(!targeted_text.contains("binds     "), "{targeted_text}");

    // Repeatable `--binds` stores each workspace once in order; text and JSON both print them.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web", "--binds", "app"]);
    let multi = group.json(Some(LIEUTENANT), &multi_args);
    let multi_id = multi["id"].as_str().unwrap();
    assert_eq!(multi["workspace"], "app");
    assert_eq!(multi["binds"], json!(["app", "web"]));
    let multi_text = success(group.request(None, &["show", multi_id]));
    assert!(multi_text.contains("binds     app, web\n"), "{multi_text}");
    assert_eq!(
        group.json(None, &["show", multi_id])["binds"],
        json!(["app", "web"])
    );
    let listed = group.json(None, &["list"]);
    let listed_multi = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == multi_id)
        .unwrap();
    assert_eq!(listed_multi["binds"], json!(["app", "web"]));

    // The first bind chooses the target even for an asker assigned elsewhere or nowhere.
    for asker in [LIEUTENANT, COLONEL] {
        let other = group.json(Some(asker), &open_on("other", &["--binds", "web"]));
        assert_eq!(other["workspace"], "web");
        assert_eq!(other["binds"], json!(["web"]));
        let text = group.text(None, &["show", other["id"].as_str().unwrap()]);
        assert!(!text.contains("binds     "), "{text}");
    }
    let explicit = group.json(
        Some(LIEUTENANT),
        &with_workspace(
            "web",
            &["--binds", "app", "--binds", "web", "--binds", "app"],
        ),
    );
    assert_eq!(explicit["workspace"], "web");
    assert_eq!(explicit["binds"], json!(["web", "app"]));

    // Unknown bound workspace is refused without storing a request or mailing the colonel.
    let before_count = group.json(None, &["list"]).as_array().unwrap().len();
    let before_mail = group.inbox(COLONEL).len();
    let mut bad_args = OPEN.to_vec();
    bad_args.extend(["--binds", "app", "--binds", "missing"]);
    let error = group.refuse(Some(LIEUTENANT), &bad_args, "unknown_workspace");
    assert!(
        error["error"].as_str().unwrap().contains("`app`"),
        "{error}"
    );
    assert_eq!(
        group.json(None, &["list"]).as_array().unwrap().len(),
        before_count
    );
    assert_eq!(group.inbox(COLONEL).len(), before_mail);

    // `request carry` preserves `binds` into the next group.
    group.join_in(COLONEL, "next");
    group.apply_in("next", &two_workspace_roster());
    let carried = parse(group.request_in(
        "next",
        None,
        &["carry", "--from", "trial", "--as", COLONEL, "--json"],
    ));
    let carried_multi = carried
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == multi_id)
        .unwrap();
    assert_eq!(carried_multi["binds"], json!(["app", "web"]));
}

#[test]
fn group_wide_bindings_require_the_general_even_with_a_group_grant() {
    let usage = include_str!("../../../docs/usage.md");
    let recovery = |command: &str| {
        let key = format!("| `room_wide_binding` from `formation request {command}` |");
        usage.lines().find(|line| line.starts_with(&key)).unwrap()
    };
    let existing = recovery("settle <request>");
    assert!(existing.contains("remains open and unchanged"));
    assert!(existing.contains("settle it yourself from a terminal"));
    let immediate = recovery("open --settle");
    assert!(immediate.contains("one-step open stores no request"));
    assert!(immediate.contains("Retry `formation request open` without `--settle`"));
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant("add", COLONEL, "all");
    group.grant("withhold", COLONEL, "web");

    let mut args = OPEN.to_vec();
    args.extend(["--binds", "app", "--binds", "all"]);
    let opened = group.json(Some(LIEUTENANT), &args);
    let id = opened["id"].as_str().unwrap();
    let before = group.json(None, &["show", id]);
    group.refuse(
        Some(COLONEL),
        &["settle", id, "--option", "a"],
        "room_wide_binding",
    );
    assert_eq!(group.json(None, &["show", id]), before);

    // A successful retry must leave the original record available for the legacy case.
    let record = args.iter().position(|arg| *arg == "--record").unwrap() + 1;
    args[record] = "retry-ref";
    let mut self_settle = args.clone();
    self_settle.extend(["--settle", "a"]);
    let requests = group.json(None, &["list"]);
    group.refuse(Some(LIEUTENANT), &self_settle, "room_wide_binding");
    assert_eq!(group.json(None, &["list"]), requests);
    let retried = group.json(Some(LIEUTENANT), &args);
    assert_ne!(retried["id"], opened["id"]);
    let retry_id = retried["id"].as_str().unwrap();
    let terminal = terminal_request(
        &group,
        None,
        Some("json"),
        &["settle", retry_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    assert_eq!(
        group.json(None, &["show", retry_id])["settlement"]["seat"],
        "general"
    );

    // A record predating binding lists falls back to its group-wide target.
    let legacy = group.json(Some(ADVISOR), OPEN);
    let legacy_id = legacy["id"].as_str().unwrap();
    // The store never writes `binds` on update, so the pre-binding row is
    // written directly and read back raw.
    let mut python = group.tool_command("python3");
    python
        .args([
            "-c",
            "import sqlite3 as s,sys,json; c=s.connect(sys.argv[1]); \
             c.execute(\"UPDATE group_request SET binds='[]' WHERE id=?\",(sys.argv[2],)); \
             c.commit(); print(json.dumps(c.execute(\
             'SELECT workspace, binds FROM group_request WHERE id=?',(sys.argv[2],)).fetchone()))",
        ])
        .arg(group.home().join("formation.sqlite3"))
        .arg(legacy_id);
    let out = support::SpawnedChild::spawn(&mut python).wait_within(Duration::from_secs(30));
    assert!(out.status.success(), "{out:?}");
    let raw: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(raw, json!(["all", "[]"]));
    group.refuse(
        Some(COLONEL),
        &["settle", legacy_id, "--option", "a"],
        "room_wide_binding",
    );
    let settled = group.json(
        Some(COLONEL),
        &[
            "settle",
            legacy_id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "general");
    let settled = group.json(
        Some(COLONEL),
        &[
            "settle",
            id,
            "--option",
            "a",
            "--general",
            "--source",
            "chat",
        ],
    );
    assert_eq!(settled["settlement"]["seat"], "general");
}

/// Seed the shape written when explicit binds could replace the target.
fn earlier_request(group: &Group, original: &str, target: &str, id: &str) {
    let mut row = group.read("trial", |snapshot| {
        Ok(snapshot.requests().get(original)?.unwrap())
    });
    row.id = id.to_owned();
    row.record = id.to_owned();
    row.workspace = target.to_owned();
    row.binds = vec!["app".to_owned()];
    staffed::write(&group.home(), "trial", |tx| tx.requests().insert(&row));
}

#[test]
fn explicit_and_earlier_targets_bind_authority_and_settlement_mail() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant("add", COLONEL, "app");
    let scope = ["--workspace", "web", "--binds", "app"];
    let mut immediate = open_on("immediate", &scope);
    immediate.extend(["--settle", "a"]);
    let error = group.refuse(Some(COLONEL), &immediate, "not_authorized");
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(group.request_count("trial"), 0);

    let opened = group.json(Some(ADVISOR), &open_on("later", &scope));
    assert_eq!(opened["binds"], json!(["web", "app"]));
    let current = opened["id"].as_str().unwrap();
    earlier_request(&group, current, "web", "earlier");
    earlier_request(&group, current, "all", "earlier-all");
    for id in [current, "earlier"] {
        let before = group.json(None, &["show", id]);
        let error = group.refuse(
            Some(COLONEL),
            &["settle", id, "--option", "a"],
            "not_authorized",
        );
        assert!(
            error["error"].as_str().unwrap().contains("`web`"),
            "{error}"
        );
        assert_eq!(group.json(None, &["show", id]), before);
    }
    group.grant("add", COLONEL, "web");
    let one = group.json(Some(COLONEL), &immediate);
    assert_eq!(one["binds"], json!(["web", "app"]));
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        assert_eq!(
            settlement_envelopes(&group, seat, COLONEL, one["id"].as_str().unwrap()).len(),
            1
        );
    }
    for id in [current, "earlier"] {
        let settled = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
        assert_eq!(
            settled["settlement"]["workspaces"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            settlement_envelopes(&group, WEB_LIEUTENANT, COLONEL, id).len(),
            1
        );
    }
    let old = group.json(None, &["show", "earlier"]);
    assert_eq!(old["binds"], json!(["app"]));
    assert!(
        group
            .text(None, &["show", "earlier"])
            .contains("binds     app\n")
    );

    let wide = group.json(
        Some(ADVISOR),
        &open_on("wide", &["--workspace", "all", "--binds", "app"]),
    );
    assert_eq!(wide["binds"], json!(["all", "app"]));
    for id in [wide["id"].as_str().unwrap(), "earlier-all"] {
        group.refuse(
            Some(COLONEL),
            &["settle", id, "--option", "a"],
            "room_wide_binding",
        );
        let result = group.json(
            Some(COLONEL),
            &[
                "settle",
                id,
                "--option",
                "a",
                "--general",
                "--source",
                "chat",
            ],
        );
        assert_eq!(result["settlement"]["seat"], "general");
        assert_eq!(
            settlement_envelopes(&group, WEB_LIEUTENANT, COLONEL, id).len(),
            1
        );
    }
    assert_eq!(
        group.json(None, &["show", "earlier-all"])["binds"],
        json!(["app"])
    );
}

#[test]
fn settle_requires_covering_grant_in_every_bound_workspace() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    // Lieutenant's catalog default for `land` covers `app` only, not `web`.
    let open_land = [
        "open",
        "--class",
        "land",
        "--record",
        "pr-1",
        "--ask",
        "Land across both?",
        "--option",
        "a: Yes",
        "--option",
        "b: No",
        "--recommend",
        "a",
        "--binds",
        "app",
        "--binds",
        "web",
        "--settle",
        "a",
    ];
    let error = group.refuse(Some(LIEUTENANT), &open_land, "not_authorized");
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(group.json(None, &["list"]), json!([]));

    // Colonel granted `design` in `app` only cannot settle a request binding `app` and `web`.
    group.grant("add", COLONEL, "app");
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = group.json(Some(LIEUTENANT), &multi_args);
    let id = opened["id"].as_str().unwrap();

    let error = group.refuse(
        Some(COLONEL),
        &["settle", id, "--option", "a"],
        "not_authorized",
    );
    assert!(
        error["error"].as_str().unwrap().contains("`web`"),
        "{error}"
    );
    assert_eq!(group.json(None, &["show", id])["state"], "open");

    // Once covered in `web` too, the colonel settles it and both limits are recorded. A limit is
    // one field: a line break or tab in it cannot start a row of its own.
    group.grant_with_limit("add", COLONEL, "web", "web limit\nsecond line\tend");
    let settled = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], COLONEL);
    assert_eq!(
        settled["settlement"]["limit"],
        "reversible settings; web limit\nsecond line\tend"
    );
    let workspaces = settled["settlement"]["workspaces"].as_array().unwrap();
    assert_eq!(workspaces.len(), 2, "{settled}");
    assert_eq!(workspaces[0]["workspace"], "app");
    assert_eq!(workspaces[0]["grant_id"], 1);
    assert_eq!(workspaces[0]["limit"], "reversible settings");
    assert_eq!(workspaces[1]["workspace"], "web");
    assert_eq!(workspaces[1]["grant_id"], 2);
    assert_eq!(workspaces[1]["limit"], "web limit\nsecond line\tend");
    assert_eq!(settled["settlement"]["grant_id"], 1);

    let shown = group.text(None, &["show", id]);
    assert!(shown.contains("grant app=1, web=2"), "{shown}");
    assert!(
        shown.contains("authority app: grant 1, limit reversible settings"),
        "{shown}"
    );
    assert!(
        shown.contains("authority web: grant 2, limit web limit\\nsecond line\\tend\n"),
        "{shown}"
    );
}

#[test]
fn settlement_keeps_each_workspace_authority_whatever_order_they_were_bound() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant_with_limit("add", COLONEL, "app", "app limit");
    group.grant_with_limit("add", COLONEL, "web", "web limit");

    let mut settled = Vec::new();
    for (record, binds) in [
        ("order-ref-1", ["app", "web"]),
        ("order-ref-2", ["web", "app"]),
    ] {
        let mut args = OPEN.to_vec();
        args[4] = record;
        args.extend(["--binds", binds[0], "--binds", binds[1]]);
        let opened = group.json(Some(LIEUTENANT), &args);
        let id = opened["id"].as_str().unwrap();
        let done = group.json(Some(COLONEL), &["settle", id, "--option", "a"]);
        settled.push(done["settlement"].clone());
    }
    assert_eq!(settled[0]["workspaces"], settled[1]["workspaces"]);
    assert_eq!(settled[0]["grant_id"], settled[1]["grant_id"]);
    assert_eq!(settled[0]["limit"], settled[1]["limit"]);
    assert_eq!(
        settled[0]["workspaces"],
        json!([
            {"workspace": "app", "grant_id": 1, "limit": "app limit"},
            {"workspace": "web", "grant_id": 2, "limit": "web limit"},
        ])
    );
}

fn settlement_envelopes(group: &Group, seat: &str, sender: &str, id: &str) -> Vec<Value> {
    group
        .inbox(seat)
        .into_iter()
        .filter(|message| {
            message["sender"] == sender
                && message["request_id"] == id
                && message["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(id) && body.contains("settled"))
        })
        .collect()
}

#[test]
fn settle_two_workspaces_mails_asker_bound_lieutenants_and_colonel_once_each() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());

    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);

    // Distinct asker (advisor): asker, both bound lieutenants and the colonel each
    // receive one envelope carrying the request id.
    multi_args[4] = "advisor-ref";
    let from_advisor = group.json(Some(ADVISOR), &multi_args);
    let advisor_id = from_advisor["id"].as_str().unwrap();
    let terminal = terminal_request(
        &group,
        None,
        Some("json"),
        &["settle", advisor_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [ADVISOR, LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, "general", advisor_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // Lieutenant who is also the asker gets one envelope, not two; unbound advisor gets none.
    multi_args[4] = "lieutenant-ref";
    let from_lieutenant = group.json(Some(LIEUTENANT), &multi_args);
    let lieutenant_id = from_lieutenant["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            lieutenant_id,
            "--option",
            "b",
            "--general",
            "--source",
            "colonel chat",
        ],
    );
    for seat in [LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, lieutenant_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, COLONEL, lieutenant_id).is_empty());

    // Colonel who is also the asker gets one envelope, not two.
    multi_args[4] = "colonel-ref";
    let from_colonel = group.json(Some(COLONEL), &multi_args);
    let colonel_id = from_colonel["id"].as_str().unwrap();
    let terminal = terminal_request(
        &group,
        None,
        Some("json"),
        &["settle", colonel_id, "--option", "a"],
    );
    assert!(terminal.status.success(), "{}", terminal.stderr);
    for seat in [COLONEL, LIEUTENANT, WEB_LIEUTENANT] {
        let envelopes = settlement_envelopes(&group, seat, "general", colonel_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, "general", colonel_id).is_empty());
}

#[test]
fn delegated_settle_mails_bound_workspaces_once_per_seat_and_skips_unjoined() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, ADVISOR]);
    group.apply(&two_workspace_roster());
    group.grant("add", COLONEL, "all");

    // Two workspaces: asker/lieutenant, other bound lieutenant, and their shared colonel
    // each get one envelope from the settling colonel.
    let mut multi_args = OPEN.to_vec();
    multi_args.extend(["--binds", "app", "--binds", "web"]);
    let opened = group.json(Some(LIEUTENANT), &multi_args);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    for seat in [LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, ADVISOR, COLONEL, id).is_empty());

    // A general settlement binding `all` reaches every lieutenant and colonel once each.
    let mut all_args = OPEN.to_vec();
    all_args[4] = "all-ref";
    let all_opened = group.json(Some(ADVISOR), &all_args);
    let all_id = all_opened["id"].as_str().unwrap();
    group.json(
        Some(COLONEL),
        &[
            "settle",
            all_id,
            "--option",
            "b",
            "--general",
            "--source",
            "chat",
        ],
    );
    for seat in [ADVISOR, LIEUTENANT, WEB_LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, all_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }

    // An unjoined bound lieutenant on the roster does not fail settlement.
    let partial = Group::new(&[COLONEL, LIEUTENANT]);
    partial.apply(&two_workspace_roster());
    partial.grant("add", COLONEL, "all");
    let partial_opened = partial.json(Some(LIEUTENANT), &multi_args);
    let partial_id = partial_opened["id"].as_str().unwrap();
    let immediate = partial.json(
        Some(COLONEL),
        &open_on(
            "unjoined",
            &["--workspace", "web", "--binds", "app", "--settle", "a"],
        ),
    );
    assert_eq!(immediate["state"], "settled");
    let settled = partial.json(Some(COLONEL), &["settle", partial_id, "--option", "a"]);
    assert_eq!(settled["state"], "settled");
    for seat in [LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&partial, seat, COLONEL, partial_id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
}

#[test]
fn settle_one_workspace_mails_asker_lieutenant_and_colonel() {
    let group = Group::new(&[COLONEL, LIEUTENANT, WEB_LIEUTENANT, WORKER]);
    let mut roster = two_workspace_roster();
    roster["seats"].as_array_mut().unwrap().push(json!({
        "name": WORKER, "role": "sergeant", "workspace": "app", "reports_to": LIEUTENANT
    }));
    group.apply(&roster);
    group.grant("add", COLONEL, "app");

    // The asker, its workspace's lieutenant and the colonel each get one envelope; the other
    // workspace's lieutenant gets none.
    let opened = group.json(Some(WORKER), OPEN);
    let id = opened["id"].as_str().unwrap();
    group.json(Some(LIEUTENANT), &["pass", id]);
    group.json(Some(COLONEL), &["settle", id, "--option", "a"]);

    for seat in [WORKER, LIEUTENANT, COLONEL] {
        let envelopes = settlement_envelopes(&group, seat, COLONEL, id);
        assert_eq!(envelopes.len(), 1, "{seat}: {envelopes:?}");
    }
    assert!(settlement_envelopes(&group, WEB_LIEUTENANT, COLONEL, id).is_empty());
}

fn general_settle(group: &Group, id: &str, option: &str) {
    group.json(
        Some(COLONEL),
        &[
            "settle",
            id,
            "--option",
            option,
            "--general",
            "--source",
            "operator chat",
        ],
    );
}

#[test]
fn open_on_a_record_with_a_standing_ruling_is_refused_and_prints_it() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let reference = "task\u{202e}-ref";
    let mut open = open_on(reference, &[]);
    let option = open
        .iter_mut()
        .find(|arg| **arg == "a: Keep it local")
        .unwrap();
    *option = "a: Keep it local for task\u{202e}-ref";
    let ruled = group.json(Some(LIEUTENANT), &open);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");
    let inbox = group.inbox(COLONEL).len();
    let before = group.json(None, &["list"]);

    let error = group.refuse(Some(LIEUTENANT), &open, "ruling_exists");
    let message = error["error"].as_str().unwrap();
    assert!(
        message.contains("Keep it local for task\u{202e}-ref"),
        "{message:?}"
    );
    let out = piped_request(&group, Some(LIEUTENANT), None, &open);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr:?}");
    assert!(
        stderr.contains(r"Keep it local for task\u{202e}-ref"),
        "{stderr:?}"
    );
    assert!(!stderr.contains('\u{202e}'), "{stderr:?}");
    for shown in [
        ruled_id,
        "Keep it local",
        "settled by `general, relayed by shift-colonel` with option `a`",
        &format!("--after {ruled_id}"),
    ] {
        assert!(message.contains(shown), "{shown}: {message}");
    }
    // An open that settles at once does not get past the check either.
    group.grant("add", LIEUTENANT, "app");
    group.refuse(
        Some(LIEUTENANT),
        &open_on(reference, &["--settle", "a"]),
        "ruling_exists",
    );
    assert_eq!(group.json(None, &["list"]), before);
    assert_eq!(group.inbox(COLONEL).len(), inbox);

    // Only the same record is checked.
    let other = group.json(Some(LIEUTENANT), &open_on("other-ref", &[]));
    assert_eq!(other["state"], "open");

    let events = group.audit("request open");
    let refused = &events[events.len() - 3];
    assert_eq!(refused["status"], "failure");
    assert_eq!(refused["error_code"], "ruling_exists");
    assert_eq!(refused["inputs"]["after"], "absent");
    assert_eq!(refused["inputs"]["record"], "redacted");
}

#[test]
fn after_opens_a_follow_up_only_by_naming_the_newest_standing_ruling() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    // Two requests on one record are open together, so no ruling stands when each opens.
    let first = group.json(Some(LIEUTENANT), OPEN);
    let second = group.json(Some(LIEUTENANT), OPEN);
    let (first_id, second_id) = (
        first["id"].as_str().unwrap(),
        second["id"].as_str().unwrap(),
    );
    // The later settlement is the newest, whatever the order they opened in.
    general_settle(&group, second_id, "b");
    general_settle(&group, first_id, "a");

    for wrong in [second_id, "req-trial-missing"] {
        let error = group.refuse(
            Some(LIEUTENANT),
            &open_on("task-ref", &["--after", wrong]),
            "ruling_exists",
        );
        let message = error["error"].as_str().unwrap();
        assert!(
            message.contains(&format!("--after {first_id}")),
            "{message}"
        );
    }
    let count = group.json(None, &["list"]).as_array().unwrap().len();
    assert_eq!(count, 2);

    let follow_up = group.json(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--after", first_id]),
    );
    assert_eq!(follow_up["state"], "open");
    assert_eq!(follow_up["holder"], COLONEL);
    assert_eq!(follow_up["record"], "task-ref");
    assert!(follow_up.get("after").is_none(), "{follow_up}");
    group.assert_mail(COLONEL, LIEUTENANT, follow_up["id"].as_str().unwrap());

    let events = group.audit("request open");
    let succeeded = events.last().unwrap();
    assert_eq!(succeeded["status"], "success");
    assert_eq!(succeeded["inputs"]["after"], json!({"request": first_id}));
    for refused in events.iter().filter(|event| event["status"] == "failure") {
        assert_eq!(refused["inputs"]["after"], "redacted", "{refused}");
        assert!(!refused.to_string().contains("req-trial-missing"));
    }
}

#[test]
fn after_with_settle_follows_the_ruling_and_settles_at_once() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    group.grant("add", LIEUTENANT, "app");
    let ruled = group.json(Some(LIEUTENANT), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");

    let settled = group.json(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--settle", "b", "--after", ruled_id]),
    );
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["option"], "b");
}

#[test]
fn a_withdrawn_ruling_does_not_block_and_after_needs_a_standing_one() {
    let group = Group::new(&[COLONEL, LIEUTENANT]);
    group.apply_roster();
    let ruled = group.json(Some(LIEUTENANT), OPEN);
    let ruled_id = ruled["id"].as_str().unwrap();
    general_settle(&group, ruled_id, "a");
    group.json(Some(COLONEL), &["reopen", ruled_id, "--general"]);

    // The reopened request holds no ruling, so the record opens as it did before.
    let reopened = group.json(Some(LIEUTENANT), OPEN);
    assert_eq!(reopened["state"], "open");
    // Nothing stands to follow, so `--after` is invalid input, not `ruling_exists`.
    group.refuse(
        Some(LIEUTENANT),
        &open_on("task-ref", &["--after", ruled_id]),
        "invalid_after",
    );
    group.grant("add", LIEUTENANT, "app");
    group.refuse(
        Some(LIEUTENANT),
        &open_on(
            "fresh-ref",
            &["--settle", "a", "--after", "req-trial-missing"],
        ),
        "invalid_after",
    );
    assert_eq!(group.json(None, &["list"]).as_array().unwrap().len(), 2);

    let events = group.audit("request open");
    let refused = events.last().unwrap();
    assert_eq!(refused["error_code"], "invalid_after");
    assert_eq!(refused["inputs"]["after"], "redacted");
    assert!(!refused.to_string().contains("req-trial-missing"));
}
