#!/usr/bin/env python3
"""Check the README size and local link targets without network access."""

from html.parser import HTMLParser
from pathlib import Path
import re
from markdown_link import heading_anchors, local_links as markdown_local_links, without_code

ROOT = Path(__file__).resolve().parent.parent
README = ROOT / "README.md"
# The installer carries the release key, so it runs from a clone of the official repository.
INSTALL_SUMMARY = "<summary>Install without npm</summary>"
INSTALL_STEPS = """git clone https://github.com/constellation-works/formation.git &&
cd formation && sh install.sh vX.Y.Z &&  # the release tag you chose
"${FORMATION_INSTALL_DIR:-$HOME/.local/bin}/formation" init  # the binary this install wrote
"""


class HtmlLinks(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.anchors = set()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if not value:
                continue
            if key in {"href", "src"}:
                self.links.append(value)
            elif key == "srcset":
                self.links.extend(item.strip().split()[0] for item in value.split(",") if item.strip())
            elif key == "id" or (tag == "a" and key == "name"):
                self.anchors.add(value)


def anchors(path):
    text = path.read_text(encoding="utf-8")
    html = HtmlLinks()
    html.feed(without_code(text))
    return heading_anchors(text) | html.anchors


def local_links(text):
    html = HtmlLinks()
    html.feed(without_code(text))
    yield from markdown_local_links(text, html.links, sort_links=True)


def install_errors(text):
    """The only code in the section is INSTALL_STEPS, and nothing else runs the installer."""
    section = text.partition(INSTALL_SUMMARY)[2].partition("</details>")[0]
    blocks = re.findall(r"^```[^\n]*\n(.*?)^```$", section, re.M | re.S)
    if blocks != [INSTALL_STEPS]:
        yield "README.md 'Install without npm' must hold one code block, the clone and install steps"
    if len(re.findall(r"\bsh\s+\S*install\.sh", text)) != 1:
        yield "README.md must run install.sh once, from the clone in 'Install without npm'"


def main():
    text = README.read_text(encoding="utf-8")
    lines, words = len(text.splitlines()), len(text.split())
    errors = []
    if lines > 150 or words > 1200:
        errors.append(f"README.md has {lines} lines and {words} words (limits: 150 and 1200)")
    links = list(local_links(text))
    if not links:
        errors.append("README.md has no local links")
    for link, path, fragment in links:
        target = ROOT / path if path else README
        if not target.exists():
            errors.append(f"README.md link has no target: {link}")
        elif fragment and target.suffix.lower() == ".md" and fragment not in anchors(target):
            errors.append(f"README.md link has no heading or anchor: {link}")

    errors.extend(install_errors(text))

    manifest = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    package = manifest.split("[workspace.package]", 1)[1].split("\n[", 1)[0]
    version = re.search(r'^version\s*=\s*"([^"]+)"', package, re.M)
    if not version or f"/badge/version-{version[1].replace('-', '--')}-" not in text:
        errors.append("README.md version badge must match the Cargo.toml workspace version")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"README.md: {lines} lines, {words} words, {len(links)} local links checked")


if __name__ == "__main__":
    main()
