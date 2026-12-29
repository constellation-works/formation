#!/usr/bin/env python3
"""Exercise the document date gate in disposable Git checkouts."""

from datetime import datetime, timezone
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parent
CHECKER = "check-doc-frontmatter.py"
CREATED = "2020-01-01"
OLD = "2020-02-02"


def page(updated=OLD, body="original", created=CREATED, title=None, summary=None, validated=None):
    fields = ""
    if title is not None:
        fields += f"title: {title}\n"
    if summary is not None:
        fields += f"summary: {summary}\n"
    if validated is not None:
        fields += f"last_validated: {validated}\n"
    return f"---\n{fields}created_date: {created}\nupdated_date: {updated}\n---\n{body}\n"


class DocumentDates(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.env = {"PATH": os.environ["PATH"], "HOME": temp.name, "GIT_CONFIG_NOSYSTEM": "1"}
        scripts = self.root / "scripts"
        scripts.mkdir()
        for name in (CHECKER, "doc_field.py"):
            shutil.copyfile(SCRIPTS / name, scripts / name)
        self.git("init", "-q", "-b", "topic")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True, timeout=15)

    def commit(self):
        self.git("add", ".")
        self.git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                 "commit", "-qm", "fixture")

    def write(self, text, path="docs/a page.md"):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text, encoding="utf-8")

    def check(self, *args, error=None, **env):
        result = subprocess.run(
            [sys.executable, "-B", "scripts/" + CHECKER, *args],
            cwd=self.root, env={**self.env, **env}, capture_output=True, text=True, timeout=15,
        )
        self.assertEqual(result.returncode, int(error is not None), result.stderr + result.stdout)
        if error:
            self.assertIn(error, result.stderr)
        return result.stderr

    def test_dates_without_history(self):
        self.write(page("2020-02-29"))
        self.write(page(title="Guide", summary="A summary."), "docs/titled.md")
        self.write("plain Markdown\n", "README.md")
        self.write("---\nname: formation\n---\n", "plugin/skills/formation/SKILL.md")
        for path in ("CHANGELOG.md", "docs/standards/example.md"):
            self.write("---\ncreated: invalid\n---\n", path)
        self.write(page("YYYY-MM-DD", created="YYYY-MM-DD"), "docs/design/_templates/model.md")
        self.check()
        invalid = ("", "2020-2-01", "2023-02-29", "20200102", "YYYY-MM-DD")
        for key, old in (("created_date", CREATED), ("updated_date", OLD)):
            self.write(page().replace(f"{key}: {old}\n", ""), f"missing-{key}.md")
            for value in invalid:
                self.write(page().replace(old, value), f"{key}-{value}.md")
        for key in ("created", "updated", "last_updated"):
            self.write(page().replace("---\n", f"---\n{key}:\n", 1), key + ".md")
        errors = self.check(error="created_date")
        for key in ("created_date", "updated_date"):
            self.assertIn(f"missing-{key}.md: {key}", errors)
            for value in invalid:
                self.assertIn(f"{key}-{value}.md: {key}", errors)
        for key in ("created", "updated", "last_updated"):
            self.assertIn(f"{key}.md: legacy key {key}", errors)

    def test_explicit_base_and_unchanged_body(self):
        self.write(page())
        self.commit()
        self.write(page(title="Guide"))
        self.check("--base", "HEAD", FORMATION_DOC_BASE="invalid",
                   error="title changed without refreshing")
        self.write(page(created="2019-12-31"))
        self.check(error="created_date must stay", FORMATION_DOC_BASE="HEAD")
        self.write(page(body="edited"))
        self.check("--base", "HEAD", error="body changed")
        self.write(page("2020-02-03", "edited"))
        self.check("--base", "HEAD")
        self.check("--base", "missing-ref", error="document date check failed")
        self.git("mv", "docs/a page.md", "docs/renamed page.md")
        self.write(page(body="edited"), "docs/renamed page.md")
        self.check("--base", "HEAD", error="renamed page.md: body changed")

    def test_metadata_edits_need_refreshed_date(self):
        self.write(page(title="Guide", summary="Original.", validated="2020-02-02"))
        self.commit()
        self.write(page(title="Guide", summary="Edited.", validated="2020-02-02"))
        self.check("--base", "HEAD", error="summary changed without refreshing")
        self.write(page(title="Handbook", summary="Original.", validated="2020-02-02"))
        self.check("--base", "HEAD", error="title changed without refreshing")
        self.write(page("2020-02-03", title="Handbook", summary="Edited.", validated="2020-02-02"))
        self.check("--base", "HEAD")
        self.write(page(validated="2020-02-03", title="Guide", summary="Original."))
        self.check("--base", "HEAD")
        today = datetime.now(timezone.utc).date().isoformat()
        self.write(page(today, title="Guide", summary="Original."))
        self.commit()
        self.write(page(today, title="Guide", summary="Edited today."))
        self.check("--base", "HEAD")

    def test_two_edits_today(self):
        today = datetime.now(timezone.utc).date().isoformat()
        self.write(page())
        self.commit()
        self.git("branch", "agent-main")
        self.write(page(today, "first edit"))
        self.check()
        self.commit()
        self.write(page(today, "second edit"))
        self.check("--base", "HEAD")
        self.check()

    def test_committed_changes_and_merge_base(self):
        self.write(page())
        self.commit()
        self.write(page(body="stale"))
        self.commit()
        self.check(error="body changed")  # HEAD~1
        self.git("update-ref", "refs/remotes/origin/agent-main", "HEAD~1")
        self.git("branch", "agent-main")
        self.check(error="body changed")  # remote takes precedence
        self.write(page("2020-02-03", "fixed"))
        self.check()
        self.write("no header\n")
        self.check(error="frontmatter removed")

    def test_shallow_candidate_with_event_base(self):
        origin = self.root / "origin.git"
        work = self.root / "work"
        shallow = self.root / "shallow"
        subprocess.run(["git", "init", "-q", "--bare", "-b", "agent-main", str(origin)],
                       env=self.env, check=True, timeout=15)
        work.mkdir()
        def git_in(cwd, *args):
            return subprocess.run(["git", *args], cwd=cwd, env=self.env,
                                  capture_output=True, text=True, check=True, timeout=15).stdout.strip()
        git_in(work, "init", "-q", "-b", "agent-main")
        (work / "scripts").mkdir()
        for name in (CHECKER, "doc_field.py"):
            shutil.copyfile(SCRIPTS / name, work / "scripts" / name)
        doc = work / "docs" / "a page.md"
        doc.parent.mkdir(parents=True)
        doc.write_text(page(), encoding="utf-8")
        git_in(work, "add", ".")
        git_in(work, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
               "commit", "-qm", "base")
        base = git_in(work, "rev-parse", "HEAD")
        git_in(work, "remote", "add", "origin", f"file://{origin}")
        git_in(work, "push", "-q", "origin", "agent-main")
        doc.write_text(page(body="stale"), encoding="utf-8")
        git_in(work, "add", ".")
        git_in(work, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
               "commit", "-qm", "stale")
        head = git_in(work, "rev-parse", "HEAD")
        git_in(work, "push", "-q", "origin", "agent-main:refs/heads/topic")

        shallow.mkdir()
        git_in(shallow, "init", "-q")
        git_in(shallow, "remote", "add", "origin", f"file://{origin}")
        git_in(shallow, "fetch", "-q", "--no-tags", "--depth=1", "origin", head)
        git_in(shallow, "checkout", "-q", "--detach", "FETCH_HEAD")

        def run(extra_env):
            return subprocess.run(
                [sys.executable, "-B", "scripts/" + CHECKER],
                cwd=shallow, env={**self.env, **extra_env},
                capture_output=True, text=True, timeout=15,
            )

        no_base = run({})
        self.assertEqual(no_base.returncode, 0, no_base.stderr + no_base.stdout)
        self.assertIn("no comparison base", no_base.stdout)

        missing = run({"FORMATION_DOC_BASE": base})
        self.assertNotEqual(missing.returncode, 0, missing.stderr + missing.stdout)
        self.assertIn("document date check failed", missing.stderr)

        git_in(shallow, "fetch", "-q", "--no-tags", "--depth=1", "origin", base)
        fetched = run({"FORMATION_DOC_BASE": base})
        self.assertEqual(fetched.returncode, 1, fetched.stderr + fetched.stdout)
        self.assertIn("body changed", fetched.stderr)


if __name__ == "__main__":
    unittest.main()
