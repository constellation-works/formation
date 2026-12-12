#!/usr/bin/env python3
"""Check the usage refusal table against its canonical golden.

The golden `crates/formation/tests/goldens/output/usage-refusals.txt`
holds the canonical rows of the "When something refuses" table in
`docs/usage.md`. The page embeds that table between
`<!-- usage-refusals:begin -->` and `<!-- usage-refusals:end -->`.
This check fails when the two differ and names the first differing row;
`--write` regenerates the page's table from the golden.
"""

import argparse
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "crates/formation/tests/goldens/output/usage-refusals.txt"
USAGE = ROOT / "docs/usage.md"
BEGIN = "<!-- usage-refusals:begin -->"
END = "<!-- usage-refusals:end -->"
REFRESH = "python3 scripts/check-usage-contracts.py --write"


def table_rows(text):
    return [line.rstrip() for line in text.strip().splitlines()]


def row_name(row):
    cells = [cell.strip() for cell in row.strip("|").split("|")]
    return " / ".join(cells[:2]) if len(cells) > 1 else row


def split_usage(text):
    """Return the text before, between and after the markers, or an error."""
    if text.count(BEGIN) != 1 or text.count(END) != 1:
        return None, f"{USAGE.relative_to(ROOT)}: needs exactly one {BEGIN} and one {END} marker"
    head, rest = text.split(BEGIN, 1)
    if END not in rest:
        return None, f"{USAGE.relative_to(ROOT)}: {END} must follow {BEGIN}"
    body, tail = rest.split(END, 1)
    return (head, body, tail), None


def compare(expected, found):
    errors = []
    if not expected:
        return ["golden table is empty"]
    if expected[:2] != found[:2]:
        errors.append(f"table header differs: expected {expected[:2]!r}, found {found[:2]!r}")
    expected_rows = {row_name(row): row for row in expected[2:]}
    found_rows = {row_name(row): row for row in found[2:]}
    for name, row in expected_rows.items():
        if name not in found_rows:
            errors.append(f"row {name}: missing from the docs; expected {row}")
        elif found_rows[name] != row:
            errors.append(f"row {name}: differs; expected {row}, found {found_rows[name]}")
    for name, row in found_rows.items():
        if name not in expected_rows:
            errors.append(f"row {name}: not in the golden; found {row}")
    if not errors and expected != found:
        errors.append("rows are out of order or repeated")
    if not errors and len(expected) != len(found):
        errors.append(f"row count differs: expected {len(expected)} lines, found {len(found)} lines")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--write", action="store_true", help="regenerate the usage table from the golden")
    args = parser.parse_args()

    if not GOLDEN.is_file():
        print(f"missing {GOLDEN.relative_to(ROOT)}; seed it from the docs table", file=sys.stderr)
        return 1
    expected = table_rows(GOLDEN.read_text(encoding="utf-8"))
    parts, error = split_usage(USAGE.read_text(encoding="utf-8"))
    if error:
        print(error, file=sys.stderr)
        return 1
    head, body, tail = parts
    if args.write:
        USAGE.write_text(head + BEGIN + "\n" + "\n".join(expected) + "\n" + END + tail, encoding="utf-8")
        print(f"wrote {len(expected) - 2} rows to {USAGE.relative_to(ROOT)}")
        return 0
    errors = compare(expected, table_rows(body))
    if errors:
        for message in errors:
            print(f"{USAGE.relative_to(ROOT)}: {message}", file=sys.stderr)
        print(f"refresh with {REFRESH}", file=sys.stderr)
        return 1
    print(f"usage refusals table ok: {len(expected) - 2} rows match the golden")
    return 0


if __name__ == "__main__":
    sys.exit(main())
