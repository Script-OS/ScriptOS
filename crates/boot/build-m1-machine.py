#!/usr/bin/env python3
"""Offline Native M1 artifacts and signed raw image; runtime admission and guest launch are separate.

Run from any directory. Output and Cargo target directories must be new, outside the
checkout, and disjoint. External PKCS#8 key bytes are never copied or logged.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
SYSTEM = ("pm", "mm", "audit", "block", "rng", "raw-store", "entropy", "package", "assembler")
NORMAL = ("pm", "mm", "audit", "assembler")
COMMON_FLAGS = ("-Zunstable-options -C panic=immediate-abort -Z emit-stack-sizes=y "
                "-C jump-tables=no -C link-arg=-pie -C link-arg=--no-dynamic-linker "
                "-C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none")
LINKERS = {"mm": "mm-linker.ld", "audit": "audit-linker.ld", "block": "driver-linker.ld", "rng": "driver-linker.ld",
           "raw-store": "raw-store-linker.ld", "entropy": "entropy-linker.ld",
           "package": "package-linker.ld", "assembler": "assembler-linker.ld"}
ORDINARY_PACKAGES = ("service-loader", "ready-reporter", "uart", "terminal", "identity", "credential",
                     "consumer", "provider1", "environment", "vfs", "shell", "file-actions", "env-actions",
                     "provider2")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encoded(value):
    return (json.dumps(value, sort_keys=True, indent=2) + "\n").encode()


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("xb") as stream:
        stream.write(data)


def files():
    paths = [ROOT / name for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml")
             if (ROOT / name).is_file()]
    for directory in (".cargo", "machines", "targets", "crates"):
        for path in (ROOT / directory).rglob("*"):
            relative = path.relative_to(ROOT)
            if "target" in relative.parts or not path.is_file():
                continue
            if directory != "crates" or path.suffix in (".rs", ".S", ".ld", ".toml") \
                    or "src" in relative.parts or "fixtures" in relative.parts or path == Path(__file__).resolve():
                if path.is_symlink():
                    raise RuntimeError(f"source symlink is not an immutable input: {relative}")
                paths.append(path)
    return {str(path.relative_to(ROOT)): {"bytes": path.stat().st_size,
            "sha256": digest(path.read_bytes())} for path in sorted(set(paths))}


def contained(a, b):
    return a == b or a in b.parents


def file_fact(path):
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": digest(data)}


def check_build_inputs(bindings):
    """Compare retained inputs with facts read from the actual preceding compiler calls."""
    for name, expected in bindings.items():
        if file_fact(Path(name)) != expected:
            raise RuntimeError(f"actual build input or artifact changed: {name}")


def run(args):
    output, target = args.output.resolve(), args.target_dir.resolve()
    if any(contained(ROOT, p) for p in (output, target)) or contained(output, target) or contained(target, output):
        raise RuntimeError("output and target must be outside the checkout and disjoint")
    key_path = args.provenance_signing_key.resolve()
    boot_key_path = args.boot_signing_key.resolve() if args.boot_signing_key is not None else None
    if not args.stop_after_ordinary and boot_key_path is None:
        raise RuntimeError("boot signing key is required after ordinary package production")
    signing_inputs = [("provenance", key_path)]
    if boot_key_path is not None:
        signing_inputs.append(("boot", boot_key_path))
    for role, path in signing_inputs:
        if any(contained(p, path) for p in (ROOT, output, target)):
            raise RuntimeError(f"private {role} signing input must stay outside checkout, output and target")
        if not path.is_file():
            raise RuntimeError(f"external {role} signing input is unavailable")
    output.mkdir()  # No overwrite or resume with stale artifacts.
    target.mkdir()
    rustup = shutil.which("rustup")
    if not rustup:
        raise RuntimeError("rustup is unavailable")
    # Exclude ambient compiler wrappers, flags, arbitrary SCRIPTOS inputs and secrets.
    environment = {key: os.environ[key] for key in
                   ("HOME", "PATH", "CARGO_HOME", "RUSTUP_HOME", "TMPDIR") if key in os.environ}
    environment.update(CARGO_TARGET_DIR=str(target), CARGO_BUILD_JOBS="2",
                       CARGO_INCREMENTAL="0", LC_ALL="C")
    tools = {name: Path(subprocess.check_output([rustup, "which", "--toolchain", args.toolchain, name],
        cwd=ROOT, env=environment).decode().strip()) for name in ("cargo", "rustc", "rustdoc")}
    environment.update(RUSTC=str(tools["rustc"]), RUSTDOC=str(tools["rustdoc"]))
    cargo_prefix = [str(tools["cargo"])]
    compiler = subprocess.check_output(cargo_prefix + ["--version", "--verbose"], cwd=ROOT, env=environment)
    rustc = subprocess.check_output([str(tools["rustc"]), "-vV"], cwd=ROOT, env=environment)
    source = files()
    source_bytes = encoded(source)
    if args.source_revision is None:
        revision = subprocess.check_output(["git", "rev-parse", "HEAD^{commit}"], cwd=ROOT).strip()
    else:
        if len(args.source_revision) not in (40, 64) or any(
                character not in "0123456789abcdefABCDEF" for character in args.source_revision):
            raise RuntimeError("source revision must be a 40- or 64-digit Git object ID")
        revision = args.source_revision.encode("ascii")
    identities = output / "inputs/identities"
    write(identities / "source-revision.txt", revision + b"\n")
    write(identities / "source-revision.bin", hashlib.sha256(revision).digest())
    write(identities / "source-content.json", source_bytes)
    write(identities / "source-content.bin", hashlib.sha256(source_bytes).digest())
    env_record = encoded({"environment": environment, "cargo": compiler.decode(), "rustc": rustc.decode(),
                          "toolchain": args.toolchain, "tools": {name: {"path": str(path), "sha256": digest(path.read_bytes())}
                          for name, path in tools.items()}, "runner_sha256": digest(Path(__file__).read_bytes())})
    write(identities / "environment.json", env_record)
    write(identities / "environment.bin", hashlib.sha256(env_record).digest())
    inputs = output / "inputs"
    logs = output / "logs"
    logs.mkdir()
    calls = []
    bindings = {}
    seed_files = []
    if args.initial_blueprint is not None:
        seed_dir = args.initial_blueprint.resolve()
        if any(contained(p, seed_dir) for p in (ROOT, output, target)):
            raise RuntimeError("initial Blueprint input must stay outside checkout, output and target")
        for name in ("assembly.bin", "configuration.bin", "selection.bin"):
            source_path = seed_dir / name
            if source_path.is_symlink() or not source_path.is_file():
                raise RuntimeError(f"initial Blueprint input is unavailable: {source_path}")
            destination = inputs / "initial-blueprint" / name
            write(destination, source_path.read_bytes())
            fact = file_fact(destination)
            if file_fact(source_path) != fact:
                raise RuntimeError(f"initial Blueprint input changed while copying: {source_path}")
            bindings[str(source_path)] = fact
            bindings[str(destination)] = fact
            seed_files.append(destination)

    def invoke(label, argv, extra=None, includes=(), binary=None, retain=None, contract=None, linker=None):
        check_build_inputs(bindings)
        actual_env = dict(environment, **(extra or {}))
        before = {str(path): {"bytes": path.stat().st_size, "sha256": digest(path.read_bytes())} for path in includes}
        record = {"argv": argv, "cwd": str(ROOT), "environment": actual_env, "includes_before": before}
        write(logs / f"{label}-request.json", encoded(record))
        started = time.monotonic()
        with (logs / f"{label}-stdout.txt").open("xb") as stdout, (logs / f"{label}-stderr.txt").open("xb") as stderr:
            process = subprocess.run(argv, cwd=ROOT, env=actual_env, stdout=stdout, stderr=stderr)
        record.update(returncode=process.returncode, elapsed_seconds=time.monotonic() - started)
        record["includes_after"] = {str(path): {"bytes": path.stat().st_size,
            "sha256": digest(path.read_bytes())} for path in includes}
        if process.returncode == 0 and binary:
            messages = []
            for line in (logs / f"{label}-stdout.txt").read_text().splitlines():
                try:
                    message = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if message.get("reason") == "compiler-artifact" and message.get("target", {}).get("name") == binary \
                        and message.get("executable"):
                    messages.append(message)
            if len(messages) != 1:
                raise RuntimeError(f"{label}: expected one actual Cargo executable")
            artifact = messages[0]
            executable = Path(artifact["executable"])
            data = executable.read_bytes()
            record["artifact"] = {"path": str(executable), "bytes": len(data), "sha256": digest(data),
                                  "fresh": artifact["fresh"]}
            write(retain, data)
            bindings[str(retain)] = {"bytes": len(data), "sha256": digest(data)}
            dep = executable.with_suffix(".d")
            dep_bytes = dep.read_bytes()
            # Cargo's escaped Make paths: exact retained includes must be dependencies.
            for path in includes:
                escaped = str(path).replace("\\", "\\\\").replace(" ", "\\ ").replace("#", "\\#")
                if escaped.encode() not in dep_bytes:
                    raise RuntimeError(f"{label}: include absent from actual dep-info: {path}")
            write(logs / f"{label}.d", dep_bytes)
            record["dep_info"] = {"bytes": len(dep_bytes), "sha256": digest(dep_bytes)}
            if contract:
                directory = inputs / "contracts" / contract
                for name, content in (("compiler.txt", rustc), ("target.json", (ROOT / "targets/scriptos-rv64.json").read_bytes()),
                        ("cargo.json", encoded(argv)), ("codegen.txt", actual_env["RUSTFLAGS"].encode()),
                        ("linker.ld", (ROOT / linker).read_bytes())):
                    write(directory / name, content)
        write(logs / f"{label}-receipt.json", encoded(record))
        calls.append(label)
        if process.returncode or before != record["includes_after"]:
            raise RuntimeError(f"{label}: failed build or changed actual include")
        bindings.update(before)
        check_build_inputs(bindings)
        if files() != source:
            raise RuntimeError(f"{label}: scoped source changed during build")
        print(f"{label}: passed", flush=True)

    host = output / "build-m1-machine"
    invoke("host-producer", cargo_prefix + ["build", "--offline", "--locked", "-p", "packaging",
           "--features", "shared/c4-memory-import", "--bin", "build-m1-machine", "--message-format=json"], binary="build-m1-machine", retain=host)
    host.chmod(0o755)
    builder = encoded({"runner_sha256": digest(Path(__file__).read_bytes()), "producer_sha256": digest(host.read_bytes()),
                       "cargo_version": compiler.decode(), "rustc_version": rustc.decode()})
    write(identities / "builder.json", builder)
    write(identities / "builder.bin", hashlib.sha256(builder).digest())
    # Build original signed ordinary packages before the root profile. The host producer
    # compares their checked source and catalog with the independent machine approval.
    packager = output / "build-native-service-package"
    invoke("host-loader-packager", cargo_prefix + ["build", "--offline", "--locked", "-p", "packaging",
           "--example", "build-native-service-package", "--message-format=json"],
           binary="build-native-service-package", retain=packager)
    packager.chmod(0o755)
    notes = inputs / "loader-notes"
    invoke("loader-notes", [str(packager), "notes", str(notes), "78" * 16])
    bindings.update({str(path): file_fact(path) for path in notes.iterdir()})
    loader_linker = "crates/runtime-native/service-loader-linker.ld"
    ordinary_flags = COMMON_FLAGS + " -C codegen-units=1"
    loader_flags = ordinary_flags + " -C link-arg=-z -C link-arg=now -C link-arg=-z -C link-arg=relro -C link-arg=-T" + loader_linker
    loader_elf = inputs / "system/service-loader.elf"
    loader_argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "scriptos-system-services",
        "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
        "build-std=core,compiler_builtins", "-Z", "build-std-features=compiler-builtins-mem",
        "--release", "--message-format=json", "--features", "m1-boot", "--bin", "scriptos-service-loader"]
    invoke("system-service-loader", loader_argv,
           {"RUSTFLAGS": loader_flags, "SCRIPTOS_LOADER_NOTES_S": str(notes / "notes.S")},
           [notes / "notes.S"], "scriptos-service-loader", loader_elf,
           "system/service-loader", loader_linker)
    def service_build_facts(name):
        facts = inputs / f"{name}-build-facts"
        facts.mkdir()
        contract = inputs / "contracts/system" / name
        for key, path in {
            "source-revision": identities / "source-revision.txt",
            "source-content": identities / "source-content.json",
            "compiler": contract / "compiler.txt",
            "target-spec": contract / "target.json",
            "codegen": contract / "codegen.txt",
            "linker-script": contract / "linker.ld",
        }.items():
            write(facts / f"{key}.record", path.read_bytes())
        request = json.loads((logs / f"system-{name}-request.json").read_text())
        write(facts / "cargo.record", encoded(request["argv"]))
        write(facts / "environment.record", encoded({"environment": request["environment"],
              "includes_before": request["includes_before"]}))
        write(facts / "builder.record", builder + encoded({"packager_sha256": digest(packager.read_bytes())}))
        bindings.update({str(path): file_fact(path) for path in facts.iterdir()})
        return facts

    facts = service_build_facts("service-loader")
    loader_package = output / "service-loader-package"
    invoke("system-service-loader-package", [str(packager), str(loader_elf), str(loader_package),
           str(key_path), str(facts), "78" * 16], includes=[loader_elf, *facts.iterdir()])
    bindings.update({str(path): file_fact(path) for path in loader_package.rglob("*") if path.is_file()})
    ready_notes = inputs / "ready-reporter-notes"
    invoke("ready-reporter-notes", [str(packager), "notes", str(ready_notes), "79" * 16])
    bindings.update({str(path): file_fact(path) for path in ready_notes.iterdir()})
    ready_elf = inputs / "system/ready-reporter.elf"
    ready_argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "runtime-native",
        "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
        "build-std=core,compiler_builtins", "-Z", "build-std-features=compiler-builtins-mem",
        "--release", "--message-format=json", "--bin", "scriptos-native-ready-reporter"]
    invoke("system-ready-reporter", ready_argv,
           {"RUSTFLAGS": loader_flags, "SCRIPTOS_READY_NOTES_S": str(ready_notes / "notes.S")},
           [ready_notes / "notes.S"], "scriptos-native-ready-reporter", ready_elf,
           "system/ready-reporter", loader_linker)
    ready_facts = service_build_facts("ready-reporter")
    ready_package = output / "ready-reporter-package"
    invoke("system-ready-reporter-package", [str(packager), str(ready_elf), str(ready_package),
           str(key_path), str(ready_facts), "79" * 16], includes=[ready_elf, *ready_facts.iterdir()])
    bindings.update({str(path): file_fact(path) for path in ready_package.rglob("*") if path.is_file()})
    uart_contract = b"SOS.UART.v1!!!!!".hex()
    uart_notes = inputs / "uart-notes"
    invoke("uart-notes", [str(packager), "notes", str(uart_notes), uart_contract])
    bindings.update({str(path): file_fact(path) for path in uart_notes.iterdir()})
    uart_linker = loader_linker
    uart_flags = loader_flags
    uart_elf = inputs / "system/uart.elf"
    uart_argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "scriptos-system-services",
        "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
        "build-std=core,compiler_builtins", "-Z", "build-std-features=compiler-builtins-mem",
        "--release", "--message-format=json", "--features", "m1-boot c4-memory-import", "--bin", "scriptos-uart"]
    invoke("system-uart", uart_argv,
           {"RUSTFLAGS": uart_flags, "SCRIPTOS_UART_NOTES_S": str(uart_notes / "notes.S")},
           [uart_notes / "notes.S"], "scriptos-uart", uart_elf,
           "system/uart", uart_linker)
    uart_facts = service_build_facts("uart")
    uart_package = output / "uart-package"
    invoke("system-uart-package", [str(packager), str(uart_elf), str(uart_package),
           str(key_path), str(uart_facts), uart_contract], includes=[uart_elf, *uart_facts.iterdir()])
    bindings.update({str(path): file_fact(path) for path in uart_package.rglob("*") if path.is_file()})
    terminal_contract = b"SOS.TERM.v3!!!!!".hex()
    terminal_notes = inputs / "terminal-notes"
    invoke("terminal-notes", [str(packager), "notes", str(terminal_notes), terminal_contract])
    bindings.update({str(path): file_fact(path) for path in terminal_notes.iterdir()})
    terminal_elf = inputs / "system/terminal.elf"
    terminal_argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "scriptos-system-services",
        "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
        "build-std=core,compiler_builtins", "-Z", "build-std-features=compiler-builtins-mem",
        "--release", "--message-format=json", "--features", "c4-memory-import,m1-boot", "--bin", "scriptos-terminal"]
    invoke("system-terminal", terminal_argv,
           {"RUSTFLAGS": loader_flags, "SCRIPTOS_TERMINAL_NOTES_S": str(terminal_notes / "notes.S")},
           [terminal_notes / "notes.S"], "scriptos-terminal", terminal_elf,
           "system/terminal", loader_linker)
    terminal_facts = service_build_facts("terminal")
    terminal_package = output / "terminal-package"
    invoke("system-terminal-package", [str(packager), str(terminal_elf), str(terminal_package),
           str(key_path), str(terminal_facts), terminal_contract],
           includes=[terminal_elf, *terminal_facts.iterdir()])
    bindings.update({str(path): file_fact(path) for path in terminal_package.rglob("*") if path.is_file()})

    def build_recovery_service(name, contract_id, notes_env, binary_name, linker,
                               features="c4-memory-import,m1-boot", build_std="core,compiler_builtins"):
        contract = contract_id.hex()
        notes = inputs / f"{name}-notes"
        invoke(f"{name}-notes", [str(packager), "notes", str(notes), contract])
        bindings.update({str(path): file_fact(path) for path in notes.iterdir()})
        elf = inputs / f"system/{name}.elf"
        argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "scriptos-system-services",
            "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
            "build-std=" + build_std, "-Z", "build-std-features=compiler-builtins-mem",
            "--release", "--message-format=json", "--features", features,
            "--bin", binary_name]
        flags = ordinary_flags + " -C link-arg=-z -C link-arg=now -C link-arg=-z -C link-arg=relro -C link-arg=-T" + linker
        invoke(f"system-{name}", argv,
            {"RUSTFLAGS": flags, notes_env: str(notes / "notes.S")},
            [notes / "notes.S"], binary_name, elf, f"system/{name}", linker)
        facts = service_build_facts(name)
        package = output / f"{name}-package"
        invoke(f"system-{name}-package", [str(packager), str(elf), str(package),
            str(key_path), str(facts), contract], includes=[elf, *facts.iterdir()])
        bindings.update({str(path): file_fact(path) for path in package.rglob("*") if path.is_file()})
        return package

    identity_package = build_recovery_service(
        "identity", b"SOS.IDN.BOOT.v1!", "SCRIPTOS_IDENTITY_NOTES_S", "scriptos-identity",
        "crates/runtime-native/identity-linker.ld")
    credential_package = build_recovery_service(
        "credential", b"SOS.CRD.BOOT.v1!", "SCRIPTOS_CREDENTIAL_NOTES_S", "scriptos-credential",
        "crates/runtime-native/credential-linker.ld")
    environment_package = build_recovery_service(
        "environment", b"SOS.ENV.v1!!!!!!", "SCRIPTOS_ENVIRONMENT_NOTES_S", "scriptos-environment",
        "crates/runtime-native/environment-linker.ld")
    vfs_package = build_recovery_service(
        "vfs", b"SOS.VFS.v1!!!!!!", "SCRIPTOS_VFS_NOTES_S", "scriptos-vfs",
        "crates/runtime-native/vfs-linker.ld", "c4-memory-import,m1-boot,vfs-service",
        "core,alloc,compiler_builtins")
    shell_package = build_recovery_service(
        "shell", b"SOS.SHELL.v1!!!!", "SCRIPTOS_SHELL_NOTES_S", "scriptos-shell",
        "crates/runtime-native/shell-linker.ld")
    file_actions_package = build_recovery_service(
        "file-actions", b"SOS.FILE.v1!!!!!", "SCRIPTOS_FILE_ACTIONS_NOTES_S", "scriptos-file-actions",
        "crates/runtime-native/file-actions-linker.ld")
    env_actions_package = build_recovery_service(
        "env-actions", b"SOS.ENVACT.v1!!!", "SCRIPTOS_ENV_ACTIONS_NOTES_S", "scriptos-env-actions",
        "crates/runtime-native/environment-actions-linker.ld")
    for package_dir, name in ((loader_package, "service-loader"), (ready_package, "ready-reporter"),
                              (uart_package, "uart"), (terminal_package, "terminal"),
                              (identity_package, "identity"), (credential_package, "credential"),
                              (environment_package, "environment"), (vfs_package, "vfs"),
                              (shell_package, "shell"), (file_actions_package, "file-actions"), (env_actions_package, "env-actions")):
        destination = inputs / "ordinary" / name
        shutil.copytree(package_dir, destination)
        for source_path in package_dir.rglob("*"):
            if source_path.is_file():
                copied = destination / source_path.relative_to(package_dir)
                if file_fact(source_path) != file_fact(copied):
                    raise RuntimeError(f"ordinary package changed while copying: {source_path}")
                bindings[str(copied)] = file_fact(copied)
    # The ordinary ABI is a hard cut: rebuild both content members with the same current
    # toolchain/notes instead of importing a corpus produced for an earlier kernel ABI.
    corpus_builder = output / "build-native-content-corpus"
    invoke("host-content-corpus", cargo_prefix + ["build", "--offline", "--locked", "-p", "packaging",
           "--example", "build-native-content-corpus", "--message-format=json"],
           binary="build-native-content-corpus", retain=corpus_builder)
    corpus_builder.chmod(0o755)
    fixture_content = output / "native-content-corpus"
    invoke("ordinary-content-corpus", [str(corpus_builder), str(fixture_content), str(key_path)],
           {"CARGO_NET_OFFLINE": "true"})
    fixture_provenance = fixture_content
    bindings.update({str(path): file_fact(path) for path in fixture_content.iterdir() if path.is_file()})
    fixture_packages = {
        "consumer": {
            "package.manifest": fixture_content / "consumer.manifest",
            "contracts/answer": fixture_content / "answer.contract",
            "program/app": fixture_content / "consumer.elf",
            "z/entry.contract": fixture_content / "consumer.entry-contract",
            "package.provenance": fixture_provenance / "consumer.provenance",
        },
        "provider1": {
            "package.manifest": fixture_content / "provider1.manifest",
            "contracts/answer": fixture_content / "answer.contract",
            "lib/answer.so": fixture_content / "provider1.elf",
            "package.provenance": fixture_provenance / "provider1.provenance",
        },
        "provider2": {
            "package.manifest": fixture_content / "provider2.manifest",
            "contracts/answer": fixture_content / "answer.contract",
            "lib/answer.so": fixture_content / "provider2.elf",
            "package.provenance": fixture_provenance / "provider2.provenance",
        },
    }
    for name, files_to_stage in fixture_packages.items():
        destination = inputs / "ordinary" / name
        for relative, source_path in files_to_stage.items():
            copied = destination / relative
            copied.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source_path, copied)
            fact = file_fact(copied)
            if file_fact(source_path) != fact:
                raise RuntimeError(f"native fixture changed while copying: {source_path}")
            bindings[str(copied)] = fact
    if args.stop_after_ordinary:
        check_build_inputs(bindings)
        if files() != source:
            raise RuntimeError("source tree changed during ordinary package production")
        ordinary_facts = {
            name: {str(path.relative_to(inputs)): file_fact(path)
                   for path in sorted((inputs / "ordinary" / name).rglob("*")) if path.is_file()}
            for name in ORDINARY_PACKAGES
        }
        write(output / "ordinary-completed.json", encoded({
            "phase": "ordinary-packages",
            "packages": ordinary_facts,
            "calls": calls,
            "source_revision": revision.decode("ascii"),
            "source_revision_sha256": digest(revision),
            "source_content_sha256": digest(source_bytes),
            "source_inputs_unchanged": True,
        }))
        print(f"ordinary packages: {len(ORDINARY_PACKAGES)} fresh signed packages passed", flush=True)
        return
    profiles = output / "root-profiles"
    invoke("root-profiles", [str(host), "root-profiles", str(inputs), str(profiles)],
           includes=[path for directory in (inputs / "ordinary").iterdir() for path in directory.rglob("*") if path.is_file()])
    bindings.update({str(path): file_fact(path) for path in profiles.iterdir()})
    if not seed_files:
        initial = inputs / "initial-blueprint"
        invoke("seed-initial-blueprint", [str(host), "seed-initial-blueprint", str(inputs), str(initial)],
               includes=[path for directory in (inputs / "ordinary").iterdir() for path in directory.rglob("*") if path.is_file()])
        seed_files = [initial / name for name in ("assembly.bin", "configuration.bin", "selection.bin")]
        bindings.update({str(path): file_fact(path) for path in seed_files})
    for side, names in (("system", SYSTEM), ("normal", NORMAL)):
        for name in names:
            linker = "crates/runtime-native/" + ("audit-durable-linker.ld" if name == "audit" else "assembler-ordinary-linker.ld" if name == "assembler" else LINKERS.get(name, "linker.ld"))
            flags = COMMON_FLAGS + " -C link-arg=-T" + linker
            allocating = name in ("mm", "package", "assembler")
            if allocating:
                flags += " -C lto=fat -C embed-bitcode=yes"
            extra = {"RUSTFLAGS": flags}
            include = []
            if name in ("raw-store", "package"):
                include = [profiles / "raw-store.rs"]
                extra["SCRIPTOS_M1_RAW_STORE_PROFILE_RS"] = str(include[0])
            elif name == "audit":
                include = [profiles / f"{side}-audit.rs"]
                extra["SCRIPTOS_M1_AUDIT_PROFILE_RS"] = str(include[0])
            elif name == "assembler":
                include = [profiles / f"{side}-assembler.rs"]
                extra["SCRIPTOS_M1_ASSEMBLER_PROFILE_RS"] = str(include[0])
            argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "scriptos-system-services",
                "--target", "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z",
                "build-std=core,alloc,compiler_builtins" if allocating else "build-std=core,compiler_builtins",
                "-Z", "build-std-features=compiler-builtins-mem", "--release", "--message-format=json",
                "--features", "c4-memory-import,m1-boot" + (",package-verification" if allocating else "") + (",m1-audit-durable" if name == "audit" else ""),
                "--bin", f"scriptos-{name}"]
            invoke(f"{side}-{name}", argv, extra, include, f"scriptos-{name}",
                   inputs / side / f"{name}.elf", f"{side}/{name}", linker)
    prepared = output / "prepared"
    key = str(key_path)
    # Never retain a request containing the private key's bytes; only its external path.
    invoke("prepare-kernels", [str(host), "prepare-kernels", str(inputs), key, str(prepared)],
           includes=seed_files)
    bindings.update({str(path): file_fact(path) for path in prepared.iterdir()})
    if (prepared / "machine-input.txt").read_bytes() != (profiles / "machine-input.txt").read_bytes():
        raise RuntimeError("machine policy changed between root and kernel phases")
    for side in ("system", "normal"):
        include = prepared / f"{side}-kernel.rs"
        linker = "crates/sos-kernel/formal-linker.ld"
        argv = cargo_prefix + ["build", "--offline", "--locked", "-p", "sos-kernel", "--target",
            "targets/scriptos-rv64.json", "-Z", "json-target-spec", "-Z", "build-std=core,compiler_builtins",
            "-Z", "build-std-features=compiler-builtins-mem", "--release", "--message-format=json",
            "--features", "formal-m1", "--bin", "sos-kernel-formal-m1"]
        invoke(f"{side}-kernel", argv, {"RUSTFLAGS": COMMON_FLAGS + " -C link-arg=-z -C link-arg=norelro -C link-arg=-T" + linker,
            "SCRIPTOS_M1_LOCAL_KERNEL_PROFILE_RS": str(include)}, [include], "sos-kernel-formal-m1", inputs / f"{side}-kernel.elf")
    # The CLI is an authority-free data helper. Actual Native input/artifact binding belongs
    # to this entry, and must pass before the complete post-ELF Manifest is constructed.
    check_build_inputs(bindings)
    write(logs / "post-elf-actual-build-bindings.json", encoded(bindings))
    invoke("assemble-source", [str(host), "assemble-source", str(inputs), str(prepared), key,
                              str(boot_key_path), str(args.generation_sequence), str(output / "assembled")],
           includes=seed_files)
    assembled = output / "assembled"
    bindings.update({str(path): file_fact(path) for path in assembled.iterdir()})
    # The complete post-ELF Manifest is an HS input; neither local kernel consumes it.
    manifest_source = assembled / "machine-manifest.rs"
    hs_flags = ("-Zunstable-options -C panic=abort -Z emit-stack-sizes "
                "-C jump-tables=no -C llvm-args=--enable-machine-outliner=never "
                "-C link-arg=-Tcrates/boot/linker.ld")
    invoke("hivebase-m1", cargo_prefix + ["build", "--offline", "--locked", "-p", "boot",
           "--bin", "boot-formal-m1", "--features", "formal-m1", "--target",
           "riscv64gc-unknown-none-elf", "-Z", "build-std=core,compiler_builtins", "-Z",
           "build-std-features=compiler-builtins-mem", "--release", "--message-format=json"],
           {"RUSTFLAGS": hs_flags, "SCRIPTOS_M1_MACHINE_MANIFEST_RS": str(manifest_source)},
           [manifest_source], "boot-formal-m1", assembled / "boot-formal-m1.elf")
    # The static Native gate consumes this exact post-ELF Manifest and actual host libraries.
    # Its per-root limit may only tighten the original ceiling using the lowest approved SP.
    stack_output = output / "native-stack-proof"
    stack_verifier = ROOT / "crates/boot/verify-formal-m1-native-stacks.py"
    stack_request = {"argv": [sys.executable, "-B", str(stack_verifier), "--artifacts", str(output),
        "--output", str(stack_output), "--host-cargo-log", str(logs / "host-producer-stdout.txt"),
        "--rustc", str(tools["rustc"])], "cwd": str(ROOT), "environment": environment,
        "verifier_before": file_fact(stack_verifier)}
    write(logs / "native-stack-proof-request.json", encoded(stack_request))
    started = time.monotonic()
    with (logs / "native-stack-proof-stdout.txt").open("xb") as stdout, \
            (logs / "native-stack-proof-stderr.txt").open("xb") as stderr:
        proof = subprocess.run(stack_request["argv"], cwd=ROOT, env=environment, stdout=stdout, stderr=stderr)
    stack_receipt = {**stack_request, "returncode": proof.returncode,
        "elapsed_seconds": time.monotonic() - started, "verifier_after": file_fact(stack_verifier)}
    write(logs / "native-stack-proof-receipt.json", encoded(stack_receipt))
    if proof.returncode or stack_receipt["verifier_before"] != stack_receipt["verifier_after"] \
            or files() != source:
        raise RuntimeError("Native approved Stack/SP proof failed or its inputs changed")
    stack_fact = file_fact(stack_output / "receipt.json")
    write(output / "completed.json", encoded({"calls": calls, "source_inputs": source,
          "source_inputs_unchanged": files() == source, "runtime_admission": False,
          "initial_blueprint": {str(path): file_fact(path) for path in seed_files},
          "native_stack_proof": {"path": str(stack_output / "receipt.json"), **stack_fact},
          "raw_image": {"path": str(assembled / "machine.raw"), **file_fact(assembled / "machine.raw")},
          "source_sha256": digest((output / "assembled/source.bin").read_bytes())}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--target-dir", required=True, type=Path)
    parser.add_argument("--provenance-signing-key", required=True, type=Path)
    parser.add_argument("--boot-signing-key", type=Path,
                        help="required after ordinary package production; unused with --stop-after-ordinary")
    parser.add_argument("--generation-sequence", required=True, type=int)
    parser.add_argument("--source-revision",
                        help="optional 40- or 64-digit Git object ID; source-revision.bin hashes its ASCII bytes")
    parser.add_argument("--stop-after-ordinary", action="store_true",
                        help="build and retain the fresh signed ordinary packages, then stop")
    parser.add_argument("--initial-blueprint", type=Path,
                        help="external directory with assembly.bin, configuration.bin and selection.bin")
    parser.add_argument("--toolchain", default="nightly-2026-07-20")
    args = parser.parse_args()
    if not 0 < args.generation_sequence < 1 << 64:
        parser.error("generation sequence must be nonzero u64")
    try:
        run(args)
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"build-m1-machine: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
