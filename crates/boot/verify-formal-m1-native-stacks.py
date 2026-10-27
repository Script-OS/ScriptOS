#!/usr/bin/env python3
"""Bind each M1 Native static stack proof to its approved plan and lowest initial SP.

Use one producer's actual Cargo log while its host libraries still exist. This gate reuses
canonical Rust readers and the original Native ELF/call-depth verifiers. Runtime peaks,
interrupts, workspace pressure and guest execution remain separate acceptance gates.
"""
import argparse
import csv
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import stat
import subprocess
import sys
import time

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[2]
BOOT = ROOT / "crates/boot"
ROSTER = {"system": ("pm", "mm", "audit", "block", "rng", "raw-store", "entropy", "package", "assembler"),
          "normal": ("pm", "mm", "audit", "assembler")}
ROLE_IDS = {"system": (1, 2, 3, 4, 5, 6, 7, 8, 11), "normal": (1, 2, 3, 11)}


def load(path):
    return json.loads(Path(path).read_text())


def fact(path):
    path = Path(path)
    resolved = path.resolve(strict=True)
    if not resolved.is_file():
        raise ValueError("input is not a regular file: " + str(path))
    hasher = hashlib.sha256()
    with resolved.open("rb") as stream:
        for block in iter(lambda: stream.read(1048576), b""):
            hasher.update(block)
    return {"path": str(path), "resolved_path": str(resolved), "bytes": resolved.stat().st_size,
            "sha256": hasher.hexdigest(), "mode": stat.S_IMODE(resolved.stat().st_mode)}


def write(path, value):
    with Path(path).open("x") as stream:
        stream.write(json.dumps(value, indent=2, sort_keys=True) + "\n")


def command_path(value):
    # Preserve the alias basename in argv: llvm-readelf and llvm-readobj are a multicall binary.
    return Path(shutil.which(value) or value).absolute()


def libraries(cargo_log):
    result = {}
    for line in cargo_log.read_text().splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        name = message.get("target", {}).get("name")
        if message.get("reason") == "compiler-artifact" and name in ("shared", "packaging"):
            paths = [Path(p) for p in message["filenames"] if p.endswith(".rlib")]
            if paths:
                if name in result or len(paths) != 1:
                    raise ValueError("ambiguous actual Cargo library: " + name)
                result[name] = paths[0]
    if set(result) != {"shared", "packaging"}:
        raise ValueError("Cargo log omits the actual matching shared/packaging libraries")
    if result["shared"].parent != result["packaging"].parent:
        raise ValueError("host libraries have different dependency directories")
    return result


def original_gate():
    text = (BOOT / "verify-formal-abi.sh").read_text()
    functions = text[text.index("verify_native_vu_elf() {"):text.index("\nentropy_shape_counts() {")]
    prefix = text[text.index("# The formal closed world has one variable-size BLAKE3 domain:"):
                  text.index("FORMAL_BLAKE3_RECURSION_SYMBOL=")]
    limit = re.search(r"(?m)^FORMAL_ROOT_STACK_BYTES=(\d+)$", text)
    if not limit or int(limit[1]) != 131072:
        raise ValueError("original Native proof ceiling must remain 131072")
    return functions, prefix


def projection_rows(text):
    rows = list(csv.DictReader(text.splitlines(), delimiter="\t"))
    wanted = [(side, index, role) for side, roles in ROLE_IDS.items() for index, role in enumerate(roles)]
    if [(row["workspace"], int(row["root_index"]), int(row["role_id"])) for row in rows] != wanted:
        raise ValueError("canonical projection does not contain the exact SYSTEM9/NORMAL4 roster")
    for row in rows:
        top, padding, memory = (int(row[k]) for k in
                                ("initial_sp_top_offset", "max_stack_random_padding", "stack_memory_bytes"))
        usable, limit = int(row["min_usable_offset"]), int(row["effective_limit_bytes"])
        if not (0 < padding < top <= memory and padding % 16 == 0 and top % 16 == 0
                and usable == top - padding and limit == min(131072, usable)):
            raise ValueError("invalid canonical Stack/SP/padding bound")
    return rows


def run(args):
    artifacts, output = args.artifacts.resolve(), args.output.resolve()
    if output == ROOT or ROOT in output.parents or output == artifacts or output in artifacts.parents:
        raise ValueError("proof output must be new and outside the checkout and artifact inputs")
    output.mkdir()  # A failed or completed proof is never overwritten.
    spec = importlib.util.spec_from_file_location("m1_producer_inventory", BOOT / "build-m1-machine.py")
    producer = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(producer)
    sources = producer.files()
    if sources != load(artifacts / "inputs/identities/source-content.json"):
        raise ValueError("current compiler inputs differ from this producer")
    post_path = artifacts / "logs/post-elf-actual-build-bindings.json"
    post = load(post_path)
    staged_seed = artifacts / "inputs/initial-blueprint"
    external_seed = set()
    for name in post:
        if artifacts in Path(name).resolve().parents:
            continue
        source = Path(name)
        if source.name not in ("assembly.bin", "configuration.bin", "selection.bin") \
                or source.name in external_seed \
                or post[name] != post.get(str(staged_seed / source.name)):
            raise ValueError("retained producer binding is outside the artifact directory")
        external_seed.add(source.name)
    if external_seed and external_seed != {"assembly.bin", "configuration.bin", "selection.bin"}:
        raise ValueError("incomplete external initial Blueprint binding")
    producer.check_build_inputs(post)
    assemble = load(artifacts / "logs/assemble-source-receipt.json")
    if assemble["returncode"] != 0:
        raise ValueError("source assembly was unsuccessful")
    sequence = int(assemble["argv"][-2])
    if not 0 < sequence < 1 << 64:
        raise ValueError("invalid actual source generation sequence")
    manifest = artifacts / "assembled/machine-manifest.rs"
    hivebase = load(artifacts / "logs/hivebase-m1-receipt.json")
    manifest_fact = producer.file_fact(manifest)
    if hivebase["returncode"] != 0 or hivebase["includes_before"] != hivebase["includes_after"] \
            or hivebase["includes_before"].get(str(manifest)) != manifest_fact:
        raise ValueError("complete manifest was not a stable actual HiveBase compiler input")
    libs = libraries(args.host_cargo_log)
    deps = libs["shared"].parent
    tools = {name: command_path(value) for name, value in
             (("rustc", args.rustc), ("readelf", args.readelf), ("objdump", args.objdump), ("nm", args.nm),
              ("python", "python3"), ("awk", "awk"), ("rg", "rg"), ("shell", "/bin/sh"))}
    tools["verifier_python"] = command_path(sys.executable)
    sysroot = Path(subprocess.check_output([str(tools["rustc"]), "--print", "sysroot"], text=True).strip())
    sort = sysroot / "lib/rustlib/src/rust/library/core/src/slice/sort"
    inputs = set(Path(p) for p in post)
    inputs.update((Path(__file__).resolve(), BOOT / "build-m1-machine.py", BOOT / "formal-native-stack-plan.rs",
                   BOOT / "verify-formal-abi.sh", BOOT / "formal-call-graph.awk", BOOT / "formal-call-depth.awk",
                   BOOT / "formal-native-sort-bounds.py", args.host_cargo_log.resolve(), post_path,
                   artifacts / "inputs/identities/source-content.json", artifacts / "assembled/source.bin", manifest))
    inputs.update(tools.values())
    inputs.update(p for p in deps.iterdir() if p.suffix in (".rlib", ".rmeta", ".dylib"))
    inputs.update((sort / "shared/pivot.rs", sort / "unstable/mod.rs", sort / "unstable/quicksort.rs"))
    inputs.update((ROOT / "crates/package-native-core/src").glob("*.rs"))
    inputs.update(artifacts.joinpath("logs").glob("*-receipt.json"))
    inputs.update(artifacts.joinpath("logs").glob("*.d"))
    for side, names in ROSTER.items():
        for name in names:
            elf = artifacts / "inputs" / side / (name + ".elf")
            receipt = load(artifacts / "logs" / (side + "-" + name + "-receipt.json"))
            if receipt["returncode"] != 0 or receipt["includes_before"] != receipt["includes_after"] \
                    or any(receipt["artifact"][key] != producer.file_fact(elf)[key] for key in ("bytes", "sha256")):
                raise ValueError("ELF differs from its actual compiler receipt: " + str(elf))
            inputs.add(elf)
    before = {str(p): fact(p) for p in sorted(inputs)}
    functions, prefix = original_gate()
    request = {"scope": __doc__, "source_inputs": sources, "inputs_before": before,
               "generation_sequence": sequence, "host_libraries": {k: fact(v) for k, v in libs.items()},
               "original_native_functions_sha256": hashlib.sha256(functions.encode()).hexdigest(),
               "original_recursion_prefix_sha256": hashlib.sha256(prefix.encode()).hexdigest(), "argv": []}
    write(output / "request.json", request)
    executions = []

    def execute(label, argv, environment=None):
        write(output / (label + "-request.json"), {"argv": argv, "cwd": str(ROOT),
                                                   "environment": environment})
        started = time.monotonic()
        with (output / (label + "-stdout.log")).open("xb") as stdout, \
                (output / (label + "-stderr.log")).open("xb") as stderr:
            result = subprocess.run(argv, cwd=ROOT, env=environment, stdout=stdout, stderr=stderr)
        executions.append({"label": label, "argv": argv, "returncode": result.returncode,
                           "elapsed_seconds": time.monotonic() - started,
                           "stdout": fact(output / (label + "-stdout.log")),
                           "stderr": fact(output / (label + "-stderr.log"))})
        if result.returncode:
            raise ValueError(label + " failed; see retained stdout/stderr")

    rows = []
    error = None
    try:
        binary = output / "native-stack-plan"
        environment = {key: os.environ[key] for key in
                       ("HOME", "PATH", "CARGO_HOME", "RUSTUP_HOME", "TMPDIR") if key in os.environ}
        environment.update(SCRIPTOS_M1_MACHINE_MANIFEST_RS=str(manifest), LC_ALL="C")
        execute("compile", [str(tools["rustc"]), "--edition=2021", str(BOOT / "formal-native-stack-plan.rs"),
                            "--extern", "shared=" + str(libs["shared"]), "--extern", "packaging=" + str(libs["packaging"]),
                            "-L", "dependency=" + str(deps), "--emit=link,dep-info", "-o", str(binary)], environment)
        execute("projection", [str(binary), str(artifacts / "assembled/source.bin"), str(artifacts / "inputs"), str(sequence)], environment)
        rows = projection_rows((output / "projection-stdout.log").read_text())
        for row in rows:
            side, index = row["workspace"], int(row["root_index"])
            name, limit = ROSTER[side][index], int(row["effective_limit_bytes"])
            directory = output / (side + "-" + name)
            directory.mkdir()
            elf = artifacts / "inputs" / side / (name + ".elf")
            header = "#!/bin/sh\nset -eu\n" + "".join(key + "=" + shlex.quote(str(value)) + "\n" for key, value in
                     {"SCRIPT_DIR": BOOT, "REPO_ROOT": ROOT, "FORMAL_ARTIFACT_DIR": directory,
                      "NATIVE_ELF": elf, "READELF_BIN": tools["readelf"], "OBJDUMP_BIN": tools["objdump"],
                      "NM_BIN": tools["nm"], "FORMAL_ROOT_STACK_BYTES": limit, "FORMAL_RUSTC_BIN": tools["rustc"]}.items())
            label = shlex.quote(side + " " + name)
            script = directory / "run-original-native-gates.sh"
            script.write_text(header + prefix + "\n" + functions +
                              '\nverify_native_vu_elf "$NATIVE_ELF" ' + label +
                              '\nverify_native_call_depth "$NATIVE_ELF" ' + label + " " + shlex.quote(side + "-" + name) + "\n")
            execute(side + "-" + name, [str(tools["shell"]), str(script)], environment)
    except (ValueError, OSError, subprocess.CalledProcessError) as failure:
        error = str(failure)
    after = {str(p): fact(p) for p in sorted(inputs)}
    stable = before == after and producer.files() == sources
    receipt = {"scope": __doc__, "result": "PASS" if error is None and stable else "FAIL",
               "error": error, "inputs_stable": stable, "inputs_after": after, "executions": executions,
               "canonical_projection": rows, "root_count": len(rows),
               "original_native_functions_sha256": request["original_native_functions_sha256"],
               "outputs": {str(p.relative_to(output)): fact(p) for p in sorted(output.rglob("*")) if p.is_file()},
               "static_proof_only": True, "runtime_or_full_M1_acceptance": False}
    write(output / "receipt.json", receipt)
    if receipt["result"] != "PASS":
        raise ValueError(error or "inputs changed during proof")
    print("M1 Native approved Stack/SP proof PASS: " + str(output))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--host-cargo-log", required=True, type=Path)
    parser.add_argument("--rustc", default="rustc")
    parser.add_argument("--readelf", default="llvm-readelf")
    parser.add_argument("--objdump", default="llvm-objdump")
    parser.add_argument("--nm", default="llvm-nm")
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, OSError, KeyError, subprocess.CalledProcessError) as error:
        print("M1 Native approved Stack/SP proof failed: " + str(error), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
