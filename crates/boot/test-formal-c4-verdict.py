#!/usr/bin/env python3
import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("formal-c4-verdict.py")
spec = importlib.util.spec_from_file_location("formal_c4_verdict", SCRIPT)
verdict = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verdict)


GENERATION = 23
DIGESTS = [f"{role:064x}" for role in range(1, 12)]
EXPECTED = {"generation": GENERATION, "digests": DIGESTS}


def request(role, generation=GENERATION):
    return {"type": "request", "role": role, "generation": generation}


def reply(role, status=0, generation=GENERATION):
    return {"type": "reply", "role": role, "generation": generation, "status": status}


def snapshot(ready_mask, *, started_mask=0x7FF, digests=None, healthy=True,
             phase="Active", generation=GENERATION):
    if digests is None:
        digests = [DIGESTS[i] if ready_mask & (1 << i) else verdict.ZERO_DIGEST
                   for i in range(11)]
    return {
        "type": "snapshot", "generation": generation, "phase": phase,
        "started_mask": started_mask, "ready_mask": ready_mask,
        "healthy": healthy, "digests": digests,
    }


def success_events():
    events = [request(1), reply(1), snapshot(1, started_mask=1)]
    for role in range(2, 12):
        events.extend((request(role), reply(role)))
    events.extend((snapshot(0x7FF), {"type": "finish"}))
    return events


class C4VerdictTests(unittest.TestCase):
    def test_full_unique_set_and_committed_snapshot_succeeds(self):
        result = verdict.verify_stream(EXPECTED, success_events())
        self.assertEqual(result["successful_roles"], list(range(1, 12)))
        self.assertEqual(result["ready_mask"], 0x7FF)

    def test_ten_successes_and_one_refusal_fail(self):
        events = []
        for role in range(1, 11):
            events.extend((request(role), reply(role)))
        events.extend((request(11), reply(11, status=1)))
        with self.assertRaisesRegex(verdict.VerdictError, "not Success"):
            verdict.verify_stream(EXPECTED, events)

    def test_repeated_same_root_does_not_replace_missing_roles(self):
        events = []
        for _ in range(11):
            events.extend((request(1), reply(1)))
        events.append({"type": "finish"})
        with self.assertRaisesRegex(verdict.VerdictError, "eleven unique"):
            verdict.verify_stream(EXPECTED, events)

    def test_last_root_request_without_reply_is_not_success(self):
        events = []
        for role in range(1, 11):
            events.extend((request(role), reply(role)))
        events.extend((request(11), snapshot(0x3FF), {"type": "finish"}))
        with self.assertRaisesRegex(verdict.VerdictError, "unresolved Ready requests"):
            verdict.verify_stream(EXPECTED, events)

    def test_success_replies_without_postcommit_full_snapshot_fail(self):
        events = []
        for role in range(1, 12):
            events.extend((request(role), reply(role)))
        events.append({"type": "finish"})
        with self.assertRaisesRegex(verdict.VerdictError, "no post-commit"):
            verdict.verify_stream(EXPECTED, events)

    def test_death_after_all_ready_fails_closed(self):
        events = success_events()[:-1]
        events.append({"type": "failure", "reason": "root exited before observation finished"})
        with self.assertRaisesRegex(verdict.VerdictError, "observer reported failure"):
            verdict.verify_stream(EXPECTED, events)

    def test_wrong_generation_and_wrong_digest_fail(self):
        with self.assertRaisesRegex(verdict.VerdictError, "generation"):
            verdict.verify_stream(EXPECTED, [request(1, GENERATION + 1)])
        bad = list(DIGESTS)
        bad[10] = "f" * 64
        events = [request(1), reply(1), snapshot(1, started_mask=1)]
        events.append(snapshot(0x7FF, digests=bad))
        with self.assertRaisesRegex(verdict.VerdictError, "digest mismatch for role 11"):
            verdict.verify_stream(EXPECTED, events)

    def test_u64_generation_is_accepted_and_values_above_u64_are_rejected(self):
        wide_generation = (1 << 40) + 9
        expected = {"generation": wide_generation, "digests": DIGESTS}
        events = success_events()
        for event in events:
            if "generation" in event:
                event["generation"] = wide_generation
        result = verdict.verify_stream(expected, events)
        self.assertEqual(result["generation"], wide_generation)
        with self.assertRaisesRegex(verdict.VerdictError, "expected generation"):
            verdict.Verifier(1 << 64, DIGESTS)

    def test_expected_root_digests_must_be_unique(self):
        repeated = list(DIGESTS)
        repeated[10] = repeated[0]
        with self.assertRaisesRegex(verdict.VerdictError, "must be unique"):
            verdict.Verifier(GENERATION, repeated)

    def test_digest_must_be_exact_hex_not_fromhex_whitespace(self):
        spaced = list(DIGESTS)
        spaced[0] = " " + DIGESTS[0][1:]
        with self.assertRaisesRegex(verdict.VerdictError, "exactly 64 hexadecimal"):
            verdict.Verifier(GENERATION, spaced)

    def test_snapshot_before_final_reply_cannot_be_reused_for_finish(self):
        events = []
        for role in range(1, 11):
            events.extend((request(role), reply(role)))
        events.extend((request(11), snapshot(0x7FF), reply(11), {"type": "finish"}))
        with self.assertRaisesRegex(verdict.VerdictError, "no post-commit"):
            verdict.verify_stream(EXPECTED, events)

    def test_snapshot_must_include_every_observed_successful_role(self):
        events = []
        for role in range(1, 11):
            events.extend((request(role), reply(role)))
        events.append(snapshot(0x1FF))
        with self.assertRaisesRegex(verdict.VerdictError, "omits observed successful role 10"):
            verdict.verify_stream(EXPECTED, events)

    def test_pm_must_be_first_successful_role(self):
        with self.assertRaisesRegex(verdict.VerdictError, "PM role 1"):
            verdict.verify_stream(EXPECTED, [request(2), reply(2)])

    def test_reply_requires_pending_request_and_known_role(self):
        with self.assertRaisesRegex(verdict.VerdictError, "no pending request"):
            verdict.verify_stream(EXPECTED, [reply(1)])
        with self.assertRaisesRegex(verdict.VerdictError, "role must be in 1..11"):
            verdict.verify_stream(EXPECTED, [request(12)])

    def test_cli_reads_expected_json_and_jsonl(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            expected_path = root / "expected.json"
            events_path = root / "events.jsonl"
            expected_path.write_text(json.dumps(EXPECTED))
            events_path.write_text("\n".join(json.dumps(event) for event in success_events()) + "\n")
            result = subprocess.run(
                [sys.executable, str(SCRIPT), str(expected_path), str(events_path)],
                text=True, capture_output=True, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout)["ok"], True)


if __name__ == "__main__":
    unittest.main()
