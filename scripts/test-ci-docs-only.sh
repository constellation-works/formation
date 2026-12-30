#!/usr/bin/env bash
# Exercise the live workflow expressions, label isolation, docs-only policy checks
# and the date-base commands on real Git histories.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
workflow="${1:-$root/.github/workflows/ci.yml}"

python3 -I - "$workflow" "$root/.orbit/tmp" "$root" <<'PY'
import math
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


def to_number(v):
    """Coerce a GitHub expression scalar to a number for cross-type equality."""
    if v is None or v is False:
        return 0.0
    if v is True:
        return 1.0
    if isinstance(v, (int, float)):
        return float(v)
    if isinstance(v, str):
        stripped = v.strip()
        if stripped == "":
            return 0.0
        if "_" in stripped:
            return math.nan
        try:
            return float(stripped)
        except ValueError:
            return math.nan
    return math.nan


def values_equal(left, right):
    """Compare two values using GitHub Actions equality semantics:
    strings compare case-insensitively, same-type scalars compare directly,
    and different scalar types coerce to numbers (so true == 'true' is false)."""
    if left is None and right is None:
        return True
    if isinstance(left, bool) and isinstance(right, bool):
        return left == right
    if isinstance(left, str) and isinstance(right, str):
        return left.lower() == right.lower()
    if (
        isinstance(left, (int, float))
        and not isinstance(left, bool)
        and isinstance(right, (int, float))
        and not isinstance(right, bool)
    ):
        return float(left) == float(right)
    ln = to_number(left)
    rn = to_number(right)
    if math.isnan(ln) or math.isnan(rn):
        return False
    return ln == rn


def evaluate(expr, ctx, raw=False):
    """Evaluate the condition subset used by the workflow: ! && || == != parentheses,
    string, boolean and null literals, status functions and context lookups.
    An empty string, false, null or 0 is falsy.
    With raw=True, return the resulting value, as a concurrency group needs."""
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
        if v is None or v is False or v == "":
            return False
        if isinstance(v, (int, float)):
            return v != 0 and not math.isnan(v)
        return True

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
        if tok == "true":
            return True
        if tok == "false":
            return False
        if tok == "null":
            return None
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
            same = values_equal(left, right)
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
    return value if raw else truthy(value)


text = open(sys.argv[1], encoding="utf-8").read()
macos = job_block(text, "macos")
if not any(re.fullmatch(r"\s*needs:\s*changes\s*", l) for l in macos):
    sys.exit("macos job must need only the changes job")
linux = job_block(text, "linux")
if not any(re.fullmatch(r"    needs: changes", l) for l in linux):
    sys.exit("Linux needs the scope result to select its documentation gate")

# STD-04 R32: the docs-only gate keeps general policy checks without compiling.
# A docs-only step is one whose `if:` is exactly `env.DOCS_ONLY == 'true'`; the `!= 'true'`
# steps compile and test, so they never count. That step must run
# scripts/check-private-task-ids.sh in a `run:` command, which needs only git and sh, so a
# prose-only PR or agent-main push carrying a private ORB- ID still fails hosted CI the way
# `make structure` fails locally.
DOCS_ONLY_TRUE = "env.DOCS_ONLY == 'true'"
PRIVATE_CHECK_RUN = re.compile(r"(?:^|[;&|]\s*)(?:sh|bash)\s+scripts/check-private-task-ids\.sh(?=\s|$|[;&|])")


def indent(line):
    return len(line) - len(line.lstrip(" "))


def steps_of(block):
    """The steps of a job: each `      - ` item with the lines that follow it."""
    starts = [i for i, line in enumerate(block) if re.match(r"      - ", line)]
    return [block[a:b] for a, b in zip(starts, starts[1:] + [len(block)])]


def step_fields(step, key):
    """(line index, key column, value) for each `key:` at a step's own level."""
    found = []
    for i, line in enumerate(step):
        m = re.match(rf"( {{6}}- | {{8}}){key}:\s*(.*)$", line)
        if m:
            found.append((i, len(m.group(1)), m.group(2).strip()))
    return found


def gate_expression(value):
    """An `if:` value with any ${{ }} wrapper removed and its spacing normalised."""
    m = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", value)
    return " ".join((m.group(1) if m else value).split())


def docs_only_runs(block):
    """The steps of a job whose `if:` is exactly `env.DOCS_ONLY == 'true'`."""
    return [
        step for step in steps_of(block)
        if any(gate_expression(v) == DOCS_ONLY_TRUE for _, _, v in step_fields(step, "if"))
    ]


def step_commands(step):
    """The command lines of a step's `run:`: a block scalar's body, or a one-line value."""
    commands = []
    for i, column, value in step_fields(step, "run"):
        if value[:1] in ("|", ">"):
            for body in step[i + 1:]:
                if body.strip() and indent(body) <= column:
                    break
                commands.append(body.strip())
        else:
            commands.append(value)
    return commands


def gate_problem(block):
    """Why a linux job fails the docs-only private task ID gate, or None when it passes."""
    gated = docs_only_runs(block)
    if not gated:
        return "linux job has no DOCS_ONLY gate"
    if not any(
        not command.startswith("#") and PRIVATE_CHECK_RUN.search(command)
        for step in gated
        for command in step_commands(step)
    ):
        return "docs-only gate must run scripts/check-private-task-ids.sh in a run command (STD-04 R32)"
    return None


# Synthetic linux jobs pin the rule without depending on the live workflow text.
GATE_FIXTURES = [
    ("a docs-only step runs the check in a block scalar", True, [
        "      - uses: actions/checkout@x",
        "      - name: docs",
        "        if: ${{ env.DOCS_ONLY == 'true' }}",
        "        run: |",
        "          make docs-check standards-check",
        "          sh scripts/check-private-task-ids.sh",
        "      - name: code",
        "        if: env.DOCS_ONLY != 'true'",
        "        run: cargo test",
    ]),
    ("the check only in a DOCS_ONLY != 'true' step", False, [
        "      - name: docs",
        "        if: env.DOCS_ONLY == 'true'",
        "        run: make docs-check",
        "      - name: code",
        "        if: env.DOCS_ONLY != 'true'",
        "        run: sh scripts/check-private-task-ids.sh",
    ]),
    ("the check named or commented in the docs-only step", False, [
        "      - name: sh scripts/check-private-task-ids.sh",
        "        if: env.DOCS_ONLY == 'true'",
        "        run: |",
        "          make docs-check",
        "          # sh scripts/check-private-task-ids.sh",
    ]),
    ("the check echoed rather than run", False, [
        "      - name: docs",
        "        if: env.DOCS_ONLY == 'true'",
        "        run: echo sh scripts/check-private-task-ids.sh",
    ]),
    ("the only positive gate flipped to != 'true'", False, [
        "      - name: docs",
        "        if: env.DOCS_ONLY != 'true'",
        "        run: sh scripts/check-private-task-ids.sh",
    ]),
]
gate_failures = []
for label, accepted, block in GATE_FIXTURES:
    problem = gate_problem(block)
    if (problem is None) != accepted:
        gate_failures.append(f"fixture {label}: expected accepted={accepted}, got {problem or 'accepted'}")
problem = gate_problem(linux)
if problem:
    gate_failures.append(problem)
if gate_failures:
    for failure in gate_failures:
        print(f"FAIL {failure}", file=sys.stderr)
    sys.exit(1)
private_check = open(os.path.join(sys.argv[3], "scripts/check-private-task-ids.sh"), encoding="utf-8").read()
if re.search(r"\bcargo\b|\brustc\b|\bnextest\b|\bnpm\b|\bnode\b", private_check):
    sys.exit("private task ID check must not require compilation")
print("ci docs-only gate keeps the private task ID check without compilation")

# Evaluate the actual event expressions, including cancelled and missing scope results.
top = text.split("\njobs:", 1)[0]
for trigger in ("workflow_dispatch:", "pull_request:", "types: [opened, synchronize, reopened, closed]", "push: { branches: [main, agent-main] }"):
    if trigger not in top:
        sys.exit(f"missing CI trigger: {trigger}")
changes = job_block(text, "changes")
group = next(line.split("group: ", 1)[1] for line in top.splitlines() if line.startswith("  group: "))
cancel = next(line.split("cancel-in-progress: ", 1)[1] for line in top.splitlines() if line.startswith("  cancel-in-progress: "))


def event_context(event, action="", opted_in=False, docs=False, cancelled=False,
                  run=101, ref="refs/heads/agent-main", scope="success"):
    return {
        "status": {"cancelled": cancelled, "always": True, "success": scope == "success"},
        "context": {
            "github.event_name": event,
            "github.event.action": action,
            "github.event.pull_request.number": "42" if event == "pull_request" else "",
            "github.ref": ref,
            "github.run_id": str(run),
            "github.workflow": "ci",
            "needs.changes.result": scope,
            "needs.changes.outputs.docs": "true" if docs else "false",
            "has_label": opted_in,
        },
    }


def expression(value, ctx, raw=False):
    # The evaluator only supports scalar operands. Model this one array predicate.
    value = value.replace("contains(github.event.pull_request.labels.*.name, 'mac-ci')", "has_label")
    return evaluate(value, ctx, raw)


def render(template, ctx):
    return re.sub(r"\$\{\{\s*(.*?)\s*\}\}", lambda m: str(expression(m[1], ctx, True)), template)


def selected(job, ctx):
    condition = job_condition(job)
    if not any(re.search(rf"\b{f}\s*\(", condition) for f in STATUS_FUNCTIONS):
        if (job is not changes and not ctx["status"]["success"]) or ctx["status"]["cancelled"]:
            return False
    return expression(condition, ctx)


# GitHub prints an unevaluated name expression when a job is skipped.
for job, expected in ((linux, "ci (ubuntu-latest)"), (macos, "ci (macos-latest)")):
    if f"    name: {expected}" not in job:
        sys.exit(f"missing fixed check name {expected}")

pr = "pull_request"
ordinary = event_context(pr, "opened")
manual = "workflow_dispatch"
# Event, expected scope job, Linux, Mac.
cases = [
    (ordinary, True, True, False),
    (event_context(pr, "synchronize"), True, True, False),
    (event_context(pr, "reopened"), True, True, False),
    (event_context(pr, "opened", scope="failure"), True, True, False),
    (event_context(pr, "opened", opted_in=True), True, True, True),
    (event_context(pr, "synchronize", opted_in=True), True, True, True),
    (event_context(pr, "reopened", opted_in=True), True, True, True),
    (event_context(pr, "closed", opted_in=True), False, False, False),
    (event_context(pr, "opened", opted_in=True, docs=True), True, True, False),
    (event_context(pr, "opened", opted_in=True, docs=True, scope="failure"), True, True, True),
    (event_context(pr, "opened", opted_in=True, cancelled=True), False, False, False),
    (event_context("push"), True, True, False),
    (event_context("push", ref="refs/heads/main"), False, True, False),
    (event_context(manual, scope="skipped"), False, True, True),
]
for ctx, scope_job, ubuntu, mac in cases:
    actual = tuple(selected(job, ctx) for job in (changes, linux, macos))
    if actual != (scope_job, ubuntu, mac):
        sys.exit(f"unexpected CI jobs {actual}: {ctx}")

if render(group, ordinary) != render(group, event_context(pr, "synchronize", run=102)):
    sys.exit("new commits must still supersede old PR runs")
if not expression(gate_expression(cancel), ordinary):
    sys.exit("PR checks must cancel superseded runs")
for event in ("push", manual):
    if render(group, event_context(event)) == render(group, event_context(event, run=102)):
        sys.exit(f"{event} runs must stay independent")
releasing = open(os.path.join(sys.argv[3], "RELEASING.md"), encoding="utf-8").read()
for needle in ("mac-ci", "gh workflow run ci.yml --ref", "scripts/verify-release-ci.sh", "git push origin --delete"):
    if needle not in releasing:
        sys.exit(f"RELEASING.md does not document {needle!r}")
print(f"CI selection: {len(cases)} events, check names, concurrency and release instructions passed")


GIT_ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_") and k != "FORMATION_DOC_BASE"}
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


scratch_root = sys.argv[2]


# Document date base: both linux (docs-only and full) and macos must fetch full history
# and export FORMATION_DOC_BASE from the PR base or preceding push commit before running
# the gate commands (STD-09 R29).
DOC_BASE_STEP = "Set document date base"
DOC_BASE_EXPR = "${{ github.event.pull_request.base.sha || github.event.before }}"
DOC_BASE_FORCED_EXPR = "${{ github.event_name == 'push' && github.event.forced == true }}"


def step_index(steps, predicate):
    return next((i for i, step in enumerate(steps) if predicate(step)), None)


def is_checkout(step):
    return any(v.startswith("actions/checkout@") for _, _, v in step_fields(step, "uses"))


def is_doc_base(step):
    return any(v == DOC_BASE_STEP for _, _, v in step_fields(step, "name"))


def runs_cmd(step, needle):
    return any(
        not cmd.startswith("#") and needle in cmd
        for cmd in step_commands(step)
    )


def step_env_value(step, key):
    for i, column, _ in step_fields(step, "env"):
        for line in step[i + 1:]:
            if line.strip() and indent(line) <= column:
                break
            m = re.match(rf"\s+{re.escape(key)}:\s*(.*)$", line)
            if m:
                return m.group(1).strip()
    return None


def doc_base_run_script(step):
    for i, column, value in step_fields(step, "run"):
        if value[:1] in ("|", ">"):
            body = []
            for line in step[i + 1:]:
                if line.strip() and indent(line) <= column:
                    break
                body.append(line)
            width = min(indent(line) for line in body if line.strip())
            return "\n".join(line[width:] for line in body) + "\n"
        return value + "\n"
    return None


def doc_base_failures(job_name, block, gate_needles):
    steps = steps_of(block)
    failures = []
    co = step_index(steps, is_checkout)
    if co is None:
        return [f"{job_name}: missing actions/checkout step"]
    if not any("fetch-depth: 0" in line for line in steps[co]):
        failures.append(f"{job_name}: actions/checkout must set fetch-depth: 0")
    db = step_index(steps, is_doc_base)
    if db is None:
        return failures + [f"{job_name}: missing {DOC_BASE_STEP!r} step"]
    if db <= co:
        failures.append(f"{job_name}: {DOC_BASE_STEP!r} must run after checkout")
    if step_env_value(steps[db], "EVENT_BASE") != DOC_BASE_EXPR:
        failures.append(f"{job_name}: {DOC_BASE_STEP!r} must read EVENT_BASE from {DOC_BASE_EXPR}")
    if step_env_value(steps[db], "PR_HEAD") != "${{ github.event.pull_request.head.sha }}":
        failures.append(f"{job_name}: {DOC_BASE_STEP!r} must identify the pull request head")
    if step_env_value(steps[db], "FORCED") != DOC_BASE_FORCED_EXPR:
        failures.append(f"{job_name}: {DOC_BASE_STEP!r} must identify forced pushes with {DOC_BASE_FORCED_EXPR}")
    if any(step_fields(steps[db], "if")):
        failures.append(f"{job_name}: {DOC_BASE_STEP!r} must run unconditionally")
    for needle in gate_needles:
        gi = step_index(steps, lambda s, n=needle: runs_cmd(s, n))
        if gi is None:
            failures.append(f"{job_name}: missing gate running {needle!r}")
        elif db >= gi:
            failures.append(f"{job_name}: {DOC_BASE_STEP!r} must run before {needle!r}")
    return failures


date_failures = []
date_failures += doc_base_failures("linux", linux, ("make docs-check", "bash .github/test-cost.sh"))
date_failures += doc_base_failures("macos", macos, ("bash .github/test-cost.sh",))

linux_script = doc_base_run_script(steps_of(linux)[step_index(steps_of(linux), is_doc_base)])
macos_script = doc_base_run_script(steps_of(macos)[step_index(steps_of(macos), is_doc_base)])
if linux_script is None or linux_script != macos_script:
    date_failures.append("linux and macos must share the same document date base script")

if not date_failures:
    forced_expr = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", DOC_BASE_FORCED_EXPR).group(1)
    quoted_forced_expr = "github.event_name == 'push' && github.event.forced == 'true'"

    def eval_forced_expr(expr, event_name, forced):
        ctx = {"status": {}, "context": {"github.event_name": event_name, "github.event.forced": forced}}
        return "true" if evaluate(expr, ctx) else "false"

    def eval_forced(event_name, forced):
        return eval_forced_expr(forced_expr, event_name, forced)

    # Negative control: GitHub evaluates JSON Boolean true == 'true' as false (1 == NaN).
    if eval_forced_expr(quoted_forced_expr, "push", True) != "false":
        date_failures.append("quoted comparison control failed: true == 'true' must evaluate to false")
    if eval_forced_expr("false == 'false'", "push", False) != "false":
        date_failures.append("quoted comparison control failed: false == 'false' must evaluate to false")
    for event_name, forced, want in (
        ("push", True, "true"),
        ("push", False, "false"),
        ("push", None, "false"),
        ("push", "true", "false"),
        ("pull_request", True, "false"),
        ("pull_request", None, "false"),
        ("workflow_dispatch", None, "false"),
    ):
        got = eval_forced(event_name, forced)
        if got != want:
            date_failures.append(f"FORCED expression for ({event_name!r}, {forced!r}): expected {want!r}, got {got!r}")
    for label, left, right, want in (
        ("bool true vs string '1'", True, "1", True),
        ("bool false vs string ''", False, "", True),
        ("null vs bool true", None, True, False),
        ("null vs bool false", None, False, True),
        ("null vs string 'true'", None, "true", False),
        ("null vs empty string", None, "", True),
        ("string case-insensitive", "Push", "push", True),
    ):
        got = values_equal(left, right)
        if got != want:
            date_failures.append(f"equality rule {label}: expected {want!r}, got {got!r}")

    os.makedirs(scratch_root, exist_ok=True)
    db_scratch = tempfile.mkdtemp(prefix="ci-doc-base-", dir=scratch_root)
    try:
        origin = os.path.join(db_scratch, "origin.git")
        work = os.path.join(db_scratch, "work")
        os.makedirs(work)
        git(db_scratch, "init", "-q", "--bare", "-b", "agent-main", origin)
        git(work, "init", "-q", "-b", "agent-main")
        os.makedirs(os.path.join(work, "scripts"))
        for name in ("check-doc-frontmatter.py", "doc_field.py"):
            shutil.copyfile(os.path.join(sys.argv[3], "scripts", name), os.path.join(work, "scripts", name))
        write(work, "docs/guide.md", "---\ncreated_date: 2020-01-01\nupdated_date: 2020-02-02\n---\noriginal\n")
        header = "---\ncreated_date: 2020-01-01\nupdated_date: 2020-02-02\n---\n"
        write(work, "docs/upstream.md", header + "original\n")
        commit_all(work, "base")
        base_sha = git(work, "rev-parse", "HEAD").strip()
        git(work, "remote", "add", "origin", f"file://{origin}")
        git(work, "push", "-q", "origin", "agent-main")
        write(work, "docs/guide.md", "---\ncreated_date: 2020-01-01\nupdated_date: 2020-02-02\n---\nstale edit\n")
        commit_all(work, "stale")
        head_sha = git(work, "rev-parse", "HEAD").strip()
        git(work, "push", "-q", "origin", "agent-main:refs/heads/topic")

        def run_base_step(event_base, cwd=work, pr_head="", forced=""):
            gh_env = os.path.join(db_scratch, f"gh-env-{abs(hash(event_base))}")
            if os.path.exists(gh_env):
                os.remove(gh_env)
            open(gh_env, "w", encoding="utf-8").close()
            done = subprocess.run(
                ["bash", "-euo", "pipefail", "-c", linux_script],
                cwd=cwd,
                env={**GIT_ENV, "EVENT_BASE": event_base, "PR_HEAD": pr_head, "FORCED": forced, "GITHUB_ENV": gh_env},
                capture_output=True, text=True,
            )
            if done.returncode != 0:
                date_failures.append(f"base step failed for {event_base!r}: {done.stderr.strip()}")
                return {}
            pairs = {}
            with open(gh_env, encoding="utf-8") as f:
                for line in f.read().splitlines():
                    if "=" in line:
                        k, v = line.split("=", 1)
                        pairs[k] = v
            return pairs

        def run_checker(cwd, extra_env):
            return subprocess.run(
                [sys.executable, "-B", "scripts/check-doc-frontmatter.py"],
                cwd=cwd, env={**GIT_ENV, **extra_env}, capture_output=True, text=True,
            )

        # No-base events must not export an empty/zero FORMATION_DOC_BASE.
        for label, event_base in (
            ("new-branch push", "0" * 40),
            ("workflow_dispatch", ""),
            ("invalid sha", "not-a-sha"),
        ):
            exported = run_base_step(event_base)
            if "FORMATION_DOC_BASE" in exported:
                date_failures.append(f"{label} unexpectedly exported {exported!r}")

        # Full PR checkout rejects stale body edit using the extracted step's env.
        pr_env = run_base_step(base_sha, work, head_sha)
        if pr_env.get("FORMATION_DOC_BASE") != base_sha:
            date_failures.append(f"PR base step did not export {base_sha}, got {pr_env!r}")
        # Even if FORCED is set, a pull request still exports its base.
        pr_forced_env = run_base_step(base_sha, work, head_sha, forced="true")
        if pr_forced_env.get("FORMATION_DOC_BASE") != base_sha:
            date_failures.append(f"PR base step with forced=true did not export {base_sha}, got {pr_forced_env!r}")
        full_pr = os.path.join(db_scratch, "full-pr")
        git(db_scratch, "clone", "-q", f"file://{origin}", full_pr)
        git(full_pr, "fetch", "-q", "origin", "topic")
        git(full_pr, "checkout", "-q", "--detach", head_sha)
        pr_check = run_checker(full_pr, pr_env)
        if pr_check.returncode != 1 or "body changed" not in pr_check.stderr:
            date_failures.append(f"full PR check did not refuse stale edit: rc={pr_check.returncode} out={pr_check.stdout!r} err={pr_check.stderr!r}")

        # A merge ref may include a base-branch edit newer than the event base.
        # Reject only the topic's stale edit. A push of the same tree still checks both.
        git(full_pr, "checkout", "-q", "--detach", base_sha)
        write(full_pr, "docs/upstream.md", header + "already landed\n")
        commit_all(full_pr, "advance base")
        parent = git(full_pr, "rev-parse", "HEAD").strip()
        git(full_pr, "merge", "-q", "--no-edit", "--no-ff", head_sha)
        merged_env = run_base_step(base_sha, full_pr, head_sha)
        merged = run_checker(full_pr, merged_env)
        if (merged_env.get("FORMATION_DOC_BASE") != parent or merged.returncode != 1
                or "docs/guide.md: body changed" not in merged.stderr or "upstream.md" in merged.stderr):
            date_failures.append(f"PR merge compared the wrong edits: {merged_env!r} {merged.stderr!r}")
        pushed = run_checker(full_pr, run_base_step(base_sha, full_pr))
        if pushed.returncode != 1 or "docs/upstream.md: body changed" not in pushed.stderr:
            date_failures.append(f"push of merge ignored preceding push: {pushed.stderr!r}")

        # Full push checkout where origin/agent-main == HEAD still rejects against preceding push commit.
        git(work, "push", "-q", "origin", f"{head_sha}:refs/heads/agent-main")
        full_push = os.path.join(db_scratch, "full-push")
        git(db_scratch, "clone", "-q", f"file://{origin}", full_push)
        git(full_push, "checkout", "-q", "--detach", head_sha)
        push_without_base = run_checker(full_push, {})
        if push_without_base.returncode != 0:
            date_failures.append(f"expected push control without FORMATION_DOC_BASE to miss edit, got rc={push_without_base.returncode}")
        push_env = run_base_step(base_sha, full_push, forced=eval_forced("push", False))
        if push_env.get("FORMATION_DOC_BASE") != base_sha:
            date_failures.append(f"normal push base step did not export {base_sha}, got {push_env!r}")
        push_check = run_checker(full_push, push_env)
        if push_check.returncode != 1 or "body changed" not in push_check.stderr:
            date_failures.append(f"full push check did not refuse stale edit: rc={push_check.returncode} out={push_check.stdout!r} err={push_check.stderr!r}")

        # Forced push where `before` is still reachable via another ref (rewind/rebase):
        # exporting `before` would diff backwards from the dropped commit; skipping avoids it.
        git(work, "push", "-q", "--force", "origin", f"{base_sha}:refs/heads/agent-main")
        forced_rewind = os.path.join(db_scratch, "forced-rewind")
        git(db_scratch, "clone", "-q", f"file://{origin}", forced_rewind)
        git(forced_rewind, "checkout", "-q", "--detach", base_sha)
        rewind_unforced_env = run_base_step(head_sha, forced_rewind, forced=eval_forced("push", False))
        rewind_unforced = run_checker(forced_rewind, rewind_unforced_env)
        if rewind_unforced.returncode != 1 or "body changed" not in rewind_unforced.stderr:
            date_failures.append(f"expected unforced rewind control to reject dropped edit, got rc={rewind_unforced.returncode} err={rewind_unforced.stderr!r}")
        rewind_env = run_base_step(head_sha, forced_rewind, forced=eval_forced("push", True))
        if "FORMATION_DOC_BASE" in rewind_env:
            date_failures.append(f"forced push rewind unexpectedly exported {rewind_env!r}")
        rewind_check = run_checker(forced_rewind, rewind_env)
        if rewind_check.returncode != 0:
            date_failures.append(f"forced push rewind check failed: rc={rewind_check.returncode} out={rewind_check.stdout!r} err={rewind_check.stderr!r}")

        # Forced push where `before` was overwritten and is unreachable in the clone:
        # exporting `before` would crash git rev-parse; skipping lets the valid tip pass.
        git(work, "checkout", "-q", "--detach", base_sha)
        write(work, "docs/guide.md", "---\ncreated_date: 2020-01-01\nupdated_date: 2020-02-02\n---\noverwritten\n")
        commit_all(work, "overwritten")
        overwritten_sha = git(work, "rev-parse", "HEAD").strip()
        git(work, "push", "-q", "--force", "origin", f"{overwritten_sha}:refs/heads/agent-main")
        git(work, "push", "-q", "--force", "origin", f"{base_sha}:refs/heads/agent-main")
        forced_rewrite = os.path.join(db_scratch, "forced-rewrite")
        git(db_scratch, "clone", "-q", f"file://{origin}", forced_rewrite)
        git(forced_rewrite, "checkout", "-q", "--detach", base_sha)
        has_overwritten = subprocess.run(
            ["git", "rev-parse", "--verify", "--quiet", f"{overwritten_sha}^{{commit}}"],
            cwd=forced_rewrite, env=GIT_ENV, capture_output=True, text=True,
        )
        if has_overwritten.returncode == 0:
            date_failures.append("forced-rewrite fixture unexpectedly contains overwritten commit")
        rewrite_unforced_env = run_base_step(overwritten_sha, forced_rewrite, forced=eval_forced("push", False))
        rewrite_unforced = run_checker(forced_rewrite, rewrite_unforced_env)
        if rewrite_unforced.returncode == 0 or "Needed a single revision" not in rewrite_unforced.stderr:
            date_failures.append(f"expected unforced rewrite control to fail missing revision, got rc={rewrite_unforced.returncode} out={rewrite_unforced.stdout!r} err={rewrite_unforced.stderr!r}")
        rewrite_env = run_base_step(overwritten_sha, forced_rewrite, forced=eval_forced("push", True))
        if "FORMATION_DOC_BASE" in rewrite_env:
            date_failures.append(f"forced push rewrite unexpectedly exported {rewrite_env!r}")
        rewrite_check = run_checker(forced_rewrite, rewrite_env)
        if rewrite_check.returncode != 0:
            date_failures.append(f"forced push rewrite check failed: rc={rewrite_check.returncode} out={rewrite_check.stdout!r} err={rewrite_check.stderr!r}")

        # Shallow detached candidate: without base exits 0 ("no comparison base");
        # with the extracted step's FORMATION_DOC_BASE it fails instead of passing silently.
        shallow = os.path.join(db_scratch, "shallow")
        os.makedirs(shallow)
        git(shallow, "init", "-q")
        git(shallow, "remote", "add", "origin", f"file://{origin}")
        git(shallow, "fetch", "-q", "--no-tags", "--depth=1", "origin", head_sha)
        git(shallow, "checkout", "-q", "--detach", "FETCH_HEAD")
        shallow_no_base = run_checker(shallow, {})
        if shallow_no_base.returncode != 0 or "no comparison base" not in shallow_no_base.stdout:
            date_failures.append(f"expected shallow control without base to report no comparison base, got rc={shallow_no_base.returncode} out={shallow_no_base.stdout!r}")
        shallow_with_base = run_checker(shallow, pr_env)
        if shallow_with_base.returncode == 0:
            date_failures.append(f"shallow check with event base silently exited 0: {shallow_with_base.stdout!r}")
        shallow_with_push = run_checker(shallow, push_env)
        if shallow_with_push.returncode == 0:
            date_failures.append(f"shallow check with normal push base silently exited 0: {shallow_with_push.stdout!r}")
    finally:
        shutil.rmtree(db_scratch, ignore_errors=True)

if date_failures:
    for failure in date_failures:
        print(f"FAIL {failure}", file=sys.stderr)
    sys.exit(1)
print("ci document date base: linux (docs-only and full) and macos verified")
PY
