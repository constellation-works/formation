#!/bin/sh

# Exercise the published STD-02 R53 schema-check example from docs/standards against isolated fixtures.
set -eu

repo_root=$(cd "$(dirname "$0")/.." && pwd)
checks_doc="$repo_root/docs/standards/STD-02-architecture-and-errors/rust/checks.md"
if [ ! -f "$checks_doc" ]; then
	printf 'missing standards checks doc: %s\n' "$checks_doc" >&2
	exit 1
fi

mkdir -p "$repo_root/.orbit/tmp"
scratch=$(mktemp -d "$repo_root/.orbit/tmp/r53-schema-check.XXXXXXXX")
cleanup() {
	chmod -R u+rwx "$scratch" 2>/dev/null || true
	rm -rf "$scratch"
}
trap cleanup EXIT

gate_cmd=$(python3 - "$checks_doc" <<'PY'
import re, sys

with open(sys.argv[1], encoding="utf-8") as f:
    for line in f:
        if line.startswith("| R53 |"):
            m = re.search(r"e\.g\. `([^`]+)`", line)
            if m:
                print(m.group(1))
                sys.exit(0)
sys.stderr.write("could not extract R53 example command from checks.md\n")
sys.exit(1)
PY
)

run_gate() {
	case_name=$1
	dir=$2
	shell_mode=$3
	expected_status=$4
	expected_stdout=$5
	expected_stderr=$6
	stdout_log="$scratch/$case_name-$shell_mode.stdout"
	stderr_log="$scratch/$case_name-$shell_mode.stderr"
	status=0

	if [ "$shell_mode" = "bash" ]; then
		if (cd "$dir" && bash -euo pipefail -c "$gate_cmd") >"$stdout_log" 2>"$stderr_log"; then
			:
		else
			status=$?
		fi
	else
		if (cd "$dir" && sh -eu -c "$gate_cmd") >"$stdout_log" 2>"$stderr_log"; then
			:
		else
			status=$?
		fi
	fi

	if [ "$status" -ne "$expected_status" ]; then
		printf '%s (%s): expected exit %s, got %s\n' "$case_name" "$shell_mode" "$expected_status" "$status" >&2
		cat "$stdout_log" >&2
		cat "$stderr_log" >&2
		exit 1
	fi
	if [ -n "$expected_stdout" ] && ! grep -Fq "$expected_stdout" "$stdout_log"; then
		printf '%s (%s): expected stdout missing: %s\n' "$case_name" "$shell_mode" "$expected_stdout" >&2
		cat "$stdout_log" >&2
		exit 1
	fi
	if [ -z "$expected_stdout" ] && [ -s "$stdout_log" ]; then
		printf '%s (%s): expected empty stdout, got:\n' "$case_name" "$shell_mode" >&2
		cat "$stdout_log" >&2
		exit 1
	fi
	if [ -n "$expected_stderr" ] && ! grep -Fq "$expected_stderr" "$stderr_log"; then
		printf '%s (%s): expected stderr missing: %s\n' "$case_name" "$shell_mode" "$expected_stderr" >&2
		cat "$stderr_log" >&2
		exit 1
	fi
	if [ -z "$expected_stderr" ] && [ -s "$stderr_log" ]; then
		printf '%s (%s): expected empty stderr, got:\n' "$case_name" "$shell_mode" >&2
		cat "$stderr_log" >&2
		exit 1
	fi
}

reset_fixture() {
	fx=$1
	chmod -R u+rwx "$fx" 2>/dev/null || true
	rm -rf "$fx"
	mkdir -p "$fx"
}

fx="$scratch/fixture"

# 1. Restricted visibility struct in src/schema/mod.rs must be reported and rejected.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
cat >"$fx/src/schema/mod.rs" <<'EOF'
pub(in crate::schema) struct Helper;
EOF
run_gate "restricted-visibility-struct" "$fx" sh 1 "src/schema/mod.rs:1:pub(in crate::schema) struct Helper;" "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"
run_gate "restricted-visibility-struct" "$fx" bash 1 "src/schema/mod.rs:1:pub(in crate::schema) struct Helper;" "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"

# 2. Extern ABI function in src/schema/mod.rs must be reported and rejected.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
cat >"$fx/src/schema/mod.rs" <<'EOF'
pub extern "C" fn helper() {}
EOF
run_gate "extern-abi-fn" "$fx" sh 1 'src/schema/mod.rs:1:pub extern "C" fn helper() {}' "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"
run_gate "extern-abi-fn" "$fx" bash 1 'src/schema/mod.rs:1:pub extern "C" fn helper() {}' "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"

# 3. Combined restricted visibility, unsafe, and extern ABI under crates/ must be rejected.
reset_fixture "$fx"
mkdir -p "$fx/crates/store/src/schema"
cat >"$fx/crates/store/src/schema/mod.rs" <<'EOF'
pub(in super::driver) unsafe extern "C-unwind" fn helper() {}
EOF
run_gate "crates-restricted-extern" "$fx" sh 1 'crates/store/src/schema/mod.rs:1:pub(in super::driver) unsafe extern "C-unwind" fn helper() {}' "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"

# 4. Restricted visibility enum and multiline visibility must be rejected.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
cat >"$fx/src/schema/mod.rs" <<'EOF'
pub(
    in crate::schema
)
enum Kind {
    A,
}
EOF
run_gate "multiline-visibility-enum" "$fx" sh 1 "src/schema/mod.rs:4:enum Kind {" "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"

# 5. Real definition after comment/string traps must still be rejected.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
cat >"$fx/src/schema/mod.rs" <<'EOF'
const MARKER: &str = "/*";
// /*
fn real_after_traps() {}
EOF
run_gate "real-after-traps" "$fx" sh 1 "src/schema/mod.rs:3:fn real_after_traps() {}" "schema/mod.rs defines a function, struct or enum (STD-02 §R53)"

# 6. Block-comment-only mention in an otherwise clean schema must pass.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
cat >"$fx/src/schema/mod.rs" <<'EOF'
/*
fn only_mentioned() {}
*/
mod steps;
pub(crate) const SCHEMA_VERSION: u32 = 1;
EOF
run_gate "block-comment-mention" "$fx" sh 0 "" ""
run_gate "block-comment-mention" "$fx" bash 0 "" ""

# 7. Nested block comments, line comments, strings, raw strings, char escapes, and fn pointer types must pass.
reset_fixture "$fx"
mkdir -p "$fx/crates/store/src/schema"
cat >"$fx/crates/store/src/schema/mod.rs" <<'EOF'
/* outer
/* inner */
pub(in crate::schema) struct OnlyInNestedComment;
*/
// pub extern "C" fn only_in_line_comment() {}
pub(crate) const DOC: &str = "pub struct OnlyInString;";
pub(crate) const RAW: &str = r#"
pub extern "C" fn only_in_raw_string() {}
"#;
pub(crate) const QUOTE: char = '"';
pub(crate) const ESC: char = '\\';
pub(crate) const STEP_FN: fn(&str) -> usize = step_impl;
EOF
run_gate "clean-comments-and-literals" "$fx" sh 0 "" ""

# 8. Absent scan roots must fail closed.
reset_fixture "$fx"
run_gate "absent-roots" "$fx" sh 1 "" "no src or crates (STD-02 §R53)"
run_gate "absent-roots" "$fx" bash 1 "" "no src or crates (STD-02 §R53)"

# 9. Broken symlink schema/mod.rs must fail closed as a scan error.
reset_fixture "$fx"
mkdir -p "$fx/src/schema"
ln -s "$fx/src/schema/missing.rs" "$fx/src/schema/mod.rs"
run_gate "broken-symlink-scan-error" "$fx" sh 1 "" "schema gate scan failed (STD-02 §R53)"

# 10. Unreadable schema/mod.rs and unreadable subdirectory must fail closed when non-root.
if [ "$(id -u)" -ne 0 ]; then
	reset_fixture "$fx"
	mkdir -p "$fx/src/schema"
	printf 'mod ok;\n' >"$fx/src/schema/mod.rs"
	chmod 000 "$fx/src/schema/mod.rs"
	run_gate "unreadable-file-scan-error" "$fx" sh 1 "" "schema gate scan failed (STD-02 §R53)"

	reset_fixture "$fx"
	mkdir -p "$fx/crates/locked/src/schema"
	printf 'mod ok;\n' >"$fx/crates/locked/src/schema/mod.rs"
	chmod 000 "$fx/crates/locked"
	run_gate "unreadable-dir-scan-error" "$fx" sh 1 "" "schema gate scan failed (STD-02 §R53)"
fi

# 11. Formation's own repository passes the published R53 check.
run_gate "formation-repo" "$repo_root" sh 0 "" ""

printf '%s\n' 'r53 schema check example regression passed'
