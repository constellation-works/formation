#!/usr/bin/env python3
"""Exercise cancellation of the lint fixture and its owned make group."""

import os
import runpy
import select
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import call, patch

DRIVER = Path(__file__).with_name("test-ci-lint.py")
DRIVER_CODE = runpy.run_path(str(DRIVER))
GATED_RUN = "formation-test-ci-lint.*/ci-lint-serial"
TIMEOUT = 5
interrupted_by = None

# Run the real driver's main. Hold its first gate long enough for the test
# to signal it and use stdout EOF to observe the entire make tree's exit.
GATED_DRIVER = """
import os
import runpy
import subprocess
import sys

main = runpy.run_path(sys.argv[1])["main"]
main.__globals__["OBSERVE_SECONDS"] = 20
writer = int(sys.argv[2])
popen = subprocess.Popen

def observe_gated_make(*args, **kwargs):
    if kwargs["env"]["FIXTURE_GATE"] != "1":
        return popen(*args, **kwargs)
    kwargs["stdout"] = writer
    try:
        return popen(*args, **kwargs)
    finally:
        os.close(writer)

subprocess.Popen = observe_gated_make
sys.exit(main())
"""

# Both processes hold stdout open. The leader exits on SIGTERM while the
# descendant ignores it. Closing stdin rescues both on a failing test.
STUBBORN_MAKE = """
import os
import select
import signal

if os.fork() == 0:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    os.write(1, b"ready")
select.select([0], [], [], 20)
"""


def reaches_eof(fd):
    deadline = time.monotonic() + TIMEOUT
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([fd], [], [], remaining)[0]:
            return False
        if not os.read(fd, 4096):
            return True


def record_interrupt(number, _frame):
    global interrupted_by
    if interrupted_by is None:
        interrupted_by = number


class TerminationCases(unittest.TestCase):
    def setUp(self):
        self.check_interrupted()
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.scratch = Path(scratch.name)
        self.env = dict(os.environ, TMPDIR=str(self.scratch), HOME=str(self.scratch))

    def check_interrupted(self):
        if interrupted_by is not None:
            self.fail(f"interrupted by {signal.Signals(interrupted_by).name}")

    def wait_for_gate(self, driver):
        deadline = time.monotonic() + TIMEOUT
        while time.monotonic() < deadline and not driver.has_exited():
            self.check_interrupted()
            if any(self.scratch.glob(f"{GATED_RUN}/clippy-started")):
                return
            time.sleep(0.02)
        self.fail("driver did not reach the first Clippy gate")

    def check_driver_signal(self, number):
        reader, writer = os.pipe()
        try:
            try:
                child = subprocess.Popen(
                    [sys.executable, "-I", "-c", GATED_DRIVER, str(DRIVER), str(writer)],
                    env=self.env,
                    pass_fds=(writer,),
                    start_new_session=True,
                )
            finally:
                os.close(writer)
            driver = DRIVER_CODE["OwnedGroup"]("gated driver", child)
            try:
                self.wait_for_gate(driver)
                driver.signal_group(number)
                status = driver.wait(timeout=TIMEOUT)
                stopped = reaches_eof(reader)
                if number == signal.SIGTERM:
                    leftovers = list(self.scratch.glob("formation-test-ci-lint.*"))
                    self.assertTrue(
                        stopped and not leftovers,
                        f"make tree stopped: {stopped}, scratch removed: {not leftovers}",
                    )
                    self.assertNotEqual(status, 0)
                else:
                    self.assertEqual(status, -signal.SIGKILL)
                    self.assertTrue(stopped, "make tree stayed gated after driver SIGKILL")
            finally:
                try:
                    driver.terminate()
                finally:
                    # Release an orphaned gate even if cleanup raised.
                    for release_dir in self.scratch.glob(GATED_RUN):
                        (release_dir / "release-clippy").touch(exist_ok=True)
                    self.assertTrue(reaches_eof(reader), "could not drain the make tree")
        finally:
            os.close(reader)

    def test_sigterm_cleans_up_gated_driver(self):
        self.check_driver_signal(signal.SIGTERM)

    def test_sigkill_releases_gated_standin(self):
        self.check_driver_signal(signal.SIGKILL)

    def test_clean_exit_cannot_signal_a_reused_group(self):
        run = DRIVER_CODE["OwnedMake"](self.scratch, "clean", self.env, ["-v"])
        try:
            self.assertEqual(run.wait(timeout=TIMEOUT), 0)
            with patch.object(os, "killpg") as send:
                self.assertTrue(run.has_exited())
                self.assertFalse(run.group_exists())
                run.signal_group(signal.SIGTERM)
                run.terminate()
                self.assertEqual(run.sweep_and_reap(), 0)
                send.assert_not_called()
        finally:
            run.terminate()

    def test_terminate_sweeps_surviving_descendant(self):
        owned_make = DRIVER_CODE["OwnedMake"]
        popen = subprocess.Popen

        def start_stubborn_make(_command, **kwargs):
            kwargs.update(stdin=subprocess.PIPE, stdout=subprocess.PIPE)
            return popen([sys.executable, "-I", "-c", STUBBORN_MAKE], **kwargs)

        with patch.object(subprocess, "Popen", side_effect=start_stubborn_make):
            run = owned_make(self.scratch, "stubborn-make", self.env, [])
        with run.child.stdin, run.child.stdout:
            stdout = run.child.stdout.fileno()
            try:
                self.assertTrue(select.select([stdout], [], [], TIMEOUT)[0])
                self.assertEqual(os.read(stdout, 5), b"ready")
                with patch.object(run, "signal_group", wraps=run.signal_group) as send:
                    run.terminate()
                self.assertEqual(send.call_args_list, [call(signal.SIGTERM), call(signal.SIGKILL)])
                self.assertIn(run.child.returncode, (-signal.SIGTERM, -signal.SIGKILL))
                self.assertTrue(reaches_eof(stdout), "SIGTERM-resistant descendant survived")
            finally:
                run.child.stdin.close()
                run.terminate()
                self.assertTrue(reaches_eof(stdout), "could not drain the make group")


if __name__ == "__main__":
    previous = {}
    try:
        for number in (signal.SIGTERM, signal.SIGINT):
            previous[number] = signal.signal(number, record_interrupt)
        tests = unittest.main(exit=False)
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)
    if interrupted_by is not None:
        sys.exit(128 + interrupted_by)
    sys.exit(not tests.result.wasSuccessful())
