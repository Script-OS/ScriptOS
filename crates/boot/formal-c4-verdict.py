#!/usr/bin/env python3
"""Fail-closed verdict for externally observed C4 Ready commits.

The input is a JSONL stream emitted by a post-commit observer. A Ready reply is
counted only when it matches a pending request for the same role and generation;
success requires the unique eleven-role set and a final committed ledger snapshot.
"""

import argparse
import json
import re
import sys
from pathlib import Path


ROLE_MASK = (1 << 11) - 1
U32_MAX = (1 << 32) - 1
U64_MAX = (1 << 64) - 1
ZERO_DIGEST = "0" * 64


class VerdictError(ValueError):
    """The observed event stream cannot establish successful C4 Ready commits."""


def _object(value, fields, label):
    if not isinstance(value, dict) or set(value) != set(fields):
        raise VerdictError(f"{label} fields must be exactly: {', '.join(fields)}")
    return value


def _uint(value, maximum, label):
    if type(value) is not int or value < 0 or value > maximum:
        raise VerdictError(f"{label} must be an integer in 0..{maximum}")
    return value


def _digest(value, label):
    if not isinstance(value, str) or re.fullmatch(r"[0-9a-fA-F]{64}", value) is None:
        raise VerdictError(f"{label} must be exactly 64 hexadecimal characters")
    return value.lower()


class Verifier:
    def __init__(self, expected_generation, expected_digests):
        self.generation = _uint(expected_generation, U64_MAX, "expected generation")
        if self.generation == 0:
            raise VerdictError("expected generation must be nonzero")
        if not isinstance(expected_digests, (list, tuple)) or len(expected_digests) != 11:
            raise VerdictError("expected_digests must contain exactly eleven role-ordered digests")
        self.expected_digests = tuple(
            _digest(value, f"expected digest for role {role}")
            for role, value in enumerate(expected_digests, 1)
        )
        if any(value == ZERO_DIGEST for value in self.expected_digests):
            raise VerdictError("expected digests must be nonzero")
        if len(set(self.expected_digests)) != 11:
            raise VerdictError("expected digests must be unique across roles")
        self.pending = [0] * 12
        self.successful_roles = set()
        self.latest_snapshot = None
        self.finished = False

    def apply(self, event):
        if self.finished:
            raise VerdictError("event follows finish")
        if not isinstance(event, dict) or not isinstance(event.get("type"), str):
            raise VerdictError("event must be an object with a string type")
        kind = event["type"]
        if kind == "request":
            self._request(event)
        elif kind == "reply":
            self._reply(event)
        elif kind == "snapshot":
            self._snapshot(event)
        elif kind == "failure":
            _object(event, ("type", "reason"), "failure")
            if not isinstance(event["reason"], str) or not event["reason"].strip():
                raise VerdictError("failure reason must be nonempty text")
            raise VerdictError(f"observer reported failure: {event['reason']}")
        elif kind == "finish":
            _object(event, ("type",), "finish")
            self._finish()
            self.finished = True
        else:
            raise VerdictError(f"unknown event type: {kind}")
        return self

    def _event_identity(self, event, fields, label):
        _object(event, ("type", *fields), label)
        role = _uint(event["role"], U32_MAX, f"{label} role")
        generation = _uint(event["generation"], U64_MAX, f"{label} generation")
        if role < 1 or role > 11:
            raise VerdictError(f"{label} role must be in 1..11")
        if generation != self.generation:
            raise VerdictError(f"{label} generation does not match expected generation")
        return role

    def _request(self, event):
        role = self._event_identity(event, ("role", "generation"), "request")
        self.pending[role] += 1
        self.latest_snapshot = None

    def _reply(self, event):
        role = self._event_identity(event, ("role", "generation", "status"), "reply")
        status = _uint(event["status"], U32_MAX, "reply status")
        if self.pending[role] == 0:
            raise VerdictError("reply has no pending request for this role and generation")
        self.pending[role] -= 1
        if status != 0:
            raise VerdictError(f"role {role} Ready reply was not Success")
        if not self.successful_roles and role != 1:
            raise VerdictError("PM role 1 must be the first successful Ready reply")
        self.successful_roles.add(role)
        self.latest_snapshot = None

    def _snapshot(self, event):
        _object(
            event,
            ("type", "generation", "phase", "started_mask", "ready_mask", "healthy", "digests"),
            "snapshot",
        )
        generation = _uint(event["generation"], U64_MAX, "snapshot generation")
        if generation != self.generation:
            raise VerdictError("snapshot generation does not match expected generation")
        if event["phase"] != "Active":
            raise VerdictError("snapshot phase is not Active")
        if type(event["healthy"]) is not bool or not event["healthy"]:
            raise VerdictError("snapshot is unhealthy")
        started = _uint(event["started_mask"], U32_MAX, "snapshot started_mask")
        ready = _uint(event["ready_mask"], U32_MAX, "snapshot ready_mask")
        if started & ~ROLE_MASK or ready & ~ROLE_MASK or ready & ~started:
            raise VerdictError("snapshot masks are outside the eleven-role started set")
        values = event["digests"]
        if not isinstance(values, list) or len(values) != 11:
            raise VerdictError("snapshot digests must contain exactly eleven role-ordered entries")
        digests = tuple(_digest(value, f"snapshot digest for role {role}")
                        for role, value in enumerate(values, 1))
        for role, digest in enumerate(digests, 1):
            bit = 1 << (role - 1)
            if ready & bit:
                if digest != self.expected_digests[role - 1]:
                    raise VerdictError(f"ready snapshot digest mismatch for role {role}")
            elif digest != ZERO_DIGEST:
                raise VerdictError(f"unready role {role} must have a zero digest")
        for role in self.successful_roles:
            if not ready & (1 << (role - 1)):
                raise VerdictError(f"snapshot omits observed successful role {role}")
        self.latest_snapshot = {
            "generation": generation,
            "phase": event["phase"],
            "started_mask": started,
            "ready_mask": ready,
            "healthy": event["healthy"],
            "digests": digests,
        }

    def _finish(self):
        if any(self.pending[1:]):
            raise VerdictError("finish has unresolved Ready requests")
        if self.successful_roles != set(range(1, 12)):
            raise VerdictError("finish lacks eleven unique successful Ready replies")
        snapshot = self.latest_snapshot
        if snapshot is None:
            raise VerdictError("finish has no post-commit ledger snapshot")
        if snapshot["generation"] != self.generation or snapshot["phase"] != "Active":
            raise VerdictError("final snapshot is not the expected Active generation")
        if not snapshot["healthy"] or snapshot["started_mask"] != ROLE_MASK:
            raise VerdictError("final snapshot is unhealthy or does not contain all started roles")
        if snapshot["ready_mask"] != ROLE_MASK:
            raise VerdictError("final snapshot does not contain all eleven Ready commits")
        if snapshot["digests"] != self.expected_digests:
            raise VerdictError("final snapshot digests do not match all expected roots")

    def result(self):
        if not self.finished:
            raise VerdictError("event stream ended without finish")
        return {
            "ok": True,
            "generation": self.generation,
            "successful_roles": sorted(self.successful_roles),
            "ready_mask": ROLE_MASK,
        }


def verify_stream(expected, events):
    _object(expected, ("generation", "digests"), "expected roots")
    verifier = Verifier(expected["generation"], expected["digests"])
    for event in events:
        verifier.apply(event)
    return verifier.result()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("expected", type=Path, help="JSON with generation and role-ordered digests")
    parser.add_argument("events", type=Path, help="JSONL post-commit observer events")
    args = parser.parse_args(argv)
    try:
        expected = json.loads(args.expected.read_text())
        events = []
        for number, line in enumerate(args.events.read_text().splitlines(), 1):
            if not line.strip():
                raise VerdictError(f"blank JSONL line at {number}")
            try:
                events.append(json.loads(line))
            except json.JSONDecodeError as error:
                raise VerdictError(f"invalid JSON on event line {number}: {error.msg}") from error
        print(json.dumps(verify_stream(expected, events), separators=(",", ":")))
        return 0
    except (OSError, json.JSONDecodeError, VerdictError) as error:
        print(f"c4 verdict: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
