#!/usr/bin/env python3
"""Regenerate host-test excerpts from the checked-in legacy assembler sources."""
import hashlib
import json
import pathlib
import re
import sys

SCRIPT_DIR = pathlib.Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[3]
OUT = pathlib.Path(sys.argv[1]).resolve()
ASM = "crates/sos-services/src/bin/service_assembler.rs"
REG = "crates/sos-services/src/bin/service_ipc_reg.rs"
LIB = "crates/sos-services/src/lib.rs"
sources = {path: (ROOT / path).read_text() for path in (ASM, REG, LIB)}
records = []

def excerpt(path, pattern, kind, name):
    source = sources[path]
    match = re.search(pattern, source, re.M | re.S)
    if not match:
        raise SystemExit(f"could not extract {name} from {path}")
    value = match.group(0)
    records.append({
        "source": path,
        "source_sha256": hashlib.sha256(source.encode()).hexdigest(),
        "kind": kind,
        "name": name,
        "start_line": source[:match.start()].count("\n") + 1,
        "end_line": source[:match.end()].count("\n"),
        "bytes": len(value.encode()),
        "sha256": hashlib.sha256(value.encode()).hexdigest(),
    })
    return value

protocol = excerpt(LIB, r"^pub mod asm_protocol \{\n.*?^}\n", "module", "asm_protocol")
for name in ("CMD_REGISTER_ASM", "CMD_DEREG_ASM", "KIND_PROC", "KIND_ASM_ENTRY", "DEP_MAX"):
    protocol += excerpt(LIB, r"^    pub const " + name + r": [^\n]+?;[^\n]*\n", "constant", name)
protocol += excerpt(LIB, r"^    pub const ASM_PID: [^\n]+?;[^\n]*\n", "constant", "ASM_PID")
(OUT / "protocol_fixture.rs").write_text(protocol)

asm_text = excerpt(ASM, r"^const CODE_LEN: [^\n]+\n", "constant", "CODE_LEN")
asm_text += excerpt(ASM, r"^#\[derive\(Clone, Copy\)\]\nstruct Binding \{\n.*?^static ENTRIES: [^\n]+\n", "declarations", "assembler-table")
for name in ("reconcile", "re_attach", "load_pkg", "l_raise", "dependent_closure", "remove_entry", "provider_name_of"):
    asm_text += "\n" + excerpt(ASM, r"^(?:unsafe )?fn " + name + r"\([^\n]*\n.*?^}\n", "function", name)
(OUT / "assembler_fixture.rs").write_text(asm_text)

reg_text = excerpt(REG, r"^const REG_CAP: [^\n]+\n.*?^static REGS: [^\n]+\n", "declarations", "registry-table")
for name in ("handle_register_asm", "handle_dereg_asm"):
    reg_text += "\n" + excerpt(REG, r"^fn " + name + r"\([^\n]*\n.*?^}\n", "function", name)
(OUT / "registry_fixture.rs").write_text(reg_text)

fixture_names = ("protocol_fixture.rs", "assembler_fixture.rs", "registry_fixture.rs")
manifest = {
    "records": records,
    "generated": {name: hashlib.sha256((OUT / name).read_bytes()).hexdigest() for name in fixture_names},
    "limits": "Exact current-source declarations and function bodies. Host adapters replace fixed VA, store, IPC, and registry transport. No replacement-effect scenarios are included.",
}
(OUT / "excerpts.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n")
print(f"generated {len(records)} exact source excerpts")
