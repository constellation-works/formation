#!/usr/bin/env bash
# Offline verification of Formation's release workflow, publication retry safety,
# and post-release main promotion checks (STD-16 R1-R10). Makes no network calls
# and performs no live GitHub Release, tag, npm or main mutations.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
workflow="${1:-$root/.github/workflows/release.yml}"

python3 -I - "$workflow" "$root" <<'PY'
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile

workflow_path = sys.argv[1]
repo_root = sys.argv[2]
workflow_text = open(workflow_path, encoding="utf-8").read()

EXPECTED_TARGETS = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
]


def top_section(text, name):
    lines = text.splitlines()
    start = next((i for i, l in enumerate(lines) if l == f"{name}:"), None)
    if start is None:
        sys.exit(f"workflow has no top-level {name}: section")
    out = []
    for line in lines[start + 1:]:
        if line and not line[0].isspace() and not line.startswith("#"):
            break
        out.append(line)
    return out


def job_block(text, job):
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


def job_steps(block, job_name):
    steps_index = next((i for i, line in enumerate(block) if line == "    steps:"), None)
    if steps_index is None:
        sys.exit(f"{job_name} job has no steps:")
    steps = []
    for line in block[steps_index + 1:]:
        if re.match(r"    \S", line):
            break
        if re.match(r"      - ", line):
            steps.append([line])
        elif steps:
            steps[-1].append(line)
    return steps


def job_condition(block, job_name):
    for line in block:
        m = re.match(r"    if:\s*(.*)$", line)
        if m:
            value = m.group(1).strip()
            m2 = re.fullmatch(r"\$\{\{\s*(.*?)\s*\}\}", value)
            return m2.group(1) if m2 else value
    sys.exit(f"{job_name} job has no if: condition")


def eval_simple_and_eq(expr, ctx):
    parts = [p.strip() for p in expr.split("&&")]
    for part in parts:
        m = re.fullmatch(r"([A-Za-z_][\w.-]*)\s*==\s*'([^']*)'", part)
        if not m:
            sys.exit(f"unexpected publish condition term: {part!r}")
        key, expected = m.group(1), m.group(2)
        if ctx.get(key) != expected:
            return False
    return True


# ---------------------------------------------------------------------------
# 1. Workflow triggers, targets, permissions, and publish guard (STD-16 R2-R6)
# ---------------------------------------------------------------------------
on_block = "\n".join(top_section(workflow_text, "on"))
if re.search(r"^\s+branches:", on_block, re.M):
    sys.exit("release.yml must never trigger push on branches (including main)")
if not re.search(r"^\s+tags:\s*\n\s+-\s+'v\*'", on_block, re.M):
    sys.exit("release.yml must trigger push on v* tags")

# Pull requests build release binaries only for release-pipeline changes. The
# filter must list exactly these paths, so ordinary code, manifest and changelog
# PRs never start the release matrix (ci.yml covers them).
RELEASE_PR_PATHS = {
    ".github/workflows/release.yml",
    "install.sh",
    "release-signing.pub",
    "scripts/test-install.sh",
    "scripts/publish-release.sh",
    "scripts/check-promotion.sh",
    "scripts/test-release.sh",
}
ORDINARY_PR_FILES = [
    "Cargo.toml",
    "Cargo.lock",
    "CHANGELOG.md",
    "crates/formation/src/main.rs",
    "crates/formation-core/src/app/roster/mod.rs",
]


def path_filter_matches(pattern, path):
    # GitHub path filters: ** crosses directories, * and ? do not.
    regex = ""
    i = 0
    while i < len(pattern):
        if pattern.startswith("**", i):
            regex += ".*"
            i += 2
        elif pattern[i] == "*":
            regex += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            regex += "[^/]"
            i += 1
        else:
            regex += re.escape(pattern[i])
            i += 1
    return re.fullmatch(regex, path) is not None


def parse_yaml_scalar(token):
    # Read one YAML scalar the way the workflow's paths filter writes them:
    # single-quoted, double-quoted, or plain, each with an optional comment.
    text = token.strip()
    if not text or text.startswith("#"):
        return None
    if text.startswith("'"):
        out = []
        i = 1
        while i < len(text):
            char = text[i]
            if char == "'":
                if i + 1 < len(text) and text[i + 1] == "'":
                    out.append("'")
                    i += 2
                    continue
                rest = text[i + 1:].strip()
                if rest and not rest.startswith("#"):
                    sys.exit(f"unexpected content after single-quoted path: {token!r}")
                return "".join(out)
            out.append(char)
            i += 1
        sys.exit(f"unterminated single-quoted path: {token!r}")
    if text.startswith('"'):
        simple_escapes = {
            "0": "\0", "a": "\a", "b": "\b", "t": "\t", "n": "\n",
            "v": "\v", "f": "\f", "r": "\r", "e": "\x1b",
            '"': '"', "\\": "\\", "/": "/", " ": " ",
            "N": "\x85", "_": "\xa0", "L": "\u2028", "P": "\u2029",
        }
        out = []
        i = 1
        while i < len(text):
            char = text[i]
            if char == "\\":
                nxt = text[i + 1] if i + 1 < len(text) else ""
                if nxt in simple_escapes:
                    out.append(simple_escapes[nxt])
                    i += 2
                    continue
                hex_digits = {"x": 2, "u": 4, "U": 8}.get(nxt)
                if hex_digits is not None:
                    digits = text[i + 2:i + 2 + hex_digits]
                    if len(digits) != hex_digits or not re.fullmatch(r"[0-9A-Fa-f]+", digits):
                        sys.exit(f"bad escape in double-quoted path: {token!r}")
                    out.append(chr(int(digits, 16)))
                    i += 2 + hex_digits
                    continue
                sys.exit(f"bad escape in double-quoted path: {token!r}")
            if char == '"':
                rest = text[i + 1:].strip()
                if rest and not rest.startswith("#"):
                    sys.exit(f"unexpected content after double-quoted path: {token!r}")
                return "".join(out)
            out.append(char)
            i += 1
        sys.exit(f"unterminated double-quoted path: {token!r}")
    comment = re.search(r"\s+#", text)
    if comment is not None:
        text = text[:comment.start()].rstrip()
    return text


def extract_pr_paths(pr_lines):
    paths = []
    for line in pr_lines:
        item = re.match(r"^\s*-\s+(.*)$", line)
        if item is None:
            continue
        scalar = parse_yaml_scalar(item.group(1))
        if scalar is None:
            continue
        paths.append(scalar)
    return paths


def pr_paths_error(pr_paths):
    if len(pr_paths) != len(RELEASE_PR_PATHS) or set(pr_paths) != RELEASE_PR_PATHS:
        return f"on.pull_request.paths must list exactly the release-pipeline files, got {pr_paths}"
    for path in ORDINARY_PR_FILES:
        if any(path_filter_matches(p, path) for p in pr_paths):
            return f"release.yml must not trigger on pull_request for ordinary change {path}"
    for path in sorted(RELEASE_PR_PATHS):
        if not any(path_filter_matches(p, path) for p in pr_paths):
            return f"on.pull_request.paths does not match release-pipeline file {path}"
    return None


def pr_lines_for(items):
    return ["    paths:"] + [f"      - {item}" for item in items]


on_lines = on_block.splitlines()
pr_start = next((i for i, l in enumerate(on_lines) if l == "  pull_request:"), None)
if pr_start is None:
    sys.exit("release.yml must declare on.pull_request with a paths filter")
pr_lines = []
for line in on_lines[pr_start + 1:]:
    if re.match(r"  \S", line):
        break
    pr_lines.append(line)
pr_paths = extract_pr_paths(pr_lines)
pr_error = pr_paths_error(pr_paths)
if pr_error is not None:
    sys.exit(pr_error)
print(f"release pull_request paths: {len(RELEASE_PR_PATHS)} release files, {len(ORDINARY_PR_FILES)} ordinary files excluded")

# The filter above once read only single-quoted list items, so a valid YAML
# entry such as - "Cargo.toml" widened the workflow without failing the
# guard. These regression cases keep the guard quoting-aware.
quoted = sorted(f"'{p}'" for p in RELEASE_PR_PATHS)
double_quoted = sorted(f'"{p}"' for p in RELEASE_PR_PATHS)
plain = sorted(RELEASE_PR_PATHS)
mixed = [f"'{p}'" if i % 3 == 0 else (f'"{p}"' if i % 3 == 1 else p) for i, p in enumerate(sorted(RELEASE_PR_PATHS))]
for label, items in (("single-quoted", quoted), ("double-quoted", double_quoted), ("plain", plain), ("mixed", mixed)):
    error = pr_paths_error(extract_pr_paths(pr_lines_for(items)))
    if error is not None:
        sys.exit(f"release paths regression ({label}) wrongly rejected: {error}")
for label, extra in (("double-quoted", '"Cargo.toml"'), ("plain", "Cargo.toml"), ("single-quoted", "'Cargo.toml'")):
    error = pr_paths_error(extract_pr_paths(pr_lines_for(quoted + [extra])))
    if error is None:
        sys.exit(f"release paths regression ({label} extra path) wrongly accepted")
    if "Cargo.toml" not in error:
        sys.exit(f"release paths regression ({label} extra path) reported the wrong error: {error}")
try:
    import yaml as _yaml

    for label, items in (("double-quoted", double_quoted), ("plain", plain), ("mixed", mixed)):
        loaded = _yaml.safe_load("\n".join(pr_lines_for(items)))["paths"]
        if loaded != extract_pr_paths(pr_lines_for(items)):
            sys.exit(f"release paths regression ({label}) disagrees with YAML parsing")
    loaded = _yaml.safe_load("\n".join(pr_lines_for(quoted + ['"Cargo.toml"'])))["paths"]
    if len(loaded) != len(RELEASE_PR_PATHS) + 1 or "Cargo.toml" not in loaded:
        sys.exit("release paths regression (YAML fixture) did not read the extra path")
except ImportError:
    pass
print("release pull_request paths quoting: 4 accepted variants, 3 rejected extras")

perms_block = "\n".join(top_section(workflow_text, "permissions"))
if not re.search(r"^\s+contents:\s*read\b", perms_block, re.M):
    sys.exit("release.yml top-level permissions must stay contents: read")

build_block = "\n".join(job_block(workflow_text, "build"))
for target in EXPECTED_TARGETS:
    if f"target: {target}" not in build_block:
        sys.exit(f"build job missing required target {target}")
if "scripts/test-install.sh" not in build_block:
    sys.exit("build job must run offline installer smoke test scripts/test-install.sh")
if 'if [[ "v${version#formation }" != "$GITHUB_REF_NAME" ]]; then' not in build_block:
    sys.exit("build job must verify packaged binary version matches pushed tag")

if re.search(r"^  draft:", workflow_text, re.M):
    sys.exit("release.yml must not keep a manual draft-only job (STD-16 R6)")

publish_lines = job_block(workflow_text, "publish")
publish_block = "\n".join(publish_lines)
if not any(re.fullmatch(r"\s*needs:\s*build\s*", l) for l in publish_lines):
    sys.exit("publish job must require needs: build")
if "scripts/publish-release.sh" not in publish_block:
    sys.exit("publish job must invoke scripts/publish-release.sh")
if not re.search(r"^\s+contents:\s*write\b", publish_block, re.M):
    sys.exit("publish job must request contents: write")

publish_steps = job_steps(publish_lines, "publish")
checkout_steps = [step for step in publish_steps if re.match(r"      - uses: actions/checkout@", step[0])]
if len(checkout_steps) != 1:
    sys.exit(f"publish job must have exactly one checkout step, found {len(checkout_steps)}")
if not any(re.fullmatch(r"\s+persist-credentials:\s*false\s*", line) for line in checkout_steps[0]):
    sys.exit("publish checkout must set persist-credentials: false")

publish_cond = job_condition(publish_lines, "publish")
trigger_cases = [
    ({"github.ref_type": "tag", "github.event_name": "push", "github.repository": "constellation-works/formation"}, True, "authorized v* tag push"),
    ({"github.ref_type": "branch", "github.event_name": "push", "github.repository": "constellation-works/formation"}, False, "branch push (main or agent-main)"),
    ({"github.ref_type": "branch", "github.event_name": "pull_request", "github.repository": "constellation-works/formation"}, False, "pull request"),
    ({"github.ref_type": "tag", "github.event_name": "pull_request", "github.repository": "constellation-works/formation"}, False, "pull request even with tag ref_type"),
    ({"github.ref_type": "branch", "github.event_name": "workflow_dispatch", "github.repository": "constellation-works/formation"}, False, "manual workflow_dispatch on branch"),
    ({"github.ref_type": "tag", "github.event_name": "workflow_dispatch", "github.repository": "constellation-works/formation"}, False, "manual workflow_dispatch on tag"),
    ({"github.ref_type": "tag", "github.event_name": "push", "github.repository": "fork-owner/formation"}, False, "tag push on a fork"),
]
for ctx, expected, label in trigger_cases:
    actual = eval_simple_and_eq(publish_cond, ctx)
    if actual != expected:
        sys.exit(f"publish condition mismatch for {label}: expected {expected}, got {actual}")

smoke_lines = job_block(workflow_text, "smoke-published")
if not any(re.fullmatch(r"\s*needs:\s*publish\s*", l) for l in smoke_lines):
    sys.exit("smoke-published job must require needs: publish")
smoke_cond = job_condition(smoke_lines, "smoke-published")
for ctx, expected, label in trigger_cases:
    if eval_simple_and_eq(smoke_cond, ctx) != expected:
        sys.exit(f"smoke-published condition mismatch for {label}")

publish_job = "\n".join(job_block(workflow_text, "publish"))
publish_release_steps = [step for step in publish_steps if any("Verify and publish GitHub release" in line for line in step)]
if len(publish_release_steps) != 1:
    sys.exit(f"publish job must have exactly one GitHub release step, found {len(publish_release_steps)}")
if not any(re.fullmatch(r"\s+GH_TOKEN:\s*\$\{\{\s*github\.token\s*\}\}\s*", line) for line in publish_release_steps[0]):
    sys.exit("GitHub release step must expose its explicit GH_TOKEN")
if any(
    re.search(r"^\s+GH_TOKEN:", line)
    for step in publish_steps
    if step is not publish_release_steps[0]
    for line in step
):
    sys.exit("GH_TOKEN must remain scoped to the GitHub release step")
secret = "${{ secrets.FORMATION_RELEASE_SIGNING_KEY_PEM }}"
assert publish_job.count(secret) == 1
if workflow_text.count(secret) != 1:
    sys.exit("only the publish job may read the signing secret")
if not any(re.fullmatch(r"\s*environment:\s*release\s*", line) for line in publish_lines):
    sys.exit("publish job must run in the release environment")
for job in ("build", "publish", "smoke-published"):
    for step in job_steps(job_block(workflow_text, job), job):
        if re.match(r"      - uses: actions/checkout@", step[0]) and not any(
            re.fullmatch(r"\s+persist-credentials:\s*false\s*", line) for line in step
        ):
            sys.exit(f"{job} checkout must set persist-credentials: false")
with open(os.path.join(repo_root, ".github", "workflows", "ci.yml"), encoding="utf-8") as ci_file:
    ci_steps = re.split(r"^      - ", ci_file.read(), flags=re.M)[1:]
ci_checkouts = [step for step in ci_steps if "uses: actions/checkout@" in step]
if not ci_checkouts or any(
    not re.search(r"^[^#\n]*\bpersist-credentials:\s*false\b", step, re.M) for step in ci_checkouts
):
    sys.exit("every ci.yml checkout must set persist-credentials: false")
assert (
    publish_job.index(secret)
    < publish_job.index("scripts/publish-release.sh --sign ")
    < publish_job.index("scripts/publish-release.sh \"$GITHUB_REF_NAME\"")
)
with open(os.path.join(repo_root, "release-signing.pub"), encoding="utf-8") as key_file:
    trusted_key = key_file.read()
for path in ("install.sh", "npm/scripts/install-binary.js"):
    with open(os.path.join(repo_root, path), encoding="utf-8") as consumer:
        keys = re.findall(r"-----BEGIN PUBLIC KEY-----\n.*?-----END PUBLIC KEY-----\n", consumer.read(), re.S)
    assert keys == [trusted_key], f"{path} must pin release-signing.pub"

print(f"release workflow triggers & guards: {len(trigger_cases)} cases passed")

# ---------------------------------------------------------------------------
# 2. publish-release.sh offline verification with fake gh CLI (STD-16 R4-R7)
# ---------------------------------------------------------------------------
scratch_root = os.path.join(repo_root, ".orbit", "tmp")
os.makedirs(scratch_root, exist_ok=True)
scratch = tempfile.mkdtemp(prefix="release-test-", dir=scratch_root)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def write_file(path, content, binary=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    mode = "wb" if binary else "w"
    with open(path, mode, encoding=None if binary else "utf-8") as fh:
        fh.write(content)


def make_candidate(base_dir, version="0.5.0", seed="v1"):
    dist = os.path.join(base_dir, "dist")
    os.makedirs(dist, exist_ok=True)
    installer = os.path.join(base_dir, "install.sh")
    write_file(installer, f"#!/bin/sh\necho installer {version} {seed}\n")
    for target in EXPECTED_TARGETS:
        payload = f"binary:{target}:{version}:{seed}\n".encode("utf-8")
        bin_path = os.path.join(dist, f"formation-{target}")
        write_file(bin_path, payload, binary=True)
        write_file(f"{bin_path}.sha256", sha256_bytes(payload) + "\n")
    changelog = os.path.join(base_dir, "CHANGELOG.md")
    write_file(
        changelog,
        "# Changelog\n\n"
        "## Unreleased\n\n"
        f"## {version} - 2026-12-12\n\n"
        "### Added\n\n"
        f"- Automated release for {version}.\n\n"
        "## 0.4.0 - 2026-12-12\n\n"
        "- Older notes.\n",
    )
    return dist, changelog, installer


FAKE_GH = r"""#!/usr/bin/env python3
import json
import os
import shutil
import sys

state_dir = os.environ["FAKE_GH_STATE"]
log_path = os.path.join(state_dir, "calls.log")
os.makedirs(state_dir, exist_ok=True)
with open(log_path, "a", encoding="utf-8") as fh:
    fh.write(json.dumps(sys.argv[1:]) + "\n")

args = sys.argv[1:]
if len(args) < 3 or args[0] != "release":
    sys.exit(f"unexpected gh invocation: {args}")

sub = args[1]
tag = args[2]
rel_dir = os.path.join(state_dir, "releases", tag)
meta_path = os.path.join(rel_dir, "meta.json")
assets_dir = os.path.join(rel_dir, "assets")


def fail_not_found():
    print("release not found", file=sys.stderr)
    sys.exit(1)


if sub == "view":
    if not os.path.exists(meta_path):
        fail_not_found()
    meta = json.load(open(meta_path, encoding="utf-8"))
    print(json.dumps({"isDraft": meta["isDraft"], "assets": [{"name": n} for n in sorted(meta["assets"])]}))
    sys.exit(0)

if sub == "download":
    if not os.path.exists(meta_path):
        fail_not_found()
    out_dir = "."
    i = 3
    while i < len(args):
        if args[i] == "--dir":
            out_dir = args[i + 1]
            i += 2
        elif args[i] == "--repo":
            i += 2
        else:
            i += 1
    os.makedirs(out_dir, exist_ok=True)
    for name in os.listdir(assets_dir):
        shutil.copy2(os.path.join(assets_dir, name), os.path.join(out_dir, name))
    sys.exit(0)

if sub == "create":
    if os.path.exists(meta_path):
        print("release already exists", file=sys.stderr)
        sys.exit(1)
    is_draft = False
    is_prerelease = False
    title = ""
    notes = ""
    verify_tag = False
    files = []
    i = 3
    while i < len(args):
        a = args[i]
        if a == "--draft":
            is_draft = True
            i += 1
        elif a == "--prerelease":
            is_prerelease = True
            i += 1
        elif a == "--verify-tag":
            verify_tag = True
            i += 1
        elif a in ("--repo", "--title", "--notes-file"):
            val = args[i + 1]
            if a == "--title":
                title = val
            elif a == "--notes-file":
                notes = open(val, encoding="utf-8").read()
            i += 2
        else:
            files.append(a)
            i += 1
    if not verify_tag:
        print("missing --verify-tag", file=sys.stderr)
        sys.exit(1)
    os.makedirs(assets_dir, exist_ok=True)
    names = []
    for f in files:
        name = os.path.basename(f)
        shutil.copy2(f, os.path.join(assets_dir, name))
        names.append(name)
    meta = {
        "tag": tag,
        "title": title,
        "notes": notes,
        "isDraft": is_draft,
        "isPrerelease": is_prerelease,
        "isLatest": None,
        "assets": sorted(names),
    }
    json.dump(meta, open(meta_path, "w", encoding="utf-8"))
    sys.exit(0)

if sub == "edit":
    if not os.path.exists(meta_path):
        fail_not_found()
    meta = json.load(open(meta_path, encoding="utf-8"))
    i = 3
    while i < len(args):
        a = args[i]
        if a == "--draft=false":
            meta["isDraft"] = False
            i += 1
        elif a == "--draft=true" or a == "--draft":
            meta["isDraft"] = True
            i += 1
        elif a == "--latest":
            meta["isLatest"] = True
            i += 1
        elif a == "--latest=false":
            meta["isLatest"] = False
            i += 1
        elif a == "--prerelease":
            meta["isPrerelease"] = True
            i += 1
        elif a == "--repo":
            i += 2
        else:
            sys.exit(f"unexpected edit flag: {a}")
    json.dump(meta, open(meta_path, "w", encoding="utf-8"))
    sys.exit(0)

sys.exit(f"unsupported gh release subcommand: {sub}")
"""


def run_release(bin_dir, state_dir, tag, dist, changelog, installer, *, sign=False, key=None, path=None):
    env = dict(os.environ)
    env["PATH"] = path or f"{bin_dir}:{env.get('PATH', '')}"
    env["FAKE_GH_STATE"] = state_dir
    env.pop("FORMATION_RELEASE_SIGNING_KEY_PEM", None)
    if key is not None:
        env["FORMATION_RELEASE_SIGNING_KEY_PEM"] = key
    script = os.path.join(scratch, "scripts", "publish-release.sh")
    return subprocess.run(
        [
            shutil.which("sh"),
            script,
            *(["--sign"] if sign else []),
            tag,
            dist,
            changelog,
            installer,
            "constellation-works/formation",
        ],
        env=env,
        capture_output=True,
        text=True,
    )


def run_publish(bin_dir, state_dir, tag, dist, changelog, installer):
    result = run_release(bin_dir, state_dir, tag, dist, changelog, installer, sign=True, key=signing_key)
    if result.returncode:
        return result
    return run_release(bin_dir, state_dir, tag, dist, changelog, installer)


def fixture_key():
    result = subprocess.run(
        ["openssl", "genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"],
        capture_output=True, check=True,
    )
    return result.stdout


def read_calls(state_dir):
    log_path = os.path.join(state_dir, "calls.log")
    if not os.path.exists(log_path):
        return []
    return [json.loads(line) for line in open(log_path, encoding="utf-8") if line.strip()]


def mutating_calls(calls):
    return [c for c in calls if len(c) >= 2 and c[0] == "release" and c[1] not in ("view", "download")]


try:
    bin_dir = os.path.join(scratch, "bin")
    os.makedirs(bin_dir)
    gh_path = os.path.join(bin_dir, "gh")
    write_file(gh_path, FAKE_GH)
    os.chmod(gh_path, os.stat(gh_path).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)

    # The fixture uses the real publication code with a throwaway public key.
    fixture_scripts = os.path.join(scratch, "scripts")
    os.makedirs(fixture_scripts)
    shutil.copy2(os.path.join(repo_root, "scripts", "publish-release.sh"), fixture_scripts)
    key_bytes = fixture_key()
    signing_key = key_bytes.decode("ascii")
    public_key = os.path.join(scratch, "release-signing.pub")
    subprocess.run(["openssl", "pkey", "-pubout", "-out", public_key], input=key_bytes, check=True)
    manifest_name = "formation-checksums.txt"
    signature_name = f"{manifest_name}.sig"

    # Case 2a: Fresh stable tag publishes automatically with 11 assets and CHANGELOG notes (R4-R6).
    c1 = os.path.join(scratch, "pub-fresh")
    s1 = os.path.join(c1, "gh-state")
    dist1, chg1, inst1 = make_candidate(c1, "0.5.0", "fresh")
    res = run_publish(bin_dir, s1, "v0.5.0", dist1, chg1, inst1)
    if res.returncode != 0:
        sys.exit(f"fresh publish failed: {res.stderr}")
    meta = json.load(open(os.path.join(s1, "releases", "v0.5.0", "meta.json"), encoding="utf-8"))
    assert meta["isDraft"] is False, "release must be published automatically (not left draft)"
    assert meta["isLatest"] is True, "stable release must be marked latest"
    assert meta["isPrerelease"] is False
    assert meta["title"] == "Formation v0.5.0"
    assert "Automated release for 0.5.0." in meta["notes"]
    assert "Older notes." not in meta["notes"], "adjacent changelog section leaked into notes"
    assert len(meta["assets"]) == 11, f"expected 11 assets, got {len(meta['assets'])}"
    published = os.path.join(s1, "releases", "v0.5.0", "assets")
    subprocess.run(
        ["openssl", "dgst", "-sha256", "-verify", public_key, "-signature", signature_name, manifest_name],
        cwd=published, check=True, capture_output=True,
    )
    with open(os.path.join(published, manifest_name), encoding="utf-8") as manifest:
        assert next(manifest) == "# release v0.5.0\n"
        entries = dict(line.rstrip("\n").split("  ")[::-1] for line in manifest)
    assert set(entries) == set(meta["assets"]) - {manifest_name, signature_name}
    for name, digest in entries.items():
        with open(os.path.join(published, name), "rb") as asset:
            assert digest == sha256_bytes(asset.read()), name

    # Case 2b: Retry against identical public release makes ZERO mutating calls and exits 0 (R7).
    before = len(read_calls(s1))
    res_retry = run_publish(bin_dir, s1, "v0.5.0", dist1, chg1, inst1)
    if res_retry.returncode != 0:
        sys.exit(f"identical retry failed: {res_retry.stderr}")
    retry_calls = read_calls(s1)[before:]
    assert not mutating_calls(retry_calls), f"identical retry must not mutate release: {retry_calls}"

    # Case 2c: Retry against public release with different bytes makes ZERO writes and exits non-zero (R7).
    c1_diff = os.path.join(scratch, "pub-diff")
    dist_diff, chg_diff, inst_diff = make_candidate(c1_diff, "0.5.0", "different-build")
    before = len(read_calls(s1))
    res_diff = run_publish(bin_dir, s1, "v0.5.0", dist_diff, chg_diff, inst_diff)
    assert res_diff.returncode != 0, "retry with differing bytes must fail"
    assert "refusing to overwrite" in res_diff.stderr
    assert not mutating_calls(read_calls(s1)[before:]), "differing retry must never write"

    # Case 2d: Retry against public release with missing asset makes ZERO writes and exits non-zero (R7).
    meta_missing = json.load(open(os.path.join(s1, "releases", "v0.5.0", "meta.json"), encoding="utf-8"))
    meta_missing["assets"].remove("install.sh")
    json.dump(meta_missing, open(os.path.join(s1, "releases", "v0.5.0", "meta.json"), "w", encoding="utf-8"))
    before = len(read_calls(s1))
    res_missing_pub = run_publish(bin_dir, s1, "v0.5.0", dist1, chg1, inst1)
    assert res_missing_pub.returncode != 0, "incomplete public release retry must fail"
    assert not mutating_calls(read_calls(s1)[before:]), "incomplete public retry must never write"

    # Case 2e: Existing draft release is refused without overwriting.
    c_draft = os.path.join(scratch, "pub-draft")
    s_draft = os.path.join(c_draft, "gh-state")
    dist_d, chg_d, inst_d = make_candidate(c_draft, "0.5.1", "d")
    os.makedirs(os.path.join(s_draft, "releases", "v0.5.1", "assets"))
    json.dump(
        {"isDraft": True, "assets": []},
        open(os.path.join(s_draft, "releases", "v0.5.1", "meta.json"), "w", encoding="utf-8"),
    )
    res_draft = run_publish(bin_dir, s_draft, "v0.5.1", dist_d, chg_d, inst_d)
    assert res_draft.returncode != 0 and "draft release already exists" in res_draft.stderr
    assert not mutating_calls(read_calls(s_draft)), "existing draft must not be mutated"

    # Case 2f: Prerelease publishes with --prerelease and --latest=false.
    c_pre = os.path.join(scratch, "pub-pre")
    s_pre = os.path.join(c_pre, "gh-state")
    dist_p, chg_p, inst_p = make_candidate(c_pre, "0.6.0-rc.1", "pre")
    res_pre = run_publish(bin_dir, s_pre, "v0.6.0-rc.1", dist_p, chg_p, inst_p)
    assert res_pre.returncode == 0, f"prerelease publish failed: {res_pre.stderr}"
    meta_pre = json.load(open(os.path.join(s_pre, "releases", "v0.6.0-rc.1", "meta.json"), encoding="utf-8"))
    assert meta_pre["isDraft"] is False and meta_pre["isPrerelease"] is True and meta_pre["isLatest"] is False

    # Case 2g: Missing CHANGELOG section or checksum mismatch fails before any gh call.
    c_bad = os.path.join(scratch, "pub-bad")
    s_bad = os.path.join(c_bad, "gh-state")
    dist_b, chg_b, inst_b = make_candidate(c_bad, "0.5.0", "bad")
    res_no_notes = run_publish(bin_dir, s_bad, "v0.9.9", dist_b, chg_b, inst_b)
    assert res_no_notes.returncode != 0 and "no section for version 0.9.9" in res_no_notes.stderr
    assert read_calls(s_bad) == [], "missing changelog must fail before gh calls"

    write_file(os.path.join(dist_b, "formation-aarch64-apple-darwin.sha256"), "0" * 64 + "\n")
    res_bad_sha = run_publish(bin_dir, s_bad, "v0.5.0", dist_b, chg_b, inst_b)
    assert res_bad_sha.returncode != 0 and "SHA-256 mismatch" in res_bad_sha.stderr
    assert read_calls(s_bad) == [], "checksum mismatch must fail before gh calls"

    c_miss = os.path.join(scratch, "pub-miss")
    s_miss = os.path.join(c_miss, "gh-state")
    dist_m, chg_m, inst_m = make_candidate(c_miss, "0.5.0", "miss")
    os.remove(os.path.join(dist_m, "formation-x86_64-unknown-linux-gnu"))
    res_missing_bin = run_publish(bin_dir, s_miss, "v0.5.0", dist_m, chg_m, inst_m)
    assert res_missing_bin.returncode != 0 and "missing required binary" in res_missing_bin.stderr
    assert read_calls(s_miss) == [], "missing binary must fail before gh calls"

    c_sign = os.path.join(scratch, "pub-sign")
    s_sign = os.path.join(c_sign, "gh-state")
    dist_s, chg_s, inst_s = make_candidate(c_sign)
    for key in (None, fixture_key().decode("ascii")):
        res = run_release(bin_dir, s_sign, "v0.5.0", dist_s, chg_s, inst_s, sign=True, key=key)
        assert res.returncode != 0, "missing or wrong signing key must fail"
        assert not os.path.exists(os.path.join(dist_s, signature_name))
        assert read_calls(s_sign) == [], "signing failures must precede GitHub calls"

    res = run_release(bin_dir, s_sign, "v0.5.0", dist_s, chg_s, inst_s, sign=True, key=signing_key)
    assert res.returncode == 0, res.stderr
    with open(inst_s, "a", encoding="utf-8") as installer:
        installer.write("# modified after signing\n")
    res = run_release(bin_dir, s_sign, "v0.5.0", dist_s, chg_s, inst_s)
    assert res.returncode != 0 and "do not match the candidate assets" in res.stderr
    with open(os.path.join(dist_s, signature_name), "wb") as signature:
        signature.write(b"broken signature")
    res = run_release(bin_dir, s_sign, "v0.5.0", dist_s, chg_s, inst_s)
    assert res.returncode != 0 and "invalid release checksum signature" in res.stderr
    assert read_calls(s_sign) == [], "invalid signed assets must fail before GitHub calls"

    # Signing keeps the key out of the programs it starts, and starts no notes parser. Each shim
    # records its own name and any sight of the key, then runs the real program with the usual
    # PATH. The script itself sees only the shims, so a program started by name without one fails
    # the run, and the list must match what ran. A fixed list cannot show a program started by
    # absolute path, what a real program starts or reads by itself, or a key passed in another
    # form: only one line of the key is looked for, in arguments and environment. openssl gets
    # the key as a private file, by path.
    c_env = os.path.join(scratch, "pub-env")
    dist_e, chg_e, inst_e = make_candidate(c_env)
    shims = os.path.join(c_env, "shims")
    key_line = signing_key.splitlines()[1]
    started, seen = os.path.join(c_env, "started"), os.path.join(c_env, "seen")
    digest = "sha256sum" if shutil.which("sha256sum") else "shasum"
    expected = {"cp", "dirname", "grep", "mktemp", "openssl", "rm", "tr", digest}
    for name in sorted(expected):
        real = shutil.which(name)
        assert real, f"signing needs {name}, which this host does not have"
        shim = os.path.join(shims, name)
        write_file(
            shim,
            f"""#!{sys.executable} -I
import os, sys
with open({started!r}, "a") as log:
    log.write({name!r} + "\\n")
if any({key_line!r} in value for value in [*os.environ.values(), *sys.argv]):
    with open({seen!r}, "a") as log:
        log.write({name!r} + "\\n")
os.environ["PATH"] = {os.environ["PATH"]!r}
os.execv({real!r}, [{name!r}, *sys.argv[1:]])
""",
        )
        os.chmod(shim, 0o755)
    res = run_release(
        shims, c_env, "v0.5.0", dist_e, chg_e, inst_e, sign=True, key=signing_key, path=shims
    )
    assert res.returncode == 0, res.stderr
    with open(started, encoding="utf-8") as log:
        programs = set(log.read().split())
    assert programs == expected, f"signing started {sorted(programs)}, not {sorted(expected)}"
    if os.path.exists(seen):
        with open(seen, encoding="utf-8") as log:
            sys.exit(f"signing passed the key to a child process: {log.read().split()}")

    print("publish-release.sh signing, asset verification & retry safety passed")

    # -----------------------------------------------------------------------
    # 3. check-promotion.sh tests on real isolated Git repos (STD-16 R8-R10)
    # -----------------------------------------------------------------------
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
        return done.stdout.strip()

    def run_promo(cwd, *args):
        return subprocess.run(
            ["sh", os.path.join(repo_root, "scripts", "check-promotion.sh"), *args],
            cwd=cwd,
            env=GIT_ENV,
            capture_output=True,
            text=True,
        )

    def setup_repo(name, with_main=True):
        base = os.path.join(scratch, f"git-{name}")
        work = os.path.join(base, "work")
        os.makedirs(work)
        git(base, "init", "-q", "--bare", "origin.git")
        git(work, "init", "-q", "-b", "agent-main")
        write_file(os.path.join(work, "version.txt"), "0.4.0\n")
        write_file(os.path.join(work, "app.txt"), "v1\n")
        git(work, "add", "-A")
        git(work, "commit", "-q", "-m", "v0.4.0")
        git(work, "remote", "add", "origin", os.path.join(base, "origin.git"))
        git(work, "push", "-q", "origin", "agent-main")
        if with_main:
            git(work, "push", "-q", "origin", "agent-main:refs/heads/main")
            git(work, "fetch", "-q", "origin")
        return work

    # Case 3a: Happy path with extra unshipped commit on agent-main after tag (R8-R10).
    w_ok = setup_repo("ok")
    write_file(os.path.join(w_ok, "version.txt"), "0.5.0\n")
    git(w_ok, "add", "-A")
    git(w_ok, "commit", "-q", "-m", "prepare v0.5.0")
    tag_sha = git(w_ok, "rev-parse", "HEAD")
    git(w_ok, "tag", "-a", "v0.5.0", tag_sha, "-m", "Formation v0.5.0")
    # Advance agent-main past the tag; promotion must still promote exact tag_sha.
    write_file(os.path.join(w_ok, "wip.txt"), "unshipped\n")
    git(w_ok, "add", "-A")
    git(w_ok, "commit", "-q", "-m", "post-release wip")
    git(w_ok, "push", "-q", "origin", "agent-main")
    git(w_ok, "fetch", "-q", "origin")

    r_pre = run_promo(w_ok, "pre", "v0.5.0")
    assert r_pre.returncode == 0, f"happy-path pre failed: {r_pre.stderr}"
    # Simulate merge-commit PR of promote/v0.5.0 into main.
    git(w_ok, "checkout", "-q", "-b", "main-sim", "origin/main")
    git(w_ok, "merge", "-q", "--no-ff", tag_sha, "-m", "Merge pull request: promote v0.5.0")
    git(w_ok, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(w_ok, "fetch", "-q", "origin")
    r_post = run_promo(w_ok, "post", "v0.5.0")
    assert r_post.returncode == 0 and f"promoted {tag_sha}" in r_post.stdout, f"happy-path post failed: {r_post.stderr}"

    # Case 3b: Squash merge into main is rejected by post check (R10).
    w_sq = setup_repo("squash")
    write_file(os.path.join(w_sq, "version.txt"), "0.5.0\n")
    git(w_sq, "add", "-A")
    git(w_sq, "commit", "-q", "-m", "prepare v0.5.0")
    sq_tag = git(w_sq, "rev-parse", "HEAD")
    git(w_sq, "tag", "-a", "v0.5.0", sq_tag, "-m", "Formation v0.5.0")
    git(w_sq, "push", "-q", "origin", "agent-main")
    git(w_sq, "checkout", "-q", "-b", "main-sq", "origin/main")
    git(w_sq, "merge", "-q", "--squash", sq_tag)
    git(w_sq, "commit", "-q", "-m", "squashed promotion")
    git(w_sq, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(w_sq, "fetch", "-q", "origin")
    r_sq = run_promo(w_sq, "post", "v0.5.0")
    assert r_sq.returncode != 0 and "not a promotion merge commit" in r_sq.stderr

    # Case 3c: Tag not on agent-main is rejected by pre check (R8).
    w_off = setup_repo("off-branch")
    git(w_off, "checkout", "-q", "-b", "side")
    write_file(os.path.join(w_off, "side.txt"), "off agent-main\n")
    git(w_off, "add", "-A")
    git(w_off, "commit", "-q", "-m", "side commit")
    git(w_off, "tag", "-a", "v0.5.0", "HEAD", "-m", "side tag")
    r_off = run_promo(w_off, "pre", "v0.5.0")
    assert r_off.returncode != 0 and "not an ancestor of origin/agent-main" in r_off.stderr

    # Case 3d: Unreconciled clean hotfix on main causes tree mismatch and is rejected (R9).
    w_drift = setup_repo("main-drift")
    git(w_drift, "checkout", "-q", "-b", "hotfix-main", "origin/main")
    write_file(os.path.join(w_drift, "hotfix-only.txt"), "unbackported\n")
    git(w_drift, "add", "-A")
    git(w_drift, "commit", "-q", "-m", "hotfix on main only")
    git(w_drift, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(w_drift, "checkout", "-q", "agent-main")
    write_file(os.path.join(w_drift, "version.txt"), "0.5.0\n")
    git(w_drift, "add", "-A")
    git(w_drift, "commit", "-q", "-m", "prepare v0.5.0")
    git(w_drift, "tag", "-a", "v0.5.0", "HEAD", "-m", "Formation v0.5.0")
    git(w_drift, "push", "-q", "origin", "agent-main")
    git(w_drift, "fetch", "-q", "origin")
    r_drift = run_promo(w_drift, "pre", "v0.5.0")
    assert r_drift.returncode != 0 and "differs from v0.5.0 tree" in r_drift.stderr

    # Case 3e: Conflicting change on main is rejected by pre check (R9).
    w_conf = setup_repo("main-conflict")
    git(w_conf, "checkout", "-q", "-b", "hotfix-conf", "origin/main")
    write_file(os.path.join(w_conf, "version.txt"), "0.4.1\n")
    git(w_conf, "add", "-A")
    git(w_conf, "commit", "-q", "-m", "hotfix 0.4.1")
    git(w_conf, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(w_conf, "checkout", "-q", "agent-main")
    write_file(os.path.join(w_conf, "version.txt"), "0.5.0\n")
    git(w_conf, "add", "-A")
    git(w_conf, "commit", "-q", "-m", "prepare v0.5.0")
    conf_tag = git(w_conf, "rev-parse", "HEAD")
    git(w_conf, "tag", "-a", "v0.5.0", conf_tag, "-m", "Formation v0.5.0")
    git(w_conf, "push", "-q", "origin", "agent-main")
    git(w_conf, "fetch", "-q", "origin")
    r_conf = run_promo(w_conf, "pre", "v0.5.0")
    assert r_conf.returncode != 0 and "failed or conflicted" in r_conf.stderr

    # Case 3f: First promotion after hotfix using ours-merge verified with --after-hotfix.
    git(w_conf, "checkout", "-q", "-b", "promote/v0.5.0", conf_tag)
    git(w_conf, "merge", "-q", "-s", "ours", "origin/main", "-m", "Merge main into promote/v0.5.0, keeping v0.5.0 tree")
    ours_head = git(w_conf, "rev-parse", "HEAD")
    git(w_conf, "checkout", "-q", "-b", "main-after-hotfix", "origin/main")
    git(w_conf, "merge", "-q", "--no-ff", ours_head, "-m", "Merge promote/v0.5.0 into main")
    git(w_conf, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(w_conf, "fetch", "-q", "origin")
    r_hotfix_post = run_promo(w_conf, "post", "v0.5.0", "--after-hotfix")
    assert r_hotfix_post.returncode == 0 and f"promoted {conf_tag}" in r_hotfix_post.stdout

    # Case 3g: Missing origin/main fails with explicit bootstrap guidance.
    w_nomain = setup_repo("no-main", with_main=False)
    git(w_nomain, "tag", "-a", "v0.4.0", "HEAD", "-m", "Formation v0.4.0")
    git(w_nomain, "fetch", "-q", "origin")
    r_nomain = run_promo(w_nomain, "pre", "v0.4.0")
    assert r_nomain.returncode != 0 and "bootstrap origin/main" in r_nomain.stderr

    print("check-promotion.sh ancestry, tree equality & merge-commit checks: 7 cases passed")
finally:
    shutil.rmtree(scratch, ignore_errors=True)
PY
