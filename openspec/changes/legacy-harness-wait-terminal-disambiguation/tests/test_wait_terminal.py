#!/usr/bin/env python3
"""Run production wait decisions under macOS /bin/sh with controlled children."""

from __future__ import annotations

import os
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[4]
BOOT = REPO / "crates/boot"


def function_source(source: str, name: str) -> str:
    match = re.search(rf"(?m)^{re.escape(name)}\(\) \{{\n", source)
    if match is None:
        raise AssertionError(f"missing shell function {name}")
    end = source.find("\n}", match.end())
    if end < 0:
        raise AssertionError(f"unterminated shell function {name}")
    return source[match.start() : end + 2]


def if_source(source: str, marker: str) -> str:
    offset = source.find(marker)
    if offset < 0:
        raise AssertionError(f"missing shell decision {marker}")
    start = offset
    depth = 0
    for line in source[offset:].splitlines(keepends=True):
        stripped = line.lstrip()
        if re.match(r"if\s", stripped):
            depth += 1
        elif re.match(r"fi(?:\s|$)", stripped):
            depth -= 1
            if depth == 0:
                return source[start : offset + len(line)]
        offset += len(line)
    raise AssertionError(f"unterminated shell decision {marker}")


def seam_for(owner: str) -> tuple[str, str, str, str]:
    source = (BOOT / owner).read_text(encoding="utf-8")
    if owner == "normal_retry.sh":
        pid_name, status_name, stop_name = "RUN_PID", "RC", "stop_owned_child"
    else:
        pid_name, status_name, stop_name = "QEMU_PID", "QEMU_STATUS", "stop_owned_qemu"
    functions = "\n".join(
        function_source(source, name)
        for name in ("owned_child_is_running", "watchdog_timeout", stop_name)
    )
    branch = if_source(source, 'if [ "$TIMED_OUT" -eq 1 ]; then')
    return pid_name, status_name, functions, branch


class WaitTerminalTests(unittest.TestCase):
    def run_seam(self, owner: str, scenario: str) -> tuple[int, str, int]:
        pid_name, status_name, functions, branch = seam_for(owner)
        if scenario == "late-natural-158":
            child = "(exit 158) &"
            watcher = '''(
  while [ ! -e "$TEST_WAIT_RETURNED" ]; do :; done
  kill -USR1 "$TEST_PARENT_PID" 2>/dev/null || :
  : > "$TEST_SIGNAL_SENT"
) &'''
            coordination = ''': > "$TEST_WAIT_RETURNED"
while [ ! -e "$TEST_SIGNAL_SENT" ]; do :; done'''
        elif scenario == "interrupted-live-child":
            child = "(while :; do :; done) &"
            watcher = '''(
  /bin/sleep 0.05
  kill -USR1 "$TEST_PARENT_PID" 2>/dev/null || :
) &'''
            coordination = ":"
        elif scenario == "late-term-cleanup":
            child = "(exit 158) &"
            watcher = '''(
  while [ ! -e "$TEST_WAIT_RETURNED" ]; do :; done
  kill -TERM "$TEST_PARENT_PID" 2>/dev/null || :
  : > "$TEST_SIGNAL_SENT"
) &'''
            coordination = ''': > "$TEST_WAIT_RETURNED"
while [ ! -e "$TEST_SIGNAL_SENT" ]; do :; done'''
        else:
            raise AssertionError(scenario)

        with tempfile.TemporaryDirectory(prefix="scriptos-wait-terminal-") as tmp:
            temp = Path(tmp)
            cleanup = ""
            signal_traps = "trap 'watchdog_timeout' USR1\n"
            if scenario == "late-term-cleanup":
                cleanup_stop = "stop_owned_child" if owner == "normal_retry.sh" else "stop_owned_qemu"
                cleanup = f'''cleanup() {{
  cleanup_status=$?
  {cleanup_stop} "${{{pid_name}}}"
  printf 'RESULT=%s CHILD=%s TIMEOUT=%s\\n' "$cleanup_status" "$TEST_CHILD_PID" "$TIMED_OUT"
}}
trap cleanup 0
trap 'exit 143' TERM
'''
            script = f'''#!/bin/sh
TEST_PARENT_PID=$$
export TEST_PARENT_PID
TIMED_OUT=0
{functions}
kill() {{
  printf '%s\\n' "$*" >> "$TEST_KILL_LOG"
  command kill "$@"
}}
{signal_traps}{cleanup}
{child}
{pid_name}=$!
TEST_CHILD_PID=${{{pid_name}}}
export TEST_CHILD_PID
{watcher}
wait "${{{pid_name}}}"
{status_name}=$?
{coordination}
{branch}
printf 'RESULT=%s CHILD=%s TIMEOUT=%s\\n' "${{{status_name}}}" "$TEST_CHILD_PID" "$TIMED_OUT"
'''
            path = temp / "seam.sh"
            path.write_text(script, encoding="utf-8")
            path.chmod(0o755)
            kill_log = temp / "kills"
            env = os.environ.copy()
            env.update(
                TEST_KILL_LOG=str(kill_log),
                TEST_WAIT_RETURNED=str(temp / "wait-returned"),
                TEST_SIGNAL_SENT=str(temp / "signal-sent"),
            )
            proc = subprocess.run(
                ["/bin/sh", str(path)], cwd=REPO, env=env, text=True,
                stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=5, check=False,
            )
            output = proc.stdout
            match = re.search(r"RESULT=(\d+) CHILD=(\d+) TIMEOUT=(\d+)", output)
            self.assertIsNotNone(match, output)
            result, child_pid, _ = map(int, match.groups())
            child_kills = []
            if kill_log.exists():
                child_kills = [
                    line for line in kill_log.read_text().splitlines()
                    if re.search(rf"(?:^|\s){child_pid}(?:\s|$)", line)
                ]
            return result, output, len(child_kills)

    def test_late_usr1_preserves_natural_158_without_signaling_old_pid(self) -> None:
        for owner in ("normal_retry.sh", "run.sh"):
            with self.subTest(owner=owner):
                result, output, child_kills = self.run_seam(owner, "late-natural-158")
                self.assertEqual(result, 158, output)
                self.assertEqual(child_kills, 0, output)

    def test_interrupted_wait_stops_a_live_child_and_reports_124(self) -> None:
        for owner in ("normal_retry.sh", "run.sh"):
            with self.subTest(owner=owner):
                result, output, child_kills = self.run_seam(owner, "interrupted-live-child")
                self.assertEqual(result, 124, output)
                self.assertGreater(child_kills, 0, output)

    def test_exit_cleanup_does_not_signal_child_after_natural_wait(self) -> None:
        for owner in ("normal_retry.sh", "run.sh"):
            with self.subTest(owner=owner):
                result, output, child_kills = self.run_seam(owner, "late-term-cleanup")
                self.assertEqual(result, 143, output)
                self.assertEqual(child_kills, 0, output)


if __name__ == "__main__":
    unittest.main(verbosity=2)
