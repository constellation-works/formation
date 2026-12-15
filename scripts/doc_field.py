"""Read single-line frontmatter scalars from a Markdown document, shared by the doc generators."""

import re


def read_fields(path, keys=r"\w+"):
    """Return the scalar fields of the frontmatter, or None when it has no complete delimiters.

    `keys` is a regex alternative for the accepted keys. A value is the stripped rest of a
    single line, minus one pair of matching quotes; the last line for a key wins.
    """
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[0] != "---" or "---" not in lines[1:]:
        return None
    fields = {}
    for line in lines[1 : lines.index("---", 1)]:
        match = re.fullmatch(rf"({keys}):\s*(\S.*)", line)
        if match:
            key, value = match.groups()
            value = value.strip()
            if value[0] in {"'", '"'} and value[0] == value[-1]:
                value = value[1:-1]
            fields[key] = value
    return fields
