#!/usr/bin/env python3
"""Fixture tests for scripts/check-skill.py same-repository link and anchor checks."""

import importlib.util
from pathlib import Path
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


if __name__ == "__main__":
    unittest.main()
