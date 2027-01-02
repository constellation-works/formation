#!/usr/bin/env python3
"""Check the Formation skill budgets and links."""

import argparse
import re
import string
from pathlib import Path
from urllib.parse import unquote, urlsplit
from markdown_link import heading_anchors, local_links, without_code

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SKILL = ROOT / "plugin" / "skills" / "formation"
SAME_REPO_PREFIXES = (
    "https://github.com/constellation-works/formation/blob/agent-main/",
    "https://github.com/constellation-works/formation/blob/HEAD/",
)

SKILL_MAX_BYTES = 16_000
SKILL_MAX_LINES = 500
REFERENCE_MAX_BYTES = 16_000
BUNDLED_DIRS = ("references", "scripts", "assets")
# A blank line, or one holding only blockquote markers, ends a CommonMark paragraph.
PARAGRAPH_BREAK = re.compile(r"\n(?:[^\S\n]*>)*[^\S\n]*(?=\n|\Z)")
# A list item, an ATX heading or a pipe-leading line starts a new block, so it also ends an open
# code span. Ordered markers count too: inside a list they start an item. The checker has no list
# or table context, so outside one such a line cuts a span short and a broken link in it is reported.
BLOCK_START = re.compile(
    r"\n(?:[^\S\n]*>)*[^\S\n]*(?:(?:[-+*]|\d{1,9}[.)]|#{1,6})(?=\s|\Z)|\|)"
)


def same_repo_links(text):
    cleaned = _without_inline_code(without_code(text))
    inline = re.findall(r"\]\(\s*(<[^>]+>|[^\s)]+)", cleaned)
    references = re.findall(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]+>|\S+)", cleaned, re.M)
    autolinks = re.findall(r"<https?://[^<>\s]+>", cleaned)
    seen = set()
    for link in inline + references + autolinks:
        if link in seen:
            continue
        seen.add(link)
        bare = link.strip("<>")
        for prefix in SAME_REPO_PREFIXES:
            if bare.startswith(prefix):
                parsed = urlsplit(bare[len(prefix) :])
                yield link, unquote(parsed.path), unquote(parsed.fragment)
                break


def _paragraph_end(text, index):
    # The first line that ends the block holding index, whether a blank line or a block start.
    ends = []
    for pattern in (PARAGRAPH_BREAK, BLOCK_START):
        found = pattern.search(text, index)
        if found:
            ends.append(found.start())
    return min(ends, default=len(text))


def _without_inline_code(text):
    parts = []
    cursor = 0
    index = 0
    while index < len(text):
        if text[index] == "\\" and index + 1 < len(text) and text[index + 1] in string.punctuation:
            # A backslash escapes the next ASCII punctuation character, so "\`" is literal text.
            index += 2
            continue
        if text[index] != "`":
            index += 1
            continue

        start = index
        while index < len(text) and text[index] == "`":
            index += 1
        delimiter = text[start:index]
        # A code span cannot cross a block boundary, so its closing run must sit in this block.
        limit = _paragraph_end(text, index)
        close = text.find(delimiter, index, limit)
        while close >= 0 and (
            (close > 0 and text[close - 1] == "`")
            or (close + len(delimiter) < len(text) and text[close + len(delimiter)] == "`")
        ):
            close = text.find(delimiter, close + 1, limit)
        if close < 0:
            continue

        end = close + len(delimiter)
        parts.append(text[cursor:start])
        parts.append("\n" * text[start:end].count("\n"))
        cursor = end
        index = end

    parts.append(text[cursor:])
    return "".join(parts)


def check_same_repo_links(label, text, repo_root, errors):
    repo_root = repo_root.resolve()
    for link, rel_path, fragment in same_repo_links(text):
        target = (repo_root / rel_path).resolve()
        try:
            target.relative_to(repo_root)
        except ValueError:
            errors.append(f"{label}: same-repo link escapes repository: {link}")
            continue
        if not target.exists():
            errors.append(f"{label}: broken same-repo link: {link}")
            continue
        if fragment and target.suffix.lower() == ".md":
            if fragment not in heading_anchors(target.read_text(encoding="utf-8")):
                errors.append(f"{label}: same-repo link has no heading or anchor: {link}")


def check_skill(skill_dir, repo_root=ROOT):
    errors = []
    skill_dir = skill_dir.resolve()
    skill_md = skill_dir / "SKILL.md"
    if not skill_md.is_file():
        return [f"{skill_md}: missing SKILL.md"], {}

    skill_raw = skill_md.read_bytes()
    skill_text = skill_raw.decode("utf-8")
    skill_lines = len(skill_text.splitlines())
    if len(skill_raw) > SKILL_MAX_BYTES:
        errors.append(f"SKILL.md: {len(skill_raw)} bytes exceeds {SKILL_MAX_BYTES}-byte budget")
    if skill_lines > SKILL_MAX_LINES:
        errors.append(f"SKILL.md: {skill_lines} lines exceeds {SKILL_MAX_LINES}-line budget")

    ref_dir = skill_dir / "references"
    ref_files = sorted(
        path for path in ref_dir.rglob("*") if path.is_file() and not path.name.startswith(".")
    ) if ref_dir.is_dir() else []
    for ref in ref_files:
        rel = ref.relative_to(skill_dir).as_posix()
        size = ref.stat().st_size
        if size > REFERENCE_MAX_BYTES:
            errors.append(f"{rel}: {size} bytes exceeds {REFERENCE_MAX_BYTES}-byte budget")

    linked_from_skill = set()
    for link, rel_path, fragment in local_links(skill_text):
        target = (skill_md.parent / rel_path).resolve() if rel_path else skill_md
        try:
            rel_target = target.relative_to(skill_dir).as_posix()
        except ValueError:
            errors.append(f"SKILL.md: link escapes skill directory: {link}")
            continue
        if not target.exists():
            errors.append(f"SKILL.md: broken link: {link}")
            continue
        if rel_path:
            linked_from_skill.add(rel_target)
        if fragment and target.suffix.lower() == ".md":
            if fragment not in heading_anchors(target.read_text(encoding="utf-8")):
                errors.append(f"SKILL.md: link has no heading or anchor: {link}")
    check_same_repo_links("SKILL.md", skill_text, repo_root, errors)

    for ref in ref_files:
        if ref.suffix.lower() != ".md":
            continue
        rel_ref = ref.relative_to(skill_dir).as_posix()
        ref_text = ref.read_text(encoding="utf-8")
        for link, rel_path, fragment in local_links(ref_text):
            target = (ref.parent / rel_path).resolve() if rel_path else ref
            try:
                target.relative_to(skill_dir)
            except ValueError:
                errors.append(f"{rel_ref}: link escapes skill directory: {link}")
                continue
            if not target.exists():
                errors.append(f"{rel_ref}: broken link: {link}")
                continue
            if fragment and target.suffix.lower() == ".md":
                if fragment not in heading_anchors(target.read_text(encoding="utf-8")):
                    errors.append(f"{rel_ref}: link has no heading or anchor: {link}")
        check_same_repo_links(rel_ref, ref_text, repo_root, errors)

    bundled_files = []
    for subdir in BUNDLED_DIRS:
        base = skill_dir / subdir
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*")):
            if path.is_file() and not path.name.startswith("."):
                rel = path.relative_to(skill_dir).as_posix()
                bundled_files.append(rel)
                if rel not in linked_from_skill:
                    errors.append(f"{rel}: not linked from SKILL.md")

    stats = {
        "skill_bytes": len(skill_raw),
        "skill_lines": skill_lines,
        "bundled": len(bundled_files),
    }
    return errors, stats


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "skill_dir",
        nargs="?",
        default=str(DEFAULT_SKILL),
        help="path to the skill directory to validate",
    )
    args = parser.parse_args()
    errors, stats = check_skill(Path(args.skill_dir))
    if errors:
        raise SystemExit("\n".join(errors))
    print(
        f"skill check: SKILL.md {stats['skill_bytes']} bytes / {stats['skill_lines']} lines, "
        f"{stats['bundled']} bundled files linked"
    )


if __name__ == "__main__":
    main()
