//! End-to-end tests for seat procedures through the built binary: trust boundaries,
//! denominators, incarnations, live house reload, readiness, controlled close, and replay of
//! external house catalogs kept only in test fixtures.
#![allow(
    clippy::unwrap_used,
    reason = "integration tests panic on unexpected setup errors"
)]

mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use std::process::Output;
use std::time::Duration;

use support::SpawnedChild;

const ROOM: &str = "shift";

/// External house trial for a paired captain, kept only as a test fixture.
const CAPTAIN_WORKSPACE_HEALTH: &str =
    include_str!("fixtures/procedure/captain-workspace-health.toml");

/// External house trial for a chief's close handoff, kept only as a test fixture.
const CHIEF_EPIC_HANDOFF: &str = include_str!("fixtures/procedure/chief-epic-handoff.toml");

/// A room driven only through the CLI. Each call passes `--room` and, for a session, the
/// Claude session ID its seat joined from.
struct Shift {
    root: TempRoot,
}

impl Shift {
    fn new() -> Self {
        Self {
            root: TempRoot::new("FORMATION").unwrap(),
        }
    }

    /// Run through the bounded owner from `session`, or from a terminal for `None`.
    fn run(&self, session: Option<&str>, args: &[&str], stdin: Option<&[u8]>) -> Output {
        let mut cmd = self.root.command(env!("CARGO_BIN_EXE_formation"));
        cmd.args(args)
            .args(["--room", ROOM])
            .current_dir(self.root.home());
        if let Some(session) = session {
            cmd.env("CLAUDE_CODE_SESSION_ID", session);
        }
        match stdin {
            Some(bytes) => support::output_with_input(&mut cmd, self.root.path(), bytes),
            None => SpawnedChild::spawn(&mut cmd).wait_within(Duration::from_secs(10)),
        }
    }

    fn ok(&self, session: Option<&str>, args: &[&str]) -> String {
        let out = self.run(session, args, None);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, session: Option<&str>, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        serde_json::from_str(&self.ok(session, &args)).unwrap()
    }

    /// Assert a refusal with exit code `code` whose stderr names `needle`.
    fn refused(&self, session: Option<&str>, args: &[&str], code: i32, needle: &str) {
        let out = self.run(session, args, None);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {stderr}");
        assert!(stderr.contains(needle), "{args:?}: {stderr}");
    }

    /// Assert a `seat_required` refusal, as JSON, that points to the session bound to a seat
    /// and names no `--as`: procedure commands take no seat flag.
    fn bound_session_refusal(&self, session: Option<&str>, args: &[&str]) {
        let mut args = args.to_vec();
        args.push("--json");
        let out = self.run(session, &args, None);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(1), "{args:?}: {stderr}");
        let body: Value = serde_json::from_str(stderr.trim()).unwrap();
        assert_eq!(body["code"], "seat_required", "{args:?}: {stderr}");
        let message = body["error"].as_str().unwrap();
        assert!(
            message.contains("run it from the session bound to a seat in this room"),
            "{args:?}: {message}"
        );
        assert!(!message.contains("--as"), "{args:?}: {message}");
    }

    fn join(&self, session: &str, seat: &str) {
        self.ok(Some(session), &["mail", "join", seat]);
    }

    fn roster(&self, roster: &Value) {
        let out = self.run(
            None,
            &["roster", "apply"],
            Some(&serde_json::to_vec(roster).unwrap()),
        );
        assert!(out.status.success(), "{out:?}");
    }

    fn load_output(&self, catalog: &[u8]) -> Output {
        self.run(None, &["house", "load", "--as", "chief"], Some(catalog))
    }

    /// Load a catalog and return the seats the load notified.
    fn load(&self, catalog: &[u8]) -> Vec<String> {
        let out = self.load_output(catalog);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let loaded: Value = serde_json::from_slice(&out.stdout).unwrap();
        serde_json::from_value(loaded["notified"].clone()).unwrap()
    }

    fn load_json(&self, catalog: &Value) -> Vec<String> {
        self.load(&serde_json::to_vec(catalog).unwrap())
    }

    /// Every duty `procedure list` prints, with attempts.
    fn duties(&self) -> Vec<Value> {
        let rows = self.json(None, &["procedure", "list", "--history"]);
        rows.as_array().unwrap().clone()
    }

    /// One duty by phase and `SEAT/STEP` or `SEAT/WORKSPACE/STEP` item.
    fn duty(&self, phase: &str, item: &str) -> Value {
        self.duties()
            .into_iter()
            .find(|row| row["phase"] == phase && row["item"] == item)
            .unwrap_or_else(|| panic!("no {phase} duty {item}"))
    }

    fn has_duty(&self, phase: &str, item: &str) -> bool {
        self.duties()
            .iter()
            .any(|row| row["phase"] == phase && row["item"] == item)
    }

    /// One seat's summary from `formation status --json`.
    fn summary(&self, seat: &str) -> Value {
        self.room_status()["procedures"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["seat"] == seat)
            .unwrap_or_else(|| panic!("no summary for {seat}"))
            .clone()
    }

    fn room_status(&self) -> Value {
        self.json(None, &["status", "--as", "chief", "--recent", "0"])
    }

    /// Every attempt the seat recorded, across occupants.
    fn history(&self, seat: &str) -> Vec<Value> {
        let shown = self.json(None, &["procedure", "show", seat, "--history"]);
        shown["attempts"].as_array().unwrap().clone()
    }

    /// Subjects of the seat's unacknowledged mail.
    fn inbox(&self, session: &str) -> String {
        self.ok(Some(session), &["mail", "inbox"])
    }

    fn report(&self, session: &str, step: &str, extra: &[&str]) -> Value {
        let mut args = vec!["procedure", "report", step, "--evidence-ref", "receipt"];
        args.extend_from_slice(extra);
        self.json(Some(session), &args)
    }

    fn review(&self, session: &str, seat: &str, step: &str, extra: &[&str]) -> Value {
        self.review_at(session, seat, step, "rev-1", extra)
    }

    /// Review `step` of `seat` as having read revision `revision` of the source.
    fn review_at(
        &self,
        session: &str,
        seat: &str,
        step: &str,
        revision: &str,
        extra: &[&str],
    ) -> Value {
        let mut args = vec![
            "procedure",
            "verify",
            step,
            "--seat",
            seat,
            "--target",
            "source",
            "--revision",
            revision,
            "--evidence-ref",
            "review-receipt",
        ];
        args.extend_from_slice(extra);
        self.json(Some(session), &args)
    }
}

fn paired_roster() -> Value {
    json!({"version": 2, "routes": [], "seats": [
        {"name": "chief", "role": "chief", "host": "headless"},
        {"name": "cap", "role": "captain", "host": "headless", "workspace": "app",
         "workspaces": ["web"]},
        {"name": "away", "role": "captain", "host": "headless", "workspace": "api"}]})
}

/// A shift with chief and cap joined and away rostered but never joined.
fn staffed() -> Shift {
    staffed_with(&paired_roster())
}

fn staffed_with(roster: &Value) -> Shift {
    let shift = Shift::new();
    shift.join("chief-s", "chief");
    shift.join("cap-s", "cap");
    shift.roster(roster);
    shift
}

fn trust_catalog() -> Value {
    json!({"version": 3,
        "procedure_steps": [
            {"id": "board", "instructions": "Read the workspace board.",
             "evidence": "independent_reader", "reader": "board-health"},
            {"id": "note", "instructions": "Write the shift note.", "evidence": "self_report"},
            {"id": "review", "instructions": "Review the shift note.", "evidence": "peer_review"},
            {"id": "notices", "instructions": "Clear the open notices.",
             "evidence": "peer_review"}],
        "procedures": [
            {"role": "captain", "phase": "start", "scope": "assigned_workspaces",
             "steps": ["board"]},
            {"role": "captain", "phase": "start", "scope": "seat",
             "steps": ["note", "review", "notices"]}]})
}

#[test]
fn self_reports_and_false_receipts_never_count_as_verified() {
    let shift = staffed();
    shift.load_json(&trust_catalog());

    // A claimant's report against an independent or peer requirement stays `reported`.
    for (step, workspace) in [("board", Some("app")), ("review", None)] {
        let mut extra = Vec::new();
        if let Some(workspace) = workspace {
            extra.extend(["--workspace", workspace]);
        }
        let recorded = shift.report("cap-s", step, &extra);
        assert_eq!(recorded["status"], "reported");
        assert_eq!(recorded["satisfied"], false, "{recorded}");
    }
    assert_eq!(shift.duty("start", "cap/app/board")["satisfied"], false);
    assert_eq!(shift.duty("start", "cap/review")["status"], "reported");
    assert_eq!(shift.duty("start", "cap/review")["satisfied"], false);

    // The claimant cannot review its own duty, and no review stands in for a reader or a
    // self report.
    shift.refused(
        Some("cap-s"),
        &[
            "procedure",
            "verify",
            "review",
            "--seat",
            "cap",
            "--target",
            "notes",
            "--revision",
            "r1",
            "--evidence-ref",
            "mine",
        ],
        1,
        "only a different joined seat may verify by review",
    );
    for (step, workspace) in [("board", "app"), ("note", "")] {
        let mut args = vec![
            "procedure",
            "verify",
            step,
            "--seat",
            "cap",
            "--target",
            "t",
            "--revision",
            "r1",
            "--evidence-ref",
            "e",
        ];
        if !workspace.is_empty() {
            args.extend(["--workspace", workspace]);
        }
        shift.refused(
            Some("chief-s"),
            &args,
            1,
            "step does not accept peer review",
        );
    }

    // No reader is registered in this build: asking one is refused with accurate guidance that
    // names no peer-review fallback, and records nothing.
    let before = shift.duty("start", "cap/web/board");
    let out = shift.run(
        Some("cap-s"),
        &[
            "procedure",
            "verify",
            "board",
            "--workspace",
            "web",
            "--reader",
        ],
        None,
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("no registered reader may observe this step; the duty stays unsatisfied"),
        "{stderr}"
    );
    assert!(!stderr.contains("peer review"), "{stderr}");
    assert_eq!(shift.duty("start", "cap/web/board"), before);
    assert_eq!(before["status"], Value::Null);
    assert_eq!(before["satisfied"], false);

    // Blank evidence is no receipt at all.
    shift.refused(
        Some("cap-s"),
        &["procedure", "report", "note", "--evidence-ref", " "],
        1,
        "missing procedure evidence",
    );
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "verify",
            "review",
            "--seat",
            "cap",
            "--target",
            "notes",
            "--revision",
            " ",
            "--evidence-ref",
            "e",
        ],
        1,
        "missing procedure evidence",
    );
    assert_eq!(shift.summary("cap")["start"]["satisfied"], 0);
    assert_eq!(shift.summary("cap")["readiness"], "not_ready");
}

#[test]
fn peer_review_names_its_source_and_an_empty_board_needs_an_explicit_scoped_read() {
    let shift = staffed();
    shift.load_json(&trust_catalog());

    // A review that does not name the source, revision and receipt is not a read.
    let out = shift.run(
        Some("chief-s"),
        &["procedure", "verify", "notices", "--seat", "cap", "--empty"],
        None,
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(shift.duty("start", "cap/notices")["status"], Value::Null);

    // A complete scoped review that observed nothing open verifies the empty board.
    let empty = shift.review("chief-s", "cap", "notices", &["--empty"]);
    assert_eq!(empty["status"], "verified");
    assert_eq!(empty["reviewer"], "chief");
    assert_eq!(empty["actor"], "chief");
    assert_eq!(empty["reason"], "empty scope observed");
    assert_eq!(empty["observed_target"], "source");
    assert_eq!(empty["observed_revision"], "rev-1");
    assert_eq!(empty["satisfied"], true);

    // A later block of the same duty supersedes the verification: the latest result counts.
    shift.ok(
        Some("cap-s"),
        &[
            "procedure",
            "block",
            "notices",
            "--reason",
            "notice feed unreadable",
        ],
    );
    let notices = shift.duty("start", "cap/notices");
    assert_eq!(notices["status"], "blocked");
    assert_eq!(notices["satisfied"], false);
    assert_eq!(notices["attempts"].as_array().unwrap().len(), 2);
}

#[test]
fn blocked_and_waived_duties_stay_unsatisfied_and_visible() {
    let shift = staffed();
    shift.load_json(&trust_catalog());
    shift.ok(
        Some("cap-s"),
        &[
            "procedure",
            "block",
            "board",
            "--workspace",
            "web",
            "--reason",
            "web board unreachable",
        ],
    );
    shift.ok(
        Some("cap-s"),
        &["procedure", "waive", "note", "--reason", "quiet shift"],
    );
    // A waiver or block is the claimant's own exception, never another seat's.
    shift.refused(
        Some("chief-s"),
        &["procedure", "waive", "note", "--reason", "skip it"],
        1,
        "no open duty",
    );
    let blocked = shift.duty("start", "cap/web/board");
    assert_eq!(blocked["status"], "blocked");
    assert_eq!(blocked["reason"], "web board unreachable");
    assert_eq!(blocked["satisfied"], false);
    let waived = shift.duty("start", "cap/note");
    assert_eq!(waived["status"], "waived");
    assert_eq!(waived["reason"], "quiet shift");
    assert_eq!(waived["satisfied"], false);
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["satisfied"], 0);
    assert_eq!(cap["start"]["total"], 5);
    assert_eq!(cap["start"]["state"], "open");
    assert_eq!(cap["readiness"], "not_ready");
    let shown = shift.ok(None, &["procedure", "show", "cap"]);
    assert!(shown.contains("blocked (web board unreachable)"), "{shown}");
    assert!(shown.contains("waived (quiet shift)"), "{shown}");
}

#[test]
fn a_revised_step_or_source_cannot_reuse_stale_evidence() {
    let shift = staffed();
    let mut catalog = trust_catalog();
    shift.load_json(&catalog);
    let verified = shift.review("chief-s", "cap", "review", &[]);
    let old_revision = verified["step_revision"].clone();
    assert_eq!(shift.duty("start", "cap/review")["satisfied"], true);

    // Revising the step's instructions gives it a new revision; the old review no longer counts.
    catalog["procedure_steps"][2]["instructions"] = "Review the shift note and the board.".into();
    shift.load_json(&catalog);
    let review = shift.duty("start", "cap/review");
    assert_ne!(review["step_revision"], old_revision);
    assert_eq!(review["status"], Value::Null);
    assert_eq!(review["satisfied"], false);
    assert!(review["attempts"].as_array().unwrap().is_empty());
    // The superseded review is retained and still names the source revision it read.
    let history = shift.history("cap");
    let old = history
        .iter()
        .find(|row| row["step_id"] == "review")
        .unwrap();
    assert_eq!(old["step_revision"], old_revision);
    assert_eq!(old["observed_revision"], "rev-1");

    // A fresh review must name the source revision it read; it binds the current step revision.
    let fresh = shift.review_at("chief-s", "cap", "review", "rev-2", &[]);
    assert_eq!(fresh["observed_revision"], "rev-2");
    assert_eq!(fresh["step_revision"], review["step_revision"]);
    assert_eq!(fresh["satisfied"], true);
}

fn per_workspace_catalog() -> Value {
    json!({"version": 3,
        "procedure_steps": [
            {"id": "health", "instructions": "Check workspace health.",
             "evidence": "peer_review"},
            {"id": "queue", "instructions": "Check the workspace queue.",
             "evidence": "peer_review"},
            {"id": "note", "instructions": "Write the shift note.", "evidence": "self_report"}],
        "procedures": [
            {"role": "captain", "phase": "start", "scope": "assigned_workspaces",
             "steps": ["health", "queue"]},
            {"role": "captain", "phase": "close", "scope": "seat", "steps": ["note"]}]})
}

#[test]
fn a_paired_captain_owes_every_step_for_every_assigned_workspace() {
    let shift = staffed();
    shift.load_json(&per_workspace_catalog());
    let cap = shift.summary("cap");
    assert_eq!(cap["workspaces"], json!(["app", "web"]));
    assert_eq!(cap["start"]["total"], 4);
    for step in ["health", "queue"] {
        shift.review("chief-s", "cap", step, &["--workspace", "app"]);
    }
    // The primary workspace alone leaves the phase incomplete.
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["satisfied"], 2);
    assert_eq!(cap["start"]["state"], "open");
    assert_eq!(cap["readiness"], "not_ready");
    assert_eq!(shift.duty("start", "cap/web/health")["satisfied"], false);
    // The step name alone is ambiguous across the two workspaces.
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "verify",
            "queue",
            "--seat",
            "cap",
            "--target",
            "t",
            "--revision",
            "r",
            "--evidence-ref",
            "e",
        ],
        2,
        "names several open duties",
    );
    for step in ["health", "queue"] {
        shift.review("chief-s", "cap", step, &["--workspace", "web"]);
    }
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["satisfied"], 4);
    assert_eq!(cap["start"]["state"], "complete");
    assert_eq!(cap["readiness"], "ready");
}

#[test]
fn absent_seats_stay_visible_and_zero_steps_differ_from_complete() {
    let shift = staffed();
    shift.load_json(&per_workspace_catalog());
    let away = shift.summary("away");
    assert_eq!(away["readiness"], "absent");
    assert_eq!(away["incarnation"], Value::Null);
    assert_eq!(away["start"]["state"], "open");
    assert_eq!(away["start"]["total"], 2);
    assert_eq!(away["start"]["satisfied"], 0);
    assert_eq!(away["close"]["total"], 1);
    for item in ["away/api/health", "away/api/queue"] {
        assert_eq!(shift.duty("start", item)["readiness"], "absent");
    }
    let human = shift.ok(None, &["status", "--as", "chief", "--recent", "0"]);
    assert!(human.contains("not joined: away"), "{human}");
    assert!(
        human
            .lines()
            .any(|line| line.contains("away") && line.contains("absent")),
        "{human}"
    );
    // Nobody can record evidence for a seat that never joined.
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "verify",
            "health",
            "--seat",
            "away",
            "--workspace",
            "api",
            "--target",
            "t",
            "--revision",
            "r",
            "--evidence-ref",
            "e",
        ],
        1,
        "has not joined",
    );

    // The chief role has no configured steps: no_steps, never complete.
    let chief = shift.summary("chief");
    assert_eq!(chief["start"]["state"], "no_steps");
    assert_eq!(chief["start"]["total"], 0);
    assert_eq!(chief["close"]["state"], "no_steps");
    assert_eq!(chief["readiness"], "ready");
    for step in ["health", "queue"] {
        for workspace in ["app", "web"] {
            shift.review("chief-s", "cap", step, &["--workspace", workspace]);
        }
    }
    assert_eq!(shift.summary("cap")["start"]["state"], "complete");
    assert_ne!(
        shift.summary("cap")["start"]["state"],
        chief["start"]["state"]
    );
}

#[test]
fn rejoining_resumes_and_replacement_starts_a_fresh_incarnation() {
    let shift = staffed();
    shift.load_json(&per_workspace_catalog());
    shift.review("chief-s", "cap", "health", &["--workspace", "app"]);
    assert_eq!(shift.summary("cap")["incarnation"], 1);

    // A restart rejoins from the same session and resumes the same occupant and evidence.
    shift.join("cap-s", "cap");
    shift.join("cap-s", "cap");
    let cap = shift.summary("cap");
    assert_eq!(cap["incarnation"], 1);
    assert_eq!(cap["start"]["satisfied"], 1);
    assert_eq!(shift.duty("start", "cap/app/health")["satisfied"], true);

    // A new session taking the seat is a new occupant that must be verified afresh.
    shift.join("cap-new", "cap");
    let cap = shift.summary("cap");
    assert_eq!(cap["incarnation"], 2);
    assert_eq!(cap["start"]["satisfied"], 0);
    assert_eq!(cap["readiness"], "not_ready");
    let health = shift.duty("start", "cap/app/health");
    assert_eq!(health["status"], Value::Null);
    assert_eq!(health["incarnation"], 2);
    assert!(health["attempts"].as_array().unwrap().is_empty());
    // The prior occupant's attempt remains queryable.
    let history = shift.history("cap");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["incarnation"], 1);
    assert_eq!(history[0]["status"], "verified");
    // The replaced session no longer speaks for the seat.
    shift.bound_session_refusal(
        Some("cap-s"),
        &[
            "procedure",
            "block",
            "health",
            "--workspace",
            "app",
            "--reason",
            "x",
        ],
    );
    shift.review("chief-s", "cap", "health", &["--workspace", "app"]);
    assert_eq!(shift.summary("cap")["start"]["satisfied"], 1);
    assert_eq!(shift.history("cap").len(), 2);
}

#[test]
fn unbound_callers_get_session_advice_and_record_nothing() {
    let shift = staffed();
    shift.load_json(&trust_catalog());
    let before = shift.duties();
    let before_history = shift.history("cap");

    // From a terminal with no session, a report and a verify both need the seat's session.
    shift.bound_session_refusal(
        None,
        &["procedure", "report", "note", "--evidence-ref", "log"],
    );
    shift.bound_session_refusal(
        None,
        &[
            "procedure",
            "verify",
            "review",
            "--seat",
            "cap",
            "--target",
            "notes",
            "--revision",
            "r1",
            "--evidence-ref",
            "mine",
        ],
    );
    // A session that never joined the room holds no seat, so it is refused the same way.
    shift.bound_session_refusal(
        Some("stranger-s"),
        &["procedure", "report", "note", "--evidence-ref", "log"],
    );
    assert_eq!(shift.duties(), before);
    assert_eq!(shift.history("cap"), before_history);

    // A replaced session is unbound too; the new occupant's own report still records.
    shift.join("cap-new", "cap");
    let before = shift.duties();
    shift.bound_session_refusal(
        Some("cap-s"),
        &["procedure", "report", "note", "--evidence-ref", "late"],
    );
    assert_eq!(shift.duties(), before);
    assert_eq!(shift.report("cap-new", "note", &[])["satisfied"], true);
}

fn reload_catalog() -> Value {
    json!({"version": 3,
        "procedure_steps": [
            {"id": "note", "instructions": "Write the shift note.", "evidence": "self_report"},
            {"id": "review", "instructions": "Review the shift note.", "evidence": "peer_review"},
            {"id": "health", "instructions": "Check workspace health.",
             "evidence": "peer_review"},
            {"id": "handoff", "instructions": "Record remaining work.",
             "evidence": "self_report"}],
        "procedures": [
            {"role": "captain", "phase": "start", "scope": "seat", "steps": ["note", "review"]},
            {"role": "captain", "phase": "start", "scope": "assigned_workspaces",
             "steps": ["health"]},
            {"role": "captain", "phase": "close", "scope": "seat", "steps": ["handoff"]}]})
}

#[test]
fn live_reload_keeps_unchanged_evidence_and_opens_new_or_revised_duties() {
    let shift = staffed();
    shift.load_json(&reload_catalog());
    shift.report("cap-s", "note", &[]);
    shift.review("chief-s", "cap", "review", &[]);
    shift.review("chief-s", "cap", "health", &["--workspace", "app"]);
    let note_revision = shift.duty("start", "cap/note")["step_revision"].clone();

    // An invalid catalog is refused whole and leaves every duty and result untouched.
    let before = shift.duties();
    let before_status = shift.summary("cap");
    let before_inbox = shift.inbox("cap-s");
    let mut invalid = reload_catalog();
    invalid["procedures"][0]["steps"] = json!(["note", "missing-step"]);
    let out = shift.load_output(&serde_json::to_vec(&invalid).unwrap());
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown_procedure_step"));
    assert_eq!(shift.duties(), before);
    assert_eq!(shift.summary("cap")["start"], before_status["start"]);
    assert_eq!(shift.inbox("cap-s"), before_inbox);

    // Revise review, retire health, add a startup check and a closing check.
    let mut revised = reload_catalog();
    revised["procedure_steps"] = json!([
        {"id": "note", "instructions": "Write the shift note.", "evidence": "self_report"},
        {"id": "review", "instructions": "Review the note against the board.",
         "evidence": "peer_review"},
        {"id": "roster-check", "instructions": "Confirm the roster.", "evidence": "peer_review"},
        {"id": "handoff", "instructions": "Record remaining work.", "evidence": "self_report"},
        {"id": "close-review", "instructions": "Review the handoff.", "evidence": "peer_review"}]);
    revised["procedures"] = json!([
        {"role": "captain", "phase": "start", "scope": "seat",
         "steps": ["note", "review", "roster-check"]},
        {"role": "captain", "phase": "close", "scope": "seat",
         "steps": ["handoff", "close-review"]}]);
    let notified = shift.load_json(&revised);
    assert!(notified.contains(&"cap".to_owned()), "{notified:?}");
    assert!(!notified.contains(&"away".to_owned()), "{notified:?}");

    // Unchanged evidence survives; revised and new duties open without results.
    let note = shift.duty("start", "cap/note");
    assert_eq!(note["step_revision"], note_revision);
    assert_eq!(note["status"], "reported");
    assert_eq!(note["satisfied"], true);
    assert_eq!(shift.duty("start", "cap/review")["status"], Value::Null);
    assert_eq!(
        shift.duty("start", "cap/roster-check")["status"],
        Value::Null
    );
    assert_eq!(
        shift.duty("close", "cap/close-review")["status"],
        Value::Null
    );
    // The retired duty leaves the denominator but its evidence is kept.
    assert!(!shift.has_duty("start", "cap/app/health"));
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["total"], 3);
    assert_eq!(cap["start"]["satisfied"], 1);
    assert_eq!(cap["close"]["total"], 2);
    assert!(
        shift
            .history("cap")
            .iter()
            .any(|row| row["step_id"] == "health" && row["status"] == "verified")
    );

    // The impacted joined seat is told by mail.
    let inbox = shift.inbox("cap-s");
    assert!(
        inbox.contains("Procedure revision 2 changed start and close duties for cap"),
        "{inbox}"
    );
}

#[test]
fn a_roster_change_that_opens_duties_mails_the_impacted_joined_seat() {
    let mut single = paired_roster();
    single["seats"][1] = json!({"name": "cap", "role": "captain", "host": "headless",
        "workspace": "app"});
    let shift = staffed_with(&single);
    shift.load_json(&per_workspace_catalog());
    assert_eq!(shift.summary("cap")["start"]["total"], 2);
    let loaded = shift.inbox("cap-s");
    assert_eq!(
        loaded
            .matches("changed start and close duties for cap")
            .count(),
        1,
        "{loaded}"
    );
    let chief_before = shift.inbox("chief-s");

    // Replacing the roster gives cap a second workspace and opens new start duties.
    let out = shift.run(
        Some("chief-s"),
        &["roster", "apply"],
        Some(&serde_json::to_vec(&paired_roster()).unwrap()),
    );
    assert!(out.status.success(), "{out:?}");
    assert!(shift.has_duty("start", "cap/web/health"));
    assert_eq!(shift.summary("cap")["readiness"], "not_ready");
    let inbox = shift.inbox("cap-s");
    assert_eq!(
        inbox.matches("changed start duties for cap").count(),
        1,
        "{inbox}"
    );
    // Seats whose duties did not change hear nothing.
    assert_eq!(shift.inbox("chief-s"), chief_before);
}

#[test]
fn close_refuses_watches_before_opening_duties_and_accepts_a_live_reader() {
    let shift = staffed();
    shift.load_json(&reload_catalog());
    shift.ok(
        Some("chief-s"),
        &["watch", "add", "ci", "--every", "10", "--", "true"],
    );
    for state in ["on", "paused"] {
        if state == "paused" {
            shift.ok(Some("chief-s"), &["watch", "pause", "ci"]);
        }
        let out = shift.run(Some("chief-s"), &["roster", "close", "--json"], None);
        assert_eq!(out.status.code(), Some(1));
        let body: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(body["code"], "watches_active");
        let message = body["error"].as_str().unwrap();
        assert!(message.contains("formation watch stop"));
        assert!(message.contains("formation watch remove"));
        assert_eq!(shift.room_status()["roster"]["status"], "active");
        assert!(
            !shift
                .duties()
                .iter()
                .any(|duty| duty["phase"] == "close" && duty["status"] != Value::Null)
        );
    }
    shift.ok(Some("chief-s"), &["watch", "remove", "ci"]);
    let mut cmd = shift.root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(["watch", "run", "--room", ROOM])
        .env("CLAUDE_CODE_SESSION_ID", "chief-s");
    let mut reader = SpawnedChild::spawn(&mut cmd);
    let pid = reader.pid();
    reader.until(Duration::from_secs(10), || {
        (shift.json(Some("chief-s"), &["watch", "list"])["reader"]["active"]["pid"] == pid)
            .then_some(())
    });
    // Closing duties still apply; the reader lease itself is not a close refusal.
    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "closing_duties_pending",
    );
    reader.kill().unwrap();
    reader.wait_within(Duration::from_secs(10));

    let clean = staffed();
    let mut cmd = clean.root.command(env!("CARGO_BIN_EXE_formation"));
    cmd.args(["watch", "run", "--room", ROOM])
        .env("CLAUDE_CODE_SESSION_ID", "chief-s");
    let mut reader = SpawnedChild::spawn(&mut cmd);
    let pid = reader.pid();
    reader.until(Duration::from_secs(10), || {
        (clean.json(Some("chief-s"), &["watch", "list"])["reader"]["active"]["pid"] == pid)
            .then_some(())
    });
    assert_eq!(
        clean.json(Some("chief-s"), &["roster", "close"])["outcome"],
        "clean"
    );
    reader.kill().unwrap();
    reader.wait_within(Duration::from_secs(10));
}

#[test]
fn reload_during_close_requires_fresh_evidence_and_closed_phases_stay_pinned() {
    // No absent seat, so a clean close is possible once every closing duty is satisfied.
    let mut roster = paired_roster();
    roster["seats"].as_array_mut().unwrap().pop();
    let shift = staffed_with(&roster);
    shift.load_json(&reload_catalog());
    shift.report("cap-s", "note", &[]);
    shift.review("chief-s", "cap", "review", &[]);
    for workspace in ["app", "web"] {
        shift.review("chief-s", "cap", "health", &["--workspace", workspace]);
    }
    assert_eq!(shift.summary("cap")["readiness"], "ready");

    // The first close opens closing duties and is refused while they are pending.
    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "closing_duties_pending",
    );
    shift.report("cap-s", "handoff", &["--phase", "close"]);

    // A closing check added mid-close needs its own fresh evidence.
    let mut revised = reload_catalog();
    revised["procedure_steps"].as_array_mut().unwrap().push(
        json!({"id": "close-review", "instructions": "Review the handoff.",
                     "evidence": "peer_review"}),
    );
    revised["procedures"][2]["steps"] = json!(["handoff", "close-review"]);
    let notified = shift.load_json(&revised);
    assert_eq!(notified, vec!["cap".to_owned()]);
    let inbox = shift.inbox("cap-s");
    assert!(inbox.contains("changed close duties for cap"), "{inbox}");
    assert_eq!(shift.duty("close", "cap/handoff")["satisfied"], true);
    assert_eq!(
        shift.duty("close", "cap/close-review")["status"],
        Value::Null
    );
    let refused = shift.run(Some("chief-s"), &["roster", "close"], None);
    assert_eq!(refused.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("cap/close-review (pending)"), "{stderr}");
    assert!(!stderr.contains("cap/handoff"), "{stderr}");
    // A report is not a review, and the startup review does not carry over.
    shift.report("cap-s", "close-review", &[]);
    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "cap/close-review (reported)",
    );
    shift.review("chief-s", "cap", "close-review", &[]);
    let start_revision = shift.summary("cap")["start"]["revision"].clone();
    shift.ok(Some("chief-s"), &["roster", "close"]);

    // Closed phases are pinned: their catalog revision and results do not move.
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["state"], "complete");
    assert_eq!(cap["close"]["state"], "complete");
    assert_eq!(cap["start"]["revision"], start_revision);
    assert_eq!(cap["close"]["revision"], start_revision);
    let pinned = shift.duties();
    let inboxes_before = [shift.inbox("chief-s"), shift.inbox("cap-s")];
    shift.refused(
        Some("cap-s"),
        &["procedure", "report", "note", "--evidence-ref", "late"],
        1,
        "is closed; its procedures are pinned",
    );
    let mut later = reload_catalog();
    later["procedure_steps"][0]["instructions"] = "Write a longer note.".into();
    // A closed room refuses later catalog writes; its pinned phases and mail stay unchanged.
    let refused = shift.load_output(&serde_json::to_vec(&later).unwrap());
    assert_eq!(refused.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert_eq!(error["code"], "room_closed");
    assert_eq!(shift.duties(), pinned);
    assert_eq!(shift.summary("cap")["start"]["revision"], start_revision);
    assert_eq!(
        [shift.inbox("chief-s"), shift.inbox("cap-s")],
        inboxes_before
    );
}

#[test]
fn incomplete_startup_blocks_readiness_but_not_mail_recovery_or_reporting() {
    let shift = staffed();
    shift.load_json(&reload_catalog());
    assert_eq!(shift.summary("cap")["readiness"], "not_ready");
    // Mail still flows both ways.
    shift.ok(
        Some("cap-s"),
        &[
            "mail",
            "send",
            "chief",
            "--id",
            "m1",
            "--body",
            "starting up",
        ],
    );
    assert!(shift.inbox("chief-s").contains("starting up"));
    shift.ok(
        Some("chief-s"),
        &[
            "mail",
            "send",
            "cap",
            "--id",
            "m2",
            "--body",
            "acknowledged",
        ],
    );
    assert!(shift.inbox("cap-s").contains("acknowledged"));
    // Recovery: rejoining from the same session resumes, and status still reads.
    shift.join("cap-s", "cap");
    let status = shift.ok(None, &["status", "--as", "chief", "--recent", "0"]);
    assert!(status.contains("not_ready"), "{status}");
    // Reporting and evidence stay open to the not-ready seat.
    assert_eq!(shift.report("cap-s", "note", &[])["satisfied"], true);
    assert_eq!(shift.summary("cap")["readiness"], "not_ready");
}

#[test]
fn closing_with_pending_duties_needs_an_explicit_visible_handoff() {
    let shift = staffed();
    shift.load_json(&reload_catalog());
    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "closing_duties_pending",
    );
    // Without every pending item and a next action for each, the handoff is refused.
    shift.refused(
        Some("chief-s"),
        &["procedure", "handoff"],
        2,
        "pass --handoff-owner, --handoff-reason",
    );
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "handoff",
            "--handoff-owner",
            "next-chief",
            "--handoff-reason",
            "outage",
            "--unresolved",
            "cap/handoff",
        ],
        2,
        "exactly one --next-action",
    );
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "handoff",
            "--handoff-owner",
            "next-chief",
            "--handoff-reason",
            "outage",
            "--unresolved",
            "cap/handoff",
            "--next-action",
            "write it",
        ],
        1,
        "away/handoff",
    );
    assert_eq!(shift.room_status()["handoff"], Value::Null);
    assert_eq!(shift.room_status()["roster"]["status"], "active");

    let closed = shift.json(
        Some("chief-s"),
        &[
            "procedure",
            "handoff",
            "--handoff-owner",
            "next-chief",
            "--handoff-reason",
            "board outage",
            "--unresolved",
            "cap/handoff",
            "--next-action",
            "write the handoff",
            "--unresolved",
            "away/handoff",
            "--next-action",
            "staff the seat",
        ],
    );
    assert_eq!(closed["outcome"], "incomplete", "{closed}");
    assert_eq!(closed["unresolved"], 2);
    let status = shift.room_status();
    assert_eq!(status["roster"]["status"], "closed");
    let handoff = &status["handoff"];
    assert_eq!(handoff["owner"], "next-chief");
    assert_eq!(handoff["reason"], "board outage");
    let items = handoff["unresolved_items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|row| row["seat"] == "away"
        && row["status"] == "absent"
        && row["next_action"] == "staff the seat"));
    assert!(items.iter().any(|row| row["seat"] == "cap"
        && row["status"] == "pending"
        && row["next_action"] == "write the handoff"));
    assert_eq!(shift.summary("cap")["close"]["state"], "incomplete");
    assert_eq!(shift.summary("cap")["start"]["state"], "incomplete");
    let human = shift.ok(None, &["status", "--as", "chief", "--recent", "0"]);
    assert!(human.contains("next-chief"), "{human}");
    assert!(human.contains("board outage"), "{human}");
    assert!(human.contains("staff the seat"), "{human}");
}

#[test]
fn captain_workspace_health_replays_startup_reload_and_close() {
    let shift = staffed();
    shift.load(CAPTAIN_WORKSPACE_HEALTH.as_bytes());
    let cap = shift.summary("cap");
    assert_eq!(cap["workspaces"], json!(["app", "web"]));
    // Two assigned workspaces, two per-workspace checks each, plus the seat note.
    assert_eq!(cap["start"]["total"], 5);
    for step in ["workspace-health", "health-review"] {
        for workspace in ["app", "web"] {
            assert!(shift.has_duty("start", &format!("cap/{workspace}/{step}")));
        }
    }
    // The primary workspace is reviewed; the secondary cannot be read and stays open.
    shift.review("chief-s", "cap", "health-review", &["--workspace", "app"]);
    shift.ok(
        Some("cap-s"),
        &[
            "procedure",
            "block",
            "workspace-health",
            "--workspace",
            "web",
            "--reason",
            "secondary workspace unavailable",
        ],
    );
    shift.refused(
        Some("cap-s"),
        &[
            "procedure",
            "verify",
            "workspace-health",
            "--workspace",
            "app",
            "--reader",
        ],
        1,
        "no registered reader",
    );
    shift.report("cap-s", "shift-note", &["--phase", "start"]);
    let cap = shift.summary("cap");
    assert_eq!(cap["start"]["satisfied"], 2);
    assert_eq!(cap["readiness"], "not_ready");

    // Reload a revision of the house trial: the review step is revised, the rest kept.
    let revised = CAPTAIN_WORKSPACE_HEALTH.replace(
        "Review the workspace health evidence.",
        "Review the workspace health evidence and its CI run.",
    );
    assert_ne!(revised, CAPTAIN_WORKSPACE_HEALTH);
    assert_eq!(shift.load(revised.as_bytes()), vec!["cap".to_owned()]);
    assert_eq!(
        shift.duty("start", "cap/app/health-review")["status"],
        Value::Null
    );
    assert_eq!(
        shift.duty("start", "cap/web/workspace-health")["status"],
        "blocked"
    );
    assert_eq!(shift.duty("start", "cap/shift-note")["satisfied"], true);
    assert_eq!(shift.summary("cap")["start"]["satisfied"], 1);

    // Close: the closing note is reported, the secondary's closing review is handed off.
    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "closing_duties_pending",
    );
    shift.report("cap-s", "shift-note", &["--phase", "close"]);
    shift.review(
        "chief-s",
        "cap",
        "health-review",
        &["--phase", "close", "--workspace", "app"],
    );
    shift.ok(
        Some("chief-s"),
        &[
            "procedure",
            "handoff",
            "--handoff-owner",
            "next-captain",
            "--handoff-reason",
            "secondary workspace unavailable",
            "--unresolved",
            "cap/web/health-review",
            "--next-action",
            "review web when it returns",
            "--unresolved",
            "away/api/health-review",
            "--next-action",
            "staff the api seat",
            "--unresolved",
            "away/shift-note",
            "--next-action",
            "staff the api seat",
        ],
    );
    let status = shift.room_status();
    assert_eq!(status["handoff"]["owner"], "next-captain");
    assert_eq!(
        status["handoff"]["unresolved_items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(shift.summary("cap")["close"]["state"], "incomplete");
}

#[test]
fn chief_epic_handoff_replays_startup_reload_and_clean_close() {
    let shift = staffed();
    shift.load(CHIEF_EPIC_HANDOFF.as_bytes());
    // Captains carry no duties in this trial; the chief's are seat-scoped.
    assert_eq!(shift.summary("cap")["start"]["state"], "no_steps");
    assert_eq!(shift.summary("away")["start"]["state"], "no_steps");
    let chief = shift.summary("chief");
    assert_eq!(chief["start"]["total"], 1);
    assert_eq!(chief["close"]["total"], 2);
    assert_eq!(chief["readiness"], "not_ready");
    // The chief cannot review its own epic board; a captain can.
    shift.refused(
        Some("chief-s"),
        &[
            "procedure",
            "verify",
            "epic-board",
            "--seat",
            "chief",
            "--target",
            "epic",
            "--revision",
            "r1",
            "--evidence-ref",
            "self",
        ],
        1,
        "only a different joined seat may verify by review",
    );
    shift.review("cap-s", "chief", "epic-board", &["--empty"]);
    assert_eq!(shift.summary("chief")["readiness"], "ready");

    // Reload adds a closing step: the chief is told and the close needs fresh evidence for it.
    let revised = CHIEF_EPIC_HANDOFF.replace(
        "steps = [\"epic-handoff\", \"handoff-review\"]",
        "steps = [\"epic-handoff\", \"handoff-review\", \"epic-board\"]",
    );
    assert_ne!(revised, CHIEF_EPIC_HANDOFF);
    assert_eq!(shift.load(revised.as_bytes()), vec!["chief".to_owned()]);
    assert!(
        shift
            .inbox("chief-s")
            .contains("changed close duties for chief")
    );
    assert_eq!(shift.summary("chief")["readiness"], "ready");
    assert_eq!(
        shift.duty("close", "chief/epic-board")["status"],
        Value::Null
    );

    shift.refused(
        Some("chief-s"),
        &["roster", "close"],
        1,
        "chief/epic-board (pending)",
    );
    shift.report("chief-s", "epic-handoff", &[]);
    shift.review("cap-s", "chief", "handoff-review", &[]);
    shift.review("cap-s", "chief", "epic-board", &["--phase", "close"]);
    let closed = shift.json(Some("chief-s"), &["roster", "close"]);
    assert_eq!(closed["closed_by"], "chief", "{closed}");
    assert_ne!(closed["outcome"], "incomplete", "{closed}");
    let status = shift.room_status();
    assert_eq!(status["handoff"], Value::Null);
    let chief = shift.summary("chief");
    assert_eq!(chief["close"]["state"], "complete");
    assert_eq!(chief["close"]["satisfied"], 3);
}

/// The replayed trials are house configuration only: no production source names them.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test reads the repository's own source tree, not room state"
)]
fn external_trials_exist_only_as_test_fixtures() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut pending = vec![crates];
    let mut scanned = 0;
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                // Test code and fixtures may name the trials; production source may not.
                if name != "tests" && name != "target" {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !path.components().any(|part| part.as_os_str() == "src")
            {
                continue;
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                scanned += 1;
                for trial in ["captain-workspace-health", "chief-epic-handoff"] {
                    assert!(
                        !text.contains(trial),
                        "{} embeds the {trial} house policy",
                        path.display()
                    );
                }
            }
        }
    }
    assert!(scanned > 0, "no production source scanned");
}
