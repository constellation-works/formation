#!/usr/bin/env python3
"""Check the Formation skill budgets and links."""

import argparse
from bisect import bisect_left
from dataclasses import dataclass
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
# A code span cannot cross a blank line or a new block. These patterns read a line after its
# enclosing list indentation and blockquote markers.
QUOTE_STEP = re.compile(r" {0,3}> ?")
# A bullet item or an ATX heading starts a new block anywhere.
BLOCK_START = re.compile(r"(?:[-+*]|#{1,6})(?=\s|$)")
ORDERED_ITEM = re.compile(r"(\d{1,9})[.)](?=\s|$)(.*)")
# The list markers that open a line, which set the column where its text begins.
ITEM_MARKERS = re.compile(r"(?:(?:[-+*]|\d{1,9}[.)])\s+)*")
# The line after an ATX heading, a thematic break or a setext underline starts a new block.
HEADING = re.compile(r"#{1,6}(?=\s|$)")
THEMATIC_BREAK = re.compile(r"(?:(?:\*\s*){3,}|(?:-\s*){3,}|(?:_\s*){3,})$")
SETEXT_UNDERLINE = re.compile(r"(?:=+|-+)\s*$")
TABLE_DELIMITER = re.compile(r"(?=.*[|:])\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$")
CELL_SEPARATOR = re.compile(r"(?<!\\)\|")


@dataclass(frozen=True)
class ParsedLine:
    """A line after stripping open list-item indentation and blockquote markers."""

    quote_depth: int
    content_col: int
    rest: str
    matched: list[tuple[int, int]]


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


def _cell_count(row):
    return len(CELL_SEPARATOR.split(row.strip().removeprefix("|").removesuffix("|")))


def _block_breaks(text):
    # Offsets of the newlines that no code span can cross. A line starting "2." or "|" may just
    # continue a paragraph, so both depend on the block that is open above it.
    lines = [(len(line), line.expandtabs(4)) for line in text.split("\n")]

    breaks = []
    offset = -1
    block = None  # (quote depth, text column) of the open paragraph, item or table
    block_quotes = ()  # list items enclosing the open block's blockquote markers
    items = []  # (quote depth, text column) stack of open list items
    table = False
    header = False
    for number, (length, expanded) in enumerate(lines):
        parsed = _parse_line(expanded, items)
        body = parsed.rest.lstrip()
        indent = len(parsed.rest) - len(body)
        if not body:
            starts, header, table = True, False, False
        else:
            is_delimiter = header
            ordered = ORDERED_ITEM.match(body)
            quote_changed = False
            if block is not None:
                shared_quotes = min(block[0], parsed.quote_depth)
                quote_changed = (
                    tuple(item for item in block_quotes if item[0] < shared_quotes)
                    != _quote_items(parsed, shared_quotes)
                )
            same_container = block is not None and not quote_changed
            # Neither line can be indented four columns past the text, and no underline is lazy.
            near = indent < (block[1] if same_container else parsed.content_col) + 4
            underline = (
                same_container
                and parsed.quote_depth == block[0]
                and indent >= block[1]
                and SETEXT_UNDERLINE.match(body)
            )
            ends_block = near and bool(THEMATIC_BREAK.match(body) or underline)
            starts = not is_delimiter and bool(
                block is None
                or ends_block
                or (near and BLOCK_START.match(body))
                or quote_changed
                or parsed.quote_depth > block[0]
                or (table and parsed.quote_depth < block[0])
                # Inside a paragraph only an item numbered 1 with text interrupts. Left of the
                # paragraph's text, or outside its blockquote, any number starts an item.
                or (
                    ordered
                    and (
                        table
                        or parsed.quote_depth < block[0]
                        or indent < block[1]
                        or (int(ordered[1]) == 1 and ordered[2].strip())
                    )
                )
            )
            marker_len = ITEM_MARKERS.match(body + " ").end() if starts else 0
            header_body = body[marker_len:]
            base_col = (
                indent + marker_len
                if marker_len
                else (
                    block[1]
                    if same_container and parsed.quote_depth == block[0]
                    else parsed.content_col
                )
            )
            # A table exists only when a delimiter row with as many cells follows its header.
            following = (
                _parse_line(lines[number + 1][1], parsed.matched)
                if number + 1 < len(lines)
                else None
            )
            header = False
            if (
                not is_delimiter
                and not ends_block
                and near
                and header_body
                and following is not None
                and following.quote_depth == parsed.quote_depth
                and _quote_items(following) == _quote_items(parsed)
            ):
                following_body = following.rest.lstrip()
                following_indent = len(following.rest) - len(following_body)
                header = (
                    following_indent < base_col + 4
                    and TABLE_DELIMITER.match(following_body) is not None
                    and _cell_count(following_body) == _cell_count(header_body)
                )
            table = header or (table and not starts)
        # Every row of an established table is its own block, with or without a leading pipe.
        if number and (starts or header or table):
            breaks.append(offset)
        if not body:
            items = [item for item in items if item[0] <= parsed.quote_depth]
            block = None
            block_quotes = ()
        else:
            items = parsed.matched
            if starts and marker_len:
                items.append((parsed.quote_depth, indent + marker_len))
            if starts and (HEADING.match(body) or ends_block):
                block = None
                block_quotes = ()
            elif starts or header:
                block = (parsed.quote_depth, indent + marker_len)
                block_quotes = _quote_items(parsed)
        offset += length + 1
    return breaks


def _quote_items(parsed, limit=None):
    depth = parsed.quote_depth if limit is None else min(parsed.quote_depth, limit)
    return tuple(item for item in parsed.matched if item[0] < depth)


def _parse_line(expanded, items):
    # Strip open list-item indentation and blockquote markers in nesting order, returning the
    # quote depth, the deepest matched list-item column at that depth, the remainder of that
    # depth (still including its leading spaces), and the list items that stayed open.
    pos = 0
    depth = 0
    matched = []
    idx = 0
    while True:
        item_col = 0
        while idx < len(items) and items[idx][0] == depth:
            needed = items[idx][1] - item_col
            if expanded[pos : pos + needed] != " " * needed:
                break
            pos += needed
            item_col = items[idx][1]
            matched.append(items[idx])
            idx += 1
        quote = QUOTE_STEP.match(expanded, pos)
        if quote is None:
            return ParsedLine(
                quote_depth=depth,
                content_col=item_col,
                rest=expanded[pos - item_col :],
                matched=matched,
            )
        pos = quote.end()
        depth += 1


def _paragraph_end(breaks, index, length):
    # The first block break at or after index, else the end of the text.
    found = bisect_left(breaks, index)
    return breaks[found] if found < len(breaks) else length


def _without_inline_code(text):
    parts = []
    cursor = 0
    index = 0
    breaks = _block_breaks(text)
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
        limit = _paragraph_end(breaks, index, len(text))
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
