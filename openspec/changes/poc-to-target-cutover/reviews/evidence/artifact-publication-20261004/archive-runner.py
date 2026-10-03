import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[3]
WORK = pathlib.Path(__file__).resolve().parent
EVIDENCE = ROOT / "openspec/changes/poc-to-target-cutover/reviews/evidence/artifact-publication-20261004"
assert not EVIDENCE.exists()
EVIDENCE.mkdir()
sha = lambda b: hashlib.sha256(b).hexdigest()
baseline = json.loads((WORK / "baseline.json").read_text())
publication = json.loads((WORK / "publication.json").read_text())
owned = set(publication["owned_documents"])
def normalize(path):
    blob = (ROOT / path).read_bytes()
    for operation in publication["operations"]:
        if operation["path"] == path:
            block = operation["block"].encode()
            assert blob.count(block) == 1
            blob = blob.replace(block, b"", 1)
    return blob
assert subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip() == baseline["head"]
assert not subprocess.check_output(["git", "diff", "--cached", "--name-only"], cwd=ROOT).strip()
for path, digest in baseline["inputs"].items():
    if path not in owned:
        assert sha(normalize(path)) == digest, path
for path, digest in baseline["foreign_tracked"].items():
    assert sha(normalize(path)) == digest, path

for source, target in [
    (WORK / "baseline.json", "baseline.json"),
    (WORK / "raw-inputs.zip", "raw-inputs.zip"),
    (ROOT / "target/os-review-20261004/artifact-publication-inventory/inventory.json", "inventory.json"),
    (ROOT / "target/os-review-20261004/artifact-publication-tests/summary.json", "test-summary.json"),
    (WORK / "independent-check.json", "independent-check.json"),
    (WORK / "atomic-observer-summary.json", "atomic-observer-summary.json"),
    (WORK / "cli-observer-summary.json", "cli-observer-summary.json"),
    (WORK / "strict-summary.json", "strict-summary.json"),
    (WORK / "publication.json", "publication.json"),
    (WORK / "independent-check-correction.json", "independent-check-correction.json"),
    (WORK / "publication-correction.json", "publication-correction.json"),
    (WORK / "archive_evidence.py", "archive-runner.py"),
]:
    shutil.copy2(source, EVIDENCE / target)

raw = {}
for directory, prefix in [
    (WORK, "root"),
    (ROOT / "target/os-review-20261004/artifact-publication-tests", "tests"),
    (ROOT / "target/os-review-20261004/artifact-publication-inventory", "inventory"),
]:
    for path in sorted(directory.rglob("*")):
        if path.is_file() and path.name != "raw-inputs.zip":
            raw[prefix + "/" + str(path.relative_to(directory))] = path.read_bytes()
with zipfile.ZipFile(EVIDENCE / "raw-execution.zip", "w", zipfile.ZIP_DEFLATED) as archive:
    for name, blob in raw.items():
        archive.writestr(name, blob)
(EVIDENCE / "raw-execution-members.json").write_text(json.dumps({n: sha(b) for n, b in raw.items()}, indent=2) + "\n")

with zipfile.ZipFile(EVIDENCE / "raw-inputs.zip") as archive:
    slices = {}
    ranges = {
        "crates/packaging/src/atomic_file.rs": [(1, 117)],
        "crates/packaging/src/bin/provision-raw-store.rs": [(1, 94)],
        "crates/packaging/src/bin/build-system-root-artifact.rs": [(28, 108), (297, 336), (391, 404)],
        "crates/packaging/src/bin/build_c3_common/mod.rs": [(644, 674)],
        "crates/packaging/src/raw_image.rs": [(100, 282), (459, 595), (596, 674), (710, 749)],
        "crates/packaging/src/raw_store_image.rs": [(107, 158), (476, 640)],
        "crates/packaging/src/raw_store_seed.rs": [(1, 92)],
        "crates/packaging/src/bootstrap_provision.rs": [(20, 140), (141, 210)],
        "crates/packaging/src/bin/build-c3-raw-image.rs": [(43, 89)],
        "crates/packaging/src/bin/build-c3-profile-source.rs": [(28, 62)],
        "crates/shared/src/system_boot.rs": [(82, 91), (341, 355)],
        "openspec/dev/build-and-toolchain.md": [(68, 103)],
        "docs/decisions/D125-machine-generation-manifest.md": [(123, 190)],
        "docs/interfaces/storage-formats/raw-store-v1.1.md": [(736, 747)],
        "docs/interfaces/storage-formats/build-provenance-v1.1.md": [(102, 107)],
        "openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md": [(62, 73)],
    }
    for path, sections in ranges.items():
        lines = archive.read(path).decode().splitlines()
        for start, end in sections:
            assert 1 <= start <= end <= len(lines), (path, start, end, len(lines))
            name = path.replace("/", "__") + f"--{start}-{end}.txt"
            slices[name] = "\n".join(f"{index + 1:5} {lines[index]}" for index in range(start - 1, end)) + "\n"
with zipfile.ZipFile(EVIDENCE / "source-slices.zip", "w", zipfile.ZIP_DEFLATED) as archive:
    for name, text in slices.items():
        archive.writestr(name, text)
(EVIDENCE / "source-slices-members.json").write_text(json.dumps({n: sha(s.encode()) for n, s in slices.items()}, indent=2) + "\n")

with zipfile.ZipFile(EVIDENCE / "owned-documents.zip", "w", zipfile.ZIP_DEFLATED) as archive:
    for path in sorted(owned):
        archive.writestr(path, (ROOT / path).read_bytes())

links = []
for path in sorted(owned):
    if not path.endswith(".md"):
        continue
    for link in re.findall(r"\]\(([^)]+)\)", (ROOT / path).read_text()):
        if "://" in link:
            continue
        target = (ROOT / path).parent / link.split("#")[0]
        if target.name in ["manifest.json", "verify.py"] and target.parent == EVIDENCE:
            continue
        assert target.exists(), (path, link)
        links.append({"source": path, "link": link})
(EVIDENCE / "links.json").write_text(json.dumps(links, ensure_ascii=False, indent=2) + "\n")

cleanup = []
for key in ["owned_cache", "owned_observer_artifacts"]:
    path = ROOT / baseline[key]
    assert path.parent == ROOT / "target/os-review-20261004"
    assert path.exists()
    physical_kib = int(subprocess.check_output(["du", "-sk", str(path)], text=True).split()[0])
    files = [p for p in path.rglob("*") if p.is_file()]
    cleanup.append({"path": baseline[key], "initially_absent": True, "physical_kib_before": physical_kib,
                    "files_before": len(files), "logical_bytes_before": sum(p.stat().st_size for p in files)})
    shutil.rmtree(path)
    assert not path.exists()
    cleanup[-1]["removed"] = True
(EVIDENCE / "cleanup.json").write_text(json.dumps(cleanup, indent=2) + "\n")
print(json.dumps({"raw_execution_members": len(raw), "source_slices": len(slices), "owned_documents": len(owned),
                  "cleanup_physical_kib": sum(x["physical_kib_before"] for x in cleanup), "foreign_preserved": len(baseline["foreign_tracked"])}))
