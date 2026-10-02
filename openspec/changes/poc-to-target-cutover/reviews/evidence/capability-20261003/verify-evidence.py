"""只读核对本次审计证据；未来修改输入后应使用原 baseline checkout。"""
from datetime import datetime
from pathlib import Path
import gzip
import hashlib
import json
import re
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]
manifest = json.loads((HERE / "manifest.json").read_text())
assert {str(p.relative_to(HERE)) for p in HERE.rglob("*") if p.is_file() and p.name != "manifest.json"} == {e["path"] for e in manifest["evidence_files"]}


def sha(data):
    return hashlib.sha256(data).hexdigest()


for entry in manifest["evidence_files"]:
    raw = (HERE / entry["path"]).read_bytes()
    assert len(raw) == entry["size"] and sha(raw) == entry["sha256"], entry["path"]
    if "original" in entry:
        original = gzip.decompress(raw)
        assert len(original) == entry["original"]["size"]
        assert sha(original) == entry["original"]["sha256"]
for entry in manifest["unchanged_inputs"]:
    current = (ROOT / entry["path"]).read_bytes()
    baseline = subprocess.check_output(
        ["git", "show", f'{manifest["baseline_head"]}:{entry["path"]}'], cwd=ROOT
    )
    assert current == baseline and sha(current) == entry["sha256"], entry["path"]
    assert len(current) == entry["size"]

baseline = HERE / "baseline"
for name in ["hashes-after.txt", "hashes-post-cleanup.txt"]:
    assert (baseline / name).read_bytes() == (baseline / "hashes-before.txt").read_bytes()
assert f'HEAD={manifest["baseline_head"]}\n' in (baseline / "environment.txt").read_text()
for line in (baseline / "hashes-before.txt").read_text().splitlines():
    digest, path = line.split("  ", 1)
    assert sha((ROOT / path).read_bytes()) == digest

passed_names = set()
for attempt in manifest["attempts"]:
    meta = (HERE / attempt["meta"]).read_text()
    assert f'rc={attempt["rc"]}' in meta
    assert "RUST_MIN_STACK=67108864" in meta and "CARGO_TARGET_DIR=" in meta
    times = dict(re.findall(r"^(start_utc|end_utc)=(.+)$", meta, re.M))
    assert datetime.fromisoformat(times["start_utc"].replace("Z", "+00:00")) <= datetime.fromisoformat(times["end_utc"].replace("Z", "+00:00"))
    out = (HERE / attempt["stdout"]).read_text()
    names = re.findall(r"^test (\S+) \.\.\. ok$", out, re.M)
    if attempt["rc"] == 0:
        footer = f'{attempt["passed"]} passed; 0 failed; 0 ignored; 0 measured; {attempt["filtered"]} filtered out'
        assert footer in out and len(names) == attempt["passed"], attempt["meta"]
        assert not (passed_names & set(names))
        passed_names.update(names)
    else:
        err = gzip.decompress((HERE / attempt["stderr"]).read_bytes()).decode()
        assert attempt["rc"] == 101 and not names and "test result:" not in out
        assert "error[E0433]: cannot find module or crate `std`" in err
        assert "could not compile `sos-kernel` (lib test)" in err
assert len(passed_names) == 50
assert "capability::tests::review_borrow_duplicates_cannot_escape_and_terminal_cleans_entire_scope" in passed_names

for folder, additions in [("borrow-first", 69), ("borrow-retry", 68)]:
    proof = HERE / folder
    assert (proof / "before.txt").read_bytes() == (proof / "after.txt").read_bytes()
    head_line, hash_line = (proof / "before.txt").read_text().splitlines()
    assert head_line == f'HEAD={manifest["baseline_head"]}'
    digest, source = hash_line.split("  ", 1)
    patch = proof / "diff.patch"
    assert patch.read_bytes() == (proof / "diff-after.patch").read_bytes()
    subprocess.run(["git", "apply", "--check", str(patch)], cwd=ROOT, check=True)
    numstat = subprocess.check_output(["git", "apply", "--numstat", str(patch)], cwd=ROOT, text=True)
    assert numstat.strip() == f"{additions}\t0\t{source}"
    with tempfile.TemporaryDirectory(prefix="scriptos-cap-proof-") as scratch:
        destination = Path(scratch) / source
        destination.parent.mkdir(parents=True)
        destination.write_bytes((ROOT / source).read_bytes())
        subprocess.run(["git", "apply", str(patch)], cwd=scratch, check=True)
        assert sha(destination.read_bytes()) == digest
    assert "cleanup=CONFIRMED absent" in (proof / "cleanup-result.txt").read_text()
assert "cleanup=CONFIRMED absent" in (baseline / "cleanup-result.txt").read_text()

print(json.dumps({"evidence_files": len(manifest["evidence_files"]),
                  "unchanged_inputs": len(manifest["unchanged_inputs"]),
                  "cargo_commands": 8, "successful_commands": 7,
                  "fixture_compile_failures": 1, "existing_tests_passed": 49,
                  "isolated_tests_passed": 1, "main_source_unchanged": True,
                  "both_patches_apply_and_reproduce_source_hash": True}, ensure_ascii=False))
