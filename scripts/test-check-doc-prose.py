#!/usr/bin/env python3
"""Regression cases for the STD-09 prose ratchet."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUARD = Path("scripts/check-doc-prose.py")
CHECKER = Path("docs/standards/STD-09-project-docs/checks/project-docs.py")
BASELINE = Path("scripts/doc-prose-baseline.txt")
SCRATCH = ROOT / ".orbit" / "tmp"
PAGE = "docs/guide.md"


def words(count):
    return " ".join(["word"] * count)


def page(*blocks):
    """A guide whose first block starts on line 3; a blank line parts blocks."""
    return "# Guide\n\n" + "\n\n".join(blocks) + "\n"


def paragraph(count):
    return words(count)


def item(count):
    return "- " + words(count)


def table(count):
    """One body cell of `count` words, on the third line of the table."""
    return f"| Head |\n| --- |\n| {words(count)} |"


def long_page(linked, sections, total=1300):
    """A page of `total` words whose contents list links the first `linked` sections."""
    names = [f"part{number}" for number in range(sections)]
    contents = [f"- [{name}](#{name})" for name in names[:linked]]
    lines = ["# Guide", "", *contents, ""]
    for name in names:
        lines += [f"## {name}", ""]
    text = "\n".join(lines)
    # Filler comes in short paragraphs so that only §R36 can warn.
    left = total - len(text.split())
    while left > 0:
        text += "\n" + words(min(left, 50)) + "\n"
        left -= 50
    return text


class DocProseCases(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for source in (GUARD, CHECKER):
            (self.root / source).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / source, self.root / source)

    def run_guard(self, text, rows):
        (self.root / PAGE).write_text(text, encoding="utf-8")
        (self.root / BASELINE).write_text(
            "# comment\n" + "".join(f"{PAGE} {row}\n" for row in rows), encoding="utf-8"
        )
        return self.run_again()

    def run_again(self):
        return subprocess.run(
            [sys.executable, "-B", "-I", str(self.root / GUARD)],
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )

    def test_pages_within_the_baseline_pass(self):
        cases = {
            "at every cap": (page(paragraph(80), item(60), table(40)), []),
            "1200 words with no list": (long_page(0, 2, total=1200), []),
            "matching": (
                page(paragraph(90), paragraph(90), item(70), table(50)),
                ["paragraph 90", "paragraph 90", "list-item 70", "table-cell 50"],
            ),
            "matching contents": (long_page(1, 3), ["contents 2"]),
        }
        for name, (text, rows) in cases.items():
            with self.subTest(name):
                result = self.run_guard(text, rows)

                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, "doc-prose: ok\n")

    def test_improved_pages_pass_and_are_reported(self):
        cases = {
            "shorter block": (page(paragraph(90)), ["paragraph 100"], "paragraph", "90"),
            "block removed": (page(paragraph(90)), ["paragraph 100", "paragraph 90"], "paragraph", "90"),
            "debt cleared": (page(paragraph(10)), ["table-cell 50"], "table-cell", "none"),
            "more sections linked": (long_page(2, 3), ["contents 3"], "contents", "1"),
        }
        for name, (text, rows, kind, now) in cases.items():
            with self.subTest(name):
                result = self.run_guard(text, rows)

                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"{PAGE} {kind} improved; lower its baseline rows to: {now}\n", result.stdout)

    def test_new_and_worsened_warnings_fail(self):
        # Each case names the line, rule, count and cap the failure must give.
        cases = {
            "new paragraph": (page(paragraph(81)), [], ":3: STD-09 §R39: paragraph of 81 words (cap 80)"),
            "new list item": (page(item(61)), [], ":3: STD-09 §R39: list item of 61 words (cap 60)"),
            "new table cell": (page(table(41)), [], ":5: STD-09 §R39: table cell of 41 words (cap 40)"),
            "longer block": (page(paragraph(91)), ["paragraph 90"], ":3: STD-09 §R39: paragraph of 91 words (cap 80)"),
            # The page's longest block and block count both stay as they were.
            "longer block behind the longest": (
                page(paragraph(200), paragraph(95)),
                ["paragraph 200", "paragraph 90"],
                ":5: STD-09 §R39: paragraph of 95 words (cap 80)",
            ),
            "one more block": (
                page(paragraph(90), paragraph(85)),
                ["paragraph 90"],
                ":5: STD-09 §R39: paragraph of 85 words (cap 80)",
            ),
            "one more duplicate-length block": (
                page(paragraph(90), paragraph(90)),
                ["paragraph 90"],
                ":5: STD-09 §R39: paragraph of 90 words (cap 80)",
            ),
            "another kind's row": (
                page(item(70)),
                ["paragraph 90"],
                ":3: STD-09 §R39: list item of 70 words (cap 60)",
            ),
            "new long page": (long_page(0, 2), [], ":4: STD-09 §R36: 1300 words (cap 1200"),
            "one more unlinked section": (long_page(1, 3), ["contents 1"], "2 sections unlinked, baseline 1"),
        }
        for name, (text, rows, expected) in cases.items():
            with self.subTest(name):
                result = self.run_guard(text, rows)

                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                self.assertIn(f"doc-prose: {PAGE}:", result.stderr)
                self.assertIn(expected, result.stderr)

    def test_improved_rank_does_not_get_reported_with_a_worsened_rank(self):
        result = self.run_guard(
            page(paragraph(95), paragraph(105)),
            ["paragraph 100", "paragraph 100"],
        )

        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertNotIn(f"{PAGE}:3:", result.stderr)
        self.assertIn(
            f"{PAGE}:5: STD-09 §R39: paragraph of 105 words (cap 80)",
            result.stderr,
        )

    def test_unreadable_inputs_fail_closed(self):
        cases = {
            "short row": (["paragraph"], "not <path> <kind> <number>"),
            "unknown kind": (["sentence 90"], "unknown kind sentence"),
            "bad number": (["paragraph 090"], "invalid number 090"),
            "row under the cap": (["paragraph 80"], "not over the paragraph cap of 80"),
            "second contents row": (["contents 1", "contents 9"], "a second contents row"),
        }
        for name, (rows, expected) in cases.items():
            with self.subTest(name):
                result = self.run_guard(page(paragraph(10)), rows)

                self.assertEqual(result.returncode, 2, result.stdout)
                self.assertIn(expected, result.stderr)
        for missing in (BASELINE, CHECKER):
            with self.subTest(missing=missing.name):
                self.run_guard(page(paragraph(10)), [])
                (self.root / missing).unlink()

                result = self.run_again()

                self.assertEqual(result.returncode, 2, result.stdout)
                self.assertIn("doc-prose: cannot run", result.stderr)


if __name__ == "__main__":
    unittest.main()
