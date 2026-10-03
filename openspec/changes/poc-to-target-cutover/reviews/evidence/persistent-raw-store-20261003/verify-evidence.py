#!/usr/bin/env python3
"""Read-only audit verification; no Cargo, guest execution or mutation."""
import hashlib
import json
import re
import subprocess
from pathlib import Path

E = Path(__file__).resolve().parent
R = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], cwd=E, text=True).strip())


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def read_json(path):
    return json.loads(path.read_text())


manifest = read_json(E / "manifest.json")
for item in manifest["files"]:
    raw = (E / item["path"]).read_bytes()
    assert len(raw) == item["bytes"] and sha(raw) == item["sha256"], item["path"]
for item in manifest["review_artifacts"]:
    raw = (R / item["path"]).read_bytes()
    assert len(raw) == item["bytes"] and sha(raw) == item["sha256"], item["path"]

inputs = read_json(E / "inputs/pre-edit.json")
assert inputs["baseline"] == manifest["baseline"]
baseline_files = {}
for item in inputs["inputs"]:
    raw = subprocess.check_output(["git", "show", inputs["baseline"] + ":" + item["path"]], cwd=R)
    assert len(raw) == item["baseline_bytes"] and sha(raw) == item["baseline_sha256"], item["path"]
    baseline_files[item["path"]] = raw
    if item["path"].startswith("crates/") or item["path"] in {
        "Cargo.toml", "Cargo.lock", "docs/architecture/storage/persistent-raw-store.md",
        "docs/interfaces/storage-formats/raw-store-v1.1.md",
    }:
        assert (R / item["path"]).read_bytes() == raw, "Source/spec/tasks modified: " + item["path"]
    if item["path"] == "openspec/changes/poc-to-target-cutover/tasks.md":
        assert sha((R / item["path"]).read_bytes()) == item["worktree_sha256"], "Preexisting task edits changed"

inventory = read_json(E / "inventory.json")
declarations = inventory["test_declarations"]
assert len(declarations) == 101 and inventory["test_summary"]["ignored_declaration_count"] == 0
for item in inventory["physical_inputs"]:
    assert sha(baseline_files[item["path"]]) == item["sha256"], item["path"]
for item in declarations:
    line = baseline_files[item["source"]].decode().splitlines()[item["fn_line"] - 1]
    assert "fn " + item["cargo_display_name"].split("::")[-1] + "(" in line, item

pre = read_json(E / "runs/pre-run.json")
post = read_json(E / "runs/post-run.json")
assert pre["head"] == post["head"] == inputs["baseline"]
assert pre["input_sha256"] == post["input_sha256"]
assert pre["cache_initially_absent"] and post["cache_exists"]  # post-run precedes cleanup
for path, digest in pre["input_sha256"].items():
    assert sha((R / path).read_bytes()) == digest, path
runner = read_json(E / "runs/runner.json")
assert (runner["requested_commands"], runner["executed_commands"], runner["selected"], runner["passed"],
        runner["failed"], runner["ignored"]) == (6, 6, 101, 101, 0, 0)

selected = []
groups = [
    ("shared", "lib", "shared", "raw_store::tests::", 71),
    ("shared", "lib", "shared", "raw_store_service::tests::", 17),
    ("shared", "integration-test", "raw_store_authorization", "", 5),
    ("packaging", "lib", "packaging", "raw_store_image::tests::", 5),
    ("packaging", "integration-test", "raw_store_seed", "", 2),
    ("packaging", "bin", "provision-raw-store", "tests::", 1),
]
for number, (package, kind, target, module, count) in enumerate(groups, 1):
    meta = read_json(E / "runs" / (f"{number:02}.json"))
    assert meta == runner["runs"][number - 1]
    argv = [pre["cargo"], "test", "--locked", "--offline", "-p", package]
    argv += ["--lib"] if kind == "lib" else ["--test" if kind == "integration-test" else "--bin", target]
    if package == "shared":
        argv += ["--features", "raw-store-format"]
    if module:
        argv += [module]
    argv += ["--", "--nocapture", "--test-threads=1"]
    assert meta["argv"] == argv and meta["rc"] == 0
    assert meta["env"] == {"CARGO_TARGET_DIR": pre["cache_path"], "RUSTC": pre["rustc"],
                           "RUST_MIN_STACK": "67108864"}
    assert meta["selected_count"] == meta["passed_count"] == count
    assert meta["failed_count"] == meta["ignored_count"] == 0
    stdout = (E / "runs" / meta["stdout_file"]).read_bytes()
    stderr = (E / "runs" / meta["stderr_file"]).read_bytes()
    assert sha(stdout) == meta["stdout_sha256"] and sha(stderr) == meta["stderr_sha256"]
    names = re.findall(r"^test (\S+) \.\.\. ok$", stdout.decode(), re.M)
    declared = [d["cargo_display_name"] for d in declarations
                if d["cargo_target"] == {"package": package, "kind": kind, "name": target}
                and d["cargo_display_name"].startswith(module)]
    assert len(names) == count and set(names) == set(declared) and names == meta["test_names"]
    assert f"{count} passed; 0 failed; 0 ignored" in stdout.decode()
    selected.extend((package, kind, target, name) for name in names)
assert len(selected) == len(set(selected)) == 101

cleanup = read_json(E / "runs/cleanup.json")
assert post["utc"] <= cleanup["cleanup_start_utc"] <= cleanup["cleanup_end_utc"]
assert cleanup["rm_rc"] == 0 and cleanup["absent_after"] and not Path(pre["cache_path"]).exists()
assert cleanup["rm_argv"] == ["rm", "-rf", pre["cache_path"]]
assert int(cleanup["du_before_stdout"].split()[0]) == 650112

for item in read_json(E / "inputs/source-slices.json"):
    source = baseline_files[item["path"]]
    # Shared plan already contained parallel edits, so use the captured slice identity there.
    if sha(source) == item["source_sha256"]:
        lines = source.decode().splitlines(keepends=True)
        raw = "".join(f"{i}: {lines[i - 1]}" for i in range(item["start"], item["end"] + 1)).encode()
        assert raw == (E / item["output"]).read_bytes(), item["output"]
    assert sha((E / item["output"]).read_bytes()) == item["sha256"]

coverage = read_json(E / "inputs/coverage-inventory.json")
assert coverage["head"] == inputs["baseline"] and len(coverage["reports"]) == 26
assert coverage["scope"]["total_report_rows"] == 479
assert len(coverage["plan_to_report_literal_mapping"]) == 65
for item in coverage["scope"]["read_file_sha256"]:
    if item["path"] != "openspec/changes/poc-to-target-cutover/plan.md":
        assert sha((R / item["path"]).read_bytes()) == item["sha256"], item["path"]

for change in manifest["changes"]:
    tasks = (R / "openspec/changes" / change / "tasks.md").read_text()
    assert "- [ ]" in tasks and "- [x]" not in tasks and "- [X]" not in tasks
    assert "PROPOSED" in (R / "openspec/changes" / change / "proposal.md").read_text()
    assert "skip_specs: true" in (R / "openspec/changes" / change / ".openspec.yaml").read_text()
report = (R / manifest["report_path"]).read_text()
assert re.findall(r"^\| (R\d\d) \|", report, re.M) == [f"R{i:02}" for i in range(1, 28)]
assert "未确认新的实现缺陷" in report and "101个唯一" in report and "C5 apply未开" in report
validations = read_json(E / "validation/summary.json")
assert len(validations["runs"]) == 4 and all(item["rc"] == 0 for item in validations["runs"])
for item in validations["runs"]:
    assert item["argv"][-1] == "--strict" and item["argv"][1] == "validate"
    for suffix in ["stdout", "stderr"]:
        assert sha((E / "validation" / item[suffix + "_file"]).read_bytes()) == item[suffix + "_sha256"]
scope = read_json(E / "shared-index-scope.json")
assert scope["baseline"] == inputs["baseline"]
for item in scope["files"]:
    candidate = baseline_files[item["path"]].decode()
    for operation in item["operations"]:
        if operation["kind"] == "append":
            candidate += operation["content"]
        else:
            assert candidate.count(operation["anchor"]) == 1
            replacement = (operation["anchor"] + operation["content"] if operation["kind"] == "insert_after"
                           else operation["content"] + operation["anchor"])
            candidate = candidate.replace(operation["anchor"], replacement, 1)
    assert sha(candidate.encode()) == item["candidate_sha256"]
    assert item["owned_marker"] in (R / item["path"]).read_text()
print("PASS: 27 audit rows, 101 declared/selected/passed host tests, baseline/spec/source, 3 unimplemented proposals, strict validation and owned cache cleanup.")
