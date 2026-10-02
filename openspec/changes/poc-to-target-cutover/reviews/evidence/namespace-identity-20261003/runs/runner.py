#!/usr/bin/env python3
"""Deterministic, serial host-test runner for namespace/static Native identity evidence."""
from __future__ import annotations
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

EVIDENCE = Path(__file__).resolve().parent
ROOT = EVIDENCE.parents[2]
OWNED = ROOT / "target/namespace-identity-audit-owned-cargo"
FEATURE_ENV = {"CARGO_TARGET_DIR": str(OWNED), "RUST_MIN_STACK": "67108864"}
ENV_KEYS = ["PATH", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN", "RUSTC", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"]
HASH_PATHS = ["Cargo.toml", "Cargo.lock", "crates/packaging/Cargo.toml"]
HASH_PATHS += [str(p.relative_to(ROOT)) for p in sorted((ROOT / "crates/packaging/src").rglob("*.rs"))]
HASH_PATHS += [
    "crates/packaging/tests/namespace_bindings.rs",
    "crates/packaging/tests/namespace_state_bindings.rs",
    "crates/packaging/tests/dependency_bindings.rs",
    "crates/packaging/tests/state_bindings.rs",
    "crates/packaging/tests/external_views.rs",
    "crates/packaging/tests/dependency_resources_services.rs",
]
TESTS = [
    ("01-namespace_bindings", ["cargo", "test", "-p", "packaging", "--test", "namespace_bindings", "--", "--nocapture"]),
    ("02-namespace_state_bindings", ["cargo", "test", "-p", "packaging", "--test", "namespace_state_bindings", "--", "--nocapture"]),
    ("03-dependency_bindings", ["cargo", "test", "-p", "packaging", "--test", "dependency_bindings", "--", "--nocapture"]),
    ("04-state_bindings", ["cargo", "test", "-p", "packaging", "--test", "state_bindings", "--", "--nocapture"]),
    ("05-external_views", ["cargo", "test", "-p", "packaging", "--test", "external_views", "--", "--nocapture"]),
    ("06-native-selection", ["cargo", "test", "-p", "packaging", "--test", "dependency_resources_services", "selection_", "--", "--nocapture"]),
    ("07-native-correspondence", ["cargo", "test", "-p", "packaging", "--test", "dependency_resources_services", "correspondence", "--", "--nocapture"]),
    ("08-native-initial-capability", ["cargo", "test", "-p", "packaging", "--test", "dependency_resources_services", "initial_capability_", "--", "--nocapture"]),
    ("09-native-namespace-assembler", ["cargo", "test", "-p", "packaging", "--test", "dependency_resources_services", "workspace_assembler_must_match_each_native_namespace", "--", "--nocapture"]),
]

def utc():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")

def capture(label: str, argv: list[str], env: dict[str, str]):
    start = utc()
    p = subprocess.run(argv, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    end = utc()
    (EVIDENCE / f"pre-run-{label}.stdout").write_bytes(p.stdout)
    (EVIDENCE / f"pre-run-{label}.stderr").write_bytes(p.stderr)
    return {"argv": argv, "start_utc": start, "end_utc": end, "rc": p.returncode,
            "stdout_file": f"pre-run-{label}.stdout", "stderr_file": f"pre-run-{label}.stderr",
            "stdout": p.stdout.decode(errors="replace"), "stderr": p.stderr.decode(errors="replace")}

def sha_snapshot():
    rows = {}
    for rel in HASH_PATHS:
        path = ROOT / rel
        rows[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return rows

def main():
    initial_exists = OWNED.exists()
    pre = {"recorded_utc": utc(), "root": str(ROOT), "owned_target": str(OWNED),
           "owned_target_initially_exists": initial_exists,
           "feature_env": FEATURE_ENV,
           "inherited_cargo_environment": {k: os.environ.get(k) for k in ENV_KEYS if os.environ.get(k) is not None},
           "checks": []}
    # Save the gate output even when it blocks; never delete a pre-existing directory.
    gate = "OWNED_TARGET_EXISTS\n" if initial_exists else "OWNED_TARGET_ABSENT\n"
    (EVIDENCE / "pre-run.stdout").write_text(gate)
    (EVIDENCE / "pre-run.stderr").write_text("")
    if initial_exists:
        (EVIDENCE / "pre-run.json").write_text(json.dumps(pre, indent=2) + "\n")
        print("Refusing: dedicated target already exists", file=sys.stderr)
        return 41
    env = os.environ.copy(); env.update(FEATURE_ENV)
    checks = [
        ("head", ["git", "rev-parse", "HEAD"]),
        ("status", ["git", "status", "--short"]),
        ("tracked-diff", ["git", "diff", "--quiet"]),
        ("index-diff", ["git", "diff", "--cached", "--quiet"]),
        ("target-du", ["du", "-sk", str(ROOT / "target")]),
        ("target-df", ["df", "-k", str(ROOT / "target")]),
        ("rustc-version", ["rustc", "--version"]),
        ("cargo-version", ["cargo", "--version"]),
    ]
    all_ok = True
    for label, argv in checks:
        item = capture(label, argv, env); pre["checks"].append(item)
        if label in ("tracked-diff", "index-diff") and item["rc"] != 0: all_ok = False
        if label not in ("tracked-diff", "index-diff") and item["rc"] != 0: all_ok = False
    head = next((x["stdout"].strip() for x in pre["checks"] if x["argv"][0:2] == ["git", "rev-parse"]), None)
    pre["head"] = head
    pre["source_sha256"] = sha_snapshot()
    pre["test_inventory_file"] = "test-inventory.json"
    pre["command_plan"] = [{"id": i, "argv": a} for i, a in TESTS]
    (EVIDENCE / "pre-run.json").write_text(json.dumps(pre, indent=2) + "\n")
    if not all_ok:
        print("Refusing to run: one or more baseline checks failed", file=sys.stderr)
        return 42
    commands = []
    names_by_command = {}
    stop_on_failure = False
    for ident, argv in TESTS:
        record = {"id": ident, "argv": argv, "command": " ".join(argv),
                  "env": FEATURE_ENV | {k: os.environ[k] for k in ENV_KEYS if k in os.environ},
                  "start_utc": utc()}
        p = subprocess.run(argv, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        record["end_utc"] = utc(); record["rc"] = p.returncode
        stdout_name = f"{ident}.stdout"; stderr_name = f"{ident}.stderr"
        (EVIDENCE / stdout_name).write_bytes(p.stdout); (EVIDENCE / stderr_name).write_bytes(p.stderr)
        record["stdout_file"] = stdout_name; record["stderr_file"] = stderr_name
        text = p.stdout.decode(errors="replace")
        test_names = re.findall(r"(?m)^test (.+?) \.\.\. (?:ok|FAILED)$", text)
        result = re.search(r"test result: .*?(\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out", text)
        record["tests"] = test_names
        record["test_summary"] = ({"passed": int(result.group(1)), "failed": int(result.group(2)),
                                   "ignored": int(result.group(3)), "measured": int(result.group(4)),
                                   "filtered_out": int(result.group(5))} if result else None)
        record["listed_test_count"] = len(test_names)
        commands.append(record); names_by_command[ident] = test_names
        (EVIDENCE / "commands.json").write_text(json.dumps(commands, indent=2) + "\n")
        print(f"{ident}: rc={p.returncode}, listed={len(test_names)}, summary={record['test_summary']}")
        if p.returncode != 0:
            stop_on_failure = True
            break
    after_sha = sha_snapshot()
    after_head = capture("after-head", ["git", "rev-parse", "HEAD"], env)
    after_status = capture("after-status", ["git", "status", "--short"], env)
    tracked = capture("after-tracked-diff", ["git", "diff", "--quiet"], env)
    indexed = capture("after-index-diff", ["git", "diff", "--cached", "--quiet"], env)
    executed = [name for c in commands for name in c["tests"]]
    unique = list(dict.fromkeys(executed))
    finals = {"recorded_utc": utc(), "head_before": head, "head_after": after_head["stdout"].strip(),
              "test_command_count": len(commands), "test_execution_count_including_repeated_filters": len(executed),
              "unique_existing_test_count": len(unique), "unique_test_names": unique,
              "all_test_commands_rc_zero": bool(commands) and all(c["rc"] == 0 for c in commands),
              "stopped_after_failure": stop_on_failure, "source_sha256_before": pre["source_sha256"],
              "source_sha256_after": after_sha, "source_inputs_unchanged": pre["source_sha256"] == after_sha,
              "tracked_unstaged_rc": tracked["rc"], "index_diff_rc": indexed["rc"],
              "after_status_file": "pre-run-after-status.stdout"}
    # Ensure post-state check raw files have explicit aliases in final metadata.
    finals["post_checks"] = {"head_rc": after_head["rc"], "status_rc": after_status["rc"],
                             "tracked_diff_rc": tracked["rc"], "index_diff_rc": indexed["rc"]}
    cleanup = None
    if not stop_on_failure and all(c["rc"] == 0 for c in commands):
        cleanup = {"start_utc": utc(), "target": str(OWNED), "du_argv": ["du", "-sk", str(OWNED)]}
        d = subprocess.run(cleanup["du_argv"], cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        (EVIDENCE / "cleanup-du.stdout").write_bytes(d.stdout); (EVIDENCE / "cleanup-du.stderr").write_bytes(d.stderr)
        cleanup["du_rc"] = d.returncode; cleanup["du_stdout_file"] = "cleanup-du.stdout"; cleanup["du_stderr_file"] = "cleanup-du.stderr"
        rm_start = utc()
        try:
            shutil.rmtree(OWNED); cleanup["remove_rc"] = 0; cleanup["remove_error"] = None
        except Exception as exc:
            cleanup["remove_rc"] = 1; cleanup["remove_error"] = repr(exc)
        cleanup["remove_start_utc"] = rm_start; cleanup["end_utc"] = utc(); cleanup["exists_after"] = OWNED.exists()
    finals["cleanup"] = cleanup
    finals["native_claim_limit"] = "These are host tests of namespace/direct-dependency/static selection identity; they do not prove runtime /app or /deps success and do not run guest code or the old ELF dynamic parser target."
    (EVIDENCE / "final.json").write_text(json.dumps(finals, indent=2) + "\n")
    (EVIDENCE / "source-sha-after.json").write_text(json.dumps(after_sha, indent=2) + "\n")
    print(json.dumps({k: finals[k] for k in ["test_command_count", "test_execution_count_including_repeated_filters", "unique_existing_test_count", "all_test_commands_rc_zero", "cleanup"]}, indent=2))
    return 1 if stop_on_failure else 0

if __name__ == "__main__":
    raise SystemExit(main())
