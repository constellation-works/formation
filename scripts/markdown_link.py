"""Shared Markdown heading and local-link parsing for repository checks."""

import re
from urllib.parse import unquote, urlsplit


def without_code(text):
    return re.sub(r"(?ms)^ {0,3}(```+|~~~+)[^\n]*\n.*?^ {0,3}\1[ \t]*$", "", text)


def heading_anchors(text):
    found = set()
    for line in re.findall(r"^ {0,3}#{1,6}[ \t]+(.+?)[ \t]*$", without_code(text), re.M):
        heading = re.sub(r"\[([^\]]+)\]\([^)]+\)|<[^>]+>", r"\1", line)
        slug = re.sub(r"[^\w -]", "", heading.strip().lower()).replace(" ", "-")
        candidate = slug
        suffix = 1
        while candidate in found:
            candidate = f"{slug}-{suffix}"
            suffix += 1
        found.add(candidate)
    return found


def local_links(text, extra_links=(), sort_links=False):
    cleaned = without_code(text)
    inline = re.findall(r"\]\(\s*(<[^>]+>|[^\s)]+)", cleaned)
    references = re.findall(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]+>|\S+)", cleaned, re.M)
    links = inline + references + list(extra_links)
    if sort_links:
        links = sorted(set(links))
    seen = set()
    for link in links:
        if link in seen:
            continue
        seen.add(link)
        target = urlsplit(link.strip("<>"))
        if not target.scheme and not target.netloc:
            yield link, unquote(target.path), unquote(target.fragment)
