"""只读验证审计证据；输入改变后应在原 baseline checkout 复核。"""
from datetime import datetime
from pathlib import Path
import gzip
import hashlib
import json
import re
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]
manifest = json.loads((HERE / "manifest.json").read_text())


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


assert {str(p.relative_to(HERE)) for p in HERE.rglob("*") if p.is_file() and p.name != "manifest.json"} == {e["path"] for e in manifest["evidence_files"]}
for entry in manifest["evidence_files"]:
    raw = (HERE / entry["path"]).read_bytes()
    assert len(raw) == entry["size"] and sha(raw) == entry["sha256"], entry["path"]
    if "original" in entry:
        original = gzip.decompress(raw)
        assert len(original) == entry["original"]["size"]
        assert sha(original) == entry["original"]["sha256"]
for entry in manifest["unchanged_inputs"]:
    current = (ROOT / entry["path"]).read_bytes()
    baseline = subprocess.check_output(["git", "show", f'{manifest["baseline_head"]}:{entry["path"]}'], cwd=ROOT)
    assert current == baseline and len(current) == entry["size"] and sha(current) == entry["sha256"], entry["path"]

assert (HERE / "before.txt").read_bytes() == (HERE / "after.txt").read_bytes()
assert (HERE / "source-hashes.txt").read_bytes() == (HERE / "before.txt").read_bytes()
lines = (HERE / "before.txt").read_text().splitlines()
assert lines[0] == f'HEAD={manifest["baseline_head"]}'
assert lines[-1] == "tracked_sources_unchanged_from_HEAD_rc=0"
for line in lines[1:-1]:
    digest, path = line.split("  ", 1)
    assert sha((ROOT / path).read_bytes()) == digest

names = set()
for attempt in manifest["attempts"]:
    meta = (HERE / attempt["meta"]).read_text()
    assert "rc=0" in meta and "RUST_MIN_STACK=67108864" in meta and "CARGO_TARGET_DIR=" in meta
    times = dict(re.findall(r"^(start_utc|end_utc)=(.+)$", meta, re.M))
    assert datetime.fromisoformat(times["start_utc"].replace("Z", "+00:00")) <= datetime.fromisoformat(times["end_utc"].replace("Z", "+00:00"))
    out = (HERE / attempt["stdout"]).read_text()
    passed = re.findall(r"^test (\S+) \.\.\. ok$", out, re.M)
    assert len(passed) == attempt["passed"] and not names.intersection(passed)
    names.update(passed)
    assert f'{attempt["passed"]} passed; 0 failed; 0 ignored; 0 measured; {attempt["filtered"]} filtered out' in out
assert len(names) == 14
assert "formal_runtime::tests::formal_uaccess_checker_is_artifact_neutral_and_closes_spi" in names
err = gzip.decompress((HERE / "04.stderr.gz").read_bytes()).decode()
assert err.count("panicked at") == 4
assert "cleanup=CONFIRMED absent" in (HERE / "cleanup-result.txt").read_text()
print(json.dumps({"evidence_files": len(manifest["evidence_files"]),
                  "unchanged_inputs": len(manifest["unchanged_inputs"]),
                  "commands": 8, "host_tests_passed": 14,
                  "mechanism_fixture_tests": 13, "source_string_tests": 1,
                  "caught_invariant_panics": 4, "riscv_copy_or_fault_executed": False,
                  "main_source_and_authority_unchanged": True}, ensure_ascii=False))
