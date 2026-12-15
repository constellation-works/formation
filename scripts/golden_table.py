"""Shared marker and golden table checks for documentation scripts."""

import sys


def table_rows(text):
    return [line.rstrip() for line in text.strip().splitlines()]


def split_markers(text, path, begin, end):
    if text.count(begin) != 1 or text.count(end) != 1:
        return None, f"{path}: needs exactly one {begin} and one {end} marker"
    head, rest = text.split(begin, 1)
    if end not in rest:
        return None, f"{path}: {end} must follow {begin}"
    body, tail = rest.split(end, 1)
    return (head, body, tail), None


def compare(expected, found, row_name, location):
    errors = []
    if not expected:
        return ["golden table is empty"]
    if expected[:2] != found[:2]:
        errors.append(f"table header differs: expected {expected[:2]!r}, found {found[:2]!r}")
    expected_rows = {row_name(row): row for row in expected[2:]}
    found_rows = {row_name(row): row for row in found[2:]}
    for name, row in expected_rows.items():
        if name not in found_rows:
            errors.append(f"row {name}: missing from the {location}; expected {row}")
        elif found_rows[name] != row:
            errors.append(f"row {name}: differs; expected {row}, found {found_rows[name]}")
    for name, row in found_rows.items():
        if name not in expected_rows:
            errors.append(f"row {name}: not in the golden; found {row}")
    if not errors and expected != found:
        errors.append("rows are out of order or repeated")
    return errors


def check(root, golden, document, begin, end, refresh, missing, location, success, row_name, write):
    if not golden.is_file():
        print(f"missing {golden.relative_to(root)}; {missing}", file=sys.stderr)
        return 1
    expected = table_rows(golden.read_text(encoding="utf-8"))
    path = document.relative_to(root)
    parts, error = split_markers(document.read_text(encoding="utf-8"), path, begin, end)
    if error:
        print(error, file=sys.stderr)
        return 1
    head, body, tail = parts
    if write:
        document.write_text(head + begin + "\n" + "\n".join(expected) + "\n" + end + tail, encoding="utf-8")
        print(f"wrote {len(expected) - 2} rows to {path}")
        return 0
    errors = compare(expected, table_rows(body), row_name, location)
    if errors:
        for message in errors:
            print(f"{path}: {message}", file=sys.stderr)
        print(f"refresh with {refresh}", file=sys.stderr)
        return 1
    print(f"{success}: {len(expected) - 2} rows match the golden")
    return 0
