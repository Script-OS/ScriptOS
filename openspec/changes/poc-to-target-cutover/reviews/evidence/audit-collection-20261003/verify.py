"""Read-only verification; never builds, signs, runs a guest, or changes Git."""
import hashlib
import json
import re
import subprocess
import tarfile
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[5]


def read_json(relative):
    return json.loads((HERE / relative).read_text())


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


manifest = read_json("manifest.json")
files = {str(p.relative_to(HERE)) for p in HERE.rglob("*") if p.is_file()}
assert files == set(manifest["evidence_files"]) | {"manifest.json"}
for relative, entry in manifest["evidence_files"].items():
    path = HERE / relative
    assert path.stat().st_size == entry["bytes"], relative
    assert digest(path) == entry["sha256"], relative
for relative, entry in manifest["review_artifacts"].items():
    assert digest(ROOT / relative) == entry["sha256"], relative

inventory = read_json("inventory.json")
declared = {x["test_name"]: x for x in inventory["test_declarations"]}
assert len(declared) == inventory["test_declaration_count"] == 48
runner = read_json("host/runner.json")
assert len(runner["runs"]) == runner["executed_commands"] == 32
member_manifest = read_json("host/raw-log-members.json")["members"]
with tarfile.open(HERE / "host/raw-logs.tar.gz", "r:gz") as archive:
    members = archive.getmembers()
    assert len(members) == len(member_manifest) == 64
    assert {m.name for m in members} == set(member_manifest)
    assert all(m.isfile() for m in members)
    logs = {m.name: archive.extractfile(m).read() for m in members}
for name, data in logs.items():
    assert len(data) == member_manifest[name]["bytes"]
    assert hashlib.sha256(data).hexdigest() == member_manifest[name]["sha256"]
actual_names = []
for run in runner["runs"]:
    for kind in ("stdout", "stderr"):
        assert hashlib.sha256(logs[run[kind + "_file"]]).hexdigest() == run[kind + "_sha256"]
    stdout = logs[run["stdout_file"]].decode()
    names = re.findall(r"^test ([^ ]+) \.\.\. ok$", stdout, re.M)
    results = re.findall(r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;", stdout, re.M)
    assert len(results) == 1
    assert tuple(map(int, results[0])) == (len(names), 0, 0)
    assert names == run["test_names"]
    assert len(names) == run["expected_selected"] == run["selected_count"] == run["passed_count"]
    assert run["rc"] == run["failed_count"] == run["ignored_count"] == 0
    assert "--locked" in run["argv"] and "--offline" in run["argv"] and "--lib" in run["argv"]
    assert Path(run["argv"][0]).is_absolute()
    assert Path(run["env"]["RUSTC"]).is_absolute()
    assert Path(run["argv"][0]).parent == Path(run["env"]["RUSTC"]).parent
    assert run["env"]["RUST_MIN_STACK"] == "67108864"
    actual_names.extend(names)
assert len(actual_names) == len(set(actual_names)) == runner["selected"] == runner["passed"] == 42
assert runner["failed"] == runner["ignored"] == 0 and runner["stopped"] is None
classes = Counter(declared[name]["classification"] for name in actual_names)
assert classes == Counter(pure_codec_helper=11, contract_helper=1, pure_wire_helper=1,
                          typed_helper=1, host_mechanism_model=27, host_capability_mechanism=1)

pre = read_json("host/pre-run.json")
post = read_json("host/post-run.json")
assert pre["head"] == post["head"] == manifest["baseline_head"]
assert pre["input_sha256"] == post["input_sha256"]
assert digest(HERE / "inventory.json") == pre["inventory_sha256"]
assert len(pre["input_sha256"]) == 25
for relative, expected in pre["input_sha256"].items():
    assert digest(ROOT / relative) == expected, relative
for run in runner["runs"]:
    assert run["input_sha256_after"] == pre["input_sha256"]
    assert run["head_after"] == pre["head"]
assert pre["cache_initially_absent"] and post["cache_exists"]
cleanup = read_json("host/cleanup.json")
assert cleanup["du_before_rc"] == cleanup["rm_rc"] == 0 and cleanup["absent_after"]
assert int(cleanup["du_before_stdout"].split()[0]) == 934548
assert cleanup["rm_argv"] == ["rm", "-rf", pre["cache"]]
assert pre["cache"] == post["cache"]
assert not Path(pre["cache"]).exists()
ignored = {x["test_name"] for x in pre["ignored_overlap_declarations"]}
assert len(ignored) == 6 and ignored.isdisjoint(actual_names)

for entry in read_json("slices/index.json"):
    source = ROOT / entry["source"]
    assert digest(source) == entry["source_sha256"], entry["source"]
    lines = source.read_text().splitlines(keepends=True)
    expected = "".join(f"{n:6d}\t{lines[n - 1]}" for lo, hi in entry["ranges"] for n in range(lo, hi + 1))
    assert (HERE / entry["file"]).read_text() == expected

validation = read_json("validation/summary.json")
assert len(validation["runs"]) == 2 and all(x["rc"] == 0 for x in validation["runs"])
proposal = ROOT / "openspec/changes/audit-record-current-evidence-reconciliation"
assert "skip_specs: true" in (proposal / ".openspec.yaml").read_text()
tasks = (proposal / "tasks.md").read_text()
assert len(re.findall(r"^- \[ \]", tasks, re.M)) == 4
assert not re.search(r"^- \[x\]", tasks, re.M)
report = ROOT / "openspec/changes/poc-to-target-cutover/reviews/20261003-audit-collection.md"
assert re.findall(r"^\| (A\d\d) \|", report.read_text(), re.M) == [f"A{i:02d}" for i in range(1, 26)]
for relative in ("docs/interfaces/kernel-abi/audit-record-v1.1.md",
                 "docs/interfaces/kernel-abi/native-abi-v10.0.md",
                 "docs/interfaces/kernel-abi/native-abi-v9.1.md"):
    original = subprocess.check_output(["git", "show", manifest["baseline_head"] + ":" + relative], cwd=ROOT)
    assert (ROOT / relative).read_bytes() == original
subprocess.run(["git", "merge-base", "--is-ancestor", manifest["baseline_head"], "HEAD"], cwd=ROOT, check=True)
print(json.dumps({"evidence_files": len(manifest["evidence_files"]), "host_commands": 32,
                  "passed": 42, "failed": 0, "ignored": 0, "overlap_not_run": 6,
                  "source_slices": len(read_json("slices/index.json")), "cache_absent": True,
                  "classes": dict(classes)}, ensure_ascii=False))
