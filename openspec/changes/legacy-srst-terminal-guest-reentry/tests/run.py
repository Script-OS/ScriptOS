#!/usr/bin/env python3
"""Compile the current legacy rotation owner into a bounded host adapter."""

from __future__ import annotations

import re
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[4]
TESTS = (
    "verify_last_srst_closes_without_done_guest_entry",
    "verify_second_srst_selects_other_ready_guest",
    "verify_last_termination_closes_without_reentry",
    "normal_srst_closes_all_without_reentry",
    "single_ready_timer_none_legitimately_resumes_current",
    "single_ready_stip_none_legitimately_resumes_current",
    "verify_b_ready_window_closes_before_extra_entry",
)


def extract(path: Path, pattern: str) -> str:
    match = re.search(pattern, path.read_text(encoding="utf-8"), re.M | re.S)
    if match is None:
        raise RuntimeError(f"source seam changed: {path}: {pattern}")
    return match.group(0)


def main() -> None:
    source = ROOT / "crates/hivebase/src"
    context = source / "context.rs"
    owner = source / "lib.rs"
    state = extract(
        context,
        r"^#\[derive\(Clone, Copy, PartialEq, Eq, Debug\)\]\n#\[repr\(C, u8\)\]\npub enum GuestState \{.*?^\}\n",
    )
    state += "\n" + extract(context, r"^impl GuestState \{.*?^\}\n")
    functions = "\n".join(
        extract(owner, rf"^unsafe fn {name}\(\) \{{.*?^\}}\n")
        for name in ("run_rotation", "close_out_all", "reprogram_timer")
    )
    template = (Path(__file__).parent / "rotation-template.rs").read_text(encoding="utf-8")
    for marker in ("// ORIGINAL_GUEST_STATE", "// ORIGINAL_ROTATION_FUNCTIONS", "SCHED_SOURCE_PATH"):
        if template.count(marker) != 1:
            raise RuntimeError(f"expected one fixture marker: {marker}")
    fixture = (
        template.replace("// ORIGINAL_GUEST_STATE", state)
        .replace("// ORIGINAL_ROTATION_FUNCTIONS", functions)
        .replace("SCHED_SOURCE_PATH", str(source / "sched.rs"))
    )
    with tempfile.TemporaryDirectory(prefix="scriptos-srst-host-") as temp:
        rust_file = Path(temp) / "fixture.rs"
        binary = Path(temp) / "observer"
        rust_file.write_text(fixture, encoding="utf-8")
        subprocess.run(
            ["rustc", "--edition=2021", "--test", str(rust_file), "-o", str(binary)],
            check=True,
            cwd=ROOT,
        )
        subprocess.run([str(binary), "sched::tests", "--test-threads=1"], check=True)
        for name in TESTS:
            subprocess.run(
                [str(binary), f"observations::{name}", "--exact", "--test-threads=1"],
                check=True,
            )


if __name__ == "__main__":
    main()
