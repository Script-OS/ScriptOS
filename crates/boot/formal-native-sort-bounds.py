#!/usr/bin/env python3
"""Add audited bounds for Package and the exact Audit prefix sort.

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


def audit_sort_bound(symbol):
    owner = "24scriptos_system_services17audit_persistence13select_prefix"
    if owner not in symbol or "4sort" not in symbol:
        return None
    # Rust v0: Ahj290_ is [u8; 0x290], and the key type y is u64. Only the
    # source-pinned select_prefix closure may use this 2048-record bound.
    if "20sort_unstable_by_keyyNCNv" not in symbol:
        raise ValueError("unaudited Audit sort element/key type: " + symbol)
    count = 2048
    if "4sort8unstable9quicksort9quicksortAhj290_" in symbol:
        return 2 * count.bit_length() - 1
    if "4sort6shared5pivot11median3_recAhj290_" in symbol:
        count //= 8
        frames = 1
        while count >= 8:
            count //= 8
            frames += 1
        return frames
    raise ValueError("unaudited Audit sort element type or recursion: " + symbol)


def checked_bounds(graph, sysroot, repo):
    recursive = set()
    for line in graph.splitlines():
        words = line.split("\t")
        if len(words) == 3 and words[0] == "CALL":
            caller, callee = (word.split(".llvm.")[0] for word in words[1:])
            if caller == callee:
                recursive.add(caller)
    bounds = [(symbol, sort_bound(symbol) or audit_sort_bound(symbol))
              for symbol in sorted(recursive)]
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
        repo / "crates/package-native-core/src/lib.rs": "c341c41f8bffe159494598e91ce078f645fe0e0023fc5a6083dc7b1b9720dcc4",
        repo / "crates/package-native-core/src/native_attributes.rs": "7a85fa9264ef3b937651ffe0a5e8c00ef020cc609a577bbe29ba27cac555aa0c",
        repo / "crates/package-native-core/src/native_elf.rs": "16d449fd904bb673e7421df15d3960bb6a0d47da7b1a0b2e7b97a2cf5eae05e2",
        repo / "crates/package-native-core/src/native_profile.rs": "a3683704489fda06cb7276312689879615863149ecf9dc2d38c0ce7baf50301b",
        repo / "crates/package-native-core/src/package_record.rs": "fd604fb2eea488e76fd1198425531f872774d87651b83cfe6a70773fab170fad",
        # Shared composition modules are outside Package's current profile entry, but their
        # call/type closure must not change unnoticed or reuse an audited tuple sort bound.
        repo / "crates/package-native-core/src/dependency_bindings.rs": "b7fe47177417270a97952334aaa958fd41b86f26616a62a000c859e2c7265ba5",
        repo / "crates/package-native-core/src/external_views.rs": "022764df5c2bc07b169cda0ee7f755446c27759f2124718705a9393b52f7a9ed",
        repo / "crates/package-native-core/src/initial_capability_bindings.rs": "9c58eef55af5aa29e3f2b81d43262d6bf15a94aa5ffd5badb08b4e338386d2dd",
        repo / "crates/package-native-core/src/namespace_bindings.rs": "4d1398e4d3785ecf2ec19c799413005ec71477d76e1b2e52c3cec89e322c4949",
        repo / "crates/package-native-core/src/namespace_projection.rs": "b19569e19fa1e7afcdadbd9a8b27e2720d96fb06d861bd43a39b362b4a220939",
        repo / "crates/package-native-core/src/native_capability_bindings.rs": "8a13caac80161a197565ffbea0ac47cafaf3cc4e63e49ee2bede8b3a339486dd",
        repo / "crates/package-native-core/src/native_correspondence.rs": "8416a52640b9053df313a64b80d1dc4714ef643087cf40131a686e9365ebb188",
        repo / "crates/package-native-core/src/native_deployment_bindings.rs": "030caeba39a7529f5f30909558373683ce42b20d3240bed5afe95768acbfc76a",
        repo / "crates/package-native-core/src/native_load_plan.rs": "2b8ca780755b22af20865a659ddf58f57ee99f4e53e01675f00a304011147521",
        repo / "crates/package-native-core/src/native_selection.rs": "c8982997880cfe55f0444d03134089659626bd7769b1870c7d64d0c3dd45cbb9",
        repo / "crates/package-native-core/src/native_selection_import.rs": "1a37a32ccd9d56a8e351dec957f83ca08c2589c5540f06e3d201bd3e2de2996b",
        repo / "crates/package-native-core/src/native_service_bindings.rs": "b9eea3e427745ae28aebedaf5f4cc3328f201197d00d62dff6874919c0efa1c0",
        repo / "crates/package-native-core/src/state_bindings.rs": "27d07959bd5d088ac5cde49cc9a4594606816cbbaaaa38370e72d70bcce158d4",
    }
    for path, expected in fingerprints.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Native sort proof input changed; re-audit bounds: {path}")
    if any(audit_sort_bound(symbol) is not None for symbol, _ in bounds):
        # Pin the whole name-binding closure, including imports, module/cfg selection
        # and Cargo crate identities. Function-only or declaration-only hashes are insufficient.
        audit_fingerprints = {
            repo / 'crates/system-services/src/audit_persistence.rs': '9a47efb45a0c35115d846daa015d559c09e81ab35fb6c4d6f4fadcf782e8298e',
            repo / 'crates/shared/src/system_boot.rs': 'be11fd9591ce08a66f326085f558f0ca0e68bf4a6442eee55291e8bf5ee543f7',
            repo / 'crates/shared/src/lib.rs': '14945da0ad769eb168caa66bb1f04f68dd71e74210782db941394ed1f8c813ef',
            repo / 'crates/system-services/src/lib.rs': 'd051d223729dbc2ea0ade5346e267bb509df766dd1dde1fbb5db3859d49be555',
            repo / 'crates/shared/Cargo.toml': '7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d',
            repo / 'crates/system-services/Cargo.toml': '19f4133cfec4880a37c30028dea498a26ed4fe82097565f7de795a5e94a57f03',
            repo / 'Cargo.toml': 'f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349',
            repo / 'crates/shared/src/audit_record.rs': 'cb7815bcdad3d92116a9597c73c40c982856c7e470dfbe3be351784902c4e6d3',
            repo / 'crates/shared/src/audit_checkpoint.rs': '728441894acfc39ee851deb4bae4857ba7ede6336b3401b9365bf6dec06a1211',
            repo / 'crates/system-services/src/bin/audit.rs': '55bbf4c48851434ae270b28198f3bd243c17755b12fd5180abf66ca79e20adbf',
        }
        for path, expected in audit_fingerprints.items():
            if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
                raise ValueError(f"Audit sort proof input changed; re-audit bounds: {path}")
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
