#!/usr/bin/env python3
"""Regression cases for the usage-refusal contract checker."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHECKER = ROOT / "scripts" / "check-usage-contracts.py"
SCRATCH = ROOT / ".orbit" / "tmp"
GOLDEN = Path("crates/formation/tests/goldens/output/usage-refusals.txt")
USAGE = Path("docs/usage.md")
BEGIN = "<!-- usage-refusals:begin -->"
END = "<!-- usage-refusals:end -->"
HEADER = "| Error or symptom | What to do |"
SEPARATOR = "| --- | --- |"
SYMPTOM = "`room_wide_binding` from `formation request settle <request>`"


def refusal_row(symptom, recovery):
    return f"| {symptom} | {recovery} |"


class UsageContractCases(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.root = Path(self.temp.name)
        self.checker = self.root / "scripts" / CHECKER.name
        self.checker.parent.mkdir(parents=True)
        shutil.copyfile(CHECKER, self.checker)
        shutil.copyfile(ROOT / "scripts/golden_table.py", self.checker.parent / "golden_table.py")
        self.golden = self.root / GOLDEN
        self.golden.parent.mkdir(parents=True)
        self.usage = self.root / USAGE
        self.usage.parent.mkdir(parents=True)

    def tearDown(self):
        self.temp.cleanup()

    def run_checker(self, expected_rows, found_rows):
        self.golden.write_text(
            "\n".join([HEADER, SEPARATOR, *expected_rows]) + "\n",
            encoding="utf-8",
        )
        self.usage.write_text(
            f"{BEGIN}\n{HEADER}\n{SEPARATOR}\n"
            + "\n".join(found_rows)
            + f"\n{END}\n",
            encoding="utf-8",
        )
        return subprocess.run(
            [sys.executable, "-I", str(self.checker)],
            cwd=self.root,
            capture_output=True,
            text=True,
            check=False,
        )

    def test_matching_rows_pass(self):
        rows = [
            refusal_row(SYMPTOM, "ask the admiral to settle it"),
            refusal_row("`not_authorized`", "settle it yourself"),
        ]

        result = self.run_checker(rows, rows)

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("usage refusals table ok: 2 rows match the golden", result.stdout)
        self.assertEqual(result.stderr, "")

    def test_changed_recovery_reports_one_differs_row(self):
        expected = refusal_row(SYMPTOM, "ask the admiral to settle it")
        found = refusal_row(SYMPTOM, "open a new request and retry")

        result = self.run_checker([expected], [found])

        diagnostics = [line for line in result.stderr.splitlines() if ": row " in line]
        self.assertEqual(result.returncode, 1)
        self.assertEqual(len(diagnostics), 1, result.stderr)
        self.assertIn(f"row {SYMPTOM}: differs", diagnostics[0])
        self.assertIn(f"expected {expected}", diagnostics[0])
        self.assertIn(f"found {found}", diagnostics[0])
        self.assertNotIn("missing from the docs", result.stderr)
        self.assertNotIn("not in the golden", result.stderr)

    def test_missing_row_is_reported(self):
        alpha = refusal_row("`alpha`", "recover alpha")
        beta = refusal_row("`beta`", "recover beta")

        result = self.run_checker([alpha, beta], [alpha])

        self.assertEqual(result.returncode, 1)
        self.assertIn("row `beta`: missing from the docs", result.stderr)
        self.assertNotIn("not in the golden", result.stderr)

    def test_extra_row_is_reported(self):
        alpha = refusal_row("`alpha`", "recover alpha")
        beta = refusal_row("`beta`", "recover beta")

        result = self.run_checker([alpha], [alpha, beta])

        self.assertEqual(result.returncode, 1)
        self.assertIn("row `beta`: not in the golden", result.stderr)
        self.assertNotIn("missing from the docs", result.stderr)

    def test_out_of_order_rows_are_reported(self):
        alpha = refusal_row("`alpha`", "recover alpha")
        beta = refusal_row("`beta`", "recover beta")

        result = self.run_checker([alpha, beta], [beta, alpha])

        self.assertEqual(result.returncode, 1)
        self.assertIn("rows are out of order or repeated", result.stderr)
        self.assertNotIn("missing from the docs", result.stderr)
        self.assertNotIn("not in the golden", result.stderr)


class BothCheckerCases(unittest.TestCase):
    def test_entry_points_in_isolation(self):
        configurations = (
            ("check-usage-contracts.py", "usage-refusals", "docs/usage.md", "docs"),
            ("check-request-routing-docs.py", "request-routing",
             "docs/design/delegated-authority/2_design.md", "design"),
        )
        SCRATCH.mkdir(parents=True, exist_ok=True)
        for script, name, document, location in configurations:
            with self.subTest(script=script), tempfile.TemporaryDirectory(dir=SCRATCH) as temp:
                root = Path(temp)
                scripts = root / "scripts"
                scripts.mkdir()
                for filename in (script, "golden_table.py"):
                    shutil.copyfile(ROOT / "scripts" / filename, scripts / filename)
                golden = root / "crates/formation/tests/goldens/output" / (name + ".txt")
                golden.parent.mkdir(parents=True)
                doc = root / document
                doc.parent.mkdir(parents=True, exist_ok=True)
                begin, end = f"<!-- {name}:begin -->", f"<!-- {name}:end -->"
                header = "| A | B | C |\n| --- | --- | --- |"
                alpha, beta = "| alpha | one | yes |", "| beta | two | yes |"
                expected = f"{header}\n{alpha}\n{beta}\n"
                golden.write_text(expected, encoding="utf-8")

                def invoke(body, *args, markers=(begin, end)):
                    doc.write_text(f"outer before\n{markers[0]}\n{body}\n{markers[1]}\nouter after\n", encoding="utf-8")
                    return subprocess.run([sys.executable, "-I", str(scripts / script), *args],
                                          cwd=root, capture_output=True, text=True, check=False)

                result = invoke(expected.rstrip())
                self.assertEqual(result.returncode, 0, result.stderr)
                cases = (
                    (f"{header}\n| alpha | one | changed |\n{beta}", "differs"),
                    (f"{header}\n{alpha}", f"missing from the {location}"),
                    (f"{expected.rstrip()}\n| extra | three | yes |", "not in the golden"),
                    (f"{expected.rstrip()}\n{beta}", "rows are out of order or repeated"),
                    (f"{header}\n{beta}\n{alpha}", "rows are out of order or repeated"),
                )
                for body, diagnostic in cases:
                    with self.subTest(diagnostic=diagnostic):
                        result = invoke(body)
                        self.assertEqual(result.returncode, 1)
                        self.assertIn(diagnostic, result.stderr)
                result = invoke(expected.rstrip(), markers=(end, begin))
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"{end} must follow {begin}", result.stderr)
                result = invoke("stale", "--write")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(doc.read_text(encoding="utf-8"),
                                 f"outer before\n{begin}\n{expected}{end}\nouter after\n")

                if name == "request-routing":
                    first, second = "| same | first | yes |", "| same | second | yes |"
                    golden.write_text(f"{header}\n{first}\n{second}\n", encoding="utf-8")
                    result = invoke(f"{header}\n{first}\n| same | second | changed |")
                    self.assertEqual(result.returncode, 1)
                    self.assertIn("row same / second: differs", result.stderr)
                    self.assertNotIn("row same / first:", result.stderr)


if __name__ == "__main__":
    unittest.main()
