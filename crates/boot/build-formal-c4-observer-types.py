#!/usr/bin/env python3
"""Build isolated formal C4 observer ELFs and a normal type-size report.

The kernel command, target, and Rust codegen contract are extracted from
verify-formal-abi.sh. Each Cargo build gets a private target directory; the
script retains only its ELF and logs after the build and removes build/deps.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys


SCRIPT = Path(__file__).resolve()
ROOT = SCRIPT.parents[2]
FORMAL_SCRIPT = ROOT / "crates/boot/verify-formal-abi.sh"
FORMAL_LINKER = ROOT / "crates/sos-kernel/formal-linker.ld"
KERNEL_ELF_NAME = "sos-kernel-formal-c3"


class BuildError(RuntimeError):
    pass


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def input_source_hash():
    """Hash tracked Rust/build inputs as present in the working tree."""
    command = [
        "git", "-C", str(ROOT), "ls-files", "-z", "--",
        "Cargo.toml", "Cargo.lock", ".cargo", "targets/scriptos-rv64.json",
        "crates", "machines",
    ]
    result = subprocess.run(command, check=True, capture_output=True)
    paths = sorted(Path(os.fsdecode(item)) for item in result.stdout.split(b"\0") if item)
    digest = hashlib.sha256()
    count = 0
    for relative in paths:
        path = ROOT / relative
        if not path.is_file() or path.suffix not in {".rs", ".toml", ".json", ".ld"}:
            continue
        raw_path = relative.as_posix().encode()
        digest.update(len(raw_path).to_bytes(4, "big"))
        digest.update(raw_path)
        digest.update(bytes.fromhex(sha256(path)))
        count += 1
    return {"sha256": digest.hexdigest(), "file_count": count}


def _single_match(pattern, text, label, flags=0):
    matches = list(re.finditer(pattern, text, flags))
    if len(matches) != 1:
        raise BuildError(f"expected exactly one {label} in {FORMAL_SCRIPT}")
    return matches[0]


def formal_contract():
    text = FORMAL_SCRIPT.read_text()
    toolchain_match = _single_match(
        r"^FORMAL_KERNEL_TOOLCHAIN=\$\{SCRIPTOS_FORMAL_KERNEL_TOOLCHAIN:-([^}]+)\}$",
        text, "formal kernel toolchain", re.MULTILINE,
    )
    target_match = _single_match(
        r"^FORMAL_NATIVE_TARGET=([^\n]+)$", text, "formal Native target", re.MULTILINE
    )
    start = text.find("# The formal SoS is a distinct")
    end = text.find('if [ ! -f "$FORMAL_BOOT_ELF"', start)
    if start < 0 or end < 0:
        raise BuildError("formal kernel build block was not found")
    block = text[start:end]
    flags_match = _single_match(r'RUSTFLAGS="(.*?)"', block,
                                "formal kernel Rust flags", re.DOTALL)
    raw_flags = flags_match.group(1).replace("\\\n", " ")
    official_flags = shlex.split(raw_flags)
    cargo_prefix = '"$FORMAL_CARGO_BIN" build'
    if block.count(cargo_prefix) != 1:
        raise BuildError("formal kernel build block must have exactly one Cargo build command")
    command_tail = block.split(cargo_prefix, 1)[1]
    marker = "--bin sos-kernel-formal-c3"
    if command_tail.count(marker) != 1:
        raise BuildError("formal kernel build block must name one formal kernel binary")
    args_text = command_tail.split(marker, 1)[0].replace("\\\n", " ")
    args = shlex.split(args_text) + ["--bin", KERNEL_ELF_NAME]
    target = target_match.group(1).strip()
    toolchain = os.environ.get(
        "SCRIPTOS_FORMAL_KERNEL_TOOLCHAIN", toolchain_match.group(1).strip()
    )
    args = [target if item == "$FORMAL_NATIVE_TARGET" else item for item in args]
    if "$" in " ".join(args):
        raise BuildError("formal build arguments contain an unrecognized shell variable")
    return toolchain, target, official_flags, args


def debug_linker_text():
    source = FORMAL_LINKER.read_text()
    discard_debug_rows = [
        line for line in source.splitlines()
        if ".debug*" in line and "/DISCARD/" not in line
    ]
    if len(discard_debug_rows) != 1:
        raise BuildError("formal linker must contain exactly one .debug* discard row")
    result = source.replace(discard_debug_rows[0], "    /* Keep .debug* sections for offline observer symbolization. */")
    if result == source:
        raise BuildError("could not derive observer linker from the formal linker")
    return result


def shell_ansi_c_quote(value):
    """Render control separators readably while preserving a runnable shell assignment."""
    escaped = []
    for character in value:
        if character == "\\":
            escaped.append("\\\\")
        elif character == "'":
            escaped.append("\\'")
        elif character == "\x1f":
            escaped.append("\\x1f")
        elif character == "\n":
            escaped.append("\\n")
        elif character == "\r":
            escaped.append("\\r")
        elif character == "\t":
            escaped.append("\\t")
        else:
            escaped.append(character)
    return "$'" + "".join(escaped) + "'"


def run_build(label, cargo, rustc, flags, args, target_dir, output_dir):
    env = os.environ.copy()
    env["RUSTC"] = str(rustc)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env.pop("RUSTFLAGS", None)
    env.pop("CARGO_BUILD_RUSTFLAGS", None)
    command = [str(cargo), "build", *args, "--target-dir", str(target_dir)]
    rendered = "cd " + shlex.quote(str(ROOT)) + " && env RUSTC=" + shlex.quote(str(rustc))
    rendered += " CARGO_ENCODED_RUSTFLAGS=" + shell_ansi_c_quote(env["CARGO_ENCODED_RUSTFLAGS"])
    rendered += " " + shlex.join(command)
    (output_dir / "command.txt").write_text(rendered + "\n")
    result = subprocess.run(command, cwd=ROOT, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log = output_dir / "build.log"
    log.write_text(result.stdout)
    if result.returncode:
        return None, result.returncode, f"Cargo build failed with RC={result.returncode}"
    elf = target_dir / "scriptos-rv64/release" / KERNEL_ELF_NAME
    if not elf.is_file():
        return None, result.returncode, f"expected ELF was not produced: {elf}"
    return elf, result.returncode, None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path,
                        help="new output directory for retained observer artifacts")
    args = parser.parse_args(argv)
    output = args.output.expanduser().resolve()
    if output.exists() and any(output.iterdir()):
        print(f"observer output directory is not empty: {output}", file=sys.stderr)
        return 2
    output.mkdir(parents=True, exist_ok=True)
    try:
        toolchain, target, official_flags, cargo_args = formal_contract()
        rustc = Path(subprocess.check_output(
            ["rustup", "which", "rustc", "--toolchain", toolchain], text=True
        ).strip())
        cargo = Path(subprocess.check_output(
            ["rustup", "which", "cargo", "--toolchain", toolchain], text=True
        ).strip())
        rustc_contract = subprocess.check_output([str(rustc), "-vV"], text=True)
        cargo_contract = subprocess.check_output([str(cargo), "-Vv"], text=True)
        sysroot = Path(subprocess.check_output([str(rustc), "--print", "sysroot"], text=True).strip())
        rust_src = sysroot / "lib/rustlib/src/rust/library/core/src/lib.rs"
        if not rust_src.is_file():
            raise BuildError(f"rust-src missing from formal toolchain sysroot: {rust_src}")

        linker_path = output / "formal-linker-debug-sections.ld"
        linker_path.write_text(debug_linker_text())
        debug_flags = list(official_flags)
        linker_indices = [i for i, item in enumerate(debug_flags)
                          if item == "link-arg=-Tcrates/sos-kernel/formal-linker.ld"]
        if len(linker_indices) != 1:
            raise BuildError("formal Rust flags must contain one authoritative kernel linker argument")
        debug_flags[linker_indices[0]] = f"link-arg=-T{linker_path}"
        debug_flags.extend(["-C", "strip=none", "-C", "debuginfo=2"])
        normal_flags = list(official_flags) + ["-Zprint-type-sizes"]
        source_hash = input_source_hash()
        input_hashes = {
            "observer_script_sha256": sha256(SCRIPT),
            "formal_script_sha256": sha256(FORMAL_SCRIPT),
            "formal_linker_sha256": sha256(FORMAL_LINKER),
            "target_spec_sha256": sha256(ROOT / target),
            "cargo_lock_sha256": sha256(ROOT / "Cargo.lock"),
            "observer_linker_sha256": sha256(linker_path),
            "tracked_source_tree": source_hash,
            "rustc_binary_sha256": sha256(rustc),
            "cargo_binary_sha256": sha256(cargo),
            "rust_core_lib_sha256": sha256(rust_src),
        }
        (output / "rustc-version.txt").write_text(rustc_contract)
        (output / "cargo-version.txt").write_text(cargo_contract)
        metadata = {
            "toolchain": toolchain,
            "target": target,
            "python_version": sys.version,
            "formal_cargo_args": cargo_args,
            "debug_flags": debug_flags,
            "normal_type_size_flags": normal_flags,
            "source_commit": subprocess.check_output(
                ["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True
            ).strip(),
            "input_hashes": input_hashes,
            "artifacts": {},
        }
        (output / "manifest.json").write_text(json.dumps(metadata, indent=2) + "\n")

        failures = []
        for label, build_flags in (("debug", debug_flags), ("normal", normal_flags)):
            artifact_dir = output / label
            artifact_dir.mkdir()
            target_dir = output / f"{label}-target"
            metadata["artifacts"][label] = {
                "elf": str((artifact_dir / "sos-kernel-formal-c3.elf").relative_to(output)),
                "build_log": str((artifact_dir / "build.log").relative_to(output)),
                "command": str((artifact_dir / "command.txt").relative_to(output)),
                "target_dir_cleaned": str(target_dir.relative_to(output)),
                "cargo_rc": None,
                "status": "running",
                "flags": build_flags,
            }
            (output / "manifest.json").write_text(json.dumps(metadata, indent=2) + "\n")
            try:
                elf, rc, failure = run_build(label, cargo, rustc, build_flags, cargo_args,
                                             target_dir, artifact_dir)
                record = metadata["artifacts"][label]
                record["cargo_rc"] = rc
                if failure:
                    record["status"] = "failed"
                    record["failure"] = failure
                    failures.append(f"{label}: {failure}")
                else:
                    retained_elf = artifact_dir / "sos-kernel-formal-c3.elf"
                    shutil.copy2(elf, retained_elf)
                    if label == "normal":
                        type_lines = [line for line in (artifact_dir / "build.log").read_text().splitlines()
                                      if line.startswith("print-type-size ")]
                        if not type_lines:
                            record["status"] = "failed"
                            record["failure"] = "normal build emitted no -Zprint-type-sizes report"
                            failures.append(f"normal: {record['failure']}")
                        else:
                            (artifact_dir / "type-sizes.txt").write_text("\n".join(type_lines) + "\n")
                            record["type_sizes"] = "normal/type-sizes.txt"
                    if record["status"] != "failed":
                        record["status"] = "success"
                        record["elf_sha256"] = sha256(retained_elf)
            except (OSError, subprocess.CalledProcessError, BuildError) as error:
                record = metadata["artifacts"][label]
                record["status"] = "failed"
                record["failure"] = str(error)
                failures.append(f"{label}: {error}")
            finally:
                shutil.rmtree(target_dir, ignore_errors=True)
            (output / "manifest.json").write_text(json.dumps(metadata, indent=2) + "\n")

        readme = [
            "# Formal C4 observer build artifacts",
            "",
            "These ELFs are offline observer inputs; this tool never starts QEMU or executes them.",
            "The normal ELF uses the formal linker and codegen contract with only `-Zprint-type-sizes` added.",
            "The debug ELF uses the same formal Cargo command and codegen contract, with a derived linker",
            "that keeps `.debug*`, plus `-C strip=none -C debuginfo=2`.",
            "Each Cargo target directory was private to one build and removed after ELF/report retention.",
            "See `manifest.json`, per-build `command.txt` and `build.log`, and `normal/type-sizes.txt`.",
            "",
        ]
        (output / "README.md").write_text("\n".join(readme))
        print(json.dumps({"output": str(output), "artifacts": metadata["artifacts"]},
                         separators=(",", ":")))
        if failures:
            print("observer build: " + "; ".join(failures), file=sys.stderr)
            return 1
        return 0
    except (OSError, subprocess.CalledProcessError, BuildError) as error:
        print(f"observer build: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
