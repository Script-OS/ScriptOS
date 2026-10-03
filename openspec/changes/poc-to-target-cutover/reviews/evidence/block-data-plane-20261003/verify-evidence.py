#!/usr/bin/env python3
"""Read-only audit verification. No Cargo, guest, signing, or source mutation."""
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


def git(*args):
    return subprocess.check_output(["git", *args], cwd=R)


manifest = read_json(E / "manifest.json")
assert len(manifest["files"]) == manifest["files_count"]
assert len({x["path"] for x in manifest["files"]}) == manifest["files_count"]
for item in manifest["files"]:
    raw = (E / item["path"]).read_bytes()
    assert len(raw) == item["bytes"] and sha(raw) == item["sha256"], item["path"]
for item in manifest["review_artifacts"]:
    raw = (R / item["path"]).read_bytes()
    assert len(raw) == item["bytes"] and sha(raw) == item["sha256"], item["path"]

baseline = read_json(E / "baseline.json")
assert baseline["head"] == manifest["baseline"]
sources = {}
for item in baseline["inputs"] + read_json(E / "additional-inputs.json")["inputs"]:
    raw = git("show", baseline["head"] + ":" + item["path"])
    assert sha(raw) == item["baseline_sha256"], item["path"]
    assert git("rev-parse", baseline["head"] + ":" + item["path"]).decode().strip() == item["baseline_blob"]
    sources[item["path"]] = raw
    if item["path"].startswith("crates/") or item["path"] in {"Cargo.toml", "Cargo.lock", "targets/scriptos-rv64.json"}:
        assert sha((R / item["path"]).read_bytes()) == item["sha256"] == sha(raw), item["path"]

inventory = read_json(E / "inventory.json")
assert inventory["baseline_head"] == baseline["head"]
assert inventory["test_declaration_count"] == 33 and inventory["primary_test_declaration_count"] == 27
assert len(inventory["test_declarations"]) == 33
for path, digest in inventory["source_sha256"].items():
    assert sha(sources[path]) == digest
for item in inventory["test_declarations"]:
    lines = sources[item["file"]].decode().splitlines()
    assert "fn " + item["qualified_test_name"].split("::")[-1] + "(" in lines[item["declaration_line"] - 1], item

pre = read_json(E / "runs/pre-run.json")
post = read_json(E / "runs/post-run.json")
assert pre["head"] == post["head"] == baseline["head"]
assert pre["source_sha256"] == post["source_sha256"]
for path, digest in pre["source_sha256"].items():
    assert sha((R / path).read_bytes()) == digest
assert pre["inventory_sha256"] == sha((E / "inventory.json").read_bytes())
runner = read_json(E / "runs/runner.json")
assert (runner["requested_groups"], runner["executed_groups"], runner["selected"], runner["passed"],
        runner["failed"], runner["ignored"]) == (8, 8, 34, 34, 0, 0)
groups = [
    ("device-data", "scriptos-system-services", ["--lib"], "device_data::tests::", 10),
    ("block-driver", "scriptos-system-services", ["--bin", "scriptos-block"], "tests::", 1),
    ("block-service", "shared", ["--lib"], "block_service::tests::", 5),
    ("virtio-block-core", "virtio-block-core", ["--lib"], "tests::", 8),
    ("virtio-mmio-core", "virtio-mmio-core", ["--lib"], "tests::", 3),
    ("runtime-native", "runtime-native", ["--lib"], "tests::typed_calls_round_trip_through_the_shared_decoder", 1),
    ("sos-kernel", "sos-kernel", ["--lib"], "tests::qemu_block_io_descriptor_budget_matches_policy_and_source_grant", 1),
    ("sos-kernel", "sos-kernel", ["--lib"], "tests::formal_block_", 5),
]
selected = []
for number, (target_id, package, target_args, filter_text, count) in enumerate(groups, 1):
    meta = read_json(E / "runs" / f"{number:02}.json")
    assert meta == runner["runs"][number - 1]
    argv = [pre["cargo"], "test", "--locked", "--offline", "-p", package, *target_args,
            filter_text, "--", "--nocapture", "--test-threads=1"]
    assert meta["argv"] == argv and meta["rc"] == 0
    assert meta["env"]["RUSTC"] == pre["rustc"]
    assert meta["env"]["RUST_MIN_STACK"] == "67108864"
    assert meta["env"]["CARGO_TARGET_DIR"] == pre["cache"]
    assert meta["selected_count"] == meta["passed_count"] == count
    assert meta["failed_count"] == meta["ignored_count"] == 0
    out = (E / "runs" / meta["stdout_file"]).read_bytes()
    err = (E / "runs" / meta["stderr_file"]).read_bytes()
    assert sha(out) == meta["stdout_sha256"] and sha(err) == meta["stderr_sha256"]
    names = re.findall(r"^test (\S+) \.\.\. ok$", out.decode(), re.M)
    assert names == meta["test_names"] and len(names) == count
    assert f"{count} passed; 0 failed; 0 ignored" in out.decode()
    declared = {d["qualified_test_name"].split("::")[-1] for d in inventory["test_declarations"]
                if d["target_id"] == target_id and filter_text in d["qualified_test_name"]}
    if number == 8:
        declared.add("formal_block_advances_only_sepc_and_cannot_replay_the_same_continuation")
    assert {name.split("::")[-1] for name in names} == declared, number
    selected.extend((package, tuple(target_args), name) for name in names)
assert len(selected) == len(set(selected)) == 34

reconciliation = read_json(E / "selection-reconciliation.json")
assert reconciliation["initial_inventory_declarations"] == 33 and reconciliation["actual_passed"] == 34
extra = reconciliation["extra"]
assert "fn " + extra["qualified_test_name"].split("::")[-1] + "(" in sources[extra["file"]].decode().splitlines()[extra["declaration_line"] - 1]
assert sha(sources[extra["file"]]) == extra["source_sha256"]
assert extra["file"] not in pre["source_sha256"]  # supplemental hash is post-run only
cleanup = read_json(E / "runs/cleanup.json")
assert pre["cache_initially_absent"] and post["cache_exists"]
assert post["utc"] <= cleanup["start_utc"] <= cleanup["end_utc"]
assert cleanup["rm_argv"] == ["rm", "-rf", pre["cache"]]
assert cleanup["rm_rc"] == 0 and cleanup["absent_after"] and not Path(pre["cache"]).exists()
assert int(cleanup["du_before_stdout"].split()[0]) == 926064

lowering = read_json(E / "lowering/metadata.json")
assert lowering["rc"] == lowering["version_rc"] == 0
assert lowering["target"] == "riscv64gc-unknown-none-elf"
assert sha((E / "lowering/lowering.rs").read_bytes()) == lowering["source_sha256"]
assert "not ScriptOS target" in lowering["scope"]
asm = (E / "lowering/lowering.s").read_text()
body = asm.split("publication_lowering:\n", 1)[1].split(".Lfunc_end0:", 1)[0]
assert len(re.findall(r"\bfence\b", body)) == 1 and re.search(r"fence\s+rw, w", body)
assert re.search(r"sh\s+a2, 0\(a1\)\s+sw\s+zero, 0\(a3\)", body)

for item in read_json(E / "source-slices.json"):
    raw = (E / "source-slices" / item["name"]).read_bytes()
    assert sha(raw) == item["slice_sha256"]
    source = sources[item["path"]]
    if sha(source) == item["source_sha256"]:
        lines = source.decode().splitlines()
        expected = "".join(f"{i}: {lines[i-1]}\n" for i in range(item["first_line"], item["last_line"] + 1))
        assert raw == expected.encode(), item["name"]
    else:
        assert item["path"] == "openspec/changes/poc-to-target-cutover/plan.md"

scope = read_json(E / "shared-index-scope.json")
assert scope["baseline"] == baseline["head"]
for item in scope["files"]:
    raw = git("show", baseline["head"] + ":" + item["path"])
    assert sha(raw) == item["baseline_sha256"]
    candidate = raw.decode()
    for op in item["operations"]:
        if op["kind"] == "after":
            assert candidate.count(op["marker"]) == 1
            candidate = candidate.replace(op["marker"], op["marker"] + op["addition"])
        else:
            assert op["kind"] == "append"
            candidate += op["addition"]
        assert op["addition"] in (R / item["path"]).read_text()
    assert sha(candidate.encode()) == item["candidate_sha256"]
    current_head = git("rev-parse", "HEAD").decode().strip()
    if current_head != baseline["head"]:
        assert sha(git("show", "HEAD:" + item["path"])) == item["candidate_sha256"]

report = R / "openspec/changes/poc-to-target-cutover/reviews/20261003-block-data-plane.md"
assert re.findall(r"^\| (B\d\d) \|", report.read_text(), re.M) == [f"B{i:02}" for i in range(1, 25)]
tasks = (R / "openspec/changes/block-dma-mmio-ordering-integrity/tasks.md").read_text()
assert len(re.findall(r"^- \[ \]", tasks, re.M)) == 5 and not re.search(r"^- \[[xX]\]", tasks, re.M)
validation = read_json(E / "validation/summary.json")["runs"]
assert [x["name"] for x in validation] == ["block-dma-mmio-ordering-integrity", "poc-to-target-cutover"]
for meta in validation:
    assert meta["rc"] == 0 and meta["argv"][1:] == ["validate", meta["name"], "--strict"]
    assert sha((E / "validation" / meta["stdout_file"]).read_bytes()) == meta["stdout_sha256"]
    assert sha((E / "validation" / meta["stderr_file"]).read_bytes()) == meta["stderr_sha256"]
print("Verified: 24 audit rows; 34 host passes (27 primary + 7 auxiliary); reduced RV64 lowering; two strict validations; source SHA and cache cleanup; audit-only scope.")
