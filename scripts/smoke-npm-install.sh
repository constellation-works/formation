#!/usr/bin/env bash
# Smoke the Formation npm package: the unpublished candidate or a published version.
#
#   scripts/smoke-npm-install.sh --local-package-check
#       Pack npm/, inspect the tarball, install it into a temporary prefix
#       without lifecycle scripts and drive the `formation` command against a
#       fixture binary. No network and no native binary.
#   scripts/smoke-npm-install.sh --local-binary-check PATH
#       Install the packed candidate the same way and run a built native
#       binary (for example target/release/formation) through the wrapper.
#   scripts/smoke-npm-install.sh --self-test
#       Self-test the version comparison.
#   scripts/smoke-npm-install.sh VERSION
#       Install the published package at exactly VERSION from the npm
#       registry, run its postinstall download against the GitHub Release,
#       and check the binary against the release's SHA-256 sidecar. VERSION is
#       a plain MAJOR.MINOR.PATCH, with or without a leading v. It must be a
#       release in which `group check` needs no `--cli-version` flag.
#
# Pass: exit 0. Fail: non-zero with the relevant output. Supported: macOS and
# Linux on arm64 or x86_64. State lives in a temporary HOME and npm cache.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PKG_JSON="$ROOT/npm/package.json"
PLAN="$ROOT/examples/plan.json"
PLAN_SEATS=8

usage() {
  echo "usage: $0 --local-package-check | --local-binary-check PATH | --self-test | VERSION" >&2
  exit 2
}

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

require_bin() {
  command -v "$1" >/dev/null 2>&1 || { echo "smoke-npm-install: required binary '$1' not on PATH" >&2; exit 2; }
}

assert_equal() {
  local label="$1" expected="$2" actual="$3"
  if [[ "$actual" != "$expected" ]]; then
    echo "FAIL: $label: expected '$expected', got '$actual'" >&2
    return 1
  fi
  echo "ok: $label => $actual"
}

assert_semver() {
  [[ "$1" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] || fail "not a MAJOR.MINOR.PATCH version: $1"
}

# The number of agent seats `formation group check` counts in the example plan.
plan_seats() {
  "$1" group check --json < "$PLAN" | node -p 'JSON.parse(require("fs").readFileSync(0, "utf8")).agent_seats'
}

self_test() {
  assert_equal "equal versions" "0.1.0" "0.1.0"
  if (assert_equal "mismatch" "0.1.0" "0.1.1") 2>/dev/null; then
    fail "version assertion accepted a mismatch"
  fi
  assert_semver "0.1.0"
  if (assert_semver "v0.1.0") 2>/dev/null || (assert_semver "0.1") 2>/dev/null || (assert_semver "0.1.0-rc.1") 2>/dev/null; then
    fail "version check accepted a malformed version"
  fi
  echo "PASS: version assertions reject mismatched and malformed versions"
}

workspace_version() {
  awk '/^\[workspace.package\]/ { in_pkg = 1; next } /^\[/ { in_pkg = 0 } in_pkg && /^version[ ]*=/ { gsub(/[" ]/, "", $0); sub(/^version=/, "", $0); print; exit }' "$ROOT/Cargo.toml"
}

MODE=""
LOCAL_BINARY=""
VERSION=""
case "${1:-}" in
  --self-test) [[ "$#" -eq 1 ]] || usage; MODE=self-test ;;
  --local-package-check) [[ "$#" -eq 1 ]] || usage; MODE=package ;;
  --local-binary-check)
    [[ "$#" -eq 2 ]] || usage
    MODE=binary
    [[ -x "$2" && -f "$2" ]] || { echo "FAIL: local candidate is not an executable file: $2" >&2; exit 2; }
    LOCAL_BINARY="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
    ;;
  -*|"") usage ;;
  *) [[ "$#" -eq 1 ]] || usage; MODE=published; VERSION="${1#v}" ;;
esac

if [[ "$MODE" == self-test ]]; then
  self_test
  exit 0
fi

case "$(uname -s)" in
  Darwin|Linux) ;;
  *) echo "smoke-npm-install: unsupported OS '$(uname -s)'; supported: Darwin, Linux" >&2; exit 2 ;;
esac
require_bin node
require_bin npm
require_bin tar

NPM_PKG="$(node -p "require('$PKG_JSON').name")"
PKG_VERSION="$(node -p "require('$PKG_JSON').version")"
CARGO_VERSION="$(workspace_version)"
[[ -n "$CARGO_VERSION" ]] || fail "could not read the workspace version from Cargo.toml"

SCRATCH="$(mktemp -d "${TMPDIR:-/tmp}/formation-npm-smoke.XXXXXX")"
trap 'rm -rf "$SCRATCH"' EXIT

# A disposable HOME, npm cache and user config; the public registry is explicit
# so a developer's .npmrc cannot redirect the install. Formation state variables
# are cleared so the binary never touches a real room.
export HOME="$SCRATCH/home"
mkdir -p "$HOME"
export npm_config_cache="$SCRATCH/npm-cache"
: > "$SCRATCH/user-npmrc"
: > "$SCRATCH/global-npmrc"
export npm_config_userconfig="$SCRATCH/user-npmrc"
export npm_config_globalconfig="$SCRATCH/global-npmrc"
export npm_config_registry="https://registry.npmjs.org/"
export npm_config_update_notifier=false
unset FORMATION_ROOM FORMATION_GROUP FORMATION_HOME FORMATION_BINARY FORMATION_SKIP_DOWNLOAD

# Install a tarball or registry spec into a fresh prefix; print the prefix.
install_into_prefix() {
  local prefix="$SCRATCH/prefix-$1"
  shift
  mkdir -p "$prefix"
  npm install --prefix "$prefix" --no-audit --no-fund --loglevel=error "$@" >&2
  echo "$prefix"
}

pack_candidate() {
  assert_equal "package version equals workspace version" "$CARGO_VERSION" "$PKG_VERSION"
  mkdir -p "$SCRATCH/pack"
  (cd "$ROOT" && npm pack ./npm --ignore-scripts --offline --loglevel=error --pack-destination "$SCRATCH/pack" >/dev/null)
  TARBALL="$SCRATCH/pack/$(echo "$NPM_PKG" | sed -e 's/^@//' -e 's#/#-#')-$PKG_VERSION.tgz"
  [[ -f "$TARBALL" ]] || fail "npm pack did not produce $TARBALL"
  local listing
  listing="$(tar -tzf "$TARBALL" | LC_ALL=C sort | tr '\n' ' ')"
  assert_equal "packed files" \
    "package/LICENSE package/README.md package/bin/formation.js package/package.json package/scripts/install-binary.js " \
    "$listing"
}

run_wrapper_checks() {
  local prefix="$1" binary="$2" expected_version="$3" cli
  cli="$prefix/node_modules/.bin/formation"
  [[ -x "$cli" ]] || fail "the installed package did not expose a formation command"
  export FORMATION_BINARY="$binary"
  assert_equal "formation --version" "formation $expected_version" "$("$cli" --version)"
  unset FORMATION_BINARY
}

case "$MODE" in
  package)
    pack_candidate
    prefix="$(install_into_prefix package --ignore-scripts "$TARBALL")"
    fixture="$SCRATCH/fixture-formation"
    cat > "$fixture" <<FIXTURE
#!/bin/sh
case "\$1" in
  --version) echo "formation $PKG_VERSION" ;;
  exit-status) exit "\$2" ;;
  *) for arg in "\$@"; do printf '[%s]\n' "\$arg"; done ;;
esac
FIXTURE
    chmod +x "$fixture"
    run_wrapper_checks "$prefix" "$fixture" "$PKG_VERSION"
    cli="$prefix/node_modules/.bin/formation"
    export FORMATION_BINARY="$fixture"
    assert_equal "argument forwarding" "$(printf '[a b]\n[--c]\n[]')" "$("$cli" 'a b' --c '')"
    status=0
    "$cli" exit-status 7 || status=$?
    assert_equal "exit status" "7" "$status"
    unset FORMATION_BINARY
    echo "PASS: local package check ($NPM_PKG@$PKG_VERSION)"
    ;;
  binary)
    pack_candidate
    prefix="$(install_into_prefix binary --ignore-scripts "$TARBALL")"
    run_wrapper_checks "$prefix" "$LOCAL_BINARY" "$PKG_VERSION"
    export FORMATION_BINARY="$LOCAL_BINARY" FORMATION_HOME="$SCRATCH/formation-home"
    assert_equal "group check" "$PLAN_SEATS" "$(plan_seats "$prefix/node_modules/.bin/formation")"
    echo "PASS: local binary check ($LOCAL_BINARY through $NPM_PKG@$PKG_VERSION)"
    ;;
  published)
    assert_semver "$VERSION"
    require_bin curl
    case "$(uname -m)" in
      arm64|aarch64) arch=aarch64 ;;
      x86_64|amd64) arch=x86_64 ;;
      *) fail "unsupported CPU architecture: $(uname -m)" ;;
    esac
    case "$(uname -s)" in
      Darwin) target="$arch-apple-darwin" ;;
      Linux) target="$arch-unknown-linux-gnu" ;;
    esac
    if command -v sha256sum >/dev/null 2>&1; then
      digest_of() { sha256sum "$1" | awk '{print $1}'; }
    else
      digest_of() { shasum -a 256 "$1" | awk '{print $1}'; }
    fi

    echo "--- step 1: the registry has $NPM_PKG@$VERSION ---"
    registry_version="$(npm view "$NPM_PKG@$VERSION" version)"
    assert_equal "registry version" "$VERSION" "$registry_version"

    echo "--- step 2: install it (postinstall downloads the binary; npm 12 defers that to the first run) ---"
    prefix="$(install_into_prefix published --foreground-scripts "$NPM_PKG@$VERSION")"
    package_dir="$prefix/node_modules/$NPM_PKG"
    assert_equal "installed package version" "$VERSION" "$(node -p "require('$package_dir/package.json').version")"

    echo "--- step 3: the binary is the release's, for this platform ---"
    cli="$prefix/node_modules/.bin/formation"
    assert_equal "formation --version" "formation $VERSION" "$("$cli" --version)"
    sidecar="$SCRATCH/sidecar"
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --retry 3 \
      --output "$sidecar" \
      "https://github.com/constellation-works/formation/releases/download/v$VERSION/formation-$target.sha256"
    assert_equal "installed binary SHA-256 equals the release sidecar" "$(tr -d '\n' < "$sidecar")" \
      "$(digest_of "$package_dir/binaries/formation")"

    echo "--- step 4: the command works in an isolated home ---"
    export FORMATION_HOME="$SCRATCH/formation-home"
    assert_equal "group check" "$PLAN_SEATS" "$(plan_seats "$cli")"
    echo "PASS: published smoke ($NPM_PKG@$VERSION on $target)"
    ;;
esac
