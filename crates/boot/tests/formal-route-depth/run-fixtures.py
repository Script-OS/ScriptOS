#!/usr/bin/env python3
import pathlib
import subprocess
import sys

root = pathlib.Path(__file__).parent
checker = root.parents[1] / "check-formal-route-depth.py"

def run(name, expected):
    command = [sys.executable, str(checker),
               "--symbols-file", str(root / ("duplicate-symbols.txt" if name == "duplicate-symbol" else "symbols.txt")),
               "--stack-sizes-file", str(root / ("missing-stack.txt" if name == "missing-stack" else "duplicate-stack.txt" if name == "duplicate-stack" else "stack_sizes.txt")),
               "--disassembly-file", str(root / (name + ".objdump")),
               "--route", "pre:route_pre", "--route", "post:route_post", "--switch", "formal_terminal_entry", "--limit", "24576"]
    result = subprocess.run(command, text=True, capture_output=True)
    if (result.returncode == 0) != expected:
        raise SystemExit(f"fixture {name} unexpected result\n{result.stdout}{result.stderr}")

for fixture, expected in (("ok", True), ("unknown-indirect", False),
                          ("copy-helper", False), ("cycle", False),
                          ("missing-stack", False), ("return", True),
                          ("duplicate-symbol", False), ("duplicate-stack", False)):
    run(fixture, expected)
print("formal route-depth fixtures passed")
