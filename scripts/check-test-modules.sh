#!/usr/bin/env bash
# scripts/check-test-modules.sh — STD-02 R19: every unit-test directory under
# `src/**/tests/` is declared (`mod tests;`) by its parent module, and every
# unit-test file inside it is declared in that directory's `mod.rs`.
# An undeclared module or file compiles to nothing, so its tests silently never run.
# A `tests/mod.rs` only wires modules: tests of a module's own file live in
# `tests/<source_file>.rs`, so `mod.rs` holds nothing but `mod` declarations.
# A `tests/` directory sits beside the source it tests: its parent is `src/`, holds a
# `mod.rs` or holds a source file of its own, and each `tests/<name>.rs` names a source file
# beside it (`<dir>/<name>.rs`) or the module itself when its directory has `mod.rs`.
# A directory made only to hold tests is refused: put them in `<parent>/tests/<file>.rs`.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0

# 1. Every `src/**/tests/` directory must be declared by its parent module.
while IFS= read -r test_dir; do
  parent_dir=$(dirname "$test_dir")
  candidates=()
  if [[ "$(basename "$parent_dir")" == "src" ]]; then
    [[ -f "$parent_dir/lib.rs" ]] && candidates+=("$parent_dir/lib.rs")
    [[ -f "$parent_dir/main.rs" ]] && candidates+=("$parent_dir/main.rs")
  else
    [[ -f "$parent_dir/mod.rs" ]] && candidates+=("$parent_dir/mod.rs")
    [[ -f "${parent_dir}.rs" ]] && candidates+=("${parent_dir}.rs")
  fi

  declared=0
  for parent in "${candidates[@]}"; do
    if grep -qE '^[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?mod[[:space:]]+tests[[:space:]]*;' "$parent"; then
      declared=1
      break
    fi
  done

  if [[ "$declared" -eq 0 ]]; then
    echo "test-modules: $test_dir is not declared by its parent module (add \`mod tests;\`)" >&2
    fail=1
  fi
done < <(find crates -path '*/src/*' -type d -name tests | sort)

# 2. Every `.rs` file inside a `tests/` directory must be declared in `tests/mod.rs`.
while IFS= read -r file; do
  dir=$(dirname "$file")
  name=$(basename "$file" .rs)
  [[ "$name" == "mod" ]] && continue
  if [[ ! -f "$dir/mod.rs" ]] || ! grep -qE "^[[:space:]]*mod[[:space:]]+${name}[[:space:]]*;" "$dir/mod.rs"; then
    echo "test-modules: $file is not declared in $dir/mod.rs (add \`mod $name;\`)" >&2
    fail=1
  fi
done < <(find crates -path '*/src/*' -path '*/tests/*' -name '*.rs' | sort)

# 3. Every `tests/mod.rs` holds only `mod` declarations (plus comments, blank lines and attributes).
while IFS= read -r file; do
  body=$(grep -vE '^[[:space:]]*(//.*|#!?\[.*\])?[[:space:]]*$' "$file" \
    | grep -vE '^[[:space:]]*(pub(\([^)]*\))?[[:space:]]+)?mod[[:space:]]+[A-Za-z_][A-Za-z0-9_]*[[:space:]]*;[[:space:]]*(//.*)?$' || true)
  if [[ -n "$body" ]]; then
    echo "test-modules: $file holds more than \`mod\` declarations; move the tests to tests/<source_file>.rs" >&2
    fail=1
  fi
done < <(find crates -path '*/src/*' -path '*/tests/mod.rs' | sort)

# 4. A `tests/` directory's parent is `src/`, holds a `mod.rs` or holds a source file of its own.
while IFS= read -r test_dir; do
  parent_dir=$(dirname "$test_dir")
  [[ "$(basename "$parent_dir")" == "src" ]] && continue
  [[ -f "$parent_dir/mod.rs" ]] && continue
  if [[ -z "$(find "$parent_dir" -maxdepth 1 -type f -name '*.rs' -print -quit)" ]]; then
    echo "test-modules: $test_dir sits in $parent_dir, which holds no source file of its own; move the tests to the parent module's tests/<source_file>.rs" >&2
    fail=1
  fi
done < <(find crates -path '*/src/*' -type d -name tests | sort)

# 5. Every `tests/<name>.rs` names a source file beside the `tests/` directory, or the module itself.
while IFS= read -r file; do
  [[ "$(basename "$(dirname "$file")")" == "tests" ]] || continue
  dir=$(dirname "$(dirname "$file")")
  name=$(basename "$file" .rs)
  [[ "$name" == "mod" ]] && continue
  [[ "$name" == "$(basename "$dir")" && -f "$dir/mod.rs" ]] && continue
  if [[ ! -f "$dir/$name.rs" ]]; then
    echo "test-modules: $file names no source file ($dir/$name.rs); name it after the file it tests" >&2
    fail=1
  fi
done < <(find crates -path '*/src/*' -path '*/tests/*' -name '*.rs' | sort)

if [[ "$fail" -eq 0 ]]; then
  echo "test-modules: ok"
fi
exit "$fail"
