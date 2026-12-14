#!/usr/bin/env bash
# Pin when the macOS CI job runs: a failed or timed-out change detector selects it, a cancelled
# workflow stops it, and a successful detector skips it only on portable=true. The condition is
# read from .github/workflows/ci.yml and evaluated by a small model of the GitHub expression
# rules, including the implicit success() that applies when a condition names no status function.
# The detector is pinned too: the `detect` step's run block, extracted from the same workflow, runs
# in Git repositories that hold pull requests, and a renamed file counts both of its paths.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
workflow="${1:-$root/.github/workflows/ci.yml}"

python3 -I - "$workflow" "$root/.orbit/tmp" <<'PY'
import os
import re
import shutil
import subprocess
import sys
import tempfile

STATUS_FUNCTIONS = ("success", "failure", "cancelled", "always")
TOKEN = re.compile(r"\s*(\|\||&&|==|!=|!|\(|\)|'[^']*'|[A-Za-z_][\w.-]*)")


def job_block(text, job):
    """The lines of one top-level job under `jobs:`."""
    lines = text.splitlines()
    start = next((i for i, l in enumerate(lines) if l == f"  {job}:"), None)
    if start is None:
        sys.exit(f"workflow has no job {job!r}")
    block = []
    for line in lines[start + 1:]:
        if re.match(r"  \S", line):
            break
        block.append(line)
    return block


def job_condition(block):
    for line in block:
        m = re.match(r"    if:\s*(.*)$", line)
        if m:
            value = m.group(1).strip()
            m = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", value)
            return m.group(1) if m else value
    sys.exit("macos job has no if: condition")


def tokenize(expr):
    tokens, pos = [], 0
    while pos < len(expr):
        m = TOKEN.match(expr, pos)
        if not m:
            sys.exit(f"cannot parse condition at {expr[pos:]!r}")
        tokens.append(m.group(1))
        pos = m.end()
    return tokens


def evaluate(expr, ctx):
    """Evaluate the condition subset used by the workflow: ! && || == != parentheses,
    string literals, status functions and context lookups. An empty string is false."""
    tokens = tokenize(expr)
    pos = 0

    def peek():
        return tokens[pos] if pos < len(tokens) else None

    def take(expected=None):
        nonlocal pos
        tok = peek()
        if tok is None or (expected is not None and tok != expected):
            sys.exit(f"expected {expected!r} in condition, got {tok!r}")
        pos += 1
        return tok

    def truthy(v):
        return v not in (False, "", None)

    def primary():
        tok = take()
        if tok == "(":
            v = or_expr()
            take(")")
            return v
        if tok.startswith("'"):
            return tok[1:-1]
        if peek() == "(":
            take("(")
            take(")")
            if tok not in STATUS_FUNCTIONS:
                sys.exit(f"unsupported function {tok}()")
            return ctx["status"][tok]
        if tok not in ctx["context"]:
            sys.exit(f"unsupported context {tok!r}")
        return ctx["context"][tok]

    def unary():
        if peek() == "!":
            take("!")
            return not truthy(unary())
        return primary()

    def equality():
        left = unary()
        while peek() in ("==", "!="):
            op = take()
            right = unary()
            same = str(left).lower() == str(right).lower()
            left = same if op == "==" else not same
        return left

    def and_expr():
        left = equality()
        while peek() == "&&":
            take()
            right = equality()
            left = right if truthy(left) else left
        return left

    def or_expr():
        left = and_expr()
        while peek() == "||":
            take()
            right = and_expr()
            left = left if truthy(left) else right
        return left

    value = or_expr()
    if peek() is not None:
        sys.exit(f"trailing tokens in condition: {tokens[pos:]!r}")
    return truthy(value)


def macos_runs(condition, detector_result, portable, workflow_cancelled):
    ok = detector_result == "success"
    status = {
        "success": ok and not workflow_cancelled,
        "failure": not ok and not workflow_cancelled and detector_result != "skipped",
        "cancelled": workflow_cancelled,
        "always": True,
    }
    context = {
        "github.event.action": "opened",
        "needs.changes.result": detector_result,
        "needs.changes.outputs.portable": portable,
    }
    ctx = {"status": status, "context": context}
    # GitHub applies success() to a condition that names no status function.
    if not any(re.search(rf"\b{f}\s*\(", condition) for f in STATUS_FUNCTIONS):
        return status["success"] and evaluate(condition, ctx)
    return evaluate(condition, ctx)


text = open(sys.argv[1], encoding="utf-8").read()
macos = job_block(text, "macos")
condition = job_condition(macos)
if not any(re.fullmatch(r"\s*needs:\s*changes\s*", l) for l in macos):
    sys.exit("macos job must need only the changes job")
linux = job_block(text, "linux")
if any(re.match(r"    needs:", l) for l in linux):
    sys.exit("the linux job must not wait on change detection")

# (detector result, portable output, workflow cancelled, macOS runs, case)
cases = [
    ("success", "true", False, False, "successful detector, docs only: skipped"),
    ("success", "false", False, True, "successful detector, code change: runs"),
    ("success", "", False, True, "successful detector, empty output: runs"),
    ("success", "yes", False, True, "successful detector, unexpected output: runs"),
    ("failure", "", False, True, "failed detector (checkout failure or timeout): runs"),
    ("failure", "true", False, True, "failed detector with a stale portable=true: runs"),
    ("cancelled", "", False, True, "cancelled detector job, workflow not cancelled: runs"),
    ("skipped", "", False, True, "skipped detector: runs"),
    ("success", "false", True, False, "cancelled workflow, detector succeeded: stopped"),
    ("success", "true", True, False, "cancelled workflow, docs only: stopped"),
    ("failure", "", True, False, "cancelled workflow, detector failed: stopped"),
    ("cancelled", "", True, False, "cancelled workflow, detector cancelled: stopped"),
]
failed = False
for result, portable, cancelled, expected, label in cases:
    actual = macos_runs(condition, result, portable, cancelled)
    if actual != expected:
        failed = True
        print(f"FAIL {label}: expected runs={expected}, got runs={actual}", file=sys.stderr)
if failed:
    print(f"macos condition under test: {condition}", file=sys.stderr)
    sys.exit(1)
print(f"ci docs-only condition: {len(cases)} cases passed")


# The detector: the workflow's `detect` run block, run as written. Each case is a pull request:
# origin/main holds the base commit, the checked-out head branch carries the change, and the
# detector's portable output must select macOS exactly as the condition says.
def indent(line):
    return len(line) - len(line.lstrip(" "))


def detect_step(text):
    lines = text.splitlines()
    step = next((i for i, line in enumerate(lines) if line.strip() == "- id: detect"), None)
    run = None
    if step is not None:
        run = next((i for i in range(step + 1, len(lines)) if lines[i].strip() == "run: |"), None)
    if run is None:
        sys.exit("workflow has no detect step with a run block")
    body = []
    for line in lines[run + 1:]:
        if line.strip() and indent(line) <= indent(lines[run]):
            break
        body.append(line)
    width = min(indent(line) for line in body if line.strip())
    return "\n".join(line[width:] for line in body) + "\n"


GIT_ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
GIT_ENV.update(
    GIT_CONFIG_GLOBAL=os.devnull,
    GIT_CONFIG_NOSYSTEM="1",
    GIT_AUTHOR_NAME="fixture",
    GIT_AUTHOR_EMAIL="fixture@example.invalid",
    GIT_COMMITTER_NAME="fixture",
    GIT_COMMITTER_EMAIL="fixture@example.invalid",
)


def git(cwd, *args):
    done = subprocess.run(["git", *args], cwd=cwd, env=GIT_ENV, capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"git {' '.join(args)} failed in {cwd}: {done.stderr.strip()}")
    return done.stdout


def write(repo, path, text):
    full = os.path.join(repo, path)
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "w", encoding="utf-8") as f:
        f.write(text)


def commit_all(repo, message):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", message)


# (case, change on the head branch, portable the detector must print, whether macOS runs)
DETECTOR_CASES = [
    ("pure test", lambda r: write(r, "crates/formation/tests/math.rs", "fn sum() {}"), "true", False),
    ("native test", lambda r: write(r, "crates/formation/tests/math.rs", "use std::fs;"), "false", True),
    ("manifest", lambda r: write(r, "Cargo.toml", "[workspace]"), "false", True),
    ("code moved into docs/ keeps macOS",
     lambda r: git(r, "mv", "crates/lib.rs", "docs/retired.rs"), "false", True),
    ("code moved to a root Markdown file keeps macOS",
     lambda r: git(r, "mv", "crates/lib.rs", "RETIRED.md"), "false", True),
    ("docs-only control: Markdown edited and added",
     lambda r: (write(r, "docs/guide.md", "# Guide, revised\n"), write(r, "docs/new.md", "# New\n")),
     "true", False),
    ("docs-only rename stays docs-only",
     lambda r: git(r, "mv", "docs/guide.md", "docs/manual.md"), "true", False),
]


def run_case(number, label, change, want_portable, want_macos, scratch, detect):
    case_dir = os.path.join(scratch, f"case-{number}")
    work = os.path.join(case_dir, "work")
    os.makedirs(work)
    git(case_dir, "init", "-q", "--bare", "origin.git")
    git(work, "init", "-q", "-b", "main")
    write(work, "crates/lib.rs", "pub fn lib() {}\n")
    write(work, "docs/guide.md", "# Guide\n")
    write(work, "README.md", "# Formation\n")
    commit_all(work, "base")
    git(work, "remote", "add", "origin", os.path.join(case_dir, "origin.git"))
    git(work, "push", "-q", "origin", "main")
    git(work, "checkout", "-q", "-b", "head")
    change(work)
    commit_all(work, "head")

    output = os.path.join(case_dir, "github-output")
    env = {**GIT_ENV, "GITHUB_EVENT_NAME": "pull_request", "BASE": subprocess.check_output(["git", "rev-parse", "origin/main"], cwd=work, env=GIT_ENV, text=True).strip(), "GITHUB_OUTPUT": output}
    done = subprocess.run(["bash", "-c", detect], cwd=work, env=env, capture_output=True, text=True)
    if done.returncode:
        return [f"{label}: detect step exited {done.returncode}: {done.stderr.strip()}"]
    pairs = []
    if os.path.exists(output):
        with open(output, encoding="utf-8") as f:
            pairs = [line.split("=", 1) for line in f.read().splitlines() if "=" in line]
    portable = dict(pairs).get("portable", "")
    macos = macos_runs(condition, "success", portable, False)
    failures = []
    if portable != want_portable:
        failures.append(f"{label}: expected portable={want_portable}, got {portable!r}")
    if macos != want_macos:
        failures.append(f"{label}: expected macOS runs={want_macos}, got runs={macos}")
    return failures


detect = detect_step(text)
scratch_root = sys.argv[2]
os.makedirs(scratch_root, exist_ok=True)
scratch = tempfile.mkdtemp(prefix="ci-docs-only-", dir=scratch_root)
failures = []
try:
    for number, (label, change, want_portable, want_macos) in enumerate(DETECTOR_CASES):
        failures += run_case(number, label, change, want_portable, want_macos, scratch, detect)
finally:
    shutil.rmtree(scratch, ignore_errors=True)
for failure in failures:
    print(f"FAIL {failure}", file=sys.stderr)
if failures:
    sys.exit(1)
print(f"ci docs-only detector: {len(DETECTOR_CASES)} repositories passed")
PY
