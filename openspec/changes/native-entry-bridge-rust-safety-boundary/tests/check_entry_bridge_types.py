#!/usr/bin/env python3
"""Type-check the production Native entry macro without executing raw pointers."""

from __future__ import annotations

import re
import subprocess
import sys
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[4]
SOURCE = ROOT / "crates/runtime-native/src/lib.rs"
MACRO = re.compile(r"^#\[macro_export\]\nmacro_rules! scriptos_native_entry \{\n.*?^}\n", re.M | re.S)
STUB = """#![no_std]
pub struct StartupContext<'a>(core::marker::PhantomData<&'a [u8]>);
impl<'a> StartupContext<'a> {
    pub unsafe fn from_entry_registers(_: usize, _: usize, _: usize)
        -> Result<StartupContext<'static>, u8> { Err(1) }
}
pub fn entry_contract_failure() -> ! { loop { core::hint::spin_loop(); } }
fn application_main(_: StartupContext<'static>) -> ! { loop { core::hint::spin_loop(); } }
"""
SAFE_CALLER = """
scriptos_native_entry!(application_main);
pub fn safe_pointer() -> extern "C" fn(usize, usize, usize) -> ! {
    __scriptos_native_rust_entry
}
pub fn safe_call(va: usize, len: usize, revision: usize) -> ! {
    __scriptos_native_rust_entry(va, len, revision)
}
"""
CONTRACT_CALLER = """
scriptos_native_entry!(application_main);
pub fn unsafe_pointer() -> unsafe extern "C" fn(usize, usize, usize) -> ! {
    __scriptos_native_rust_entry
}
pub unsafe fn contract_call(va: usize, len: usize, revision: usize) -> ! {
    unsafe { __scriptos_native_rust_entry(va, len, revision) }
}
"""


def check_case(name: str, code: str, expected_errors: tuple[str, ...]) -> None:
    with tempfile.TemporaryDirectory(prefix="scriptos-native-entry-") as tmp:
        fixture = Path(tmp) / f"{name}.rs"
        fixture.write_text(code)
        command = [
            "rustc", "--edition=2021", "--crate-type=lib", "--emit=metadata",
            "--crate-name", name, str(fixture), "-o", str(Path(tmp) / "entry.rmeta"),
        ]
        result = subprocess.run(command, capture_output=True, text=True, check=False)
    if expected_errors:
        if result.returncode == 0 or any(error not in result.stderr for error in expected_errors):
            raise AssertionError(f"{name}: expected {expected_errors}, got rc={result.returncode}\n{result.stderr}")
    elif result.returncode != 0:
        raise AssertionError(f"{name}: metadata compilation failed\n{result.stderr}")
    print(f"PASS {name}")


def main() -> int:
    source = SOURCE.read_text()
    match = MACRO.search(source)
    if match is None:
        raise AssertionError("production entry macro not found")
    macro = match.group(0)
    if "unsafe extern \"C\" fn __scriptos_native_rust_entry(" not in macro:
        raise AssertionError("Native bridge must express its raw-address contract as unsafe")
    check_case("safe_caller_rejected", STUB + macro + SAFE_CALLER, ("E0133", "E0308"))
    check_case("contract_caller_accepted", STUB + macro + CONTRACT_CALLER, ())
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (AssertionError, OSError) as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        raise SystemExit(1) from exc
