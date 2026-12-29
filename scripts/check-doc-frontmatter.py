#!/usr/bin/env python3
"""Validate project document dates and compare edited bodies with a Git base."""

import argparse
from datetime import date, datetime, timezone
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from doc_field import read_fields

ROOT = Path(__file__).resolve().parent.parent
# The shipped skill has a provider manifest, checked by check-skill.py.
EXEMPT = {"CHANGELOG.md", "plugin/skills/formation/SKILL.md"}
LEGACY = re.compile(r"^(created|updated|last_updated)\s*:", re.MULTILINE)


def git(*args, optional=False):
    result = subprocess.run(
        ["git", *args], cwd=ROOT, stdout=subprocess.PIPE, check=not optional
    )
    return result.stdout if result.returncode == 0 else b""


def comparison_base(requested):
    if requested is not None:
        return git("rev-parse", "--verify", "--end-of-options", requested + "^{commit}").decode().strip()
    for ref in ("origin/agent-main", "agent-main", "HEAD~1"):
        if git("rev-parse", "--verify", "--quiet", ref, optional=True):
            base = git("merge-base", "HEAD", ref, optional=True)
            if base:
                return base.decode().strip()
    return None


def changed_paths(base):
    """Map modified or renamed files to their old names, including unstaged edits."""
    changes = git("diff", "--name-status", "-z", "--find-renames", "--diff-filter=MR",
                  base, "--", "*.md")
    parts = iter(os.fsdecode(changes).split("\0")[:-1])
    for status in parts:
        old = next(parts)
        new = next(parts) if status.startswith("R") else old
        yield new, old


def document(path):
    fields = read_fields(path)
    if fields is None:
        return None
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    end = next(i for i in range(1, len(lines)) if lines[i].rstrip("\n") == "---")
    return fields, "".join(lines[1:end]), "".join(lines[end + 1:])


def errors(name, current, previous, today):
    if current is None:
        if previous is not None:
            yield "project frontmatter removed or unterminated"
        return
    fields, header, body = current
    template = name.startswith("docs/design/_templates/")
    for key in LEGACY.findall(header):
        yield f"legacy key {key} is not allowed"
    for key in ("created_date", "updated_date"):
        value = fields.get(key, "")
        if template and value == "YYYY-MM-DD":
            continue
        try:
            if date.fromisoformat(value).isoformat() != value:
                raise ValueError
        except ValueError:
            yield f"{key} must be a calendar date in YYYY-MM-DD format"
    if previous is None:
        return
    old, _, old_body = previous
    if fields.get("created_date") != old.get("created_date"):
        yield "created_date must stay unchanged"
    updated = fields.get("updated_date")
    if template and updated == "YYYY-MM-DD":
        return
    if updated != old.get("updated_date") or updated == today:
        return
    if body != old_body:
        yield "body changed without refreshing updated_date (use today's UTC date)"
        return
    # last_validated records checking, not content (STD-09 R30); created_date is enforced above.
    changed = sorted(
        key for key in fields.keys() | old.keys()
        if key not in ("created_date", "updated_date", "last_validated")
        and fields.get(key) != old.get(key)
    )
    if changed:
        yield f"{', '.join(changed)} changed without refreshing updated_date (use today's UTC date)"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", default=os.environ.get("FORMATION_DOC_BASE"),
                        help="Git commit to compare with (default: FORMATION_DOC_BASE or merge base)")
    args = parser.parse_args()
    if (ROOT / ".git").exists():
        base = comparison_base(args.base)
        names = os.fsdecode(git("ls-files", "-co", "--exclude-standard", "-z", "--", "*.md"))
        paths = names.split("\0")[:-1]
    else:
        if args.base is not None:
            parser.error("a comparison base requires a Git checkout")
        base = None
        paths = [path.relative_to(ROOT).as_posix() for path in ROOT.rglob("*.md")]
    changes = dict(changed_paths(base)) if base else {}
    today = datetime.now(timezone.utc).date().isoformat()
    failed = False
    with tempfile.TemporaryDirectory() as directory:
        snapshot = Path(directory) / "previous.md"
        for name in sorted(paths):
            path = ROOT / name
            if name in EXEMPT or name.startswith("docs/standards/") or path.is_symlink() or not path.is_file():
                continue
            previous = None
            if name in changes:
                snapshot.write_bytes(git("show", f"{base}:{changes[name]}"))
                previous = document(snapshot)
            for message in errors(name, document(path), previous, today):
                print(f"{name}: {message}", file=sys.stderr)
                failed = True
    if not failed:
        print(f"document dates ok ({'base ' + base if base else 'no comparison base'})")
    return int(failed)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError, UnicodeError) as error:
        sys.exit(f"document date check failed: {error}")
