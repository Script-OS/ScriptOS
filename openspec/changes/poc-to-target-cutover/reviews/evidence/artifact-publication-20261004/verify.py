#!/usr/bin/env python3
"""Read-only frozen evidence reconciliation; --current adds working tree checks."""
import argparse
import hashlib
import json
import pathlib
import re
import zipfile

E = pathlib.Path(__file__).resolve().parent
R = next(p for p in E.parents if (p / ".git").exists())
parser = argparse.ArgumentParser()
parser.add_argument("--current", action="store_true")
current = parser.parse_args().current
sha = lambda b: hashlib.sha256(b).hexdigest()
read = lambda name: json.loads((E / name).read_text())
M = read("manifest.json")
B = read("baseline.json")
P = read("publication.json")
for name, digest in M["members"].items():
    assert sha((E / name).read_bytes()) == digest, name

def archive(name):
    with zipfile.ZipFile(E / name) as z:
        assert len(z.namelist()) == len(set(z.namelist())), name
        return {n: z.read(n) for n in z.namelist()}

frozen = archive("raw-inputs.zip")
assert set(frozen) == set(B["inputs"])
for name, blob in frozen.items():
    assert sha(blob) == B["inputs"][name], name
git_base = archive("git-base-inputs.zip")
git_record = read("git-base-inputs.json")
assert git_record["base_head"] == B["head"]
assert set(git_base) == set(git_record["members"])
assert len(git_base) == 7 and not (set(git_base) & set(frozen))
for name, blob in git_base.items():
    record = git_record["members"][name]
    assert sha(blob) == record["sha256"] and len(blob) == record["bytes"]
    assert name not in B["foreign_tracked"] and record["matches_current"]
raw = archive("raw-execution.zip")
raw_members = read("raw-execution-members.json")
assert set(raw) == set(raw_members)
for name, blob in raw.items():
    assert sha(blob) == raw_members[name], name
assert sha(raw["inventory/inventory.json"]) == B["inventory_sha256"]
inventory = read("inventory.json")
for source in inventory["sources"] + inventory["fixtures"]:
    blob = frozen[source["path"]]
    assert len(blob) == source["bytes"] and sha(blob) == source["sha256"]

execution = json.loads(raw["tests/execution.json"])
commands = execution["commands"]
assert len(commands) == 9
expected_counts = [1, 5, 5, 1, 8, 3, 4, 1]
qualified = set()
bare = set()
for ordinal, command in enumerate(commands):
    assert command["returncode"] == 0
    assert "--locked" in command["argv"] and "--offline" in command["argv"]
    for stream in ["stdout", "stderr"]:
        blob = raw["tests/" + command[stream + "_path"]]
        assert len(blob) == command[stream + "_bytes"]
        assert sha(blob) == command[stream + "_sha256"]
    for label, expected in [("input", B["inputs"]), ("foreign", B["foreign_tracked"])]:
        for when in ["before", "after"]:
            snapshot = command[label + "_hashes_" + when]
            assert set(snapshot) == set(expected)
            for path, digest in expected.items():
                item = snapshot[path]
                assert item["exists"] and item["sha256"] == item["expected_sha256"] == digest
                assert item["bytes"] == len(frozen[path])
    if ordinal == 8:
        assert "build" in command["argv"] and command["argv"].count("--bin") == 2
        continue
    output = raw["tests/" + command["stdout_path"]].decode()
    names = re.findall(r"^test (\S+) \.\.\. ok$", output, re.M)
    assert len(names) == expected_counts[ordinal]
    assert re.search(r"test result: ok\. " + str(len(names)) + r" passed; 0 failed; 0 ignored;", output)
    results = command["test_results"]
    assert set(names) == {x["qualified_name"] for x in results}
    assert len(results) == len(names)
    for result in results:
        lines = frozen[result["source"]].decode().splitlines()
        assert lines[result["attribute_line"] - 1].strip() == "#[test]"
        assert "fn " + result["fn_name"] + "(" in lines[result["fn_line"] - 1]
        assert result["status"] == "ok"
        identity = (result["source"], result["qualified_name"])
        assert identity not in qualified
        qualified.add(identity)
        bare.add(result["fn_name"])
assert len(qualified) == 28 and len(bare) == 27
atomic = read("atomic-observer-summary.json")
assert len(set(atomic["observations"])) == len(atomic["observations"]) == 6
assert [x["returncode"] for x in atomic["commands"]] == [0, 0]
assert atomic["original_source_sha256"] == B["inputs"][atomic["original_source"]]
assert b'#[path = "/Users/lordcasser/workspace/projects/ScriptOS/crates/packaging/src/atomic_file.rs"]' in raw["root/atomic_observer.rs"]
cli = read("cli-observer-summary.json")
assert len(cli["cases"]) == 9
assert sum(c["returncode"] == 101 for c in cli["cases"]) == 3
for case in cli["cases"]:
    assert case["returncode"] == case["expected_returncode"]
    assert case["expected_stderr_contains"] in case["stderr"]
    assert len(bytes.fromhex(case["input_utf8_hex"])) == case["input_utf8_bytes"]
    assert bytes.fromhex(case["input_utf8_hex"]).decode() == case["argv"][-1]
    assert not case["output_directory_entries"]
strict = read("strict-summary.json")
assert len(strict) == 3 and all(x["returncode"] == 0 for x in strict)
assert all("--strict" in x["argv"] for x in strict)
slices = archive("source-slices.zip")
assert set(slices) == set(read("source-slices-members.json"))
for name, blob in slices.items():
    assert sha(blob) == read("source-slices-members.json")[name]
    encoded, start, end = re.fullmatch(r"(.+)--(\d+)-(\d+)\.txt", name).groups()
    path = encoded.replace("__", "/")
    lines = frozen[path].decode().splitlines()
    expected = "\n".join(f"{i + 1:5} {lines[i]}" for i in range(int(start) - 1, int(end))) + "\n"
    assert blob.decode() == expected
owned = archive("owned-documents.zip")
assert set(owned) == set(M["owned_documents"]) == set(P["owned_documents"])
for path, blob in owned.items():
    assert sha(blob) == M["owned_documents"][path]
report = owned[M["report"]].decode()
assert re.findall(r"^\| (AP\d{2}) \|", report, re.M) == [f"AP{i:02}" for i in range(1, 27)]
task_counts = {}
for change, expected in [("raw-store-cli-input-validation", 4), ("phase-current-evidence-reconciliation", 3)]:
    text = owned["openspec/changes/" + change + "/tasks.md"].decode()
    assert len(re.findall(r"^- \[ \]", text, re.M)) == expected
    assert not re.search(r"^- \[[xX]\]", text, re.M)
    task_counts[change] = expected
for path, candidate in P["candidates"].items():
    name = "root/README-index-candidate.md" if path.endswith("README.md") else "root/plan-index-candidate.md"
    assert sha(raw[name]) == candidate["sha256"]
for item in read("cleanup.json"):
    assert item["initially_absent"] and item["removed"]

if current:
    def normalized(path):
        blob = (R / path).read_bytes()
        for operation in P["operations"]:
            if operation["path"] == path:
                block = operation["block"].encode()
                assert blob.count(block) == 1
                blob = blob.replace(block, b"", 1)
        return blob
    for path, digest in M["owned_documents"].items():
        assert sha((R / path).read_bytes()) == digest, path
    for path, digest in B["inputs"].items():
        if path not in owned:
            assert sha(normalized(path)) == digest, path
    for path, digest in B["foreign_tracked"].items():
        assert sha(normalized(path)) == digest, path
    for path, blob in git_base.items():
        assert (R / path).read_bytes() == blob, path
    for item in read("cleanup.json"):
        assert not (R / item["path"]).exists()
    for path in owned:
        if not path.endswith(".md"):
            continue
        for link in re.findall(r"\]\(([^)]+)\)", owned[path].decode()):
            if "://" not in link:
                assert ((R / path).parent / link.split("#")[0]).exists(), (path, link)
print(json.dumps({"clauses": 26, "frozen_inputs": len(frozen), "git_base_recovered_inputs": len(git_base), "foreign_tracked_preserved": len(B["foreign_tracked"]),
                  "test_commands": 8, "build_commands": 1, "unique_qualified_pass": len(qualified),
                  "bare_function_names": len(bare), "atomic_observations": 6, "cli_observations": 9,
                  "original_panic_cases": 3, "implementation_tasks_unchecked": sum(task_counts.values()),
                  "strict_commands": len(strict), "current": current}))
