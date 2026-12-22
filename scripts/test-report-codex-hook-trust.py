#!/usr/bin/env python3
"""Cases for the Codex hook trust notice and its place in `make update-plugins`."""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHECKER = ROOT / "scripts" / "report-codex-hook-trust.py"
SCRATCH = ROOT / ".orbit" / "tmp"
# A `codex` stand-in: it logs each call, and its app server answers `hooks/list`
# from CODEX_FIXTURE_REPLY. It has no method that writes trust.
FAKE_CODEX = f"""#!{sys.executable}
import json, os, sys, time
with open(os.environ["CODEX_FIXTURE_CALLS"], "a") as calls:
    calls.write(" ".join(sys.argv[1:]) + "\\n")
if sys.argv[1:3] == ["plugin", "add"]:
    sys.exit(int(os.environ.get("CODEX_FIXTURE_ADD_EXIT", "0")))
if sys.argv[1:] != ["app-server"]:
    sys.exit(0)
mode = os.environ.get("CODEX_FIXTURE_MODE", "")
if mode == "no-app-server":
    sys.exit(2)
if mode == "silent":
    time.sleep(60)
for line in sys.stdin:
    message = json.loads(line)
    with open(os.environ["CODEX_FIXTURE_CALLS"], "a") as calls:
        calls.write(message["method"] + "\\n")
    if message["method"] == "initialize":
        reply = {{"result": {{"userAgent": "check/9.9.9 (fixture)"}}}}
    elif message["method"] == "hooks/list":
        reply = json.loads(os.environ["CODEX_FIXTURE_REPLY"])
    else:
        continue
    print(json.dumps({{"method": "notice/unrelated"}}))
    print(json.dumps(dict(reply, id=message["id"])), flush=True)
"""


def hook(event, trust, enabled=True, plugin="formation@formation-local"):
    return {
        "eventName": event,
        "trustStatus": trust,
        "enabled": enabled,
        "pluginId": plugin,
        "sourcePath": "/fixture/formation/0.0.0/hooks/codex.json",
    }


def listing(*hooks):
    return {"result": {"data": [{"cwd": "/fixture", "hooks": list(hooks)}]}}


def both(trust, **options):
    return listing(
        hook("userPromptSubmit", trust, **options), hook("stop", trust, **options)
    )


class HookTrustCases(unittest.TestCase):
    def setUp(self):
        SCRATCH.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.bin = Path(self.temp.name)
        codex = self.bin / "codex"
        codex.write_text(FAKE_CODEX, encoding="utf-8")
        codex.chmod(0o755)
        self.calls = self.bin / "calls"
        self.calls.touch()

    def tearDown(self):
        self.temp.cleanup()

    def environment(self, reply=None, mode="", path=None):
        return dict(
            os.environ,
            PATH=path or f"{self.bin}{os.pathsep}{os.environ['PATH']}",
            CODEX_FIXTURE_CALLS=str(self.calls),
            CODEX_FIXTURE_MODE=mode,
            CODEX_FIXTURE_REPLY=json.dumps(reply),
        )

    def check(self, *arguments, **environment):
        result = subprocess.run(
            [sys.executable, "-I", str(CHECKER), *arguments],
            env=self.environment(**environment),
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        # Whatever Codex answers, the script starts one app server and only reads from it.
        asked = set(self.calls.read_text().split())
        self.assertLessEqual(asked, {"app-server", "initialize", "initialized", "hooks/list"})
        return result.stdout

    def test_needs_review_names_the_hooks_and_never_writes_trust(self):
        for trust in ("untrusted", "modified"):
            with self.subTest(trust):
                output = self.check(reply=both(trust))
                self.assertIn("NEEDS REVIEW. Mail hooks will not run: UserPromptSubmit, Stop.", output)
                self.assertIn("Settings → Hooks (desktop app) or /hooks (CLI)", output)
        self.assertEqual(
            set(self.calls.read_text().split("\n")),
            {"app-server", "initialize", "initialized", "hooks/list", ""},
        )

    def test_only_the_hook_that_needs_the_operator_is_named_for_review(self):
        for state, options in (("modified", {}), ("disabled", {"enabled": False})):
            with self.subTest(state):
                trust = "modified" if state == "modified" else "trusted"
                reply = listing(
                    hook("userPromptSubmit", "trusted"), hook("stop", trust, **options)
                )
                output = self.check(reply=reply)
                self.assertIn(f"Stop: {state}", output)
                self.assertIn("Mail hooks will not run: Stop.", output)

    def test_trusted_asks_for_no_reapproval_and_claims_no_delivery(self):
        for trust in ("trusted", "managed"):
            with self.subTest(trust):
                output = self.check(reply=both(trust))
                self.assertIn("No reapproval is needed.", output)
                self.assertIn("Delivery is not verified", output)
                self.assertNotIn("/hooks (CLI)", output)

    def test_no_trust_status_is_unverified_with_the_review_step(self):
        cases = {
            "no app server": {"mode": "no-app-server"},
            "no answer": {"mode": "silent"},
            "method refused": {"reply": {"error": {"message": "unknown method"}}},
            "unexpected shape": {"reply": {"result": {}}},
            "no hooks listed": {"reply": listing()},
            "another plugin's hooks": {"reply": both("trusted", plugin="other@market")},
            "one hook missing": {"reply": listing(hook("stop", "trusted"))},
            "new status value": {"reply": both("quarantined")},
            "codex not installed": {"path": str(self.bin / "empty")},
        }
        for name, environment in cases.items():
            with self.subTest(name):
                output = self.check("--timeout", "3", **environment)
                self.assertIn("trust and delivery are unverified", output)
                self.assertIn("UserPromptSubmit and Stop are enabled and trusted", output)
                self.assertIn("/hooks (CLI)", output)
                self.assertNotIn("No reapproval", output)

    def test_the_script_refuses_to_send_anything_but_a_read(self):
        spec = importlib.util.spec_from_file_location("report", CHECKER)
        report = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(report)
        server = report.AppServer(1)
        for method in ("config/value/write", "config/batchWrite", "hooks/trust"):
            with self.subTest(method), self.assertRaises(ValueError):
                server.request(1, method, {})

    def test_failed_plugin_refresh_keeps_its_failure(self):
        # The recipe's other clients are stand-ins too, so a regression cannot reach real ones.
        for name in ("claude", "agy"):
            stub = self.bin / name
            stub.write_text("#!/bin/sh\nexit 99\n", encoding="utf-8")
            stub.chmod(0o755)
        environment = self.environment()
        environment["CODEX_FIXTURE_ADD_EXIT"] = "7"
        environment["HOME"] = str(self.bin)
        result = subprocess.run(
            # `-o install` skips the release build; the recipe under test is unchanged.
            ["make", "--no-print-directory", "-o", "install", "update-plugins"],
            cwd=ROOT,
            env=environment,
            capture_output=True,
            text=True,
            check=False,
            timeout=30,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Error 7", result.stderr)
        self.assertNotIn("Codex hook check", result.stdout)
        self.assertNotIn("app-server", self.calls.read_text())


if __name__ == "__main__":
    unittest.main()
