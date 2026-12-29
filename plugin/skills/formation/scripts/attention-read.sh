#!/usr/bin/env bash
# The sentry's read of Orbit attention for one host-qualified workspace selector.
# Read-only. Prints one line per item:
#
#   <fingerprint><TAB><kind> | <severity> | <id> | <reason> | <next command>
#
# The fingerprint is Orbit's item id and the severity, so an item is mailed again when its
# severity changes or it comes back, and not when only its reason or next command does.
#
# Usage: attention-read.sh hm_<owner>/ws_<name>
#
# Both reads are pinned to the selector's owner host. This probe holds no Operator
# capability, so it covers the owner's agent-readable task kinds only. It never asks
# for the Operator-only runtime and host kinds (run_failed, run_stuck, claim_stale,
# host_unhealthy) or the Operator-only delivery kind (delivery_stale_base); those are read
# on an authorized path (references/watches.md#what-the-probes-do-not-see).
# A CI-only outage can prefix a nonempty result with a watch partial-read line.
# Exit 0 with no output means nothing needs attention. A non-zero exit with one line
# on stderr means the probe could not provide a trustworthy result.
set -uo pipefail

if [ "$#" -ne 1 ] || [ -z "${1:-}" ]; then
  echo "usage: attention-read.sh hm_<owner>/ws_<name>" >&2
  exit 2
fi

sel="$1"

if ! command -v orbit >/dev/null 2>&1; then
  echo "attention-read.sh: orbit is not installed on PATH" >&2
  exit 1
fi

if ! command -v python3 >/dev/null 2>&1; then
  echo "attention-read.sh: python3 is not installed on PATH" >&2
  exit 1
fi

exec python3 - "$sel" <<'PY'
import json
import re
import subprocess
import sys
from typing import Optional

# Orbit's maximum public page size (`per_workspace_item_cap` is 200).
QUERY_LIMIT = 500

# Operator-only runtime, host and delivery sources. Orbit answers an unprivileged read of
# these with a `capability` degradation, so the probe never requests them.
OPERATOR_KINDS = [
    "run_failed",
    "run_stuck",
    "claim_stale",
    "host_unhealthy",
    "delivery_stale_base",
]

# Agent-readable kinds that the sentry's digest covers. The fast read omits them;
# the critical read returns only their critical items.
DIGEST_KINDS = [
    "friction_untriaged",
    "notice_open",
    "review_waiting",
]

# `hm_<owner>/ws_<name>`, as `orbit.workspace.list` reports a workspace.
OWNER_SELECTOR = re.compile(r"(hm_[A-Za-z0-9_-]+)/ws_[A-Za-z0-9_-]+")

SEVERITY_ORDER = {
    "critical": 0,
    "high": 1,
    "medium": 2,
    "low": 3,
}

REF_KEYS = (
    "task_id",
    "run_id",
    "pr_id",
    "pr_number",
    "friction_id",
    "notice_id",
    "resident_id",
    "job_run_id",
)


# Control characters, line separators and marks that change the direction of text.
CONTROL = re.compile(
    "[\\u0000-\\u001f\\u007f-\\u009f\\u2028\\u2029"
    "\\u061c\\u200e\\u200f\\u202a-\\u202e\\u2066-\\u2069]"
)


def one_line(text: str) -> str:
    return " ".join(CONTROL.sub(" ", text).split())


def fail(message: str) -> None:
    line = one_line(message) or "attention read failed"
    print(f"attention-read.sh: {line}", file=sys.stderr)
    sys.exit(1)


def extract_error(stdout: str, stderr: str, returncode: int) -> str:
    for stream in (stdout, stderr):
        text = stream.strip()
        if not text:
            continue
        try:
            payload = json.loads(text)
        except json.JSONDecodeError:
            payload = None
        if isinstance(payload, dict):
            err = payload.get("error") or payload.get("message")
            if isinstance(err, str) and err.strip():
                return one_line(err)
        for line in text.splitlines():
            stripped = line.strip()
            if stripped:
                return stripped
    return f"orbit exited with status {returncode}"


def is_int(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def describe_degraded_entry(entry: object) -> str:
    if isinstance(entry, dict):
        kind = one_line(str(entry.get("kind") or ""))
        scope = one_line(str(entry.get("scope") or ""))
        code = one_line(str(entry.get("code") or ""))
        msg = one_line(str(entry.get("message") or ""))
        label = kind or scope or "source"
        if code:
            label = f"{label} [{code}]"
        if msg:
            return f"{label}: {msg}"
        return label
    return one_line(str(entry)) or "unknown source"


def degraded_error(degraded: list) -> str:
    count = len(degraded)
    noun = "source" if count == 1 else "sources"
    details = "; ".join(describe_degraded_entry(entry) for entry in degraded[:3])
    if count > 3:
        details = f"{details}; +{count - 3} more"
    return f"incomplete attention read ({count} degraded {noun}): {details}"


def truncation_error(counts: dict, item_count: int) -> str:
    matching = counts.get("matching")
    if is_int(matching):
        return f"truncated attention read: returned {item_count} of {matching} matching items"
    return f"truncated attention read: response reported truncated after {item_count} items"


def snapshot_warning(
    payload: dict, items: list, allow_ci_outage: bool, require_counts: bool
) -> Optional[str]:
    if payload.get("truncated") is True:
        fail("truncated attention read")
    if payload.get("incomplete") is True or payload.get("complete") is False:
        fail("incomplete attention read")

    counts = payload.get("counts")
    if counts is not None:
        if not isinstance(counts, dict):
            fail("unexpected counts metadata from orbit.attention")
        if counts.get("truncated") is True:
            fail(truncation_error(counts, len(items)))
        returned = counts.get("returned")
        matching = counts.get("matching")
        if not is_int(returned) or not is_int(matching) or counts.get("truncated") is not False:
            fail("unexpected counts metadata from orbit.attention")
        if returned != len(items):
            fail(
                f"incomplete attention read: counts.returned={returned} "
                f"does not match items={len(items)}"
            )
        if matching > len(items):
            fail(truncation_error(counts, len(items)))
        if matching < len(items):
            fail("incomplete attention read: counts.matching is below the returned item count")
    elif len(items) >= QUERY_LIMIT:
        fail(f"truncated attention read: reached limit {QUERY_LIMIT} without counts metadata")
    elif require_counts:
        fail("missing counts metadata for partial attention read")

    degraded = payload.get("degraded")
    if degraded is not None:
        if not isinstance(degraded, list):
            fail("unexpected degraded metadata from orbit.attention")
        if degraded:
            if (
                allow_ci_outage
                and counts is not None
                and all(
                    isinstance(entry, dict)
                    and entry.get("kind") == "ci_red"
                    and entry.get("code") == "source_unavailable"
                    for entry in degraded
                )
            ):
                return "incomplete CI read: Orbit CI source unavailable"
            fail(degraded_error(degraded))
    return None


def owner_host(selector: str) -> str:
    match = OWNER_SELECTOR.fullmatch(selector)
    if match is None:
        print(
            "attention-read.sh: the selector must be host-qualified (hm_<owner>/ws_<name>) "
            "so both reads pin to its owner",
            file=sys.stderr,
        )
        sys.exit(2)
    return match.group(1)


def read_attention(
    selector: str,
    query: dict,
    *,
    allow_ci_outage: bool = False,
    require_counts: bool = False,
) -> tuple[list, Optional[str]]:
    proc = subprocess.run(
        [
            "orbit",
            "--workspace",
            selector,
            "tool",
            "run",
            "orbit.attention",
            "--input",
            json.dumps(query),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        fail(extract_error(proc.stdout, proc.stderr, proc.returncode))
    try:
        payload = json.loads(proc.stdout)
    except json.JSONDecodeError:
        fail(extract_error("", proc.stdout or proc.stderr, proc.returncode) or "invalid JSON from orbit.attention")
    if not isinstance(payload, dict) or not isinstance(payload.get("items"), list):
        if isinstance(payload, dict) and isinstance(payload.get("error"), str):
            fail(payload["error"])
        fail("unexpected response from orbit.attention")
    items = payload["items"]
    return items, snapshot_warning(payload, items, allow_ci_outage, require_counts)


def clean_field(value: str) -> str:
    return one_line(value.replace("|", " "))


def item_id(item: dict) -> str:
    refs = item.get("refs")
    if isinstance(refs, dict):
        for key in REF_KEYS:
            val = refs.get(key)
            if val is not None and str(val).strip():
                if key == "pr_number":
                    return f"PR #{val}"
                return str(val).strip()
        for val in refs.values():
            if val is not None and str(val).strip():
                return str(val).strip()
    host = item.get("host")
    if isinstance(host, dict):
        name = host.get("name")
        if isinstance(name, str) and name.strip():
            return name.strip()
    fallback = item.get("id")
    if isinstance(fallback, str) and fallback.strip():
        return fallback.strip()
    return "-"


def truncate_reason(text: str, limit: int = 120) -> str:
    cleaned = clean_field(text) or "-"
    if len(cleaned) <= limit:
        return cleaned
    return cleaned[: limit - 1] + "…"


def next_command(item: dict) -> str:
    nxt = item.get("next")
    if isinstance(nxt, dict):
        for key in ("command", "tool", "summary"):
            val = nxt.get(key)
            if isinstance(val, str) and val.strip():
                return one_line(val)
    return "-"


def item_key(item: dict) -> str:
    """What the watch remembers: the item and its severity.

    Orbit's own fingerprint also covers the reason and the next command, so an item
    whose suggested command alternates would be mailed at every change.
    """
    ident = one_line(str(item.get("id") or ""))
    if not ident:
        return one_line(str(item.get("fingerprint") or ""))
    severity = one_line(str(item.get("severity") or "")).lower()
    return f"{ident}:{severity}" if severity else ident


def main() -> None:
    selector = sys.argv[1]
    owner = owner_host(selector)
    fast_items, warning = read_attention(
        selector,
        {
            "limit": QUERY_LIMIT,
            "host": [owner],
            "exclude_kind": DIGEST_KINDS + OPERATOR_KINDS,
        },
        allow_ci_outage=True,
    )
    crit_items, _ = read_attention(
        selector,
        {
            "kind": DIGEST_KINDS,
            "severity": "critical",
            "host": [owner],
            "limit": QUERY_LIMIT,
        },
        require_counts=warning is not None,
    )

    seen: set[str] = set()
    merged: list[dict] = []
    for item in fast_items + crit_items:
        if not isinstance(item, dict):
            continue
        if warning and item.get("kind") == "ci_red":
            continue
        fp = item_key(item)
        if not fp or fp in seen:
            continue
        seen.add(fp)
        merged.append(item)

    merged.sort(
        key=lambda item: SEVERITY_ORDER.get(
            str(item.get("severity") or "").strip().lower(), 99
        )
    )

    if warning:
        if not merged:
            fail(warning)
        print(f"!formation-watch-partial {warning}")

    for item in merged:
        fp = item_key(item)
        kind = clean_field(str(item.get("kind") or "-")) or "-"
        severity = clean_field(str(item.get("severity") or "-")) or "-"
        ident = clean_field(item_id(item)) or "-"
        reason = truncate_reason(str(item.get("reason") or "-"))
        cmd = next_command(item)
        print(f"{fp}\t{kind} | {severity} | {ident} | {reason} | {cmd}")


if __name__ == "__main__":
    main()
PY
