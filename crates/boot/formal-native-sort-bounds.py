#!/usr/bin/env python3
"""Add audited bounds for the Package verifier's four in-place sorts.

This supplements, rather than replaces, the ELF call graph. Unknown recursion and
indirect edges still fail in formal-call-depth.awk. Source fingerprints deliberately
require a new audit when either the input bounds or Rust's recursion changes.
"""

import hashlib
from pathlib import Path
import sys


def sort_bound(symbol):
    if "19package_native_core" not in symbol or "4sort" not in symbol:
        return None
    if any(kind in symbol for kind in (
        "14native_dynamic12ImportSymbol", "14native_dynamic12ExportSymbol",
        "11native_load10Relocation",
    )):
        # MAX_SYMBOLS / MAX_RELOCATIONS. Equal keys are rejected after sorting.
        count = 4096
    elif "TyyE" in symbol:
        # Two version tables, each <=4096 headers + <=4096 auxiliary records.
        count = 4 * 4096
    else:
        raise ValueError("unaudited Native sort element type: " + symbol)
    if "8unstable9quicksort9quicksort" in symbol:
        # ipnsort starts limit=2*ilog2(len|1); each descent decrements it, and
        # the limit=0 frame uses nonrecursive heapsort. Include that final frame.
        return 2 * count.bit_length() - 1
    if "6shared5pivot11median3_rec" in symbol:
        # choose_pivot passes len/8. median3_rec divides n by 8 again while
        # n*8>=64; its three recursive calls are sequential, not nested siblings.
        count //= 8
        frames = 1
        while count >= 8:
            count //= 8
            frames += 1
        return frames
    raise ValueError("unaudited Native sort recursion: " + symbol)


def checked_bounds(graph, sysroot, repo):
    recursive = set()
    for line in graph.splitlines():
        words = line.split("\t")
        if len(words) == 3 and words[0] == "CALL":
            caller, callee = (word.split(".llvm.")[0] for word in words[1:])
            if caller == callee:
                recursive.add(caller)
    bounds = [(symbol, sort_bound(symbol)) for symbol in sorted(recursive)]
    bounds = [(symbol, bound) for symbol, bound in bounds if bound is not None]
    if not bounds:
        return []
    rust = sysroot / "lib/rustlib/src/rust/library/core/src/slice/sort"
    fingerprints = {
        rust / "shared/pivot.rs": "09788115fcd10dac381446e2a68c228266ed2c78d4840fcdb3b77b7bd06bce6e",
        rust / "unstable/mod.rs": "23fa044fde8d3542f5f298654923ed2426930373259e6f71670c75b80501cf9a",
        rust / "unstable/quicksort.rs": "8fc55e114a3715dafb6b6d336b9450534ce7d45314d71faa9bd79a0c7d3e8a13",
        repo / "crates/package-native-core/src/native_dynamic.rs": "d14f14a2994ab75b1a6c6750eda5fd83456e5314039f10113fe0fa96c793052b",
        repo / "crates/package-native-core/src/native_load.rs": "a5f7cf629c3863901727ed9a309afd02373b4707baa57b1518b2cc0fbc02be57",
        # Also pin the remaining module/call closure: another tuple sort must not silently
        # inherit the version-range bound through reuse of its monomorphized symbol.
        repo / "crates/package-native-core/src/lib.rs": "3b7efd58ba622a9b6298c1688fa519b5b1256b6e111aa1499460a3edf17d10eb",
        repo / "crates/package-native-core/src/native_attributes.rs": "7a85fa9264ef3b937651ffe0a5e8c00ef020cc609a577bbe29ba27cac555aa0c",
        repo / "crates/package-native-core/src/native_elf.rs": "16d449fd904bb673e7421df15d3960bb6a0d47da7b1a0b2e7b97a2cf5eae05e2",
        repo / "crates/package-native-core/src/native_profile.rs": "a3683704489fda06cb7276312689879615863149ecf9dc2d38c0ce7baf50301b",
        repo / "crates/package-native-core/src/package_record.rs": "fd604fb2eea488e76fd1198425531f872774d87651b83cfe6a70773fab170fad",
    }
    for path, expected in fingerprints.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Native sort proof input changed; re-audit bounds: {path}")
    return [f"RECURSION_BOUND\t{symbol}\t{bound}" for symbol, bound in bounds]


if __name__ == "__main__":
    try:
        graph_path, sysroot = map(Path, sys.argv[1:])
        graph = graph_path.read_text()
        bounds = checked_bounds(graph, sysroot, Path(__file__).resolve().parents[2])
        if bounds:
            with graph_path.open("a") as output:
                output.write("\n".join(bounds) + "\n")
    except (ValueError, OSError) as error:
        sys.exit(str(error))
