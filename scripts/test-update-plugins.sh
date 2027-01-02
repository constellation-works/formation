#!/usr/bin/env bash
# Hermetic fixture tests for `make install` (PATH-shadowing detection) and
# `make update-plugins` (CLAUDE_CONFIG_DIR isolation and single-client support).
set -euo pipefail

repo_root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Build a minimal system PATH holding only standard tools (no live codex/claude/agy/formation).
sys_bin="$tmp/sys-bin"
mkdir -p "$sys_bin"
for tool in sh bash env cat cp rm mkdir mktemp mv chmod install tr printf git python3 jq make; do
  if resolved=$(command -v "$tool" 2>/dev/null); then
    ln -sf "$resolved" "$sys_bin/$tool"
  fi
done

# Create a tiny isolated git checkout holding Makefile, scripts/report-codex-hook-trust.py,
# and plugin/hooks/codex.json under an isolated HOME and empty Git config (STD-03 R20, STD-04 R7).
work="$tmp/repo"
git_home="$tmp/git-home"
mkdir -p "$work/scripts" "$work/plugin/hooks" "$git_home"
cp "$repo_root/Makefile" "$work/Makefile"
cp "$repo_root/scripts/report-codex-hook-trust.py" "$work/scripts/report-codex-hook-trust.py"
cp "$repo_root/plugin/hooks/codex.json" "$work/plugin/hooks/codex.json"
env -i HOME="$git_home" PATH="$sys_bin" \
  GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_ATTR_NOSYSTEM=1 \
  sh -eu -c '
    git -C "$1" init -q --template=
    git -C "$1" config user.email "test@example.invalid"
    git -C "$1" config user.name "Test"
    git -C "$1" config commit.gpgsign false
    git -C "$1" add Makefile scripts/report-codex-hook-trust.py plugin/hooks/codex.json
    git -C "$1" commit -q --no-verify -m "fixture"
  ' _ "$work"
head_sha=$(
  env -i HOME="$git_home" PATH="$sys_bin" \
    GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    git -C "$work" rev-parse HEAD
)

stub_cargo="$tmp/stub-cargo"
cat > "$stub_cargo" <<'EOF'
#!/bin/sh
set -eu
mkdir -p target/release
printf '#!/bin/sh\nexit 0\n' > target/release/formation
chmod 0755 target/release/formation
EOF
chmod 0755 "$stub_cargo"

make_claude_stub() {
  local dir="$1"
  cat > "$dir/claude" <<'EOF'
#!/bin/sh
set -eu
log="${STUB_LOG:?}"
printf 'claude %s\n' "$*" >> "$log"
cfg="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
case "$*" in
  "plugin marketplace list --json")
    printf '[]\n'
    ;;
  "plugin list --json")
    printf '[]\n'
    ;;
  "plugin install formation --marketplace "*" --scope user")
    mkdir -p "$cfg/plugins/cache/formation/hooks"
    printf '{}\n' > "$cfg/plugins/cache/formation/hooks/claude.json"
    printf '{"version":2,"plugins":{"formation@formation-local":[{"scope":"user","gitCommitSha":"%s","installPath":"%s/plugins/cache/formation"}]}}\n' \
      "${EXPECTED_SHA:?}" "$cfg" > "$cfg/plugins/installed_plugins.json"
    ;;
  *)
    ;;
esac
EOF
  chmod 0755 "$dir/claude"
}

make_codex_stub() {
  local dir="$1"
  cat > "$dir/codex" <<'EOF'
#!/bin/sh
set -eu
log="${STUB_LOG:?}"
printf 'codex %s\n' "$*" >> "$log"
if [ "${1:-}" = "app-server" ]; then
  exec python3 -I -c '
import json, sys
for raw in sys.stdin:
    line = raw.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    req_id = msg.get("id")
    if method == "initialize":
        resp = {"jsonrpc": "2.0", "id": req_id, "result": {"userAgent": "codex-stub/1.0"}}
        print(json.dumps(resp), flush=True)
    elif method == "hooks/list":
        resp = {
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "data": [{
                    "hooks": [
                        {
                            "sourcePath": "/stub/.codex/hooks.json",
                            "pluginId": "formation@formation-local",
                            "eventName": "userPromptSubmit",
                            "enabled": True,
                            "trustStatus": "trusted",
                        },
                        {
                            "sourcePath": "/stub/.codex/hooks.json",
                            "pluginId": "formation@formation-local",
                            "eventName": "stop",
                            "enabled": True,
                            "trustStatus": "trusted",
                        },
                    ]
                }]
            },
        }
        print(json.dumps(resp), flush=True)
        break
'
fi
EOF
  chmod 0755 "$dir/codex"
}

make_agy_stub() {
  local dir="$1"
  cat > "$dir/agy" <<'EOF'
#!/bin/sh
set -eu
log="${STUB_LOG:?}"
printf 'agy %s\n' "$*" >> "$log"
EOF
  chmod 0755 "$dir/agy"
}

assert_contains() {
  local haystack="$1" needle="$2" label="$3"
  case "$haystack" in
    *"$needle"*) ;;
    *)
      printf 'FAIL (%s): expected to find %s in:\n%s\n' "$label" "$needle" "$haystack" >&2
      exit 1
      ;;
  esac
}

assert_not_contains() {
  local haystack="$1" needle="$2" label="$3"
  case "$haystack" in
    *"$needle"*)
      printf 'FAIL (%s): did not expect %s in:\n%s\n' "$label" "$needle" "$haystack" >&2
      exit 1
      ;;
    *) ;;
  esac
}

# 1. make install detects PATH shadowing, missing PATH, clean PATH, and unsafe INSTALL_BIN_DIR.
case_dir="$tmp/install-cases"
mkdir -p "$case_dir/shadow-bin" "$case_dir/install-bin" "$case_dir/home"
printf '#!/bin/sh\nexit 0\n' > "$case_dir/shadow-bin/formation"
chmod 0755 "$case_dir/shadow-bin/formation"

shadow_err=$(
  env -i HOME="$case_dir/home" PATH="$case_dir/shadow-bin:$case_dir/install-bin:$sys_bin" \
    make -C "$work" install CARGO="$stub_cargo" INSTALL_BIN_DIR="$case_dir/install-bin" \
    2>&1 >/dev/null
)
assert_contains "$shadow_err" "shadowed" "install shadowed"
assert_contains "$shadow_err" "$case_dir/shadow-bin/formation" "install shadowed path"
assert_contains "$shadow_err" "export PATH='$case_dir/install-bin'\"\${PATH:+:\$PATH}\"" "install shadowed export"

missing_err=$(
  env -i HOME="$case_dir/home" PATH="$sys_bin" \
    make -C "$work" install CARGO="$stub_cargo" INSTALL_BIN_DIR="$case_dir/install-bin" \
    2>&1 >/dev/null
)
assert_contains "$missing_err" "is not on PATH" "install missing from PATH"
assert_contains "$missing_err" "export PATH='$case_dir/install-bin'\"\${PATH:+:\$PATH}\"" "install missing export"

clean_err=$(
  env -i HOME="$case_dir/home" PATH="$case_dir/install-bin:$sys_bin" \
    make -C "$work" install CARGO="$stub_cargo" INSTALL_BIN_DIR="$case_dir/install-bin" \
    2>&1 >/dev/null
)
assert_not_contains "$clean_err" "warning: formation" "install clean PATH has no warning"

unsafe_dir="$case_dir/odd'dir"
unsafe_err=$(
  env -i HOME="$case_dir/home" PATH="$sys_bin" \
    make -C "$work" install CARGO="$stub_cargo" INSTALL_BIN_DIR="$unsafe_dir" \
    2>&1 >/dev/null
)
assert_contains "$unsafe_err" "Use the full path or reinstall in a directory on PATH" "unsafe dir fallback"
assert_not_contains "$unsafe_err" "export PATH=" "unsafe dir omits shell export"

# 2. Claude-only with custom CLAUDE_CONFIG_DIR: updates custom profile, leaves ~/.claude untouched.
c2="$tmp/claude-only"
mkdir -p "$c2/bin" "$c2/home" "$c2/custom-claude" "$c2/install-bin"
make_claude_stub "$c2/bin"
c2_out=$(
  env -i HOME="$c2/home" CLAUDE_CONFIG_DIR="$c2/custom-claude" \
    EXPECTED_SHA="$head_sha" STUB_LOG="$c2/log" \
    PATH="$c2/bin:$c2/install-bin:$sys_bin" \
    make -C "$work" update-plugins CARGO="$stub_cargo" INSTALL_BIN_DIR="$c2/install-bin" 2>&1
)
assert_contains "$c2_out" "Skipping Codex plugin update" "claude-only skips codex"
assert_contains "$c2_out" "Skipping Antigravity plugin install" "claude-only skips agy"
if [ -e "$c2/home/.claude" ]; then
  echo "FAIL (claude-only): default ~/.claude was modified when CLAUDE_CONFIG_DIR was set" >&2
  exit 1
fi
if [ ! -f "$c2/custom-claude/plugins/installed_plugins.json" ]; then
  echo "FAIL (claude-only): custom CLAUDE_CONFIG_DIR was not updated" >&2
  exit 1
fi

# 3. Codex-only: updates Codex cleanly and verifies report-codex-hook-trust reaches a trusted verdict.
c3="$tmp/codex-only"
mkdir -p "$c3/bin" "$c3/home" "$c3/install-bin"
make_codex_stub "$c3/bin"
c3_out=$(
  env -i HOME="$c3/home" STUB_LOG="$c3/log" \
    PATH="$c3/bin:$c3/install-bin:$sys_bin" \
    make -C "$work" update-plugins CARGO="$stub_cargo" INSTALL_BIN_DIR="$c3/install-bin" 2>&1
)
assert_contains "$c3_out" "Skipping Claude Code plugin update" "codex-only skips claude"
assert_contains "$c3_out" "trusted" "codex-only trust report reached trusted"
assert_not_contains "$c3_out" "UNVERIFIED" "codex-only did not fall back to UNVERIFIED"
assert_contains "$(cat "$c3/log")" "codex plugin add formation@formation-local" "codex-only ran codex"

# 4. All three clients present: updates codex, claude, and agy, with trusted Codex report.
c4="$tmp/all-clients"
mkdir -p "$c4/bin" "$c4/home" "$c4/install-bin"
make_codex_stub "$c4/bin"
make_claude_stub "$c4/bin"
make_agy_stub "$c4/bin"
c4_out=$(
  env -i HOME="$c4/home" EXPECTED_SHA="$head_sha" STUB_LOG="$c4/log" \
    PATH="$c4/bin:$c4/install-bin:$sys_bin" \
    make -C "$work" update-plugins CARGO="$stub_cargo" INSTALL_BIN_DIR="$c4/install-bin" 2>&1
)
c4_log=$(cat "$c4/log")
assert_contains "$c4_out" "trusted" "all-clients trust report reached trusted"
assert_not_contains "$c4_out" "UNVERIFIED" "all-clients did not fall back to UNVERIFIED"
assert_contains "$c4_log" "codex plugin add formation@formation-local" "all ran codex"
assert_contains "$c4_log" "claude plugin install formation" "all ran claude"
assert_contains "$c4_log" "agy plugin install" "all ran agy"

# 5. Missing all client CLIs: fails with an actionable error.
c5="$tmp/no-clients"
mkdir -p "$c5/home" "$c5/install-bin"
set +e
c5_out=$(
  env -i HOME="$c5/home" PATH="$c5/install-bin:$sys_bin" \
    make -C "$work" update-plugins CARGO="$stub_cargo" INSTALL_BIN_DIR="$c5/install-bin" 2>&1
)
c5_rc=$?
set -e
if [ "$c5_rc" -eq 0 ]; then
  echo "FAIL (no-clients): expected non-zero exit when no client CLI is on PATH" >&2
  exit 1
fi
assert_contains "$c5_out" "none of codex, claude, or agy is on PATH" "no-clients error message"

echo "update-plugins fixture: ok"
