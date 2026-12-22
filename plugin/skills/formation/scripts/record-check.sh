#!/usr/bin/env bash
# Compare each Formation shift record's crew, orchestrator, and required rank tags
# against the roster. Read-only. Prints one line per differing record:
#
#   <fingerprint><TAB>record_mismatch | medium | <task id> | <details> | <next command>
#
# Usage: record-check.sh <workspace selector> <task id>=[<rank>:]<crew> ...
#
# Every read is pinned to the selector's owner host (`hm_<owner>/ws_<name>`).
# Each record argument accepts `<task id>=<crew>` (checks `crew` and `orchestrator`)
# or `<task id>=<rank>:<crew>` (also checks the tags that rank's record carries).
# Exit 0 with no output means every record matches. A non-zero exit with one line
# on stderr and nothing on stdout means invalid arguments (exit 2), `orbit` or
# `python3` is absent, or a read failed.
set -uo pipefail

if [ "$#" -lt 2 ] || [ -z "${1:-}" ]; then
  echo "usage: record-check.sh <workspace selector> <task id>=[<rank>:]<crew> ..." >&2
  exit 2
fi

if ! command -v orbit >/dev/null 2>&1; then
  echo "record-check.sh: orbit is not installed on PATH" >&2
  exit 1
fi

if ! command -v python3 >/dev/null 2>&1; then
  echo "record-check.sh: python3 is not installed on PATH" >&2
  exit 1
fi

exec python3 - "$@" <<'PY'
from __future__ import annotations

import json
import re
import subprocess
import sys

# Tags each rank's shift record carries (references/start.md). A sergeant has no record.
RANK_TAGS = {
    "colonel": ["orchestration", "formation-day"],
    "captain": ["orchestration"],
    "lieutenant": ["orchestration"],
    "major": ["advisor"],
}

# `hm_<owner>/ws_<name>`, as `orbit.workspace.list` reports a workspace.
OWNER_SELECTOR = re.compile(r"(hm_[A-Za-z0-9_-]+)/ws_[A-Za-z0-9_-]+")
# A task ID is a command argument and part of a printed command.
TASK_ID = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*")
# Control characters, line separators and marks that change the direction of text.
CONTROL = re.compile(
    "[\\u0000-\\u001f\\u007f-\\u009f\\u2028\\u2029"
    "\\u061c\\u200e\\u200f\\u202a-\\u202e\\u2066-\\u2069]"
)


def one_line(text: str) -> str:
    return " ".join(CONTROL.sub(" ", text).split())


def clean_field(value: str) -> str:
    return one_line(value.replace("|", " "))


def fail(message: str, code: int = 1) -> None:
    line = one_line(message) or "record check failed"
    print(f"record-check.sh: {line}", file=sys.stderr)
    sys.exit(code)


def checked_selector(selector: str) -> str:
    if OWNER_SELECTOR.fullmatch(selector) is None:
        fail(
            "the selector must be host-qualified (hm_<owner>/ws_<name>) "
            "so every read pins to its owner",
            code=2,
        )
    return selector


def parse_spec(raw: str) -> tuple[str, str | None, str]:
    if "=" not in raw:
        fail(f"invalid record argument {raw!r}; expected <task id>=[<rank>:]<crew>", code=2)
    task_id, rhs = raw.split("=", 1)
    if not TASK_ID.fullmatch(task_id) or not rhs or any(ch.isspace() for ch in rhs):
        fail(f"invalid record argument {raw!r}; expected <task id>=[<rank>:]<crew>", code=2)
    if ":" in rhs:
        role, crew = rhs.split(":", 1)
        if not role or not crew:
            fail(f"invalid record argument {raw!r}; expected <task id>=[<rank>:]<crew>", code=2)
        return task_id, role, crew
    return task_id, None, rhs


def extract_error(stdout: str, stderr: str, returncode: int) -> str:
    for stream in (stderr, stdout):
        text = stream.strip()
        if not text:
            continue
        try:
            payload = json.loads(text)
        except json.JSONDecodeError:
            payload = None
        if isinstance(payload, dict):
            err = payload.get("error") or payload.get("message")
            if isinstance(err, str) and err.strip():
                return one_line(err)
        for line in text.splitlines():
            stripped = line.strip()
            if stripped:
                return stripped
    return f"orbit exited with status {returncode}"


def read_task(selector: str, task_id: str) -> dict:
    query = {
        "id": task_id,
        "fields": ["id", "crew", "orchestrator", "tags"],
    }
    proc = subprocess.run(
        [
            "orbit",
            "--workspace",
            selector,
            "tool",
            "run",
            "orbit.task.show",
            "--input",
            json.dumps(query),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        fail(extract_error(proc.stdout, proc.stderr, proc.returncode))
    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError:
        fail(extract_error(proc.stdout, proc.stderr, proc.returncode) or "invalid JSON from orbit.task.show")
    if not isinstance(payload, dict):
        fail("unexpected response from orbit.task.show")
    err = payload.get("error")
    if isinstance(err, str) and err.strip():
        fail(err)
    return payload


def check_record(selector: str, task_id: str, expected_crew: str, required_tags: list[str] | None) -> str | None:
    task = read_task(selector, task_id)
    mismatches: list[str] = []

    raw_crew = task.get("crew")
    found_crew = raw_crew.strip() if isinstance(raw_crew, str) and raw_crew.strip() else "(unset)"
    if found_crew != expected_crew:
        mismatches.append(f"crew={found_crew} (expected {expected_crew})")

    raw_orch = task.get("orchestrator")
    found_orch = raw_orch.strip() if isinstance(raw_orch, str) and raw_orch.strip() else "(unset)"
    if found_orch != expected_crew:
        mismatches.append(f"orchestrator={found_orch} (expected {expected_crew})")

    if required_tags:
        raw_tags = task.get("tags")
        if raw_tags is None:
            present_tags: set[str] = set()
        elif isinstance(raw_tags, list):
            present_tags = {str(tag).strip() for tag in raw_tags if str(tag).strip()}
        else:
            fail(f"{task_id}: unexpected tags field from orbit.task.show")
        missing = [tag for tag in required_tags if tag not in present_tags]
        if missing:
            mismatches.append(f"missing tags: {', '.join(missing)}")

    if not mismatches:
        return None

    fp = f"record:{one_line(task_id)}"
    details = clean_field("; ".join(mismatches))
    cmd = f"orbit --workspace {selector} task show {one_line(task_id)}"
    return f"{fp}\trecord_mismatch | medium | {clean_field(task_id)} | {details} | {cmd}"


def main() -> None:
    selector = checked_selector(sys.argv[1])
    specs = [parse_spec(raw) for raw in sys.argv[2:]]

    for _, rank, _ in specs:
        if rank is not None and rank not in RANK_TAGS:
            fail(f"unknown rank {rank!r}; expected one of {', '.join(RANK_TAGS)}", code=2)

    findings: list[str] = []
    for task_id, rank, expected_crew in specs:
        required_tags = RANK_TAGS.get(rank) if rank is not None else None
        line = check_record(selector, task_id, expected_crew, required_tags)
        if line is not None:
            findings.append(line)

    for line in findings:
        print(line)


if __name__ == "__main__":
    main()
PY
