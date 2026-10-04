#!/usr/bin/env python3
"""Deterministic host-process regression for the legacy NORMAL wrappers.

This runs copied wrapper source with an isolated mock run.sh. It does not run
the real run.sh or QEMU; run.sh ownership is checked statically below.
"""

from __future__ import annotations

import os
import shutil
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path


REPO = Path(__file__).resolve().parents[4]
BOOT = REPO / "crates/boot"


def write_executable(path: Path, contents: str) -> None:
    path.write_text(contents, encoding="utf-8")
    path.chmod(0o755)


def pid_is_alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def wait_pid_gone(pid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not pid_is_alive(pid):
            return True
        time.sleep(0.01)
    return not pid_is_alive(pid)


class HarnessFixture:
    def __init__(self, root: Path):
        self.root = root
        self.bin = root / "bin"
        self.bin.mkdir()
        self.wrapper_dir = root / "harness"
        self.wrapper_dir.mkdir()
        (self.wrapper_dir / "target").mkdir()
        self.state = root / "state"
        self.state.mkdir()
        self.tmpdir = root / "tmp"
        self.tmpdir.mkdir()
        self.timeout_marker = self.state / "timeout-once"
        self.started = self.state / "run-started"

        # Copy both production wrappers to an isolated tree. Relocate fixed
        # /tmp log paths, then add a gated pause after wait only in this
        # disposable normal_retry copy to make the late-signal race repeatable.
        for name in ("verify-normal.sh", "normal_retry.sh"):
            shutil.copy2(BOOT / name, self.wrapper_dir / name)
        retry = self.wrapper_dir / "normal_retry.sh"
        retry_text = retry.read_text(encoding="utf-8")
        retry_text = retry_text.replace(
            "/tmp/normal_out_$attempt.txt", '"$TEST_OUTPUT_DIR"/normal_out_$attempt.txt'
        ).replace(
            "/tmp/normal_log_$attempt.txt", '"$TEST_OUTPUT_DIR"/normal_log_$attempt.txt'
        )
        wait_line = '  wait "$RUN_PID"\n  RC=$?\n'
        race_gate = (
            '  wait "$RUN_PID"\n  RC=$?\n'
            '  if [ "${TEST_RACE_PAUSE:-0}" = 1 ]; then\n'
            '    : > "$TEST_WAIT_RETURNED"\n'
            '    while [ ! -e "$TEST_RELEASE_WAIT" ]; do :; done\n'
            '  fi\n'
        )
        if wait_line not in retry_text:
            raise AssertionError("normal_retry.sh wait seam changed")
        retry_text = retry_text.replace(wait_line, race_gate, 1)
        retry.write_text(retry_text, encoding="utf-8")
        retry.chmod(0o755)
        self.output_dir = root / "wrapper-output"
        self.output_dir.mkdir()
        self.wrapper_processes: list[subprocess.Popen[bytes]] = []

        write_executable(
            self.bin / "sleep",
            """#!/bin/sh
if [ "$1" = 1200 ]; then
  watch_pid=$PPID
  printf '%s\\n' "$$" >> "$TEST_WATCH_SLEEP_PIDS_FILE"
  if [ -e "$TEST_TIMEOUT_MARKER" ]; then
    rm -f "$TEST_TIMEOUT_MARKER"
    if [ "${TEST_RACE_AFTER_WAIT:-0}" = 1 ]; then
      while [ ! -e "$TEST_WAIT_RETURNED" ]; do :; done
    else
      while [ ! -e "$TEST_RUN_STARTED" ]; do :; done
    fi
    wrapper_pid=$(ps -o ppid= -p "$watch_pid" | tr -d ' ')
    kill -USR1 "$wrapper_pid" 2>/dev/null || :
    : > "$TEST_TIMEOUT_SENT"
  fi
  kill -TERM "$watch_pid" 2>/dev/null || :
  exit 0
fi
# All other harness delays, including the real scripts' long waits, are no-ops.
exit 0
""",
        )
        write_executable(self.bin / "grep", "#!/bin/sh\nexit 1\n")

        write_executable(
            self.wrapper_dir / "run.sh",
            """#!/bin/sh
set -u
attempt=0
[ ! -f "$TEST_ATTEMPT_FILE" ] || attempt=$(cat "$TEST_ATTEMPT_FILE")
attempt=$((attempt + 1))
printf '%s\\n' "$attempt" > "$TEST_ATTEMPT_FILE"
printf '%s\\n' "$$" >> "$TEST_RUN_PID_FILE"
: > "$TEST_RUN_STARTED"

exec 3<&0
(while IFS= read -r line; do
  printf '%s\\n' "$line" >> "${TEST_COMMANDS_FILE}.${attempt}"
done) <&3 &
reader=$!
exec 3<&-
printf '%s\\n' "$reader" >> "$TEST_READER_PID_FILE"
( trap 'exit 0' TERM INT HUP; while :; do /bin/sleep 0.05; done ) &
helper=$!
printf '%s\\n' "$helper" >> "$TEST_HELPER_PID_FILE"
cleanup() {
  trap - EXIT TERM INT HUP
  kill "$reader" 2>/dev/null || :
  kill "$helper" 2>/dev/null || :
  wait "$reader" 2>/dev/null || :
  wait "$helper" 2>/dev/null || :
}
trap cleanup EXIT
trap 'exit 143' TERM
trap 'exit 130' INT
wait "$reader"

if [ "${TEST_HANG_ATTEMPT:-0}" = "$attempt" ]; then
  while :; do /bin/sleep 0.05; done
fi
if [ "${TEST_FAIL_ATTEMPT:-0}" = "$attempt" ]; then exit 7; fi
exit 0
""",
        )

        # Two unrelated children carry the same recognizable command names
        # that the old wrappers used to search for. They are tracked and
        # stopped only by their direct Popen handles in the test cleanup.
        for name in ("qemu-system-riscv64", "net_echo.py"):
            write_executable(
                self.wrapper_dir / name,
                "#!/usr/bin/env python3\nimport time\ntime.sleep(60)\n",
            )

    def env(self, **extra: str) -> dict[str, str]:
        env = os.environ.copy()
        env.update(
            {
                "PATH": f"{self.bin}:{env['PATH']}",
                "TEST_OUTPUT_DIR": str(self.output_dir),
                "TEST_ATTEMPT_FILE": str(self.state / "attempts"),
                "TEST_COMMANDS_FILE": str(self.state / "commands"),
                "TEST_RUN_PID_FILE": str(self.state / "run.pid"),
                "TEST_READER_PID_FILE": str(self.state / "reader.pid"),
                "TEST_HELPER_PID_FILE": str(self.state / "helper.pid"),
                "TEST_WATCH_SLEEP_PIDS_FILE": str(self.state / "watch-sleep.pids"),
                "TEST_RUN_STARTED": str(self.started),
                "TEST_TIMEOUT_MARKER": str(self.timeout_marker),
                "TEST_WAIT_RETURNED": str(self.state / "wait-returned"),
                "TEST_TIMEOUT_SENT": str(self.state / "timeout-sent"),
                "TEST_RELEASE_WAIT": str(self.state / "release-wait"),
                "TMPDIR": str(self.tmpdir),
            }
        )
        env.update(extra)
        return env

    def start_unrelated(self) -> list[subprocess.Popen[bytes]]:
        children = [
            subprocess.Popen([str(self.wrapper_dir / name)])
            for name in ("qemu-system-riscv64", "net_echo.py")
        ]
        return children

    def run_wrapper(self, name: str, env: dict[str, str], timeout: float = 5.0):
        args = ["/bin/sh", str(self.wrapper_dir / name)]
        if name == "verify-normal.sh":
            args.extend(["fixture-run", str(self.output_dir / "verify")])
        proc = subprocess.Popen(
            args,
            cwd=self.wrapper_dir,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        self.wrapper_processes.append(proc)
        return proc


class ProcessOwnershipTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory(prefix="scriptos-normal-ownership-")
        self.root = Path(self.temp.name)
        self.fixture = HarnessFixture(self.root)
        self.unrelated: list[subprocess.Popen[bytes]] = []

    def tearDown(self) -> None:
        for proc in self.fixture.wrapper_processes:
            self.stop_wrapper(proc)
        self.cleanup_recorded_mock_processes()
        for child in self.unrelated:
            if child.poll() is None:
                child.terminate()
            try:
                child.wait(timeout=1)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=1)
        self.temp.cleanup()

    def assert_owned_processes_gone(self) -> None:
        for file in (
            self.root / "state/run.pid",
            self.root / "state/reader.pid",
            self.root / "state/helper.pid",
            self.root / "state/watch-sleep.pids",
        ):
            if file.exists():
                for line in file.read_text().splitlines():
                    pid = int(line)
                    self.assertTrue(
                        wait_pid_gone(pid), f"owned process {pid} from {file.name} survived"
                    )
        self.assertEqual(list(self.fixture.tmpdir.iterdir()), [], "wrapper FIFO temp leaked")

    def finish(self, proc: subprocess.Popen[bytes], timeout: float = 5.0) -> tuple[int, str]:
        try:
            output, _ = proc.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            self.stop_wrapper(proc)
            self.cleanup_recorded_mock_processes()
            self.fail(f"wrapper exceeded {timeout}s; output so far: {output}")
        self.fixture.wrapper_processes.remove(proc)
        self.assert_owned_processes_gone()
        return proc.returncode, output

    def stop_wrapper(self, proc: subprocess.Popen[bytes]) -> None:
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.communicate(timeout=5)
        if proc in self.fixture.wrapper_processes:
            self.fixture.wrapper_processes.remove(proc)

    def cleanup_recorded_mock_processes(self) -> None:
        for name in ("run.pid", "reader.pid", "helper.pid", "watch-sleep.pids"):
            path = self.root / "state" / name
            if not path.exists():
                continue
            for line in path.read_text().splitlines():
                pid = int(line)
                if pid_is_alive(pid):
                    try:
                        os.kill(pid, signal.SIGTERM)
                    except ProcessLookupError:
                        continue
                    if not wait_pid_gone(pid, timeout=2):
                        try:
                            os.kill(pid, signal.SIGKILL)
                        except ProcessLookupError:
                            pass
                        wait_pid_gone(pid, timeout=2)

    def test_verify_normal_success_preserves_unrelated_named_children(self) -> None:
        self.unrelated = self.fixture.start_unrelated()
        proc = self.fixture.run_wrapper("verify-normal.sh", self.fixture.env())
        code, output = self.finish(proc)
        self.assertEqual(code, 0, output)
        self.assertIn("NORMAL_RUN_ID=fixture-run EXIT=0", output)
        self.assert_commands_in_order(
            self.root / "state/commands.1", ["echo hi", "rollback main", "exit"]
        )
        self.assertTrue(all(child.poll() is None for child in self.unrelated))

    def test_verify_normal_child_failure_is_returned_and_reaped(self) -> None:
        proc = self.fixture.run_wrapper(
            "verify-normal.sh", self.fixture.env(TEST_FAIL_ATTEMPT="1")
        )
        code, output = self.finish(proc)
        self.assertEqual(code, 7, output)
        self.assertIn("EXIT=7", output)

    def test_verify_normal_term_reaps_run_and_producer_but_not_unrelated(self) -> None:
        self.unrelated = self.fixture.start_unrelated()
        proc = self.fixture.run_wrapper(
            "verify-normal.sh",
            self.fixture.env(TEST_HANG_ATTEMPT="1"),
        )
        self.wait_for_file(self.fixture.started)
        proc.send_signal(signal.SIGTERM)
        code, _ = self.finish(proc)
        self.assertEqual(code, 143)
        self.assertTrue(all(child.poll() is None for child in self.unrelated))

    def test_retry_after_child_failure_then_success(self) -> None:
        proc = self.fixture.run_wrapper(
            "normal_retry.sh", self.fixture.env(TEST_FAIL_ATTEMPT="1")
        )
        code, output = self.finish(proc)
        self.assertEqual(code, 0, output)
        self.assertIn("FAILED attempt=1 rc=7", output)
        self.assertIn("SUCCESS attempt=2", output)
        for attempt in (1, 2):
            self.assert_commands_in_order(
                self.root / f"state/commands.{attempt}",
                ["echo hi", "rollback main", "exit"],
            )

    def test_watchdog_timeout_retries_and_reaps_before_next_attempt(self) -> None:
        self.fixture.timeout_marker.touch()
        proc = self.fixture.run_wrapper(
            "normal_retry.sh",
            self.fixture.env(TEST_HANG_ATTEMPT="1"),
        )
        code, output = self.finish(proc)
        self.assertEqual(code, 0, output)
        self.assertIn("FAILED attempt=1 rc=124", output)
        self.assertIn("SUCCESS attempt=2", output)

    def test_late_timeout_after_natural_wait_return_preserves_success(self) -> None:
        self.fixture.timeout_marker.touch()
        env = self.fixture.env(TEST_RACE_PAUSE="1", TEST_RACE_AFTER_WAIT="1")
        proc = self.fixture.run_wrapper("normal_retry.sh", env)
        self.wait_for_file(self.root / "state/wait-returned", timeout=20)
        self.wait_for_file(self.root / "state/timeout-sent", timeout=20)
        (self.root / "state/release-wait").touch()
        code, output = self.finish(proc)
        self.assertEqual(code, 0, output)
        self.assertIn("SUCCESS attempt=1", output)

    def test_retry_term_stops_owned_children_without_touching_unrelated(self) -> None:
        self.unrelated = self.fixture.start_unrelated()
        proc = self.fixture.run_wrapper(
            "normal_retry.sh", self.fixture.env(TEST_HANG_ATTEMPT="1")
        )
        self.wait_for_file(self.fixture.started)
        proc.send_signal(signal.SIGTERM)
        code, _ = self.finish(proc)
        self.assertEqual(code, 143)
        self.assertTrue(all(child.poll() is None for child in self.unrelated))

    def test_real_run_script_uses_owned_pids_and_no_process_name_lookup(self) -> None:
        source = (BOOT / "run.sh").read_text(encoding="utf-8")
        self.assertNotIn("pkill", source)
        self.assertNotIn("pgrep", source)
        for pid in ("ECHO_PID", "TAIL_PID", "QEMU_PID", "TIMER_PID", "INJECT_PID"):
            self.assertIn(f"{pid}=$!", source)
        self.assertIn('trap cleanup_owned_children 0', source)
        self.assertIn('wait "$QEMU_PID"', source)
        for name in ("verify-normal.sh", "normal_retry.sh"):
            wrapper = (BOOT / name).read_text(encoding="utf-8")
            self.assertIn("PRODUCER_PID=$!", wrapper)
            self.assertIn('stop_owned_child "$PRODUCER_PID"', wrapper)
            self.assertIn('wait "$owned_pid"', wrapper)

    def wait_for_file(self, path: Path, timeout: float = 10.0) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if path.exists():
                return
            time.sleep(0.01)
        self.fail(f"timed out waiting for {path}")

    def assert_commands_in_order(self, path: Path, expected: list[str]) -> None:
        self.assertTrue(path.is_file(), f"mock run.sh did not capture FIFO input: {path}")
        commands = path.read_text(encoding="utf-8").splitlines()
        positions = []
        for command in expected:
            self.assertIn(command, commands, f"missing FIFO command {command!r} in {path}")
            positions.append(commands.index(command))
        self.assertEqual(positions, sorted(positions), f"FIFO command order changed: {commands}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
