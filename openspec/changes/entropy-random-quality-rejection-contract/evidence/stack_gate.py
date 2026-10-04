"""Run the repository's exact Native call-depth gate on one Entropy ELF."""

import pathlib
import subprocess
import tempfile


ROOT = pathlib.Path(__file__).resolve().parents[4]
boot = ROOT / "crates/boot"
source = (boot / "verify-formal-abi.sh").read_text()
start = source.index("verify_native_call_depth() {")
end = source.index("\n}\n", start) + 2
function = source[start:end]
elf = pathlib.Path("/tmp/scriptos-entropy-quality-target/scriptos-rv64/release/scriptos-entropy")
assert elf.is_file()

with tempfile.TemporaryDirectory(prefix="scriptos-entropy-stack-") as directory:
    script = pathlib.Path(directory) / "verify.sh"
    script.write_text(
        "set -eu\n"
        f"SCRIPT_DIR='{boot}'\n"
        f"FORMAL_ARTIFACT_DIR='{directory}'\n"
        "FORMAL_ROOT_STACK_BYTES=131072\n"
        "FORMAL_BLAKE3_MAX_ACTIVE_FRAMES=17\n"
        "READELF_BIN=/opt/homebrew/opt/llvm/bin/llvm-readelf\n"
        "OBJDUMP_BIN=/opt/homebrew/opt/llvm/bin/llvm-objdump\n"
        f"FORMAL_RUSTC_BIN='{subprocess.check_output(['rustup', 'which', 'rustc', '--toolchain', 'nightly-2026-07-20'], text=True).strip()}'\n"
        f"{function}\n"
        f"verify_native_call_depth '{elf}' 'formal entropy SYSTEM root' entropy\n"
    )
    subprocess.run(["sh", str(script)], check=True)
