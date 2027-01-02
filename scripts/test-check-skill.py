#!/usr/bin/env python3
"""Fixture tests for scripts/check-skill.py same-repository link and anchor checks."""

import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPTS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS_DIR))

SPEC = importlib.util.spec_from_file_location("check_skill_mod", SCRIPTS_DIR / "check-skill.py")
CHECK_SKILL = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(CHECK_SKILL)


def make_fixture(root: Path, ref_body: str) -> Path:
    docs = root / "docs"
    docs.mkdir(parents=True, exist_ok=True)
    (docs / "usage.md").write_text("# Usage\n\n### Closing a group\n", encoding="utf-8")

    skill = root / "plugin" / "skills" / "formation"
    refs = skill / "references"
    refs.mkdir(parents=True, exist_ok=True)
    (skill / "SKILL.md").write_text(
        "# Formation\n\nSee [close](references/close-out.md).\n",
        encoding="utf-8",
    )
    (refs / "close-out.md").write_text(ref_body, encoding="utf-8")
    return skill


class CheckSkillSameRepoTests(unittest.TestCase):
    def test_valid_same_repo_anchor_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See [usage](https://github.com/constellation-works/formation/blob/agent-main/docs/usage.md#closing-a-group).\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_valid_same_repo_autolink_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See <https://github.com/constellation-works/formation/blob/HEAD/docs/usage.md#closing-a-group>.\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_broken_same_repo_anchor_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See [usage](https://github.com/constellation-works/formation/blob/agent-main/docs/usage.md#closing-a-version-2-group).\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("same-repo link has no heading or anchor", errors[0])
            self.assertIn("#closing-a-version-2-group", errors[0])

    def test_missing_same_repo_file_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See [missing](https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x).\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("broken same-repo link", errors[0])

    def test_missing_same_repo_autolink_fails_like_inline_link(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        diagnostics = []
        for body in (f"See [missing]({url}).\n", f"See <{url}>.\n"):
            with tempfile.TemporaryDirectory() as tmp:
                skill = make_fixture(Path(tmp), body)
                errors, _ = CHECK_SKILL.check_skill(skill, repo_root=Path(tmp))
                self.assertEqual(len(errors), 1)
                self.assertIn("broken same-repo link", errors[0])
                diagnostics.append(errors[0].split(": broken same-repo link:", 1)[0])
        self.assertEqual(diagnostics[0], diagnostics[1])

    def test_invalid_same_repo_autolink_anchor_fails_like_inline_link(self):
        url = "https://github.com/constellation-works/formation/blob/agent-main/docs/usage.md#closing-a-version-2-group"
        diagnostics = []
        for body in (f"See [usage]({url}).\n", f"See <{url}>.\n"):
            with tempfile.TemporaryDirectory() as tmp:
                skill = make_fixture(Path(tmp), body)
                errors, _ = CHECK_SKILL.check_skill(skill, repo_root=Path(tmp))
                self.assertEqual(len(errors), 1)
                self.assertIn("same-repo link has no heading or anchor", errors[0])
                diagnostics.append(
                    errors[0].split(": same-repo link has no heading or anchor:", 1)[0]
                )
        self.assertEqual(diagnostics[0], diagnostics[1])

    def test_cli_rejects_missing_same_repo_autolink(self):
        url = "https://github.com/constellation-works/formation/blob/agent-main/docs/__missing_autolink_fixture__.md#x"
        results = []
        for body in (f"See [missing]({url}).\n", f"See <{url}>.\n"):
            with tempfile.TemporaryDirectory() as tmp:
                skill = make_fixture(Path(tmp), body)
                result = subprocess.run(
                    [sys.executable, str(SCRIPTS_DIR / "check-skill.py"), str(skill)],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("broken same-repo link", result.stderr)
                results.append(result.stderr.split(": broken same-repo link:", 1)[0])
        self.assertEqual(results[0], results[1])

    def test_same_repo_path_escape_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See [escape](https://github.com/constellation-works/formation/blob/agent-main/../outside.md).\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("same-repo link escapes repository", errors[0])

    def test_unrelated_external_link_is_ignored(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(
                root,
                "See [external](https://example.invalid/docs/page.md#missing-anchor).\n",
            )
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_external_and_code_autolinks_are_ignored(self):
        same_repo_url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = (
            "External <https://example.invalid/docs/missing.md#x>.\n\n"
            f"Inline code `<{same_repo_url}>`.\n\n"
            "```markdown\n"
            f"<{same_repo_url}>\n"
            "```\n"
        )
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_unpaired_backtick_does_not_hide_link_in_later_paragraph(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = f"A lone ` mark.\n\nSee [missing]({url}).\n\nRun `cmd`.\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("broken same-repo link", errors[0])

    def test_blank_blockquote_line_ends_code_span_search(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = f"> A lone ` mark.\n>\n> See [missing]({url}).\n>\n> Run `cmd`.\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("broken same-repo link", errors[0])

    def test_backslash_escaped_backticks_do_not_hide_link(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = f"\\`See [missing]({url})\\`.\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(len(errors), 1)
            self.assertIn("broken same-repo link", errors[0])

    def test_escaped_backslash_does_not_escape_code_span_delimiter(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = f"Path \\\\`See [missing]({url})` here.\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_real_code_span_after_stray_backtick_still_hides_link(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        body = f"A lone ` mark.\n\nUse `See [missing]({url})` here.\n"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            skill = make_fixture(root, body)
            errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
            self.assertEqual(errors, [])

    def test_unpaired_backtick_does_not_hide_link_past_block_start(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        cases = {
            "bullet list item": f"- A ` mark.\n- See [missing]({url}).\n- Run `cmd`.\n",
            "ordered list item": f"1. A ` mark.\n2. See [missing]({url}).\n3. Run `cmd`.\n",
            "blockquoted list item": f"> - A ` mark.\n> - See [missing]({url}).\n> - Run `cmd`.\n",
            "ATX heading": f"A ` mark.\n## See [missing]({url})\nRun `cmd`.\n",
            "table row": (
                "| Term | Note |\n| --- | --- |\n"
                f"| ` mark | x |\n| [missing]({url}) | y |\n| `cmd` | z |\n"
            ),
            "table row without leading pipe": (
                "Term | Note\n--- | ---\n"
                f"` mark | x\n[missing]({url}) | y\n`cmd` | z\n"
            ),
            "table after paragraph text": (
                f"A ` mark.\n| Term |\n| --- |\n| [missing]({url}) |\n| `cmd` |\n"
            ),
            "bullet list table": (
                "- | Term | Note |\n  | --- | --- |\n"
                f"  | ` mark | x |\n  | [missing]({url}) | y |\n  | `cmd` | z |\n"
            ),
            "ordered list table": (
                "1. | Term | Note |\n   | --- | --- |\n"
                f"   | ` mark | x |\n   | [missing]({url}) | y |\n   | `cmd` | z |\n"
            ),
            "ordered list table past column four": (
                "100. | Term | Note |\n     | --- | --- |\n"
                f"     | ` mark | x |\n     | [missing]({url}) | y |\n     | `cmd` | z |\n"
            ),
            "table with single-dash delimiter": (
                "Term | Note\n- | -\n"
                f"` mark | x\n[missing]({url}) | y\n`cmd` | z\n"
            ),
            "bullet list table with single-dash delimiter": (
                "- Term | Note\n  - | -\n"
                f"  ` mark | x\n  [missing]({url}) | y\n  `cmd` | z\n"
            ),
            "bullet list table after paragraph text": (
                f"A ` mark.\n- | Term | Note |\n  | --- | --- |\n  | [missing]({url}) | y |\n  | `cmd` | z |\n"
            ),
            "three-space blockquote after paragraph text": (
                f"A ` mark.\n   > See [missing]({url}).\n   > Run `cmd`.\n"
            ),
            "ordered item one after paragraph text": (
                f"A ` mark.\n1. See [missing]({url}).\nRun `cmd`.\n"
            ),
            "ordered list starting past one": (
                f"2. A ` mark.\n3. See [missing]({url}).\n4. Run `cmd`.\n"
            ),
            "ordered item after bullet item": f"- A ` mark.\n2. See [missing]({url}) `cmd`.\n",
            "ordered item after later list paragraph": (
                f"- Item.\n\n  A ` mark.\n2. See [missing]({url}) `cmd`.\n"
            ),
            "ordered item after blockquote": f"> A ` mark.\n2. See [missing]({url}) `cmd`.\n",
            "ordered list after ATX heading": (
                f"## Steps\n2. A ` mark.\n3. See [missing]({url}).\n4. Run `cmd`.\n"
            ),
            "ordered list after setext heading": (
                f"Steps\n---\n2. A ` mark.\n3. See [missing]({url}).\n4. Run `cmd`.\n"
            ),
            "blockquote after paragraph text": (
                f"A ` mark.\n> See [missing]({url}).\n> Run `cmd`.\n"
            ),
            "ordered item blockquote at column four": (
                f"10. A ` mark.\n    > See [missing]({url}).\n    > Run `cmd`.\n"
            ),
            "nested bullet blockquote at column four": (
                f"- Top\n  - A ` mark.\n    > See [missing]({url}).\n    > Run `cmd`.\n"
            ),
            "ordered item table after blank line": (
                "10. Item\n\n    | Term | Note |\n    | --- | --- |\n"
                f"    | ` mark | x |\n    | [missing]({url}) | y |\n    | `cmd` | z |\n"
            ),
            "nested bullet table after blank line": (
                "- Top\n  - Item\n\n    | Term | Note |\n    | --- | --- |\n"
                f"    | ` mark | x |\n    | [missing]({url}) | y |\n    | `cmd` | z |\n"
            ),
            "double-spaced ordered item table after blank line": (
                "1.  Item\n\n    | Term | Note |\n    | --- | --- |\n"
                f"    | ` mark | x |\n    | [missing]({url}) | y |\n    | `cmd` | z |\n"
            ),
            "nested ordered item table after blank line": (
                "- Outer\n  1. Item\n\n     | Term | Note |\n     | --- | --- |\n"
                f"     | ` mark | x |\n     | [missing]({url}) | y |\n     | `cmd` | z |\n"
            ),
            "outer quote after list-contained quote": (
                f"10. Item\n\n    > A ` mark.\n> See [missing]({url}). Run `cmd`.\n"
            ),
            "enclosing quote outer quote after list-contained quote": (
                f"> 10. Item\n>\n>     > A ` mark.\n> > See [missing]({url}). Run `cmd`.\n"
            ),
            "outer quote after list-contained nested quote": (
                f"10. Item\n\n    > > A ` mark.\n> See [missing]({url}). Run `cmd`.\n"
            ),
            "parent list quote after nested list-contained quote": (
                f"10. Item\n\n    - Sub\n\n      > A ` mark.\n    > See [missing]({url}). Run `cmd`.\n"
            ),
        }
        for name, body in cases.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                skill = make_fixture(root, body)
                errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
                self.assertEqual(len(errors), 1, name)
                self.assertIn("broken same-repo link", errors[0])

    def test_code_span_within_one_block_still_hides_link(self):
        url = "https://github.com/constellation-works/formation/blob/HEAD/docs/missing.md#x"
        cases = {
            "paragraph wrap": f"Use `See\n[missing]({url})` here.\n",
            "wrap before ordered marker": f"Use `See\n2. [missing]({url})` here.\n",
            "wrap before empty ordered marker": f"Use `See\n1.\n[missing]({url})` here.\n",
            "wrap before standalone pipe": f"Use `See\n| [missing]({url})` here.\n",
            "list item wrap before ordered marker": f"1. Use `See\n   2) [missing]({url})` here.\n",
            "blockquote wrap before ordered marker": f"> Use `See\n> 2. [missing]({url})` here.\n",
            "blockquote wrap before pipe": f"> Use `See\n| [missing]({url})` here.\n",
            "wrap before indented dashes": f"Use `See\n    ---\n[missing]({url})` here.\n",
            "wrap before four-space blockquote": f"Use `See\n    > [missing]({url})` here.\n",
            "wrap before tab-indented blockquote": f"Use `See\n\t> [missing]({url})` here.\n",
            "wrap before nested four-space blockquote": (
                f"> Use `See\n>     > [missing]({url})` here.\n"
            ),
            "wrap before four-space table": (
                f"Use `See\n    Term | Note\n    --- | ---\n[missing]({url})` here.\n"
            ),
            "wrap before four-space pipe table": (
                f"Use `See\n    | Term | Note |\n    | --- | --- |\n[missing]({url})` here.\n"
            ),
            "wrap before four-space single-dash table": (
                f"Use `See\n    Term | Note\n    - | -\n[missing]({url})` here.\n"
            ),
            "wrap before four-space delimiter only": (
                f"Use `See\nTerm | Note\n    --- | ---\n[missing]({url})` here.\n"
            ),
            "wrap before ordered marker with pipe table": (
                f"Use `See\n2. | Term | Note |\n   | --- | --- |\n[missing]({url})` here.\n"
            ),
            "list item wrap before four-space-past blockquote": (
                f"10. Use `See\n        > [missing]({url})` here.\n"
            ),
            "list item wrap before four-space-past table": (
                f"10. Use `See\n        | Term | Note |\n        | --- | --- |\n    [missing]({url})` here.\n"
            ),
            "list item wrap": f"- Use `See\n  [missing]({url})` here.\n",
            "blockquoted list item wrap": f"> - Use `See\n>   [missing]({url})` here.\n",
            "table cell": f"| Term | Note |\n| --- | --- |\n| `See [missing]({url})` | y |\n",
            "ATX heading": f"## Use `See [missing]({url})` here\n",
            "list item after stray backtick": (
                f"- A ` mark.\n- Use `See [missing]({url})` here.\n"
            ),
            "list-contained blockquote wrap": (
                f"10. Item\n\n    > Use `See\n    > [missing]({url})` here.\n"
            ),
            "enclosing quote list-contained blockquote wrap": (
                f"> 10. Item\n>\n>     > Use `See\n>     > [missing]({url})` here.\n"
            ),
            "list-contained blockquote list item wrap": (
                f"10. Item\n\n    > - Use `See\n    >   [missing]({url})` here.\n"
            ),
            "outer quote after list-contained header-like line": (
                f"10. Item\n\n    > A | B\n> --- | ---\n> Use `See\n> [missing]({url})` here.\n"
            ),
        }
        for name, body in cases.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                skill = make_fixture(root, body)
                errors, _ = CHECK_SKILL.check_skill(skill, repo_root=root)
                self.assertEqual(errors, [], name)


if __name__ == "__main__":
    unittest.main()
