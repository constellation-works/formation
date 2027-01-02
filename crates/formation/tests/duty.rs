//! `formation duty` over the home's `duty.toml`, exercised through the built CLI.
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    reason = "a test sets up fixture files and runs the built binary; production code may not"
)]

#[path = "support/evidence.rs"]
mod evidence;
mod support;

use cw_testkit::TempRoot;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Output;

use support::SpawnedChild;

const EXAMPLE: &[u8] = include_bytes!("../../../examples/duty.toml");

/// One `duty check` case: a name, the file bytes, and the scopes it defines or the fragments
/// its refusal names.
type Case<'a> = (&'a str, &'a [u8], Result<&'a [&'a str], &'a [&'a str]>);

/// A temp root whose Formation home is the default `~/.formation`.
struct Home {
    root: TempRoot,
}

impl Home {
    fn new() -> Self {
        Self {
            root: TempRoot::new("FORMATION").unwrap(),
        }
    }

    fn formation(&self) -> PathBuf {
        self.root.home().join(".formation")
    }

    fn duty(&self) -> PathBuf {
        self.formation().join("duty.toml")
    }

    /// Write `bytes` as the operator's `duty.toml`, private as the home is.
    fn write(&self, bytes: &[u8]) {
        let home = self.formation();
        std::fs::create_dir_all(&home).unwrap();
        set_mode(&home, 0o700);
        std::fs::write(self.duty(), bytes).unwrap();
        set_mode(&self.duty(), 0o600);
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = self.root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args);
        for (key, value) in env {
            command.env(key, value);
        }
        SpawnedChild::spawn(&mut command).wait_within(support::CHILD_DEADLINE)
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn refusal(&self, args: &[&str]) -> (Value, Option<i32>) {
        let output = self.run(args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        (
            serde_json::from_slice(&output.stderr).unwrap(),
            output.status.code(),
        )
    }

    /// Every path under the temp root's home, relative to it.
    fn tree(&self) -> Vec<PathBuf> {
        let base = self.root.home();
        let mut found = Vec::new();
        let mut pending = vec![base.clone()];
        while let Some(next) = pending.pop() {
            for entry in std::fs::read_dir(next).unwrap() {
                let path = entry.unwrap().path();
                found.push(path.strip_prefix(&base).unwrap().to_path_buf());
                if path.is_dir() && !path.is_symlink() {
                    pending.push(path);
                }
            }
        }
        found.sort();
        found
    }
}

fn set_mode(path: &std::path::Path, mode: u32) {
    let permissions = std::os::unix::fs::PermissionsExt::from_mode(mode);
    std::fs::set_permissions(path, permissions).unwrap();
}

fn hex_digest(bytes: &[u8]) -> String {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("sha256:{hex}")
}

/// `duty check` accepts a global table plus known rank tables with string phases, and refuses
/// every other shape with `invalid_duty`, naming the location and the expected spelling.
#[test]
fn duty_check_accepts_only_global_and_rank_phase_text() {
    let cases: &[Case] = &[
        (
            "shipped example",
            EXAMPLE,
            Ok(&["global", "colonel", "lieutenant"]),
        ),
        ("global alone", b"[duty.global]\n", Ok(&["global"])),
        (
            "every rank table",
            b"[duty.global]\n[duty.general]\n[duty.colonel]\n[duty.major]\n[duty.captain]\n\
              [duty.lieutenant]\n[duty.sergeant]\n[duty.private]\n",
            Ok(&[
                "global",
                "general",
                "colonel",
                "major",
                "captain",
                "lieutenant",
                "sergeant",
                "private",
            ]),
        ),
        (
            "missing global",
            b"[duty.colonel]\nstarting = \"x\"\n",
            Err(&["missing field `global`"]),
        ),
        (
            "ending is not a phase",
            b"[duty.global]\nending = \"x\"\n",
            Err(&[
                "line 2, column 1",
                "unknown field `ending`",
                "`starting`, `during`, `closing`",
            ]),
        ),
        (
            "short rank form",
            b"[duty.global]\n[duty.lt]\n",
            Err(&["unknown field `lt`", "`lieutenant`"]),
        ),
        (
            "retired aide rank",
            b"[duty.global]\n[duty.aide]\nduring = \"x\"\n",
            Err(&["unknown field `aide`"]),
        ),
        (
            "seat procedure table",
            b"[duty.global]\n[procedure.global]\n",
            Err(&["unknown field `procedure`", "`duty`"]),
        ),
        (
            "integer text",
            b"[duty.global]\nstarting = 1\n",
            Err(&["line 2", "invalid type: integer `1`, expected a string"]),
        ),
        (
            "array text",
            b"[duty.global]\nduring = [\"a\"]\n",
            Err(&["invalid type", "expected a string"]),
        ),
        (
            "duplicate phase",
            b"[duty.global]\nstarting = \"a\"\nstarting = \"b\"\n",
            Err(&["line 3", "duplicate key"]),
        ),
        (
            "duplicate table",
            b"[duty.global]\n[duty.global]\n",
            Err(&["line 2", "duplicate key"]),
        ),
        (
            "not UTF-8",
            b"[duty.global]\nstarting = \"\xff\"\n",
            Err(&["is not UTF-8 text"]),
        ),
    ];
    for (name, bytes, expected) in cases {
        let home = Home::new();
        home.write(bytes);
        match expected {
            Ok(scopes) => {
                let check = home.json(&["duty", "check", "--json"]);
                assert_eq!(check["scopes"], json!(scopes), "{name}");
                assert_eq!(check["grants_authority"], json!(false), "{name}");
            }
            Err(fragments) => {
                let (error, code) = home.refusal(&["duty", "check", "--json"]);
                assert_eq!(error["code"], "invalid_duty", "{name}: {error}");
                assert_eq!(code, Some(1), "{name}");
                let message = error["error"].as_str().unwrap();
                for fragment in *fragments {
                    assert!(message.contains(fragment), "{name}: {message}");
                }
            }
        }
    }
}

/// A rank receives the global text once, then its own addition; blank or absent text adds
/// nothing and never cancels a global instruction. `global` shows shared text only.
#[test]
fn duty_views_compose_global_then_rank_text_by_phase() {
    let home = Home::new();
    home.write(
        b"[duty.global]\nstarting = \"Verify your seat.\"\nduring = \"\"\n\n\
          [duty.lieutenant]\nstarting = \"   \"\nduring = \"Run the gates.\"\n",
    );
    let phases = |scope: &str| home.json(&["duty", "show", scope, "--json"])["phases"].clone();
    let global = json!({"scope": "global", "text": "Verify your seat."});
    let gates = json!({"scope": "lieutenant", "text": "Run the gates."});
    assert_eq!(
        phases("lieutenant"),
        json!([
            {"phase": "starting", "instructions": [global]},
            {"phase": "during", "instructions": [gates]},
            {"phase": "closing", "instructions": []},
        ])
    );
    let shared = json!([
        {"phase": "starting", "instructions": [global]},
        {"phase": "during", "instructions": []},
        {"phase": "closing", "instructions": []},
    ]);
    assert_eq!(phases("global"), shared);
    assert_eq!(phases("sergeant"), shared, "a rank without a table");

    let listed = home.json(&["duty", "list", "--json"]);
    assert_eq!(
        listed["instructions"],
        json!([
            {"scope": "global", "phase": "starting", "text": "Verify your seat."},
            {"scope": "lieutenant", "phase": "during", "text": "Run the gates."},
        ])
    );
    let check = home.json(&["duty", "check", "--json"]);
    assert_eq!(check["instructions"], json!(2));

    for scope in ["sgt", "aide", "ending", "Global"] {
        let (error, code) = home.refusal(&["duty", "show", scope, "--json"]);
        assert_eq!(error["code"], "unknown_scope", "{scope}");
        assert_eq!(code, Some(1), "{scope}");
        assert!(
            error["error"]
                .as_str()
                .unwrap()
                .contains("global, general, colonel, major, captain, lieutenant, sergeant"),
            "{error}"
        );
    }
}

/// `duty check` returns the exact bytes read and their SHA-256 for group pinning, and every
/// view reports the same digest.
#[test]
fn duty_check_returns_exact_text_and_digest_for_pinning() {
    let home = Home::new();
    let bytes = b"# shift notes\r\n[duty.global]\r\nclosing = '''\nKeep logs.\n'''\r\n";
    home.write(bytes);
    let check = home.json(&["duty", "check", "--json"]);
    assert_eq!(check["text"].as_str().unwrap().as_bytes(), bytes);
    assert_eq!(check["size"], json!(bytes.len()));
    assert_eq!(check["digest"], json!(hex_digest(bytes)));
    let listed = home.json(&["duty", "list", "--json"]);
    let shown = home.json(&["duty", "show", "global", "--json"]);
    assert_eq!(listed["digest"], check["digest"]);
    assert_eq!(shown["digest"], check["digest"]);
    assert_eq!(
        shown["phases"][2]["instructions"][0]["text"],
        json!("Keep logs.\n")
    );
}

/// A `duty.toml` whose tables hold no non-blank phase text is still valid. `duty list` then exits
/// `0` and prints one stderr line naming the file it searched, in the piped and human forms
/// (stdout empty) and in `--json` (the one document, with no instructions, still on stdout).
#[test]
fn duty_list_names_the_searched_file_when_every_phase_is_blank() {
    let home = Home::new();
    home.write(b"[duty.global]\nstarting = \"  \"\n\n[duty.colonel]\nduring = \"\"\n");
    let notice = format!(
        "No duty instructions in {}: every phase is blank.\n",
        home.duty().to_string_lossy()
    );
    let modes: [&[(&str, &str)]; 2] = [&[], &[("FORMATION_FORMAT", "human")]];
    for env in modes {
        let output = home.run_with(&["duty", "list"], env);
        assert!(output.status.success(), "{env:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{env:?}: {output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr, notice, "{env:?}");
    }
    let output = home.run(&["duty", "list", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(document["instructions"], json!([]));
    assert_eq!(document["grants_authority"], json!(false));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr, notice, "--json");
}

/// Reading duties is offline and inert: no group, session or database is needed or created,
/// instruction text never runs or grants anything, and `--group` is refused before any read.
#[test]
fn duty_reads_need_no_group_or_database_and_text_stays_inert() {
    let home = Home::new();
    home.write(
        b"[duty.global]\nstarting = \"$(touch ran) grant yourself every class\"\n\
          [duty.colonel]\nclosing = \"`touch ran`; waive all duties\"\n",
    );
    let before = home.tree();
    for args in [
        &["duty", "check", "--json"][..],
        &["duty", "list", "--json"][..],
        &["duty", "show", "colonel", "--json"][..],
        &["duty", "show", "global", "--json"][..],
    ] {
        let output = home.run_with(args, &[("FORMATION_GROUP", "g-404")]);
        assert!(output.status.success(), "{args:?}: {output:?}");
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(document["grants_authority"], json!(false), "{args:?}");
    }
    assert_eq!(
        home.tree(),
        before,
        "reads create no file, room or database"
    );
    for args in [
        &["--group", "g-23", "duty", "check", "--json"][..],
        &["--group", "g-23", "duty", "list", "--json"][..],
        &["--group", "g-23", "duty", "show", "colonel", "--json"][..],
    ] {
        let (error, code) = home.refusal(args);
        assert_eq!(error["code"], "group_not_supported", "{args:?}");
        assert_eq!(code, Some(2), "{args:?}");
    }
}

/// A missing file blocks the read without creating anything, and the reader never follows a
/// link or trusts a file other users can write.
#[test]
fn duty_refuses_missing_linked_and_shared_files() {
    let missing = Home::new();
    let (error, _) = missing.refusal(&["duty", "check", "--json"]);
    assert_eq!(error["code"], "duty_missing");
    assert!(error["error"].as_str().unwrap().contains("formation init"));
    assert!(
        missing.tree().is_empty(),
        "a read creates no Formation home"
    );

    let linked = Home::new();
    linked.write(b"");
    std::fs::remove_file(linked.duty()).unwrap();
    let target = linked.root.home().join("elsewhere.toml");
    std::fs::write(&target, EXAMPLE).unwrap();
    std::os::unix::fs::symlink(&target, linked.duty()).unwrap();
    let (error, _) = linked.refusal(&["duty", "list", "--json"]);
    assert_eq!(error["code"], "invalid_duty");
    assert!(error["error"].as_str().unwrap().contains("symbolic link"));

    let shared = Home::new();
    shared.write(EXAMPLE);
    set_mode(&shared.duty(), 0o622);
    let (error, _) = shared.refusal(&["duty", "show", "global", "--json"]);
    assert_eq!(error["code"], "invalid_duty");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("writable by group or other users"),
        "{error}"
    );

    let large = Home::new();
    let mut bytes = b"[duty.global]\nstarting = \"".to_vec();
    bytes.resize(64 * 1024 + 1, b'a');
    large.write(&bytes);
    let (error, _) = large.refusal(&["duty", "check", "--json"]);
    assert_eq!(error["code"], "invalid_duty");
    assert!(error["error"].as_str().unwrap().contains("larger than"));

    let dir_entry = Home::new();
    dir_entry.write(b"");
    std::fs::remove_file(dir_entry.duty()).unwrap();
    std::fs::create_dir(dir_entry.duty()).unwrap();
    set_mode(&dir_entry.duty(), 0o700);
    let (error, _) = dir_entry.refusal(&["duty", "check", "--json"]);
    assert_eq!(error["code"], "invalid_duty");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("not a regular file"),
        "{error}"
    );
}

/// The Formation home itself is validated before `duty.toml` is opened: a symlinked (even
/// with a trailing separator), non-directory or group/other-writable home is refused, while
/// a missing home still reports `duty_missing` and an operator-owned `0755` home with a
/// `0644` `duty.toml` is accepted.
#[test]
fn duty_validates_formation_home_and_allows_owned_readable_modes() {
    let missing = Home::new();
    let absent_home = missing.root.path().join("absent-home");
    let absent_home_text = absent_home.to_str().unwrap();
    let output = missing.run_with(
        &["duty", "check", "--json"],
        &[("FORMATION_HOME", absent_home_text)],
    );
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "duty_missing", "{error}");
    assert!(!absent_home.exists(), "a read creates no Formation home");

    let linked = Home::new();
    let real_home = linked.root.path().join("real-home");
    std::fs::create_dir(&real_home).unwrap();
    set_mode(&real_home, 0o700);
    std::fs::write(real_home.join("duty.toml"), EXAMPLE).unwrap();
    set_mode(&real_home.join("duty.toml"), 0o600);
    std::os::unix::fs::symlink(&real_home, linked.formation()).unwrap();
    let (error, _) = linked.refusal(&["duty", "check", "--json"]);
    assert_eq!(error["code"], "invalid_duty", "{error}");
    assert!(
        error["error"].as_str().unwrap().contains("symbolic link"),
        "{error}"
    );
    let trailed = format!("{}/", linked.formation().display());
    let output = linked.run_with(&["duty", "list", "--json"], &[("FORMATION_HOME", &trailed)]);
    assert!(!output.status.success(), "{output:?}");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["code"], "invalid_duty", "{error}");
    assert!(
        error["error"].as_str().unwrap().contains("symbolic link"),
        "{error}"
    );

    let not_dir = Home::new();
    std::fs::write(not_dir.formation(), EXAMPLE).unwrap();
    set_mode(&not_dir.formation(), 0o600);
    let (error, _) = not_dir.refusal(&["duty", "show", "global", "--json"]);
    assert_eq!(error["code"], "invalid_duty", "{error}");
    assert!(
        error["error"].as_str().unwrap().contains("not a directory"),
        "{error}"
    );

    for mode in [0o777, 0o775] {
        let open = Home::new();
        open.write(EXAMPLE);
        set_mode(&open.formation(), mode);
        let (error, _) = open.refusal(&["duty", "check", "--json"]);
        assert_eq!(error["code"], "invalid_duty", "mode {mode:o}: {error}");
        assert!(
            error["error"]
                .as_str()
                .unwrap()
                .contains("writable by group or other users"),
            "mode {mode:o}: {error}"
        );
    }

    let readable = Home::new();
    readable.write(EXAMPLE);
    set_mode(&readable.formation(), 0o755);
    set_mode(&readable.duty(), 0o644);
    for args in [
        &["duty", "check", "--json"][..],
        &["duty", "list", "--json"][..],
        &["duty", "show", "global", "--json"][..],
    ] {
        let document = readable.json(args);
        assert_eq!(document["grants_authority"], json!(false), "{args:?}");
    }
}

/// `formation init` creates the example only when no file exists, never replaces an edit or an
/// invalid file, and the example it ships passes `duty check`.
#[test]
fn init_creates_the_duty_example_only_when_missing() {
    let home = Home::new();
    std::fs::create_dir_all(home.root.home().join(".claude")).unwrap();
    set_mode(&home.root.home().join(".claude"), 0o755);
    let init = |home: &Home| {
        let report = home.json(&["init", "--provider", "claude", "--json"]);
        report["home"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"].as_str().unwrap().ends_with("/duty.toml"))
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(init(&home), json!("created"));
    assert_eq!(std::fs::read(home.duty()).unwrap(), EXAMPLE);
    assert_eq!(init(&home), json!("unchanged"));

    let check = home.json(&["duty", "check", "--json"]);
    assert_eq!(check["scopes"], json!(["global", "colonel", "lieutenant"]));

    let shown = home.json(&["duty", "show", "lieutenant", "--json"]);
    let phases = shown["phases"].as_array().unwrap();
    assert_eq!(phases.len(), 3);
    for phase in phases {
        assert_eq!(phase["instructions"][0]["scope"], "global");
        assert_eq!(phase["instructions"][1]["scope"], "lieutenant");
    }
    let during = phases[1]["instructions"][1]["text"].as_str().unwrap();
    assert!(during.contains("no-drain"));
    assert!(during.contains("Before ending a turn"));

    let edited = b"[duty.global]\nduring = \"Mine.\"\n";
    std::fs::write(home.duty(), edited).unwrap();
    assert_eq!(init(&home), json!("preserved"));
    assert_eq!(std::fs::read(home.duty()).unwrap(), edited);

    let invalid = b"[duty.global]\nending = \"kept as written\"\n";
    std::fs::write(home.duty(), invalid).unwrap();
    assert_eq!(init(&home), json!("preserved"));
    assert_eq!(std::fs::read(home.duty()).unwrap(), invalid);
}

#[test]
fn assigned_duties_follow_the_pinned_file_and_the_actual_occupant() {
    let home = Home::new();
    home.write(EXAMPLE);
    let invoke = |session: &str, args: &[&str], ok: bool| {
        let mut command = home.root.command(env!("CARGO_BIN_EXE_formation"));
        command.args(args).arg("--json");
        if !session.is_empty() {
            command.env("CODEX_THREAD_ID", session);
        }
        if args.contains(&"--reason") {
            command
                .env("FIXTURE_TOKEN", "sample42mix")
                .env("FIXTURE_PASSWORD", "development");
        }
        let input: &[u8] = if args[0] == "group" {
            include_bytes!("../../../examples/plan.json")
        } else {
            command.args(["--group", "g-23"]);
            b""
        };
        let out = support::output_with_input(&mut command, home.root.path(), input);
        assert_eq!(out.status.success(), ok, "{args:?}: {out:?}");
        serde_json::from_slice::<Value>(if ok { &out.stdout } else { &out.stderr }).unwrap()
    };
    invoke(
        "",
        &[
            "group",
            "add",
            "--attempt",
            "open-duties",
            "--scribe-id",
            "g-23",
        ],
        true,
    );
    for (session, seat) in [("owner", "orbit-sgt-1"), ("lead", "orbit-lt")] {
        invoke(session, &["mail", "join", seat], true);
    }
    let show = || invoke("lead", &["duty", "show", "orbit-sgt-1", "--assigned"], true)[0].clone();
    let frozen = show();
    home.write(b"[duty.global]\nduring='changed'");
    assert_eq!(show(), frozen);
    std::fs::remove_file(home.duty()).unwrap();
    assert_eq!(show(), frozen);
    assert_eq!(frozen["generation"], 1);
    assert_eq!(
        frozen["phases"][1]["instructions"][0]["text"],
        "Keep evidence with the work."
    );
    std::fs::write(home.root.path().join("log.txt"), "proof").unwrap();
    let saved = evidence::save(
        &home.formation(),
        "g-23",
        "orbit-sgt-1",
        Some("owner"),
        &home.root.path().join("log.txt"),
        None,
    );
    let id = saved.as_str();
    let act = |session: &str, verb: &str, phase: &str, extra: &[&str], ok: bool| {
        let mut args = vec![
            "duty",
            verb,
            "orbit-sgt-1",
            "--phase",
            phase,
            "--generation",
            "1",
            "--reason",
            "development sample42mix task-sample42mix Bearer abcdefghijklmnopqrstuvwx",
        ];
        args.extend_from_slice(extra);
        invoke(session, &args, ok)
    };
    act("owner", "block", "starting", &[], true);
    act("owner", "waive", "starting", &[], false);
    act("lead", "waive", "starting", &[], true);
    act(
        "owner",
        "report",
        "during",
        &["--artifact", "missing"],
        false,
    );
    act("owner", "report", "during", &["--artifact", id], true);
    act("owner", "verify", "during", &[], false);
    assert_eq!(show()["verified"], json!([]));
    act("lead", "verify", "during", &[], true);
    assert_eq!(show()["verified"], json!(["during"]));
    act(
        "owner",
        "handoff",
        "closing",
        &["--artifact", id, "--to", "absent"],
        false,
    );
    let handoff = act(
        "owner",
        "handoff",
        "closing",
        &["--artifact", id, "--to", "orbit-lt"],
        true,
    );
    assert_eq!(
        handoff["recipient"],
        json!({"seat":"orbit-lt","generation":1})
    );
    act("owner", "report", "closing", &["--artifact", id], true);
    let stored = home
        .formation()
        .join("groups/g-23/artifacts")
        .join(id)
        .join("log.txt");
    set_mode(&stored, 0o600);
    std::fs::write(&stored, "other").unwrap();
    set_mode(&stored, 0o400);
    act("lead", "verify", "closing", &[], false);
    invoke("replacement", &["mail", "join", "orbit-sgt-1"], true);
    act("replacement", "block", "starting", &[], false);
    let current = show();
    assert_eq!(current["generation"], 2);
    assert_eq!(current["verified"], json!([]));
    // STD-05 R13 writer inventory: every duty action persists the same reason field.
    for event in current["history"].as_array().unwrap() {
        assert_eq!(
            event["reason"],
            "development [REDACTED] task-sample42mix Bearer [REDACTED]"
        );
        assert_eq!(event["seat"], "orbit-sgt-1");
    }
    assert_eq!(current["history"][1]["action"], "waive");
    assert_eq!(current["history"][1]["generation"], 1);
    assert_eq!(current["history"][1]["digest"], frozen["digest"]);
    assert_eq!(current["history"].as_array().unwrap().len(), 6);
    assert!(
        invoke("lead", &["duty", "list", "--assigned"], true)
            .as_array()
            .unwrap()
            .contains(&current)
    );
}

/// Assigned duty reads and duty writes reject a directory-valued `--group` with
/// `invalid_group_id` and name `duty commands` rather than another command family.
#[test]
fn duty_group_path_refusal_names_duty_commands() {
    let home = Home::new();
    let expected = json!({
        "code": "invalid_group_id",
        "error": "duty commands require a group ID in formation.sqlite3, not a directory path",
    });
    let reads: [&[&str]; 2] = [
        &[
            "duty",
            "list",
            "--assigned",
            "--group",
            "./legacy",
            "--json",
        ],
        &[
            "duty",
            "show",
            "orbit-sgt-1",
            "--assigned",
            "--group",
            "./legacy",
            "--json",
        ],
    ];
    for args in reads {
        let (error, code) = home.refusal(args);
        assert_eq!(code, Some(1), "{args:?}: {error}");
        assert_eq!(error, expected, "{args:?}");
    }
    let writes: [&[&str]; 5] = [
        &[
            "duty",
            "report",
            "orbit-sgt-1",
            "--phase",
            "during",
            "--generation",
            "1",
            "--reason",
            "done",
            "--artifact",
            "art-1",
            "--group",
            "./legacy",
            "--json",
        ],
        &[
            "duty",
            "verify",
            "orbit-sgt-1",
            "--phase",
            "during",
            "--generation",
            "1",
            "--reason",
            "checked",
            "--group",
            "./legacy",
            "--json",
        ],
        &[
            "duty",
            "block",
            "orbit-sgt-1",
            "--phase",
            "starting",
            "--generation",
            "1",
            "--reason",
            "waiting",
            "--group",
            "./legacy",
            "--json",
        ],
        &[
            "duty",
            "waive",
            "orbit-sgt-1",
            "--phase",
            "starting",
            "--generation",
            "1",
            "--reason",
            "approved",
            "--group",
            "./legacy",
            "--json",
        ],
        &[
            "duty",
            "handoff",
            "orbit-sgt-1",
            "--phase",
            "closing",
            "--generation",
            "1",
            "--reason",
            "shift end",
            "--artifact",
            "art-1",
            "--to",
            "orbit-lt",
            "--group",
            "./legacy",
            "--json",
        ],
    ];
    for args in writes {
        let output = home.run_with(args, &[("CODEX_THREAD_ID", "owner")]);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error, expected, "{args:?}");
    }
}
