from pathlib import Path
import hashlib
import json
import re
import tarfile

base = Path(__file__).resolve().parent
manifest = json.loads((base / "manifest.json").read_text())
archive = base / manifest["archive"]
assert archive.stat().st_size == manifest["archive_bytes"]
assert hashlib.sha256(archive.read_bytes()).hexdigest() == manifest["archive_sha256"]
expected = {row["path"]: row for row in manifest["members"]}
assert len(expected) == manifest["member_count"] == 1195
with tarfile.open(archive, "r:gz") as tar:
    members = tar.getmembers()
    assert len(members) == len(expected)
    assert len({member.name for member in members}) == len(members)
    blobs = {}
    for member in members:
        assert member.isfile() and member.name in expected
        assert not Path(member.name).is_absolute() and ".." not in Path(member.name).parts
        data = tar.extractfile(member).read()
        row = expected[member.name]
        assert len(data) == row["bytes"]
        assert hashlib.sha256(data).hexdigest() == row["sha256"]
        blobs[member.name] = data

for name, prefix in (("source-initial-drift.json", "source-initial-drift"), ("freeze-final.json", "source-final")):
    data = json.loads(blobs[name])
    rows = data["source_records"]
    assert len(rows) == len({row["path"] for row in rows}) == 572
    assert len([path for path in blobs if path.startswith(prefix + "/")]) == 572
    for row in rows:
        raw = blobs[prefix + "/" + row["path"]]
        assert len(raw) == row["bytes"]
        assert hashlib.sha256(raw).hexdigest() == row["sha256"]

initial = re.findall(r"^test (.+) \.\.\. ok$", blobs["harness-initial/four_waitcore_cases.stdout"].decode(), re.M)
rerun = re.findall(r"^test (.+) \.\.\. ok$", blobs["close-case-rerun.stdout"].decode(), re.M)
final = re.findall(r"^test (.+) \.\.\. ok$", blobs["source-final-test.stdout"].decode(), re.M)
assert (len(initial), len(rerun), len(final)) == (4, 1, 9)
assert rerun[0] in initial and len(set(initial + final)) == 13
result = json.loads(blobs["result.json"])
assert result["success"] and result["aggregate"]["execution_count"] == 14
assert result["aggregate"]["unique_test_identities"] == 13
assert result["corrected_close_case"]["preflight_precedes_release"]
assert result["final_candidate"]["before_after_all_572_match_freeze"]
corrected = blobs["harness-initial/tests/wait_channel.rs"].decode()
close = corrected.split("fn final_reader_close_publishes_broken_and_late_wait_observes_level", 1)[1]
assert close.index("preflight_publish_readiness") < close.index("release_reader")
assert "BYTE_SINK_CREDIT_CHANGED" not in corrected
for item in json.loads((base / "validation.json").read_text())["results"]:
    assert item["status"] == "fulfilled" and item["value"]["exit_code"] == 0
print(json.dumps({"ok": True, "members": len(expected), "source_epochs": [572, 572], "test_executions": 14, "unique_test_identities": 13}, indent=2))
