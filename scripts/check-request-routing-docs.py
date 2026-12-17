#!/usr/bin/env python3
"""Check the design's request-routing table against the CLI-derived golden.

The golden `crates/formation/tests/goldens/output/request-routing.txt` is
written by the `request_routing_golden` test from what `formation request open`
and `request pass` do for each seat. The delegated-authority design embeds that
table between `<!-- request-routing:begin -->` and `<!-- request-routing:end -->`.
This check fails when the two differ and names the first differing row;
`--write` regenerates the design's table from the golden.
"""

import argparse
import importlib.util
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "crates/formation/tests/goldens/output/request-routing.txt"
DESIGN = ROOT / "docs/design/delegated-authority/2_design.md"
BEGIN = "<!-- request-routing:begin -->"
END = "<!-- request-routing:end -->"
REFRESH = "make goldens UPDATE=1, then python3 scripts/check-request-routing-docs.py --write"


def row_name(row):
    cells = [cell.strip() for cell in row.strip("|").split("|")]
    return " / ".join(cells[:2]) if len(cells) > 1 else row


# Isolated Python omits the script directory from sys.path.
spec = importlib.util.spec_from_file_location("golden_table", Path(__file__).resolve().with_name("golden_table.py"))
golden_table = importlib.util.module_from_spec(spec)
spec.loader.exec_module(golden_table)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--write", action="store_true", help="regenerate the design table from the golden")
    args = parser.parse_args()
    return golden_table.check(ROOT, GOLDEN, DESIGN, BEGIN, END, REFRESH, f"run {REFRESH}",
                              "design", "request routing table ok", row_name, args.write)


if __name__ == "__main__":
    sys.exit(main())
