#!/usr/bin/env python3
"""Regression fixture for `make ci-lint`.

Both Clippy passes must finish before `cargo deny check` starts, serially
and under `make -j2`. The fixture drives the repository Makefile's public
targets with a Cargo stand-in, so no real Clippy or cargo-deny runs and
nothing touches the network.

Controlled interleaving (STD-03 section R17): for the ordering runs the
stand-in's first Clippy pass signals that it has started and then waits
in-process for a release file. This driver owns the `make` child, waits
in-process for that signal with an explicit deadline and a liveness check
on the child, and only then releases the pass. In the correct shape the
policy check cannot start while the pass is held, however the scheduler
runs; in the legacy shape (the two lint targets as independent
prerequisites) the policy check runs while the pass is held, which the
negative control asserts. Every wait is bounded and no shell polling loop
is involved.
"""

import os
import select
import signal
import subprocess
import sys
import tempfile
import time
from contextlib import closing, contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Bounds for every wait in this fixture (STD-03 section R17/R22).
MAKE_DEADLINE_SECONDS = 60.0
GATE_DEADLINE_SECONDS = 30.0
RELEASE_DEADLINE_SECONDS = 30.0
TERM_GRACE_SECONDS = 0.25
REAP_DEADLINE_SECONDS = 5.0
# How long the driver holds the first Clippy pass in the correct shape
# while watching for the policy check to (incorrectly) start. The held
# pass makes an early start impossible in the correct shape and certain
# to be observed in an independent-prerequisite shape, whose stand-in
# only needs to be scheduled once within this window; the legacy control
# below proves that sensitivity with a full gate deadline instead of
# relying on this window alone.
OBSERVE_SECONDS = 2.0
POLL_SECONDS = 0.02
interrupted_by = None

STANDIN = r'''#!/usr/bin/env python3
import os
import select
import sys
import time

LOG = os.environ["FIXTURE_LOG"]
DEADLINE = float(os.environ.get("FIXTURE_RELEASE_DEADLINE_SECONDS", "30"))


def record(line):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(line + "\n")


def wait_for_release():
    # Only the driver holds the write end of this pipe. EOF reports even
    # SIGKILL, regardless of whether the driver has been reaped.
    driver = int(os.environ["FIXTURE_DRIVER_WATCH"])
    release = os.environ["FIXTURE_RELEASE"]
    parent = os.getppid()
    deadline = time.monotonic() + DEADLINE
    while not os.path.exists(release):
        if os.getppid() != parent:
            print("cargo stand-in: parent exited while gated", file=sys.stderr)
            return 2
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            print("cargo stand-in: release deadline exceeded", file=sys.stderr)
            return 2
        if select.select([driver], [], [], min(0.02, remaining))[0]:
            print("cargo stand-in: driver exited while gated", file=sys.stderr)
            return 2
    return 0


def main():
    args = sys.argv[1:]
    if not args:
        print("cargo stand-in: unexpected invocation: ", file=sys.stderr)
        return 2
    if args[0] == "clippy":
        record("begin " + " ".join(args))
        if "--lib" in args and os.environ.get("FIXTURE_GATE") == "1":
            started = os.environ["FIXTURE_CLIPPY_STARTED"]
            with open(started, "w", encoding="utf-8") as handle:
                handle.write("started\n")
            status = wait_for_release()
            if status != 0:
                return status
        record("end " + " ".join(args))
        return 0
    if args[0] == "deny":
        if len(args) > 1 and args[1] == "--version":
            return int(os.environ["FIXTURE_DENY_VERSION_STATUS"])
        record("begin " + " ".join(args))
        with open(os.environ["FIXTURE_MARKER"], "w", encoding="utf-8") as handle:
            handle.write("started\n")
        record("end " + " ".join(args))
        return 0
    print("cargo stand-in: unexpected invocation: " + " ".join(args), file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
'''


class FixtureFailure(Exception):
    pass


def fail(message):
    raise FixtureFailure(message)


def record_interrupt(number, _frame):
    # Defer unwinding to a polling point. A signal can arrive while a
    # resource is being acquired or while its cleanup is in progress.
    global interrupted_by
    if interrupted_by is None:
        interrupted_by = number


def check_interrupted():
    if interrupted_by is not None:
        raise SystemExit(128 + interrupted_by)


class OwnedGroup:
    """Keep the process group anchored until its final sweep."""

    def __init__(self, name, child):
        self.name = name
        self.child = child

    def has_exited(self):
        if self.child.returncode is not None:
            return True
        # Keep the leader waitable so its PID anchors the group ID until
        # the final sweep. Popen.poll() would reap it.
        if hasattr(os, "waitid"):
            return os.waitid(
                os.P_PID, self.child.pid, os.WEXITED | os.WNOHANG | os.WNOWAIT
            ) is not None

        # macOS before Python 3.13 does not expose waitid.
        with closing(select.kqueue()) as queue:
            note = select.kevent(
                self.child.pid,
                filter=select.KQ_FILTER_PROC,
                flags=select.KQ_EV_ADD,
                fflags=select.KQ_NOTE_EXIT,
            )
            try:
                queue.control([note], 0, 0)
            except ProcessLookupError:
                return True  # The owned, unreaped child has already exited.
            return bool(queue.control(None, 1, 0))

    def wait(self, timeout=MAKE_DEADLINE_SECONDS):
        deadline = time.monotonic() + timeout
        while True:
            check_interrupted()
            if self.has_exited():
                return self.sweep_and_reap()
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                fail(f"{self.name}: child did not finish within {timeout:.0f}s")
            time.sleep(min(POLL_SECONDS, remaining))

    def signal_group(self, number):
        if self.child.returncode is not None:
            return
        try:
            os.killpg(self.child.pid, number)
        except ProcessLookupError:
            pass
        except PermissionError:
            if sys.platform != "darwin" or not self.only_exited_leader():
                raise

    def only_exited_leader(self):
        # Darwin can return EPERM for a group containing just the unreaped
        # leader. Require a positive group listing as well as the exit event.
        import ctypes

        if not self.has_exited():
            return False
        proc = ctypes.CDLL("/usr/lib/libproc.dylib")
        members = (ctypes.c_int * 2)()
        # PROC_PGRP_ONLY from <sys/proc_info.h>. A second PID, an empty
        # result or a failed query cannot establish that we are alone.
        proc_pgrp_only = 2
        size = proc.proc_listpids(
            proc_pgrp_only, self.child.pid, members, ctypes.sizeof(members)
        )
        return size == ctypes.sizeof(ctypes.c_int) and members[0] == self.child.pid

    def group_exists(self):
        if self.child.returncode is not None:
            return False
        try:
            os.killpg(self.child.pid, 0)
        except ProcessLookupError:
            return False
        except OSError:
            # An inconclusive probe is treated as a surviving group.
            pass
        return True

    def terminate(self):
        if self.child.returncode is not None:
            return
        try:
            self.signal_group(signal.SIGTERM)
            time.sleep(TERM_GRACE_SECONDS)
        finally:
            self.sweep_and_reap()

    def sweep_and_reap(self):
        if self.child.returncode is not None:
            return self.child.returncode
        try:
            if self.group_exists():
                self.signal_group(signal.SIGKILL)
        finally:
            status = self.child.wait(timeout=REAP_DEADLINE_SECONDS)
        return status


class OwnedMake(OwnedGroup):
    """A `make` child owned by this driver: bounded wait, group kill and
    reap on every exit path (STD-03 section R17/R18)."""

    def __init__(self, scratch, name, env, args, pass_fds=()):
        self.dir = scratch / name
        self.dir.mkdir(parents=True, exist_ok=True)
        self.log = self.dir / "log"
        self.log.touch()
        with (
            (self.dir / "stdout").open("wb") as stdout,
            (self.dir / "stderr").open("wb") as stderr,
        ):
            child = subprocess.Popen(
                ["make", "-C", str(ROOT), *args],
                env=env,
                stdout=stdout,
                stderr=stderr,
                start_new_session=True,
                pass_fds=pass_fds,
            )
        super().__init__(name, child)

    def stderr_text(self):
        return (self.dir / "stderr").read_text(encoding="utf-8", errors="replace")


def wait_for_file(path, run, deadline_seconds, what):
    """Wait in-process for `path`, checking the owned child's liveness."""
    deadline = time.monotonic() + deadline_seconds
    while not path.exists():
        check_interrupted()
        if run.has_exited():
            fail(
                f"{run.name}: make exited {run.wait()} while waiting for {what}\n"
                + run.stderr_text()
            )
        if time.monotonic() >= deadline:
            fail(f"{run.name}: {what} did not appear within {deadline_seconds:.0f}s")
        time.sleep(POLL_SECONDS)


def observe_for_file(path, run, seconds):
    """Watch for `path` for a bounded window; True when it appears."""
    deadline = time.monotonic() + seconds
    while not path.exists():
        check_interrupted()
        if run.has_exited():
            return path.exists()
        if time.monotonic() >= deadline:
            return False
        time.sleep(POLL_SECONDS)
    return True


class Fixture:
    def __init__(self, scratch, driver_watch):
        self.scratch = scratch
        self.driver_watch = driver_watch
        self.bin = self.scratch / "bin"
        self.bin.mkdir()
        cargo = self.bin / "cargo"
        cargo.write_text(STANDIN, encoding="utf-8")
        cargo.chmod(0o755)
        lib = "clippy --workspace --lib --bins --locked -- -D warnings"
        all_targets = "clippy --workspace --all-targets --locked -- -D warnings"
        self.lib = lib
        self.clippy_log = self.scratch / "clippy.log"
        self.clippy_log.write_text(
            f"begin {lib}\nend {lib}\nbegin {all_targets}\nend {all_targets}\n",
            encoding="utf-8",
        )
        self.deny_log = self.scratch / "deny.log"
        self.deny_log.write_text("begin deny check\nend deny check\n", encoding="utf-8")
        self.ordered_log = self.scratch / "ordered.log"
        self.ordered_log.write_text(
            self.clippy_log.read_text(encoding="utf-8")
            + self.deny_log.read_text(encoding="utf-8"),
            encoding="utf-8",
        )
        self.empty_log = self.scratch / "empty.log"
        self.empty_log.touch()

    def env(self, run_dir, version_status, ci, gated):
        env = dict(os.environ)
        env.pop("MAKEFLAGS", None)
        env.pop("MFLAGS", None)
        env["CI"] = ci
        env["CARGO_HOME"] = str(self.scratch / "cargo-home")
        env["FIXTURE_LOG"] = str(run_dir / "log")
        env["FIXTURE_MARKER"] = str(run_dir / "deny-started")
        env["FIXTURE_DENY_VERSION_STATUS"] = str(version_status)
        env["FIXTURE_GATE"] = "1" if gated else "0"
        env["FIXTURE_CLIPPY_STARTED"] = str(run_dir / "clippy-started")
        env["FIXTURE_RELEASE"] = str(run_dir / "release-clippy")
        env["FIXTURE_RELEASE_DEADLINE_SECONDS"] = str(int(RELEASE_DEADLINE_SECONDS))
        return env

    @contextmanager
    def start_make(self, name, version_status, ci, args, gated):
        check_interrupted()
        run_dir = self.scratch / name
        run_dir.mkdir(parents=True, exist_ok=True)
        env = self.env(run_dir, version_status, ci, gated)
        make_args = [f"CARGO={self.bin / 'cargo'}", *args]
        pass_fds = ()
        if gated:
            env["FIXTURE_DRIVER_WATCH"] = str(self.driver_watch)
            pass_fds = (self.driver_watch,)
        run = OwnedMake(self.scratch, name, env, make_args, pass_fds)
        try:
            yield run
        finally:
            run.terminate()

    def run_make(self, name, version_status, ci, args):
        with self.start_make(name, version_status, ci, args, gated=False) as run:
            return run, run.wait()

    def run_make_gated(self, name, version_status, ci, args, expect_deny_while_held):
        with self.start_make(name, version_status, ci, args, gated=True) as run:
            started = run.dir / "clippy-started"
            wait_for_file(started, run, GATE_DEADLINE_SECONDS, "the first Clippy pass")
            deny_started = run.dir / "deny-started"
            if expect_deny_while_held:
                wait_for_file(
                    deny_started, run, GATE_DEADLINE_SECONDS, "cargo-deny to start"
                )
                deny_while_held = True
            else:
                deny_while_held = observe_for_file(
                    deny_started, run, OBSERVE_SECONDS
                )
            (run.dir / "release-clippy").touch()
            status = run.wait()
            return run, status, deny_while_held

    def check_run(self, run, status, want, expected):
        if want == "ok" and status != 0:
            fail(
                f"{run.name}: make exited {status}, expected success\n"
                + run.stderr_text()
            )
        if want == "fail" and status == 0:
            fail(f"{run.name}: make succeeded, expected a failure")
        actual = run.log.read_text(encoding="utf-8")
        wanted = Path(expected).read_text(encoding="utf-8")
        if actual != wanted:
            fail(
                f"{run.name}: stand-in calls ran in the wrong order\n"
                f"expected:\n{wanted}actual:\n{actual}"
            )

    def expect_stderr(self, run, text):
        if text not in run.stderr_text():
            fail(f"{run.name}: stderr lacks: {text}\n" + run.stderr_text())

    def main(self):
        # Standalone targets keep their lint flags, and cargo-deny keeps
        # its local (warn and skip) and CI (fail) behaviour when missing.
        run, status = self.run_make("clippy-alone", 0, "", ["clippy"])
        self.check_run(run, status, "ok", self.clippy_log)

        run, status = self.run_make("deny-alone", 0, "", ["deny"])
        self.check_run(run, status, "ok", self.deny_log)

        run, status = self.run_make("deny-missing-local", 1, "", ["deny"])
        self.check_run(run, status, "ok", self.empty_log)
        self.expect_stderr(run, "warning: cargo-deny not installed")

        run, status = self.run_make("deny-missing-ci", 1, "true", ["deny"])
        self.check_run(run, status, "fail", self.empty_log)
        self.expect_stderr(run, "error: cargo-deny is not installed")

        # Under CI the policy check still runs after both Clippy passes.
        run, status = self.run_make("ci-lint-missing-ci", 1, "true", ["ci-lint"])
        self.check_run(run, status, "fail", self.clippy_log)
        self.expect_stderr(run, "error: cargo-deny is not installed")

        # The public target, serially and with parallel jobs. The first
        # Clippy pass is held at the gate while the driver watches for an
        # early policy check, so the ordering assertion does not depend
        # on how fast the scheduler runs a peer.
        for name, extra in (("ci-lint-serial", []), ("ci-lint-parallel", ["-j2"])):
            run, status, deny_while_held = self.run_make_gated(
                name, 0, "", [*extra, "ci-lint"], expect_deny_while_held=False
            )
            if deny_while_held:
                fail(
                    f"{name}: cargo-deny started during the first Clippy pass, "
                    "so the ordering assertion failed"
                )
            self.check_run(run, status, "ok", self.ordered_log)

        # Negative control: the old shape, with the two lint targets as
        # independent prerequisites of a copy of ci-lint. The held first
        # Clippy pass gives cargo-deny a deterministic window to start;
        # the fixture must see it start during that pass, or it cannot
        # judge the ordering above.
        legacy = self.scratch / "legacy.mk"
        legacy.write_text(
            "include Makefile\n\n"
            ".PHONY: legacy-ci-lint\n"
            "legacy-ci-lint: clippy deny\n",
            encoding="utf-8",
        )
        run, _status, _ = self.run_make_gated(
            "legacy-parallel",
            0,
            "",
            ["-j2", "-f", str(legacy), "legacy-ci-lint"],
            expect_deny_while_held=True,
        )
        lines = run.log.read_text(encoding="utf-8").splitlines()
        try:
            first_clippy_end = lines.index(f"end {self.lib}")
            deny_begin = lines.index("begin deny check")
        except ValueError:
            fail(
                "control: the parallel-prerequisite shape did not run both "
                f"peers, so the ordering check is inconclusive\n{run.log.read_text(encoding='utf-8')}"
            )
        if deny_begin > first_clippy_end:
            fail(
                "control: the parallel-prerequisite shape did not start "
                "cargo-deny during the first Clippy pass, so the ordering "
                "check is inconclusive"
            )


def main():
    previous = {}
    try:
        for number in (signal.SIGTERM, signal.SIGINT):
            previous[number] = signal.signal(number, record_interrupt)
        driver_watch, driver_owner = os.pipe()
        try:
            with tempfile.TemporaryDirectory(prefix="formation-test-ci-lint.") as scratch:
                Fixture(Path(scratch), driver_watch).main()
        finally:
            os.close(driver_watch)
            os.close(driver_owner)
    except FixtureFailure as error:
        print(f"ci-lint fixture: {error}", file=sys.stderr)
        return 1
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)
    check_interrupted()
    print("ci-lint fixture: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
