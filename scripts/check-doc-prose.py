#!/usr/bin/env python3
"""Ratchet the STD-09 word caps (§R39) and contents lists (§R36).

The vendored `docs/standards/STD-09-project-docs/checks/project-docs.py` warns
and always exits 0. This guard loads it unchanged, lets it decide which pages
and blocks warn, and fails when a page goes past what
`scripts/doc-prose-baseline.txt` records:

- §R39: for one page and kind of block, more blocks over the cap than rows, or
  a block longer than the row of the same rank. Each block is compared, not
  only the longest, so growth behind a longer block still fails.
- §R36: a long page whose contents list leaves out more sections than its row,
  or one with no row at all.

A page that improves passes and is reported, so its rows can be lowered. The
guard fails closed (exit 2) when the checker or the baseline cannot be read.
"""

import importlib.util
import os
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
CHECKER = ROOT / "docs/standards/STD-09-project-docs/checks/project-docs.py"
BASELINE = ROOT / "scripts/doc-prose-baseline.txt"
CONTENTS = "contents"  # the baseline's kind for a §R36 row
ROW_NUMBER = re.compile(r"[1-9][0-9]{0,8}")


class CannotRun(Exception):
    pass


def load_checker():
    if not CHECKER.is_file():
        raise CannotRun(f"the STD-09 checker is missing: {CHECKER.relative_to(ROOT)}")
    # A bytecode cache would be a new file inside the read-only vendored folder.
    sys.dont_write_bytecode = True
    spec = importlib.util.spec_from_file_location("project_docs", CHECKER)
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)
    return checker


def read_baseline(caps):
    """The rows as {(path, kind): [numbers]}, from `<path> <kind> <number>`."""
    rows = {}
    for at, line in enumerate(BASELINE.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        where = f"{BASELINE.relative_to(ROOT)}:{at}"
        fields = line.rsplit(None, 2)
        if len(fields) != 3:
            raise CannotRun(f"{where}: not <path> <kind> <number>")
        path, kind, number = fields
        if kind != CONTENTS and kind not in caps:
            raise CannotRun(f"{where}: unknown kind {kind}")
        if not ROW_NUMBER.fullmatch(number):
            raise CannotRun(f"{where}: invalid number {number}")
        if kind != CONTENTS and int(number) <= caps[kind]:
            raise CannotRun(f"{where}: {number} words is not over the {kind} cap of {caps[kind]}; remove the row")
        if kind == CONTENTS and (path, kind) in rows:
            raise CannotRun(f"{where}: a second {CONTENTS} row for {path}")
        rows.setdefault((path, kind), []).append(int(number))
    return rows


def read_warnings(checker):
    """What the checker warns on now: {(path, kind): [(number, line, detail)]}."""
    pages = checker.read_pages()
    found = {}
    for rule, path, _, _ in checker.check(pages):
        if rule == 39:
            for line, kind, words in checker.blocks(pages[path]):
                if words > checker.CAPS[kind]:
                    found.setdefault((path, kind.replace(" ", "-")), []).append((words, line, None))
        elif rule == 36:
            page = pages[path]
            unlinked = len(checker.needs_contents(page))
            # The list belongs above the first section it would link.
            line = next(at for at, title in page.sections() if title.lower() not in checker.CONTENTS)
            detail = f"{page.words()} words (cap {checker.LONG} without a full contents list)"
            found[(path, CONTENTS)] = [(unlinked, line, detail)]
    return found


def violations(path, kind, now, allowed, caps):
    """The failure lines for one page and kind; none when within its rows."""
    current = sorted((number for number, _, _ in now), reverse=True)
    baseline = sorted(allowed, reverse=True)
    if len(current) <= len(baseline) and all(new <= old for new, old in zip(current, baseline)):
        return []
    if kind == CONTENTS:
        unlinked, line, detail = now[0]
        was = f"baseline {baseline[0]}" if baseline else "not in the baseline"
        return [f"{path}:{line}: STD-09 §R36: {detail}; {unlinked} sections unlinked, {was}"]
    # The check above pairs sorted blocks and rows by rank. Use that same
    # pairing to choose locations, including when duplicate lengths are added.
    over = [
        (words, line)
        for rank, (words, line, _) in enumerate(
            sorted(now, key=lambda block: block[0], reverse=True)
        )
        if rank >= len(baseline) or words > baseline[rank]
    ]
    name = kind.replace("-", " ")
    total = f"{len(current)} over the cap on this page, baseline {len(baseline)}"
    return [
        f"{path}:{line}: STD-09 §R39: {name} of {words} words (cap {caps[kind]}) "
        f"is new or longer than the baseline allows; {total}"
        for words, line in sorted(over, key=lambda block: block[1])
    ]


def main():
    if len(sys.argv) > 1:
        print("usage: check-doc-prose.py", file=sys.stderr)
        return 2
    try:
        # The checker reads docs/ and README.md relative to the current folder.
        os.chdir(ROOT)
        if not Path("docs").is_dir():
            raise CannotRun("docs/ is missing")
        checker = load_checker()
        caps = {kind.replace(" ", "-"): cap for kind, cap in checker.CAPS.items()}
        baseline = read_baseline(caps)
        found = read_warnings(checker)
    except (CannotRun, OSError, UnicodeError) as error:
        print(f"doc-prose: cannot run: {error}", file=sys.stderr)
        return 2

    failed = False
    for path, kind in sorted(set(found) | set(baseline)):
        now = found.get((path, kind), [])
        allowed = baseline.get((path, kind), [])
        lines = violations(path, kind, now, allowed, caps)
        if lines:
            failed = True
            for line in lines:
                print(f"doc-prose: {line}", file=sys.stderr)
            continue
        current = sorted((number for number, _, _ in now), reverse=True)
        if current != sorted(allowed, reverse=True):
            rows = ", ".join(map(str, current)) or "none"
            print(f"doc-prose: {path} {kind} improved; lower its baseline rows to: {rows}")
    if failed:
        print(
            "doc-prose: shorten the block or complete the contents list; "
            "scripts/doc-prose-baseline.txt records only existing debt",
            file=sys.stderr,
        )
        return 1
    print("doc-prose: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
