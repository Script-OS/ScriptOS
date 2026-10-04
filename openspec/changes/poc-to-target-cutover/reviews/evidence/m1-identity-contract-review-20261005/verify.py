#!/usr/bin/env python3
"""Read-only evidence check. Does not extract archives or execute tests."""
from pathlib import Path, PurePosixPath
import hashlib
import json
import re
import tarfile

HERE = Path(__file__).resolve().parent
manifest = json.loads((HERE / "manifest.json").read_text())
archive = HERE / manifest["archive"]["file"]
assert hashlib.sha256(archive.read_bytes()).hexdigest() == manifest["archive"]["sha256"]
expected = {row["path"]: row for row in manifest["members"]}
assert len(expected) == len(manifest["members"])
with tarfile.open(archive, "r:gz") as tar:
    members = tar.getmembers()
    assert len(members) == len(expected)
    data = {}
    for member in members:
        name = PurePosixPath(member.name)
        assert not name.is_absolute() and ".." not in name.parts
        assert member.isfile() and member.name in expected and member.name not in data
        payload = tar.extractfile(member).read()
        row = expected[member.name]
        assert len(payload) == row["bytes"]
        assert hashlib.sha256(payload).hexdigest() == row["sha256"]
        data[member.name] = payload
assert sum(len(value) for value in data.values()) == manifest["archive"]["logical_bytes"]
assert not any("/build/" in name or name.endswith((".o", ".rlib")) for name in data)

capture = json.loads(data["review/capture-manifest.json"])
assert capture["baseline"] == manifest["baseline"]
assert len(capture["baseline_files"]) == 34
for row in capture["baseline_files"]:
    payload = data["review/frozen/baseline/" + row["path"]]
    assert hashlib.sha256(payload).hexdigest() == row["sha256"]

inputs = manifest["host"]["inputs"]
assert len(inputs) == 86 and len({row["path"] for row in inputs}) == 86
for row in inputs:
    assert hashlib.sha256(data["review/host/frozen/" + row["path"]]).hexdigest() == row["sha256"]
source = "crates/shared/src/boot_policy.rs"
assert hashlib.sha256(data["review/host/frozen/" + source]).hexdigest() == manifest["candidate_sha256"]
assert data["review/host/frozen/" + source] == data["publication/published/" + source]
run = data["review/host/boot-policy-tests.stdout.txt"].decode()
passed = re.findall(r"^test (boot_policy::\S+) \.\.\. ok$", run, re.M)
assert len(passed) == len(set(passed)) == 11
assert "11 passed; 0 failed" in run and "211 filtered out" in run
assert "222 tests, 0 benchmarks" in data["review/host/shared-test-list.stdout.txt"].decode()
execution = data["review/host/execution-log.md"].decode()
assert execution.count("- RC: `0`") == 3
assert "no --cfg feature flags" in execution
assert manifest["host"]["boot_handoff_executed"] is False

qa = json.loads(data["review/git-qa/commit-qa.json"])["checks"]
assert qa["commit_full_sha"] == manifest["published_commit"]
assert qa["parent_is_expected"] and qa["actual_paths_equal_expected"]
assert qa["remote_points_to_commit"] and qa["boot_policy_sha_matches_expected"]
assert qa["host_inventory_count"] == qa["host_frozen_comparison_match_count"] == 86
assert qa["published_content_expected_match_count"] == 86
assert len(qa["published_paths"]) == 6
tasks = data["publication/published/openspec/changes/c5-normal-workspace-runtime/tasks.md"].decode()
assert re.search(r"^- \[ \] 2\.2 ", tasks, re.M)
assert re.search(r"^- \[ \] 2\.3 ", tasks, re.M)
for change in manifest["strict_changes"]:
    assert json.loads(data["review/strict/" + change + ".json"])["exit_code"] == 0

report = (HERE / manifest["report"]["file"]).resolve()
payload = report.read_bytes()
assert hashlib.sha256(payload).hexdigest() == manifest["report"]["sha256"]
assert re.findall(r"^\| (MIP\d{2}) \|", payload.decode(), re.M) == [f"MIP{i:02d}" for i in range(1, 13)]
print(json.dumps({"verified": True, "members": len(data), "baseline_files": 34,
                  "host_inputs": 86, "executed_tests": 11, "listed_tests": 222,
                  "published_paths": 6, "strict_changes": 3,
                  "boot_handoff_independent": False, "guest_executed": False}))
