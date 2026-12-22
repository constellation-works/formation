#!/usr/bin/env python3
"""Report whether Codex will run Formation's mail hooks after a plugin refresh.

The trust status comes from the Codex app server's `hooks/list` method. This
script only reads it: approving a hook stays with the operator, in Codex.
Every reported status exits 0, so `make update-plugins` runs its other steps,
and no status means that mail was delivered.
"""

import argparse
import json
import os
import select
import signal
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUNDLE = ROOT / "plugin" / "hooks" / "codex.json"
PLUGIN_ID = "formation@formation-local"
REVIEW = "Settings → Hooks (desktop app) or /hooks (CLI)"
SMOKE = 'docs/usage.md, "Check Codex mail after a refresh"'
OUTPUT_LIMIT = 4 * 1024 * 1024
GRACE_SECONDS = 0.2
NEEDS_OPERATOR = ("untrusted", "modified", "disabled")
APPROVED = ("trusted", "managed")
# Every message this script may send. None of them changes a hook or its trust.
READ_ONLY = ("initialize", "initialized", "hooks/list")


class Unavailable(Exception):
    """Codex did not give a trust status through the supported interface."""


class AppServer:
    """One `codex app-server` child, in its own process group."""

    def __init__(self, timeout):
        self.deadline = time.monotonic() + timeout
        self.buffer = b""
        self.received = 0
        self.child = None

    def __enter__(self):
        try:
            self.child = subprocess.Popen(
                ["codex", "app-server"],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
            )
        except OSError as error:
            raise Unavailable(f"cannot run codex: {error.strerror}") from error
        return self

    def __exit__(self, *_):
        for pipe in (self.child.stdin, self.child.stdout):
            try:
                pipe.close()
            except OSError:
                pass
        # The child is not reaped yet, so its process group ID is still its own.
        self.signal_group(signal.SIGTERM)
        time.sleep(GRACE_SECONDS)
        self.signal_group(signal.SIGKILL)
        self.child.wait()

    def signal_group(self, number):
        try:
            os.killpg(self.child.pid, number)
        except (ProcessLookupError, PermissionError):
            pass  # Nothing left in the group to signal.

    def send(self, message):
        if message["method"] not in READ_ONLY:
            raise ValueError(f"{message['method']} is not a read")
        try:
            self.child.stdin.write(json.dumps(message).encode() + b"\n")
            self.child.stdin.flush()
        except OSError as error:
            raise Unavailable("codex app-server closed its input") from error

    def request(self, number, method, params):
        self.send({"id": number, "method": method, "params": params})
        while True:
            reply = self.read_message()
            if reply.get("id") != number or "method" in reply:
                continue
            if "error" in reply:
                detail = reply["error"].get("message", "no message")
                raise Unavailable(f"{method} failed: {printable(detail)}")
            return reply["result"]

    def read_message(self):
        output = self.child.stdout.fileno()
        while b"\n" not in self.buffer:
            remaining = self.deadline - time.monotonic()
            if remaining <= 0 or not select.select([output], [], [], remaining)[0]:
                raise Unavailable("codex app-server did not answer in time")
            chunk = os.read(output, 65536)
            if not chunk:
                raise Unavailable("codex app-server exited before answering")
            self.received += len(chunk)
            if self.received > OUTPUT_LIMIT:
                raise Unavailable("codex app-server sent too much output")
            self.buffer += chunk
        line, self.buffer = self.buffer.split(b"\n", 1)
        return json.loads(line)


def printable(value):
    """Bound text from Codex and drop its control characters."""
    return "".join(char for char in str(value) if char.isprintable())[:200]


def list_hooks(timeout):
    """Return the Codex version and the Formation hooks it discovered."""
    try:
        with AppServer(timeout) as server:
            client = {"name": "formation-hook-check", "version": "1"}
            agent = server.request(1, "initialize", {"clientInfo": client})["userAgent"]
            server.send({"method": "initialized"})
            listed = server.request(2, "hooks/list", {"cwds": [str(ROOT)]})
        version = printable(agent.partition("/")[2].partition(" ")[0])
        hooks = [
            hook
            for entry in listed["data"]
            for hook in entry["hooks"]
            if hook.get("pluginId") == PLUGIN_ID
        ]
        states = {
            (hook["eventName"], hook["trustStatus"] if hook["enabled"] else "disabled")
            for hook in hooks
        }
        sources = sorted({printable(hook["sourcePath"]) for hook in hooks})
    except (AttributeError, KeyError, TypeError, ValueError) as error:
        raise Unavailable("codex app-server sent an unexpected reply") from error
    return version, states, sources


def hook_state(name, states):
    """The least approved state Codex lists for one declared hook event."""
    event = name[0].lower() + name[1:]
    found = [printable(state) for listed, state in states if listed == event]
    if not found:
        return "not listed"
    for state in found:
        if state in NEEDS_OPERATOR:
            return state
    for state in found:
        if state not in APPROVED:
            return f"unknown status {state}"
    return found[0]


def unverified(reason, names):
    return [
        f"Codex hook check: UNVERIFIED ({reason}).",
        "Formation hook trust and delivery are unverified.",
        f"Next: open {REVIEW} and check that the Formation hooks "
        f"{' and '.join(names)} are enabled and trusted.",
        f"Then run the smoke check: {SMOKE}.",
    ]


def report(names, timeout):
    try:
        version, states, sources = list_hooks(timeout)
    except Unavailable as error:
        return unverified(str(error), names)
    found = {name: hook_state(name, states) for name in names}
    lines = [f"Codex {version} reports these {PLUGIN_ID} hooks:"]
    lines += [f"  {name}: {state}" for name, state in found.items()]
    lines += [f"  from {source}" for source in sources]
    waiting = [name for name, state in found.items() if state in NEEDS_OPERATOR]
    if waiting:
        return lines + [
            f"Codex hook check: NEEDS REVIEW. Mail hooks will not run: {', '.join(waiting)}.",
            f"Next: open {REVIEW}, then review, enable and trust {' and '.join(waiting)}. "
            "Nothing here approves them for you.",
            f"Then run the smoke check: {SMOKE}.",
        ]
    if any(state not in APPROVED for state in found.values()):
        reason = "Codex did not report every Formation hook as trusted"
        return lines + unverified(reason, names)
    return lines + [
        "Codex hook check: trusted. No reapproval is needed.",
        "Delivery is not verified: trust does not show that a chat receives mail.",
        f"Next: run the smoke check in a new chat: {SMOKE}.",
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("--timeout", type=float, default=30, help="seconds to wait for Codex")
    options = parser.parse_args()
    # Turn a polite stop into an exception, so the child is still cleaned up.
    signal.signal(signal.SIGTERM, lambda number, _: sys.exit(128 + number))
    names = list(json.loads(BUNDLE.read_text(encoding="utf-8"))["hooks"])
    print("\n".join(report(names, options.timeout)))


if __name__ == "__main__":
    main()
