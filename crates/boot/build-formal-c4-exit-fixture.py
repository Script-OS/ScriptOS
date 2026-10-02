#!/usr/bin/env python3
"""Build one independent C4 Ready-then-self-exit artifact in a clean checkout.

The original root performs its initialization and Ready before declaring exit.
Only this separate checkout's one root Entry and checked profile are changed;
all budgets, imports, current trust and official build/verification gates remain.
The two owned source files are restored even when a command fails. Existing
Cargo output may be reused only inside the supplied independent build directory.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import sys


ROOT_FILES = {1: "process-manager.rs", 4: "block-driver.rs", 8: "package.rs", 9: "identity.rs",
              10: "credential.rs", 11: "assembler.rs"}


def sha(path):
    return hashlib.file_digest(path.open("rb"), "sha256").hexdigest()


def command(argv, cwd, env, log, metadata):
    metadata.setdefault("commands", []).append({"argv": [str(x) for x in argv], "cwd": str(cwd), "log": log.name})
    with log.open("x") as output:
        result = subprocess.run(argv, cwd=cwd, env=env, stdout=output, stderr=subprocess.STDOUT)
    metadata["commands"][-1]["rc"] = result.returncode
    if result.returncode:
        raise RuntimeError(f"{log.name}: command failed with RC={result.returncode}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", type=Path, required=True, help="separate clean Git checkout")
    parser.add_argument("--build-target-dir", type=Path, required=True)
    parser.add_argument("--role", type=int, required=True, choices=ROOT_FILES)
    parser.add_argument("--block-operation", choices=("read", "flush"), help="role 4 only: exit after actual successful device I/O, before ReplyCommit")
    parser.add_argument("--signing-key", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True, help="new immutable evidence directory")
    args = parser.parse_args()
    if (args.role == 4) != bool(args.block_operation):
        parser.error("role 4 requires --block-operation; other roles cannot use it")
    workspace, output = args.workspace.resolve(), args.output.resolve()
    if workspace == Path(__file__).resolve().parents[2]:
        parser.error("fixture requires a separate checkout")
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=no"], cwd=workspace, text=True)
    if dirty:
        parser.error("fixture checkout has tracked changes")
    if not args.signing_key.is_file():
        parser.error("signing key does not exist")
    output.mkdir(parents=True, exist_ok=False)
    target = args.build_target_dir.resolve()
    if target == workspace / "target" or workspace in target.parents:
        parser.error("keep reusable fixture Cargo output outside the source checkout")
    target.mkdir(parents=True, exist_ok=True)
    source = workspace / "crates/system-services/src/bin" / ROOT_FILES[args.role]
    profile = workspace / "machines/qemu-virt-m1-profile.rs"
    original_source, original_profile = source.read_bytes(), profile.read_bytes()
    metadata = {"schema": "scriptos.formal-c4-exit-fixture.v1", "role": args.role,
                "baseline_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=workspace, text=True).strip(),
                "original_source_sha256": sha(source), "original_profile_sha256": sha(profile),
                "signing_key_path": str(args.signing_key.resolve()), "commands": []}
    if args.block_operation:
        metadata["block_operation"] = args.block_operation
        metadata["fault_stage"] = "execute returned Success; original ReplyCommit has not run"
    receipt = output / "manifest.json"
    try:
        text = original_source.decode()
        if args.role == 1:
            marker = "\n    loop {\n        let deadline = request_deadline(clock)"
            injected = "\n    #[cfg(target_os = \"scriptos\")]\n    fail_after_ready(PmBootstrapFailureStage::IdleSleep, KernelStatus::ProviderDead);\n"
        elif args.role == 4:
            marker = "            let status = self.execute(ticket, request, received.envelope.deadline);\n"
            request = "Read { .. }" if args.block_operation == "read" else "Flush"
            injected = marker + ("            if matches!(request, BlockRequest::" + request + ")\n"
                                  "                && status == BlockServiceProviderStatus::Success\n"
                                  "            {\n"
                                  "                fail_after_ready(BlockBootstrapFailureStage::RuntimeState);\n"
                                  "            }\n")
        elif args.role == 8:
            marker = "        ALLOCATOR.ready.set(true);\n"
            injected = marker + "        fail(Stage::Ready, KernelStatus::ProviderDead, true);\n"
        else:
            marker = "            .unwrap_or_else(|error| fail(Stage::Ready, kernel_call_failure_status(error), false));\n"
            injected = marker + "        fail(Stage::Ready, KernelStatus::ProviderDead, true);\n"
        if text.count(marker) != 1:
            raise ValueError("expected exactly one original post-Ready injection location")
        replacement = injected + marker if args.role == 1 else injected
        source.write_text(text.replace(marker, replacement))
        command(["rustfmt", "--edition", "2021", str(source)], workspace, os.environ.copy(), output / "fixture-format.log", metadata)
        metadata["fixture_source_sha256"] = sha(source)
        # The diff and full one-root fixture source are retained before the build.
        (output / "fixture-source.rs").write_bytes(source.read_bytes())
        (output / "fixture.patch").write_text(subprocess.check_output(["git", "diff", "--", str(source)], cwd=workspace, text=True))
        official = workspace / "crates/boot/verify-formal-abi.sh"
        script = official.read_text()
        metadata["official_script_sha256"] = sha(official)
        preamble_end = script.index("# Homebrew cargo + rustup target sysroot")
        roots_start = script.index("# Native VU binaries use the exact same")
        roots_end = script.index('if ! cmp -s "$FORMAL_GENERATED_C3_PROFILE_SOURCE"')
        preamble = script[:preamble_end]
        definition = 'SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)'
        if preamble.count(definition) != 1:
            raise ValueError("official SCRIPT_DIR definition changed")
        preamble = preamble.replace(definition, 'SCRIPT_DIR=' + shlex.quote(str(official.parent)))
        env = dict(os.environ, CARGO_TARGET_DIR=str(target),
                   SCRIPTOS_C3_BOOT_SIGNING_KEY=str(args.signing_key.resolve()),
                   SCRIPTOS_C3_RAW_IMAGE_OUTPUT=str(output / "fixture.raw"))
        for label in ("a", "b"):
            generated = output / f"profile-{label}.rs"
            command_file = output / f"profile-{label}.sh"
            command_file.write_text(preamble + script[roots_start:roots_end] +
                                    '\ncp "$FORMAL_GENERATED_C3_PROFILE_SOURCE" ' + shlex.quote(str(generated)) + '\n')
            command(["sh", str(command_file)], workspace, env, output / f"profile-{label}.log", metadata)
            receipt.write_text(json.dumps(metadata, indent=2) + "\n")
        if (output / "profile-a.rs").read_bytes() != (output / "profile-b.rs").read_bytes():
            raise ValueError("fixture profile is not reproducible")
        profile.write_bytes((output / "profile-a.rs").read_bytes())
        metadata["fixture_profile_sha256"] = sha(profile)
        command(["sh", str(official)], workspace, env, output / "formal-abi.log", metadata)
        elfs = output / "build-output"
        elfs.mkdir()
        for relative in ("riscv64gc-unknown-none-elf/release/boot-formal-c3",
                         "scriptos-rv64/release/sos-kernel-formal-c3",
                         *("scriptos-rv64/release/" + name for name in
                           ("scriptos-pm", "scriptos-mm", "scriptos-audit", "scriptos-block", "scriptos-rng",
                            "scriptos-raw-store", "scriptos-entropy", "scriptos-package", "scriptos-identity",
                            "scriptos-credential", "scriptos-assembler"))):
            built = target / relative
            retained = elfs / relative
            retained.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(built, retained)
        command([sys.executable, str(workspace / "crates/boot/build-formal-c4-observer-types.py"),
                 "--output", str(output / "observer-types")], workspace, env, output / "observer-types.log", metadata)
        metadata["artifacts"] = {str(path.relative_to(output)): sha(path)
                                 for path in (*(path for path in elfs.rglob("*") if path.is_file()), output / "fixture.raw", output / "profile-a.rs", output / "profile-b.rs")}
        metadata["rc"] = 0
        print(f"C4 independent exit fixture role={args.role}: {output}")
        return 0
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        metadata["rc"] = 1
        metadata["failure"] = str(error)
        print(str(error), file=sys.stderr)
        return 1
    finally:
        source.write_bytes(original_source)
        profile.write_bytes(original_profile)
        metadata["owned_sources_restored"] = sha(source) == metadata["original_source_sha256"] and sha(profile) == metadata["original_profile_sha256"]
        receipt.write_text(json.dumps(metadata, indent=2) + "\n")


if __name__ == "__main__":
    raise SystemExit(main())
