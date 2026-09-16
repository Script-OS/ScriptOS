#!/usr/bin/env python3
"""Exercise the stage-only harness's image ownership and failure verdict without a VM."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("verify-formal-c3-qemu.sh")
ANCHOR = "[hivebase] formal raw-slot authenticated source + private owner installed; entering formal kernel"


class HarnessTests(unittest.TestCase):
    def run_harness(self, output):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            boot = root / "crates/boot"
            boot.mkdir(parents=True)
            script = boot / SCRIPT.name
            shutil.copyfile(SCRIPT, script)
            for artifact in (
                boot / "target/fw/rustsbi-prototyper.bin",
                root / "target/riscv64gc-unknown-none-elf/release/boot-formal-c3",
            ):
                artifact.parent.mkdir(parents=True, exist_ok=True)
                artifact.write_bytes(b"fixture")
            original = root / "signed.raw"
            original.write_bytes(b"pristine signed input")
            qemu = root / "qemu"
            qemu.write_text(
                "#!/bin/sh\n"
                'while [ "$1" != "-drive" ]; do shift; done\n'
                'drive=${2#*file=}\n'
                'image=${drive%%,format=*}\n'
                'printf "guest recovery write" > "$image"\n'
                "cat <<'OUTPUT'\n" + output + "\nOUTPUT\n"
            )
            qemu.chmod(0o755)
            result = subprocess.run(
                ["sh", str(script)],
                env={
                    **os.environ,
                    "CARGO_TARGET_DIR": str(root / "target"),
                    "QEMU_SYSTEM_RISCV64": str(qemu),
                    "SCRIPTOS_C3_RAW_IMAGE": str(original),
                    "SCRIPTOS_C3_QEMU_TIMEOUT_SECONDS": "5",
                    "TMPDIR": str(root),
                },
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(original.read_bytes(), b"pristine signed input")
            self.assertEqual(list(root.glob("scriptos-formal-c3-qemu.*")), [])
            return result

    def test_success_preserves_signed_input(self):
        result = self.run_harness(ANCHOR)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("stage-only/pass", result.stdout)

    def test_failure_overrides_anchor_in_same_observation(self):
        result = self.run_harness(ANCHOR + "\n[ScriptOS formal C3] PANIC")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("PANIC", result.stderr)
        self.assertNotIn("stage-only/pass", result.stdout)

    def test_exit_without_anchor_is_failure(self):
        result = self.run_harness("booting")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn("exited before the stage-only anchor", result.stderr)


if __name__ == "__main__":
    unittest.main()
