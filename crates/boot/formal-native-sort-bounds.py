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
    elif ("19dependency_bindings12ContentMount" in symbol
          and "18DependencyBindings14content_mounts" in symbol):
        # One /app mount plus this root's <=64 checked content requirements.
        count = 1 + 64
    elif (any(kind in symbol for kind in (
            "26native_capability_bindings22ResolvedProviderPolicy",
            "26native_capability_bindings7SlotRef",
          )) and "16native_selection12project_mode" in symbol
          and "20sort_unstable_by_keyTtmE" in symbol):
        # <=64 instances, each with <=32 distinct checked EntryContract slots.
        # Provider rows and each provider's clients are bounded by the same total.
        count = 64 * 32
    elif ("26native_capability_bindings17declaration_order" in symbol
          and "20sort_unstable_by_keyTyReE" in symbol):
        # u16 instance ordinals, one per checked Native instance.
        count = 64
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
        repo / "crates/package-native-core/src/native_dynamic.rs": "5d9b74223b3876c012e80d029346a3d005b229281d0d80334b80aeeee259b3f6",
        repo / "crates/package-native-core/src/native_load.rs": "d813d40eccaf6891fe90e151598ec4bcdeb59dea4ef5fbf802c58f23d6ea3d01",
        # Also pin the remaining module/call closure: another tuple sort must not silently
        # inherit the version-range bound through reuse of its monomorphized symbol.
        repo / "crates/package-native-core/src/lib.rs": "c341c41f8bffe159494598e91ce078f645fe0e0023fc5a6083dc7b1b9720dcc4",
        repo / "crates/package-native-core/src/native_attributes.rs": "7a85fa9264ef3b937651ffe0a5e8c00ef020cc609a577bbe29ba27cac555aa0c",
        repo / "crates/package-native-core/src/native_elf.rs": "ef7cc6788fbdda9b848d2a152775722938abd5d43fd7a440b4e3d1e80a429c8b",
        repo / "crates/package-native-core/src/native_profile.rs": "6a06a646703e8b730e12275557b3cdc066ad0fa445387f41d7865b34c59b48b6",
        repo / "crates/package-native-core/src/package_record.rs": "fd604fb2eea488e76fd1198425531f872774d87651b83cfe6a70773fab170fad",
        # The original workspace-policy model/codec now crosses into Shared. Pin its
        # complete module/type/key-bound closure; it introduces no sort or recursion.
        repo / "crates/shared/src/lib.rs": "691cae742b7709b77be2ab5bcb6cdde0077368c186f800f2ecaaafb3948d7d4b",
        # Whole-object content observations add only fixed codecs and no sort/recursion.
        repo / "crates/shared/src/sealed_object.rs": "6ef61faaac14654cb2b371d0378480aa35bcfb6c1dec48153b715d4d9661da3f",
        # Source factory framing uses fixed eight-word control and at most two descriptor
        # words. Full ABI16 closure re-audit retains every original sort count and descent.
        repo / "crates/shared/src/memory_control_source.rs": "6a434ed09637e4249c7514ccec9e344b73ae1976d954c75bc79ff7dc1a0083ea",
        repo / "crates/shared/src/memory_service_source.rs": "7b79d3f2502c1ee0adac2ffaf189d62c724d39d3112daea200db96f211bab193",
        repo / "crates/shared/src/memory_service.rs": "6026934c0b94ac7829035a058d84b44403c98f51a2bfbcf0436c208a5194a1dd",
        # Exact Package v3 acquisition is five fixed words with no input attachment.
        # The full codec/module closure adds no sort or recursion; original bounds hold.
        repo / "crates/shared/src/package_catalog_service.rs": "bc29e1bfdfb633fd047a4660638a6f7be1d96379c6b15c9f96298d36b8f42688",
        # Native/headless Assembly byte codecs add no sort or recursion. Pin their full
        # bodies after the original module-closure re-audit; existing bounds stay unchanged.
        # Exact target wrappers reuse original Action/Raw ID/LoadPlan checks, adding no sort
        # or recursion; boot source Action encoding and all existing sort limits remain fixed.
        repo / "crates/shared/src/native_assembly.rs": "fe0d05ac59b1dabf4d566b067e2bae2f0c91632df78d296bf02274ad03d7d0c0",
        repo / "crates/shared/src/native_assembly_operation.rs": "5a97c3f3fb49480ef762547a69e021fff968a92d39366da3a5a54634b6b3d91e",
        repo / "crates/shared/src/workspace_policy.rs": "875b62bd153a6a975d8466d47f5981a53387ae8c69ca3d97ad3ef89dbde212f0",
        repo / "crates/shared/src/resource_policy.rs": "0af55227b6499bcbb931baa9d8065ae5797bbd3278d5f76edba0b5c61c5645b6",
        repo / "crates/shared/src/native_action.rs": "21fbac2aacd1032dd5569c92b464584005b529ff049a2fb1ff9a5e6858f34d05",
        repo / "crates/shared/src/assembly_data_grant.rs": "be229e883094e8d6d067afdd6f744ccc1b08edbfea7ab422a45d1bc4b0b0d43c",
        # The owned correspondence snapshot retains the original <=64 declarations/roots/nodes
        # and delegates project/declaration_order to the unchanged original bounds. The shared
        # recovery framing walker adds no sort/recursion; all Reader count limits stay fixed.
        # Shared composition modules are outside Package's current profile entry, but their
        # call/type closure must not change unnoticed or reuse an audited tuple sort bound.
        repo / "crates/package-native-core/src/dependency_bindings.rs": "eab92f1beaa0ac46ed27ff69b89e29845be547311b51a2c81d2582dbf4054e95",
        repo / "crates/package-native-core/src/external_views.rs": "022764df5c2bc07b169cda0ee7f755446c27759f2124718705a9393b52f7a9ed",
        repo / "crates/package-native-core/src/initial_capability_bindings.rs": "9c58eef55af5aa29e3f2b81d43262d6bf15a94aa5ffd5badb08b4e338386d2dd",
        repo / "crates/package-native-core/src/namespace_bindings.rs": "d32e9bcc6fd5333ad3efa82e14e3e344293a44327cad55cf96b474a7542e4fff",
        repo / "crates/package-native-core/src/namespace_projection.rs": "4b1ed652f93cb0b651664ce4578fa757c6f40a28eb62aac4e62b589e9a401a21",
        repo / "crates/package-native-core/src/native_capability_bindings.rs": "8a13caac80161a197565ffbea0ac47cafaf3cc4e63e49ee2bede8b3a339486dd",
        repo / "crates/package-native-core/src/native_correspondence.rs": "99a8148597fce1020ff9f308667a06cb9a555527112b0f5dafd87d4b77a8e81e",
        repo / "crates/package-native-core/src/native_deployment_bindings.rs": "a12c8254499b577d7768c69fba891396ea97cbc3f54fc5fa8cbabdc9d67dedc6",
        repo / "crates/package-native-core/src/native_load_plan.rs": "e15394b7d4315efb95f86c3b47e71fa70e20439670e9b256ff51c74a9b8dbf3f",
        repo / "crates/package-native-core/src/native_selection.rs": "8577a9b8a74b261c9c68e6f5db8515ac2bfe1957004420fac1bbe8fc9d00ab7e",
        repo / "crates/package-native-core/src/native_selection_import.rs": "31f13cd1ca1b1a278cc353e9063b872e6c3d0a8afb84cd3d09344d4f634e3e3d",
        repo / "crates/package-native-core/src/native_service_bindings.rs": "b9eea3e427745ae28aebedaf5f4cc3328f201197d00d62dff6874919c0efa1c0",
        repo / "crates/package-native-core/src/state_bindings.rs": "27d07959bd5d088ac5cde49cc9a4594606816cbbaaaa38370e72d70bcce158d4",
        repo / "crates/shared/src/dependency_forest.rs": "57c3ee470529ee017377fe2091a6394991f23e7ee0a08a07c673f4b919f27160",
        repo / "crates/shared/src/package_manifest.rs": "01c665f629f5686e4a2e8bd33c36930d47ed513e3028450bdd139c88b7367353",
        repo / "crates/shared/src/package_requirements.rs": "a50f92df66e4febed7c0e8778f0ddaa04934677d2816acdb999d0969c5ef1bbb",
        repo / "crates/shared/src/package_service_requirements.rs": "71f148254db46c93fd07c1a7d549e74f32bca582668ed9213575fbd425836177",
        repo / "crates/shared/src/entry_contract.rs": "b3febeb2bcf9089d7c513ed2d8c834af7e56e5f383d0f927bb3c23be4de81238",
        repo / "crates/package-native-core/Cargo.toml": "9b01b148f2dcf45ec94dc4c5d756d744b26125c68fe1430cd6ed6e0f150b86a5",
        repo / "crates/shared/Cargo.toml": "7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d",
        repo / "Cargo.toml": "f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349",
    }
    for path, expected in fingerprints.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Native sort proof input changed; re-audit bounds: {path}")
    if any(audit_sort_bound(symbol) is not None for symbol, _ in bounds):
        # Pin the whole name-binding closure, including imports, module/cfg selection
        # and Cargo crate identities. Function-only or declaration-only hashes are insufficient.
        audit_fingerprints = {
            repo / 'crates/system-services/src/audit_persistence.rs': '8703ecc2a9529a79a2afd9323a49863352492ae20f6d5327e908b6172152865c',
            repo / 'crates/shared/src/system_boot.rs': 'fdca62d27bf4e28a51ac38c14f5de505d79fd12da7b9e016c0c5b5936796311d',
            repo / 'crates/shared/src/lib.rs': '691cae742b7709b77be2ab5bcb6cdde0077368c186f800f2ecaaafb3948d7d4b',
            repo / 'crates/system-services/src/lib.rs': 'dba8091979b80e2630317a41a651cec69fc8f39cc42be2dcee8ac9c1fe911428',
            repo / 'crates/shared/Cargo.toml': '7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d',
            repo / 'crates/system-services/Cargo.toml': '5b706767624884402ba89a7365458f64957ab9605fec5b3cc9a7dc2f80c3d0cc',
            repo / 'Cargo.toml': 'f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349',
            repo / 'crates/shared/src/audit_record.rs': 'cb7815bcdad3d92116a9597c73c40c982856c7e470dfbe3be351784902c4e6d3',
            repo / 'crates/shared/src/audit_checkpoint.rs': '728441894acfc39ee851deb4bae4857ba7ede6336b3401b9365bf6dec06a1211',
            repo / 'crates/system-services/src/bin/audit.rs': 'e5379981c4c1883db85e3285d4fce316cb1fe57c9a98f3c25f20bce54c6d812e',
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
