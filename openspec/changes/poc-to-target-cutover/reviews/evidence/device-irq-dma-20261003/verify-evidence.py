#!/usr/bin/env python3
"""只读核对本次审计证据；不执行 Cargo、QEMU 或文件修改。"""
import hashlib
import json
import re
import subprocess
from pathlib import Path

E = Path(__file__).resolve().parent
R = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], cwd=E, text=True).strip())


def sha(data):
    return hashlib.sha256(data).hexdigest()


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
assert manifest["baseline"] == inputs["baseline"]
for item in inputs["inputs"]:
    raw = subprocess.check_output(["git", "show", inputs["baseline"] + ":" + item["path"]], cwd=R)
    assert len(raw) == item["baseline_bytes"] and sha(raw) == item["baseline_sha256"], item["path"]
    if item["path"].startswith("crates/") or item["path"] == "Cargo.lock":
        assert (R / item["path"]).read_bytes() == raw, "主线源码被修改: " + item["path"]

inventory = read_json(E / "inventory.json")
declarations = inventory["test_declarations"]
assert len(declarations) == 126
selected = []
for run_id, package, module, expected_count in [
    ("01", "sos-kernel", "device::tests::", 21),
    ("02", "sos-kernel", "device_gateway::tests::", 31),
    ("07", "shared", "device_gateway::tests::", 10),
    ("08", "virtio-mmio-core", "tests::", 3),
    ("09", "virtio-block-core", "tests::", 8),
]:
    meta = read_json(E / "runs" / (run_id + ".json"))
    assert meta["rc"] == 0
    assert meta["argv"] == ["cargo", "test", "--locked", "--offline", "-p", package, "--lib", module,
                            "--", "--nocapture", "--test-threads=1"]
    stdout = (E / "runs" / (run_id + ".stdout")).read_bytes()
    stderr = (E / "runs" / (run_id + ".stderr")).read_bytes()
    assert sha(stdout) == meta["stdout_sha256"] and sha(stderr) == meta["stderr_sha256"]
    names = re.findall(r"^test (\S+) \.\.\. ok$", stdout.decode(), re.M)
    declared = [d["cargo_display_name"] for d in declarations
                if d["cargo_target"]["package"] == package and d["cargo_display_name"].startswith(module)]
    assert len(names) == expected_count and set(names) == set(declared)
    assert names == meta["test_names"]
    assert f"{expected_count} passed; 0 failed; 0 ignored" in stdout.decode()
    selected.extend((package, name) for name in names)
assert len(selected) == len(set(selected)) == 73

for run_id, diagnostic in [("03", "invalid register `a7`"), ("10-cross", "can't find crate for `core`"),
                           ("observation-01", "cannot find macro `println`")]:
    meta = read_json(E / "runs" / (run_id + ".json"))
    assert meta["rc"] == 101
    stdout = (E / "runs" / (run_id + ".stdout")).read_bytes()
    stderr = (E / "runs" / (run_id + ".stderr")).read_bytes()
    assert sha(stdout) == meta["stdout_sha256"] and sha(stderr) == meta["stderr_sha256"]
    assert b"test result:" not in stdout and diagnostic in stderr.decode()
skipped = read_json(E / "runs/continuation-pre.json")["skipped_groups"]
assert [s["selection_index"] for s in skipped] == [4, 5, 6]
assert sum(s["declared_count"] for s in skipped) + 34 == 53
assert not any((E / "runs" / (run_id + ".json")).exists() for run_id in ["04", "05", "06"])

cross = read_json(E / "runs/11-cross-stable.json")
assert cross["rc"] == 0 and cross["argv"][1] == "check"
assert cross["argv"][0] == cross["stable_cargo"] and cross["env"]["RUSTC"] == cross["stable_rustc"]
assert cross["argv"][-2:] == ["--target", "riscv64gc-unknown-none-elf"]
for suffix in ["stdout", "stderr"]:
    assert sha((E / "runs" / ("11-cross-stable." + suffix)).read_bytes()) == cross[suffix + "_sha256"]

obs = read_json(E / "runs/observation-02.json")
assert obs["rc"] == 0 and "--exact" in obs["argv"]
obs_name = "device_gateway::tests::review_observe_dma_binding_key_reuse_at_device_admission"
assert obs_name in obs["argv"] and obs["selected_count"] == obs["passed_count"] == 1
stdout = (E / "runs/observation-02.stdout").read_bytes()
stderr = (E / "runs/observation-02.stderr").read_bytes()
assert sha(stdout) == obs["stdout_sha256"] and sha(stderr) == obs["stderr_sha256"]
text = stdout.decode()
assert "running 1 test" in text and "1 passed; 0 failed; 0 ignored" in text
assert re.findall(r"^test (\S+) \.\.\.", text, re.M) == [obs_name]
assert "review key=55 admitted distinct attachment=" in text and "review key=54 admitted distinct attachment=" in text
assert (E / "runs/observation-02.json.initial.json").is_file()
assert read_json(E / "runs/observation-02-metadata-correction.json")["actual_passed_count"] == 1

observation = read_json(E / "observation/metadata.json")
worktree = Path(observation["worktree"])
assert sha((worktree / observation["source"]).read_bytes()) == observation["source_after_sha256"]
base_source = subprocess.check_output(["git", "show", observation["worktree_head"] + ":" + observation["source"]], cwd=R)
assert sha(base_source) == observation["source_before_sha256"]
separator = b"#[cfg(test)]\nmod tests {"
assert (worktree / observation["source"]).read_bytes().split(separator)[0] == (R / observation["source"]).read_bytes().split(separator)[0]
production_delta = subprocess.check_output(["git", "diff", "--name-only", observation["worktree_head"], inputs["baseline"], "--", "crates", "Cargo.lock", "Cargo.toml"], cwd=R)
assert not production_delta

for change in ["dma-binding-key-generation-integrity", "scheduler-readiness-preemption-contract"]:
    tasks = (R / "openspec/changes" / change / "tasks.md").read_text()
    assert "- [ ]" in tasks and "- [x]" not in tasks and "- [X]" not in tasks
assert "faults-and-interrupts" in (R / "openspec/changes/scheduler-readiness-preemption-contract/proposal.md").read_text()
for path in ["docs/architecture/system-services/device-and-resource.md", "docs/architecture/kernel/faults-and-interrupts.md"]:
    assert not subprocess.check_output(["git", "diff", inputs["baseline"], "--", path], cwd=R), path
report = (R / manifest["report_path"]).read_text()
assert len(re.findall(r"^\| D\d\d \|", report, re.M)) == 22
assert "53项" in report and "未执行" in report and "未第二次调用 HS" in report
strict = read_json(E / "validation-original.json")
assert len(strict["commands"]) == 3 and all(c["result"]["exit_code"] == 0 for c in strict["commands"])
cleanup = read_json(E / "cleanup.json")
assert cleanup["total_kib_before"] == 1577204 and cleanup["only_exact_owned_paths_removed"]
assert all(i["initially_absent"] and i["absent_after"] and not Path(i["path"]).exists() for i in cleanup["items"])
print("PASS: 22条审计、126声明/73主线通过/53未执行、1隔离观察、cross及全部初次失败、Git/manifest/proposal/清理边界。")
