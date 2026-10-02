from pathlib import Path
import hashlib
import json
import subprocess

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]
manifest = json.loads((HERE / "manifest.json").read_text())


def check(path, entry):
    data = path.read_bytes()
    assert len(data) == entry["size"], str(path)
    assert hashlib.sha256(data).hexdigest() == entry["sha256"], str(path)


for entry in manifest["evidence_files"]:
    check(HERE / entry["path"], entry)
for entry in manifest["unchanged_inputs"]:
    check(ROOT / entry["path"], entry)
assert (HERE / "head.txt").read_text().strip() == manifest["baseline_head"]
assert (HERE / "head-after.txt").read_text() == (HERE / "head.txt").read_text()
assert (HERE / "input-sha256-after.txt").read_bytes() == (HERE / "input-sha256.txt").read_bytes()
assert (HERE / "exit-code.txt").read_text().strip() == "0"
assert (HERE / "cleanup-verification.txt").read_text().strip() == "absent"
stdout = (HERE / "stdout.log").read_text()
assert "57 passed; 0 failed; 0 ignored; 0 measured; 1036 filtered out" in stdout
for observation in manifest["observation_tests"]:
    assert f"test wait::tests::{observation} ... ok" in stdout
assert "batch=false; ordinary MAX-2->MAX-1 accepted" in stdout
assert "batch=true; ordinary MAX-2->MAX-1 accepted" in stdout
assert "legal Terminal (MAX,2)->ordinary exact ack accepted (MAX,0)" in stdout
assert (HERE / "audit-test.patch").read_bytes() == (HERE / "git-diff.patch").read_bytes()
patch = HERE / "audit-test.patch"
subprocess.run(["git", "apply", "--check", str(patch)], cwd=ROOT, check=True)
numstat = subprocess.check_output(["git", "apply", "--numstat", str(patch)], cwd=ROOT, text=True)
assert numstat.strip() == "52\t0\tcrates/sos-kernel/src/wait.rs"
print(json.dumps({
    "evidence_files": len(manifest["evidence_files"]),
    "unchanged_inputs": len(manifest["unchanged_inputs"]),
    "attempts": 1,
    "baseline_tests_passed": 55,
    "defect_observation_tests_passed": 2,
    "patch_applies_to_unchanged_main_source": True,
    "defects_fixed": False,
}))
