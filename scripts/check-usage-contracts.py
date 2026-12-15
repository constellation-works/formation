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
import importlib.util
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "crates/formation/tests/goldens/output/usage-refusals.txt"
USAGE = ROOT / "docs/usage.md"
BEGIN = "<!-- usage-refusals:begin -->"
END = "<!-- usage-refusals:end -->"
REFRESH = "python3 scripts/check-usage-contracts.py --write"


def row_name(row):
    cells = [cell.strip() for cell in row.strip("|").split("|")]
    return cells[0] if cells else row


# Isolated Python omits the script directory from sys.path.
spec = importlib.util.spec_from_file_location("golden_table", Path(__file__).resolve().with_name("golden_table.py"))
golden_table = importlib.util.module_from_spec(spec)
spec.loader.exec_module(golden_table)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--write", action="store_true", help="regenerate the usage table from the golden")
    args = parser.parse_args()
    return golden_table.check(ROOT, GOLDEN, USAGE, BEGIN, END, REFRESH, "seed it from the docs table",
                              "docs", "usage refusals table ok", row_name, args.write)


if __name__ == "__main__":
    sys.exit(main())
