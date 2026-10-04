#!/usr/bin/env python3
"""Run replacement regressions against the current assembler and registry sources."""

from __future__ import annotations

import shutil
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parents[4]
HERE = Path(__file__).resolve().parent
BASE = ROOT / "openspec/changes/legacy-assembler-transitive-withdrawal/tests"


def main() -> None:
    with tempfile.TemporaryDirectory(prefix="scriptos-replacement-dependents-") as temp:
        output = Path(temp)
        subprocess.run(
            ["python3", str(BASE / "make_fixture.py"), str(output)],
            check=True,
            cwd=ROOT,
        )
        host = output / "host.rs"
        shutil.copy2(BASE / "host.rs", host)
        with host.open("a", encoding="utf-8") as target:
            target.write("\n" + (HERE / "cases.rs").read_text(encoding="utf-8"))
        binary = output / "host-tests"
        subprocess.run(["rustc", "--edition=2021", "--test", str(host), "-o", str(binary)], check=True)
        subprocess.run([str(binary), "--test-threads=1"], check=True)


if __name__ == "__main__":
    main()
