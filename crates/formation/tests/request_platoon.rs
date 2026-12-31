//! Platoon-command escalation, scoped authority, and cross-group isolation tests.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "unrecoverable integration fixture errors"
)]

#[allow(dead_code, reason = "this crate needs only the terminal helper")]
mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Duration;

use support::bare_group;
use support::request::{open_on, parse, run_with_input, success};

/// Seed a group with a full chain of command in `HomeStore` with `seats`, joining each
/// non-private seat through the CLI so sessions and active seat bindings are real.
struct PlatoonGroup {
    root: TempRoot,
    home: PathBuf,
}

impl PlatoonGroup {
    fn new() -> Self {
        let root = TempRoot::new("FORMATION").unwrap();
        let home = root.path().join("formation-home");
        Self { root, home }
    }

    fn seat(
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

    fn command(&self) -> Command {
        let mut cmd = self.root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.env("FORMATION_HOME", &self.home)
            .env_remove("FORMATION_GROUP")
            .env_remove("FORMATION_CLI_VERSION")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("ANTIGRAVITY_CONVERSATION_ID");
        cmd
    }

    fn store(&self) -> formation_store::HomeStore {
        formation_store::HomeStore::open(&self.home).unwrap()
    }

    fn join(&self, group: &str, seat: &str, session: &str) {
        bare_group::open(&self.home, group);
        let mut cmd = self.command();
        cmd.env("CODEX_THREAD_ID", session)
            .args(["mail", "join", seat, "--group", group]);
        let out = support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(30));
        success(out);
    }

    fn apply_seats(&self, group: &str, seats: &[formation_store::RosterSeat], applied_by: &str) {
        let gid = formation_store::GroupId::try_new(group).unwrap();
        self.store()
            .write_group(&gid, |tx| {
                tx.roster().apply_seats(seats, 1, Some(applied_by), Some(2))
            })
            .unwrap();
    }

    fn run(&self, session: Option<&str>, group: Option<&str>, args: &[&str]) -> Output {
        let mut cmd = self.command();
        if let Some(session) = session {
            cmd.env("CODEX_THREAD_ID", session);
        }
        if let Some(group) = group {
            cmd.args(["--group", group]);
        }
        cmd.args(args);
        support::SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(30))
    }

    fn json(&self, session: Option<&str>, group: Option<&str>, args: &[&str]) -> Value {
        let mut full = args.to_vec();
        full.push("--json");
        parse(self.run(session, group, &full))
    }

    fn refuse(
        &self,
        session: Option<&str>,
        group: Option<&str>,
        args: &[&str],
        code: &str,
    ) -> Value {
        let mut full = args.to_vec();
        full.push("--json");
        let out = self.run(session, group, &full);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        let error: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{error}");
        error
    }
}

#[test]
fn platoon_escalation_chain_advice_and_direct_answers() {
    let env = PlatoonGroup::new();
    let group = "g-23";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("arch-major", "major", None, Some("0-colonel")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat("canon-lt", "lieutenant", Some("canon"), Some("0-colonel")),
        PlatoonGroup::seat("canon-sgt", "sergeant", Some("canon"), Some("canon-lt")),
    ];
    for entry in &seats {
        env.join(group, &entry.name, &format!("sess-{}", entry.name));
    }
    env.apply_seats(group, &seats, "0-colonel");

    // 1. Company chain: sergeant -> lieutenant -> captain -> colonel -> general.
    let mut open_company = vec!["request"];
    open_company.extend_from_slice(&open_on("company-chain", &[]));
    let opened = env.json(Some("sess-orbit-sgt"), Some(group), &open_company);
    let company_id = opened["id"].as_str().unwrap().to_owned();
    assert_eq!(opened["holder"], "orbit-lt");

    let passed_capt = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_capt["holder"], "tools-capt");

    // Advice from a major appends a recommendation and preserves the holder.
    let advised_capt = env.json(
        Some("sess-arch-major"),
        Some(group),
        &[
            "request",
            "advise",
            &company_id,
            "--recommend",
            "b",
            "--note",
            "Check shared coupling",
        ],
    );
    assert_eq!(advised_capt["holder"], "tools-capt");
    assert_eq!(advised_capt["advice"].as_array().unwrap().len(), 1);
    assert_eq!(advised_capt["advice"][0]["seat"], "arch-major");

    let passed_col = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_col["holder"], "0-colonel");

    let passed_gen = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &company_id],
    );
    assert_eq!(passed_gen["holder"], "general");
    assert_eq!(passed_gen["holder_kind"], "general");

    // Advice while held by general preserves holder and sends no extra mail to general.
    let gen_inbox_before = {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    let advised_gen = env.json(
        Some("sess-arch-major"),
        Some(group),
        &[
            "request",
            "advise",
            &company_id,
            "--recommend",
            "a",
            "--note",
            "Second pass favors local",
        ],
    );
    assert_eq!(advised_gen["holder"], "general");
    assert_eq!(advised_gen["advice"].as_array().unwrap().len(), 2);
    let gen_inbox_after = {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(gen_inbox_after, gen_inbox_before);

    // 2. Independent platoon (no captain): sergeant -> lieutenant -> colonel -> general.
    let mut open_indep = vec!["request"];
    open_indep.extend_from_slice(&open_on("indep-chain", &[]));
    let opened_indep = env.json(Some("sess-canon-sgt"), Some(group), &open_indep);
    let indep_id = opened_indep["id"].as_str().unwrap().to_owned();
    assert_eq!(opened_indep["holder"], "canon-lt");
    let passed = env.json(
        Some("sess-canon-lt"),
        Some(group),
        &["request", "pass", &indep_id],
    );
    assert_eq!(passed["holder"], "0-colonel");
    let passed = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &indep_id],
    );
    assert_eq!(passed["holder"], "general");

    // 3. Major -> colonel -> general.
    let mut open_major = vec!["request"];
    open_major.extend_from_slice(&open_on("major-chain", &["--binds", "orbit"]));
    let opened_major = env.json(Some("sess-arch-major"), Some(group), &open_major);
    let major_id = opened_major["id"].as_str().unwrap().to_owned();
    assert_eq!(opened_major["holder"], "0-colonel");
    assert_eq!(opened_major["workspace"], "orbit");
    assert_eq!(opened_major["binds"], json!(["orbit"]));
    let passed = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["request", "pass", &major_id],
    );
    assert_eq!(passed["holder"], "general");

    // 4. Direct answers cannot bypass the sole escalation route.
    for seat in ["orbit-sgt", "orbit-lt", "tools-capt", "arch-major"] {
        env.refuse(
            Some(&format!("sess-{seat}")),
            Some(group),
            &[
                "mail",
                "send",
                "general",
                "--id",
                &format!("bypass-{seat}"),
                "--body",
                "Need a direct decision",
            ],
            "general_via_colonel",
        );
    }
    // `admiral` is reserved and not a recipient in a group.
    env.refuse(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "mail",
            "send",
            "admiral",
            "--id",
            "wrong-op",
            "--body",
            "Legacy operator",
        ],
        "reserved_seat",
    );

    // General asks orbit-lt a direct question from a terminal; orbit-lt may answer in place.
    let question_receipt = {
        let mut cmd = env.command();
        cmd.args([
            "mail",
            "send",
            "orbit-lt",
            "--group",
            group,
            "--id",
            "gen-q-1",
            "--body",
            "What is the failing test?",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["receipt"]
            .as_i64()
            .unwrap()
    };
    let q_str = question_receipt.to_string();
    let answer = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &q_str,
            "--id",
            "lt-ans-1",
            "--body",
            "scheduler::retry_backoff",
        ],
    );
    assert!(answer["receipt"].as_i64().is_some());

    // Another seat cannot piggyback on orbit-lt's question receipt.
    env.refuse(
        Some("sess-canon-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &q_str,
            "--id",
            "canon-hijack",
            "--body",
            "Jumping in",
        ],
        "general_via_colonel",
    );

    // Replying to a non-general message or to a request settlement envelope cannot bypass colonel.
    let col_msg = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "mail",
            "send",
            "orbit-lt",
            "--id",
            "col-note-1",
            "--body",
            "Status check",
        ],
    );
    let col_receipt = col_msg["receipt"].as_i64().unwrap().to_string();
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &col_receipt,
            "--id",
            "lt-re-col",
            "--body",
            "Bypassing via colonel receipt",
        ],
        "general_via_colonel",
    );

    // General settles `company_id`, which sends orbit-lt a request-linked envelope from `general`.
    {
        let mut cmd = env.command();
        cmd.args([
            "request",
            "settle",
            &company_id,
            "--option",
            "a",
            "--group",
            group,
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        let settled: Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(settled["settlement"]["seat"], "general");
    }
    let lt_inbox = env.json(Some("sess-orbit-lt"), Some(group), &["mail", "inbox"]);
    let settlement_receipt = lt_inbox["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| {
            message["sender"] == "general"
                && message["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(&company_id))
        })
        .unwrap()["receipt"]
        .as_i64()
        .unwrap()
        .to_string();
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "mail",
            "send",
            "general",
            "--re",
            &settlement_receipt,
            "--id",
            "lt-re-req",
            "--body",
            "Bypassing via request receipt",
        ],
        "general_via_colonel",
    );
}

#[test]
fn scoped_settlements_refuse_private_ungranted_captain_former_parent_and_bad_session() {
    let env = PlatoonGroup::new();
    let group = "g-24";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat(
            "scribe-lt",
            "lieutenant",
            Some("scribe"),
            Some("tools-capt"),
        ),
    ];
    for entry in &seats {
        env.join(group, &entry.name, &format!("sess-{}", entry.name));
    }
    env.apply_seats(group, &seats, "0-colonel");

    // 1. Catalog defaults: sergeant -> repair, lieutenant -> ship/land, colonel -> staffing.
    let repair = env.json(
        Some("sess-orbit-sgt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "repair",
            "--record",
            "r-repair",
            "--ask",
            "Retry check?",
            "--option",
            "a: Retry",
            "--option",
            "b: Wait",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(repair["state"], "settled");
    assert_eq!(repair["settlement"]["seat"], "orbit-sgt");
    assert_eq!(repair["settlement"]["grant_id"], Value::Null);

    let ship = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "ship",
            "--record",
            "r-ship",
            "--ask",
            "Ship fix?",
            "--option",
            "a: Ship",
            "--option",
            "b: Hold",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(ship["state"], "settled");
    assert_eq!(ship["settlement"]["seat"], "orbit-lt");

    let staffing = env.json(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "staffing",
            "--record",
            "r-staff",
            "--binds",
            "orbit",
            "--ask",
            "Add second squad?",
            "--option",
            "a: Add",
            "--option",
            "b: Keep one",
            "--recommend",
            "a",
            "--settle",
            "a",
        ],
    );
    assert_eq!(staffing["state"], "settled");
    assert_eq!(staffing["workspace"], "orbit");
    assert_eq!(staffing["binds"], json!(["orbit"]));
    assert_eq!(staffing["settlement"]["seat"], "0-colonel");

    // 2. Ungranted captain has no catalog defaults and cannot settle repair/ship/land/design.
    for class in ["repair", "ship", "land", "design"] {
        let req = env.json(
            Some("sess-orbit-lt"),
            Some(group),
            &[
                "request",
                "open",
                "--class",
                class,
                "--record",
                &format!("capt-ungranted-{class}"),
                "--ask",
                "Approve?",
                "--option",
                "a: Yes",
                "--option",
                "b: No",
                "--recommend",
                "a",
            ],
        );
        let id = req["id"].as_str().unwrap();
        assert_eq!(req["holder"], "tools-capt");
        env.refuse(
            Some("sess-tools-capt"),
            Some(group),
            &["request", "settle", id, "--option", "a"],
            "not_authorized",
        );
    }

    // 3. Grant captain `design` on `all` with a limit:
    // settles inside company reach and records the limit.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            group,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "all",
            "--limit",
            "reversible config only",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    let req1 = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "capt-granted-1",
            "--ask",
            "Approve config?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let req1_id = req1["id"].as_str().unwrap();
    let settled = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", req1_id, "--option", "a"],
    );
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["settlement"]["seat"], "tools-capt");
    assert_eq!(settled["settlement"]["limit"], "reversible config only");

    // 4. Recheck withhold at settlement time.
    let req2 = env.json(
        Some("sess-orbit-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "capt-withheld-2",
            "--ask",
            "Approve second?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let req2_id = req2["id"].as_str().unwrap().to_owned();
    let withhold_id = {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "withhold",
            "--group",
            group,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["id"]
            .as_i64()
            .unwrap()
            .to_string()
    };
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", &req2_id, "--option", "a"],
        "not_authorized",
    );
    // Revoke the withhold so only the active grant remains, then move orbit-lt out of tools-capt.
    {
        let mut cmd = env.command();
        cmd.args(["grant", "revoke", &withhold_id, "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }

    // 5. Move orbit-lt to 0-colonel:
    // tools-capt becomes a former parent and loses authority over orbit.
    let moved_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
        PlatoonGroup::seat(
            "scribe-lt",
            "lieutenant",
            Some("scribe"),
            Some("tools-capt"),
        ),
    ];
    env.apply_seats(group, &moved_seats, "0-colonel");

    env.refuse(
        None,
        Some(group),
        &[
            "grant",
            "check",
            "--seat",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "settle", &req2_id, "--option", "a"],
        "not_authorized",
    );
    env.refuse(
        Some("sess-tools-capt"),
        Some(group),
        &["request", "pass", &req2_id],
        "not_authorized",
    );
    // tools-capt still covers scribe, which remains in its company.
    let scribe_req = env.json(
        Some("sess-scribe-lt"),
        Some(group),
        &[
            "request",
            "open",
            "--class",
            "design",
            "--record",
            "scribe-ok",
            "--ask",
            "Approve scribe?",
            "--option",
            "a: Yes",
            "--option",
            "b: No",
            "--recommend",
            "a",
        ],
    );
    let scribe_settled = env.json(
        Some("sess-tools-capt"),
        Some(group),
        &[
            "request",
            "settle",
            scribe_req["id"].as_str().unwrap(),
            "--option",
            "a",
        ],
    );
    assert_eq!(scribe_settled["state"], "settled");

    // 6. Refuse private across mail join, grant add, and request open.
    env.refuse(
        Some("sess-private"),
        Some(group),
        &["mail", "join", "private"],
        "private_no_seat",
    );
    env.refuse(
        Some("sess-0-colonel"),
        Some(group),
        &[
            "grant",
            "add",
            "--to",
            "private",
            "--class",
            "repair",
            "--workspace",
            "orbit",
            "--source",
            "chat",
        ],
        "private_no_seat",
    );
    let mut priv_open = vec!["request", "--as", "private"];
    priv_open.extend_from_slice(&open_on("priv-ref", &[]));
    env.refuse(None, Some(group), &priv_open, "private_no_seat");

    // 7. Refuse unauthorized sessions:
    // unbound, cross-group, mismatched `--as`, stale generation, retired.
    let mut open_bad = vec!["request"];
    open_bad.extend_from_slice(&open_on("bad-sess", &[]));
    env.refuse(
        Some("sess-unbound"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    env.join("g-other", "0-colonel", "sess-other-group");
    env.refuse(
        Some("sess-other-group"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    let mut mismatched = vec!["request", "--as", "0-colonel"];
    mismatched.extend_from_slice(&open_on("mismatch-as", &[]));
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &mismatched,
        "unauthorized_session",
    );

    // Rebind orbit-lt to a newer session: the old generation is now refused.
    env.join(group, "orbit-lt", "sess-orbit-lt-gen2");
    env.refuse(
        Some("sess-orbit-lt"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    // Retire orbit-sgt: its session is refused.
    let gid = formation_store::GroupId::try_new(group).unwrap();
    env.store()
        .write_group(&gid, |tx| tx.seats().retire("orbit-sgt", 1, 1_700_000_000))
        .unwrap();
    env.refuse(
        Some("sess-orbit-sgt"),
        Some(group),
        &open_bad,
        "unauthorized_session",
    );

    let request_id = repair["id"].as_str().unwrap();
    let reads: &[&[&str]] = &[
        &["grant", "list"],
        &[
            "grant",
            "check",
            "--seat",
            "0-colonel",
            "--class",
            "staffing",
        ],
        &["rule", "list"],
        &["rule", "show", "missing"],
        &["request", "list"],
        &["request", "show", request_id],
    ];
    for session in [
        "sess-unbound",
        "sess-other-group",
        "sess-orbit-lt",
        "sess-orbit-sgt",
    ] {
        for command in reads {
            env.refuse(Some(session), Some(group), command, "unauthorized_session");
        }
        env.refuse(
            Some(session),
            Some(group),
            &["request", "carry", "--from", "g-other"],
            "unauthorized_session",
        );
    }
    for session in [None, Some("sess-0-colonel")] {
        for command in [
            &["grant", "list"][..],
            &[
                "grant",
                "check",
                "--seat",
                "0-colonel",
                "--class",
                "staffing",
            ],
            &["rule", "list"],
            &["request", "list"],
            &["request", "show", request_id],
        ] {
            env.json(session, Some(group), command);
        }
    }
}

#[test]
fn settle_refusals_name_only_holders_that_are_not_retired() {
    let env = PlatoonGroup::new();
    let group = "g-retired-holder";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        PlatoonGroup::seat("canon-lt", "lieutenant", Some("canon"), Some("0-colonel")),
        PlatoonGroup::seat("scribe-lt", "lieutenant", Some("scribe"), Some("0-colonel")),
    ];
    for entry in &seats {
        env.join(group, &entry.name, &format!("sess-{}", entry.name));
    }
    env.apply_seats(group, &seats, "0-colonel");
    for seat in ["canon-lt", "scribe-lt"] {
        let mut cmd = env.command();
        cmd.args(["grant", "add", "--group", group, "--to", seat]);
        cmd.args(["--class", "operator", "--workspace", "canon"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }

    // `ship` has one holder by default; `operator` has the two granted above.
    let requests = ["ship", "operator"].map(|class| {
        let opened = env.json(
            Some("sess-0-colonel"),
            Some(group),
            &[
                "request",
                "open",
                "--class",
                class,
                "--record",
                class,
                "--binds",
                "canon",
                "--ask",
                "Proceed?",
                "--option",
                "a: Yes",
                "--option",
                "b: No",
                "--recommend",
                "a",
            ],
        );
        (class, opened["id"].as_str().unwrap().to_owned())
    });

    let assert_hints = |hints: [&str; 2]| {
        for ((class, id), hint) in requests.iter().zip(hints) {
            let settle = env.refuse(
                Some("sess-orbit-lt"),
                Some(group),
                &["request", "settle", id, "--option", "a"],
                "not_authorized",
            );
            let check = env.refuse(
                None,
                Some(group),
                &[
                    "grant",
                    "check",
                    "--seat",
                    "orbit-lt",
                    "--class",
                    class,
                    "--workspace",
                    "canon",
                ],
                "not_authorized",
            );
            assert_eq!(settle["error"], check["error"]);
            let message = settle["error"].as_str().unwrap();
            assert!(message.ends_with(&format!("({hint})")), "{message}");
        }
    };
    assert_hints([
        "current holders: canon-lt",
        "current holders: canon-lt, scribe-lt",
    ]);
    env.json(
        Some("sess-0-colonel"),
        Some(group),
        &["roster", "retire", "canon-lt", "--confirm"],
    );
    assert_hints(["default holder: lieutenant", "current holders: scribe-lt"]);
}

#[test]
fn cross_group_carry_requires_named_endpoints_and_recomputes_holders() {
    let env = PlatoonGroup::new();
    let src = "g-src";
    let dst = "g-dst";

    let src_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("tools-capt", "captain", None, Some("0-colonel")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("tools-capt")),
    ];
    for entry in &src_seats {
        env.join(src, &entry.name, &format!("sess-src-{}", entry.name));
    }
    env.apply_seats(src, &src_seats, "0-colonel");

    // Grant tools-capt in g-src so we can prove source grants never carry over.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            src,
            "--to",
            "tools-capt",
            "--class",
            "design",
            "--workspace",
            "all",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }

    // Open two requests in g-src: one held by tools-capt, one escalated to general.
    let mut open1 = vec!["request"];
    open1.extend_from_slice(&open_on("carry-capt", &[]));
    let req_capt = env.json(Some("sess-src-orbit-lt"), Some(src), &open1);
    let req_capt_id = req_capt["id"].as_str().unwrap().to_owned();
    assert_eq!(req_capt["holder"], "tools-capt");

    let mut open2 = vec!["request"];
    open2.extend_from_slice(&open_on("carry-gen", &[]));
    let req_gen = env.json(Some("sess-src-0-colonel"), Some(src), &open2);
    let req_gen_id = req_gen["id"].as_str().unwrap().to_owned();
    assert_eq!(req_gen["holder"], "general");

    // Destination group drops tools-capt; orbit-lt reports directly to 0-colonel.
    let dst_seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
    ];
    for entry in &dst_seats {
        env.join(dst, &entry.name, &format!("sess-dst-{}", entry.name));
    }
    env.apply_seats(dst, &dst_seats, "0-colonel");

    // Omitting `--group` (relying on session route alone) is refused.
    env.refuse(
        Some("sess-dst-0-colonel"),
        None,
        &["request", "carry", "--from", src],
        "carry_endpoints_required",
    );
    // Identical source and destination is refused.
    env.refuse(
        None,
        Some(src),
        &["request", "carry", "--from", src],
        "invalid_transfer",
    );

    // Terminal general carries with explicit named endpoints.
    let carried: Value = {
        let mut cmd = env.command();
        cmd.args(["request", "carry", "--from", src, "--group", dst, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str(&out.stdout).unwrap()
    };
    let items = carried.as_array().unwrap();
    assert_eq!(items.len(), 2, "{carried}");
    let capt_carried = items.iter().find(|row| row["id"] == req_capt_id).unwrap();
    let gen_carried = items.iter().find(|row| row["id"] == req_gen_id).unwrap();
    assert_eq!(capt_carried["holder"], "0-colonel");
    assert_eq!(gen_carried["holder"], "general");

    // Source grants never leak into destination.
    let dst_grants = env.json(None, Some(dst), &["grant", "list"]);
    assert_eq!(dst_grants["grants"], json!([]));
}

#[test]
fn closed_group_carry_refuses_a_former_colonel_session() {
    use formation_store::contract::{CloseGroup, GroupCloseKind};

    let env = PlatoonGroup::new();
    let src = "g-src-closed";
    let dst = "g-dst-closed";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
    ];
    env.join(src, "0-colonel", "sess-old-colonel");
    env.join(src, "orbit-lt", "sess-src-orbit-lt");
    env.apply_seats(src, &seats, "0-colonel");

    let mut open = vec!["request"];
    open.extend_from_slice(&open_on("closed-carry", &[]));
    let opened = env.json(Some("sess-src-orbit-lt"), Some(src), &open);
    let opened_id = opened["id"].as_str().unwrap().to_owned();

    // Rebind the colonel seat: the old session is displaced before close.
    env.join(src, "0-colonel", "sess-new-colonel");

    // Close the source group; the closing occupant is sess-new-colonel.
    let gid = formation_store::GroupId::try_new(src).unwrap();
    env.store()
        .write(|tx| {
            let revision = tx.groups().get(&gid)?.unwrap().revision;
            tx.groups().close(
                &gid,
                &CloseGroup {
                    expected_revision: revision,
                    kind: GroupCloseKind::Verified,
                    actor: Some("0-colonel"),
                    reason: "done",
                    at: 1_800_000_000,
                    affected_ids: &[],
                    evidence_refs: &[],
                    successors: &[],
                },
            )?;
            Ok(())
        })
        .unwrap();

    env.join(dst, "orbit-lt", "sess-dst-orbit-lt");
    env.join(dst, "0-colonel", "sess-old-colonel");
    env.apply_seats(dst, &seats, "0-colonel");

    // The displaced former colonel session holds destination authority but
    // was not the occupant at close, so the closed source refuses it.
    env.refuse(
        Some("sess-old-colonel"),
        Some(dst),
        &["request", "carry", "--from", src],
        "opening_colonel_required",
    );
    let dst_reqs = env.json(Some("sess-old-colonel"), Some(dst), &["request", "list"]);
    assert_eq!(dst_reqs, json!([]));

    // The closing occupant session carries the open request out.
    env.join(dst, "0-colonel", "sess-new-colonel");
    let carried = env.json(
        Some("sess-new-colonel"),
        Some(dst),
        &["request", "carry", "--from", src],
    );
    let items = carried.as_array().unwrap();
    assert_eq!(items.len(), 1, "{carried}");
    assert_eq!(items[0]["id"], opened_id);
    assert_eq!(items[0]["holder"], "0-colonel");
}

#[test]
fn identical_ids_in_different_groups_cannot_leak_state() {
    use formation_store::contract::{Request, RequestOption, RequestState};
    use time::OffsetDateTime;

    let env = PlatoonGroup::new();
    let alpha = "g-alpha";
    let beta = "g-beta";
    let seats = [
        PlatoonGroup::seat("0-colonel", "colonel", None, Some("general")),
        PlatoonGroup::seat("orbit-lt", "lieutenant", Some("orbit"), Some("0-colonel")),
        PlatoonGroup::seat("orbit-sgt", "sergeant", Some("orbit"), Some("orbit-lt")),
    ];

    for group in [alpha, beta] {
        for entry in &seats {
            env.join(group, &entry.name, &format!("sess-{group}-{}", entry.name));
        }
        env.apply_seats(group, &seats, "0-colonel");
    }

    // Seed identical request ID `shared-req-1` AND identical receipt IDs 1 & 2 in both groups.
    let now = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
    let shared_req = Request {
        id: "shared-req-1".to_owned(),
        class: "design".to_owned(),
        record: "shared-rec".to_owned(),
        workspace: "orbit".to_owned(),
        binds: vec!["orbit".to_owned()],
        ask: "Shared ID question?".to_owned(),
        options: vec![
            RequestOption {
                label: "a".to_owned(),
                text: "Option A".to_owned(),
            },
            RequestOption {
                label: "b".to_owned(),
                text: "Option B".to_owned(),
            },
        ],
        recommendation: "a".to_owned(),
        blocking: true,
        asker: "orbit-lt".to_owned(),
        state: RequestState::Open {
            holder: Some("general".to_owned()),
        },
        advice: Vec::new(),
        overturned: Vec::new(),
        opened_at: now,
        updated_at: now,
    };
    for group in [alpha, beta] {
        let gid = formation_store::GroupId::try_new(group).unwrap();
        env.store()
            .write_group(&gid, |tx| {
                tx.requests().insert(&shared_req)?;
                let r1 = tx.messages().insert(
                    "0-colonel",
                    "general",
                    "req-env-1",
                    "Request shared-req-1 passed",
                    1_700_000_000,
                )?;
                tx.messages().mark_request(r1, "shared-req-1")?;
                assert_eq!(r1, 1);
                let r2 = tx.messages().insert(
                    "general",
                    "orbit-lt",
                    "direct-q-1",
                    "Direct question in this group",
                    1_700_000_001,
                )?;
                assert_eq!(r2, 2);
                Ok(())
            })
            .unwrap();
    }

    // 1. Grant authority isolation: grant 1 in g-alpha does not authorize g-beta.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            alpha,
            "--to",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        assert_eq!(serde_json::from_str::<Value>(&out.stdout).unwrap()["id"], 1);
    }
    let alpha_ok = env.json(
        None,
        Some(alpha),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
    );
    assert_eq!(alpha_ok["grant_id"], 1);
    env.refuse(
        None,
        Some(beta),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );

    // Same grant ID `1` in g-beta survives revoking grant `1` in g-alpha.
    {
        let mut cmd = env.command();
        cmd.args([
            "grant",
            "add",
            "--group",
            beta,
            "--to",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        assert_eq!(serde_json::from_str::<Value>(&out.stdout).unwrap()["id"], 1);
    }
    {
        let mut cmd = env.command();
        cmd.args(["grant", "revoke", "1", "--group", alpha, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    env.refuse(
        None,
        Some(alpha),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
        "not_authorized",
    );
    let beta_still_ok = env.json(
        None,
        Some(beta),
        &[
            "grant",
            "check",
            "--seat",
            "orbit-lt",
            "--class",
            "design",
            "--workspace",
            "orbit",
        ],
    );
    assert_eq!(beta_still_ok["grant_id"], 1);

    // 2. Request settlement and general-inbox acknowledgment isolation for identical request ID.
    {
        let mut cmd = env.command();
        cmd.args([
            "request",
            "settle",
            "shared-req-1",
            "--option",
            "a",
            "--group",
            alpha,
            "--json",
        ]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
    }
    let alpha_req = env.json(None, Some(alpha), &["request", "show", "shared-req-1"]);
    let beta_req = env.json(None, Some(beta), &["request", "show", "shared-req-1"]);
    assert_eq!(alpha_req["state"], "settled");
    assert_eq!(beta_req["state"], "open");
    assert_eq!(beta_req["holder"], "general");

    let general_inbox = |group: &str| -> Vec<Value> {
        let mut cmd = env.command();
        cmd.args(["mail", "inbox", "--group", group, "--json"]);
        let out = support::on_terminal(cmd);
        assert!(out.status.success(), "{}", out.stderr);
        serde_json::from_str::<Value>(&out.stdout).unwrap()["messages"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert!(general_inbox(alpha).is_empty());
    assert_eq!(general_inbox(beta).len(), 1);
    assert_eq!(general_inbox(beta)[0]["receipt"], 1);

    // 3. Receipt acknowledgment and reply isolation for identical receipt ID `2`.
    env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &["mail", "ack", "2"],
    );
    env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &[
            "mail",
            "send",
            "general",
            "--re",
            "2",
            "--id",
            "alpha-reply",
            "--body",
            "Alpha answer only",
        ],
    );
    let alpha_lt_inbox = env.json(
        Some("sess-g-alpha-orbit-lt"),
        Some(alpha),
        &["mail", "inbox"],
    );
    let beta_lt_inbox = env.json(Some("sess-g-beta-orbit-lt"), Some(beta), &["mail", "inbox"]);
    assert!(
        !alpha_lt_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["receipt"] == 2)
    );
    assert!(
        beta_lt_inbox["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["receipt"] == 2)
    );
    // Alpha's reply to general appears only in g-alpha's general inbox, never g-beta's.
    assert!(
        general_inbox(alpha)
            .iter()
            .any(|message| message["body"] == "Alpha answer only")
    );
    assert!(
        !general_inbox(beta)
            .iter()
            .any(|message| message["body"] == "Alpha answer only")
    );

    // 4. House rule & retired rule history isolation for identical rule ID `r-shared`.
    let house_v2 = json!({
        "version": 2,
        "subjects": [
            {
                "name": "shipping",
                "covers": "Checks before shipping"
            }
        ],
        "rules": [
            {
                "id": "r-shared",
                "to": ["lieutenant"],
                "about": ["shipping"],
                "rule": "Verify green CI before shipping.",
                "source": "general chat"
            }
        ]
    });
    let empty_house = json!({
        "version": 2,
        "rules": []
    });

    for group in [alpha, beta] {
        let mut cmd = env.command();
        cmd.env("CODEX_THREAD_ID", format!("sess-{group}-0-colonel"))
            .args(["house", "load", "--group", group]);
        success(run_with_input(&mut cmd, env.root.path(), &house_v2));
    }
    // Retire `r-shared` in g-alpha only.
    {
        let mut cmd = env.command();
        cmd.env("CODEX_THREAD_ID", "sess-g-alpha-0-colonel")
            .args(["house", "load", "--group", alpha]);
        success(run_with_input(&mut cmd, env.root.path(), &empty_house));
    }

    let alpha_active = env.json(None, Some(alpha), &["rule", "list"]);
    let alpha_retired = env.json(None, Some(alpha), &["rule", "list", "--retired"]);
    let beta_active = env.json(None, Some(beta), &["rule", "list"]);
    let beta_retired = env.json(None, Some(beta), &["rule", "list", "--retired"]);
    assert_eq!(alpha_active["rules"].as_array().unwrap().len(), 0);
    assert_eq!(alpha_retired["rules"].as_array().unwrap().len(), 1);
    assert_eq!(alpha_retired["rules"][0]["id"], "r-shared");
    assert_eq!(beta_active["rules"].as_array().unwrap().len(), 1);
    assert_eq!(beta_active["rules"][0]["id"], "r-shared");
    assert_eq!(beta_retired["rules"].as_array().unwrap().len(), 0);
}
