//! Antigravity provider reference checks for the session-retitling `curl` snippet.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "fixture failures should panic")]
#![expect(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test writes fixture files and runs a stub shell command; production code may not"
)]

mod support;

use cw_testkit::TempRoot;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use support::SpawnedChild;

const REFERENCE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugin/skills/formation/references/provider-antigravity.md"
);

const DUMMY_CSRF_TOKEN: &str = "dummy-csrf-test-value";

const STUB_CURL: &str = r#"#!/bin/sh
set -eu
{
  printf '%s\n' "$0"
  for arg in "$@"; do
    printf '%s\n' "$arg"
  done
} > "$STUB_LOG_DIR/argv.log"
cat > "$STUB_LOG_DIR/stdin.log"
printf '{"annotations":{"title":"ok"}}\n'
"#;

/// Extract the first `sh` fenced block under `## Session title`, stripping the fence indent.
fn extract_session_title_snippet(doc: &str) -> String {
    let mut in_section = false;
    let mut fence_indent: Option<usize> = None;
    let mut lines = Vec::new();

    for line in doc.lines() {
        let trimmed = line.trim();
        if !in_section {
            if trimmed == "## Session title" {
                in_section = true;
            }
            continue;
        }
        if fence_indent.is_none() {
            if trimmed.starts_with("## ") {
                break;
            }
            if trimmed == "```sh" {
                fence_indent = Some(line.len() - line.trim_start().len());
            }
            continue;
        }
        if trimmed == "```" {
            break;
        }
        let indent = fence_indent.unwrap();
        let dedented = if line.len() >= indent && line[..indent].bytes().all(|byte| byte == b' ') {
            &line[indent..]
        } else {
            line
        };
        lines.push(dedented);
    }

    assert!(
        !lines.is_empty(),
        "expected a non-empty ```sh snippet under ## Session title"
    );
    let mut snippet = lines.join("\n");
    snippet.push('\n');
    snippet
}

/// Assert that the reference doc and its snippet never pass the CSRF header as a `curl` CLI flag.
fn assert_csrf_header_not_in_cli_args(doc: &str, snippet: &str) {
    for line in doc.lines() {
        let lower = line.to_ascii_lowercase();
        let mentions_csrf =
            lower.contains("antigravity_csrf_token") || lower.contains("x-antigravity-csrf-token");
        let has_header_flag = line.contains("-H ") || lower.contains("--header");
        assert!(
            !(mentions_csrf && has_header_flag),
            "CSRF header must not be passed via -H/--header on the command line: {line}"
        );
    }

    let mut command_lines = Vec::new();
    for line in snippet.lines() {
        command_lines.push(line);
        if line.contains("<<EOF") {
            break;
        }
    }
    let command_part = command_lines.join("\n");
    assert!(
        command_part.contains("-H @-"),
        "expected curl to read the header from stdin (-H @-):\n{snippet}"
    );
    assert!(
        !command_part.contains("ANTIGRAVITY_CSRF_TOKEN"),
        "CSRF token variable must not appear in curl command-line arguments:\n{command_part}"
    );
    assert!(
        !command_part
            .to_ascii_lowercase()
            .contains("x-antigravity-csrf-token"),
        "CSRF header must not appear in curl command-line arguments:\n{command_part}"
    );
}

fn write_executable(path: &Path, contents: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn make_dir(path: &Path, mode: u32) {
    std::fs::create_dir_all(path).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Both the plugin reference and the copy embedded by `formation init` keep the CSRF header off
/// `curl`'s command line.
#[test]
fn antigravity_reference_keeps_csrf_header_off_command_line() {
    let source_doc = std::fs::read_to_string(REFERENCE_PATH).unwrap();
    let source_snippet = extract_session_title_snippet(&source_doc);
    assert_csrf_header_not_in_cli_args(&source_doc, &source_snippet);

    let root = TempRoot::new("FORMATION").unwrap();
    let home = root.home();
    make_dir(&home.join(".gemini"), 0o755);

    let output = SpawnedChild::spawn(root.command(env!("CARGO_BIN_EXE_formation")).args([
        "init",
        "--provider",
        "antigravity",
        "--json",
    ]))
    .wait_within(Duration::from_secs(10));
    assert!(output.status.success(), "{output:?}");

    let embedded_path = home.join(
        ".gemini/config/plugins/formation/skills/formation/references/provider-antigravity.md",
    );
    let embedded_doc = std::fs::read_to_string(&embedded_path).unwrap();
    assert_eq!(embedded_doc, source_doc);

    let embedded_snippet = extract_session_title_snippet(&embedded_doc);
    assert_csrf_header_not_in_cli_args(&embedded_doc, &embedded_snippet);
}

/// Running the documented snippet against a stub `curl` passes the CSRF header on stdin while
/// keeping the token out of `curl`'s `argv`, stdout and stderr.
#[test]
fn antigravity_retitling_snippet_passes_csrf_header_via_stdin() {
    let doc = std::fs::read_to_string(REFERENCE_PATH).unwrap();
    let placeholder = "<seat>: <short role or scope>";
    assert!(
        doc.contains(placeholder),
        "the snippet's title placeholder moved"
    );
    // A title is the seat's own text: quotes and substitutions in it stay literal.
    let title = r#"x-0-capt: it's "$(touch pwned)" `touch pwned` \ $HOME"#;
    let snippet = extract_session_title_snippet(&doc).replace(placeholder, title);

    let root = TempRoot::new("FORMATION").unwrap();
    write_executable(&root.bin().join("curl"), STUB_CURL.as_bytes());
    let log_dir = root.path().join("stub-log");
    std::fs::create_dir_all(&log_dir).unwrap();

    let output = SpawnedChild::spawn(
        root.command("sh")
            .args(["-eu", "-c", &snippet])
            .env("ANTIGRAVITY_LS_ADDRESS", "127.0.0.1:42424")
            .env("ANTIGRAVITY_CONVERSATION_ID", "conv-test-123")
            .env("ANTIGRAVITY_CSRF_TOKEN", DUMMY_CSRF_TOKEN)
            .env("STUB_LOG_DIR", &log_dir),
    )
    .wait_within(Duration::from_secs(10));

    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let stderr = std::str::from_utf8(&output.stderr).unwrap();
    assert!(
        output.status.success(),
        "snippet failed: status={:?}\nstdout={stdout}\nstderr={stderr}",
        output.status
    );

    let argv_log = std::fs::read_to_string(log_dir.join("argv.log")).unwrap();
    let stdin_log = std::fs::read_to_string(log_dir.join("stdin.log")).unwrap();

    assert!(
        !argv_log.contains(DUMMY_CSRF_TOKEN),
        "token appeared in curl argv:\n{argv_log}"
    );
    assert!(
        !argv_log
            .to_ascii_lowercase()
            .contains("x-antigravity-csrf-token"),
        "CSRF header name appeared in curl argv:\n{argv_log}"
    );
    assert!(
        !stdout.contains(DUMMY_CSRF_TOKEN),
        "token appeared in stdout:\n{stdout}"
    );
    assert!(
        !stderr.contains(DUMMY_CSRF_TOKEN),
        "token appeared in stderr:\n{stderr}"
    );

    let argv_lines: Vec<&str> = argv_log.lines().collect();
    let reads_header_from_stdin = argv_lines
        .windows(2)
        .any(|pair| matches!(pair, ["-H", "@-"]));
    assert!(
        reads_header_from_stdin,
        "expected curl argv to read the header from stdin:\n{argv_log}"
    );
    assert!(
        argv_lines
            .contains(&"http://127.0.0.1:42424/product.v1.ConversationService/UpdateConversation"),
        "expected UpdateConversation URL in curl argv:\n{argv_log}"
    );
    let payload = argv_lines
        .windows(2)
        .find_map(|pair| (pair[0] == "-d").then(|| pair[1]))
        .unwrap_or_else(|| panic!("expected a -d payload in curl argv:\n{argv_log}"));
    let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(
        payload,
        serde_json::json!({"conversationId": "conv-test-123", "annotations": {"title": title}})
    );
    assert!(!root.path().join("pwned").exists());

    let expected_stdin = format!("x-antigravity-csrf-token: {DUMMY_CSRF_TOKEN}");
    assert_eq!(stdin_log, format!("{expected_stdin}\n"));
}
