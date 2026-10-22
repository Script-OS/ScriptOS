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
    # Oct20 M1 closure re-audit: ordinary launch/Namespace/Stop and initial blueprint
    # additions in the twelve refreshed source fingerprints use bounded tables and
    # iterative service cursors. The only new sort is cfg(test) setup; production sort
    # element/key/count bounds and recursive call edges remain those proved below.
    fingerprints = {
        rust / "shared/pivot.rs": "09788115fcd10dac381446e2a68c228266ed2c78d4840fcdb3b77b7bd06bce6e",
        rust / "unstable/mod.rs": "23fa044fde8d3542f5f298654923ed2426930373259e6f71670c75b80501cf9a",
        rust / "unstable/quicksort.rs": "8fc55e114a3715dafb6b6d336b9450534ce7d45314d71faa9bd79a0c7d3e8a13",
        repo / "crates/package-native-core/src/native_dynamic.rs": "5d9b74223b3876c012e80d029346a3d005b229281d0d80334b80aeeee259b3f6",
        repo / "crates/package-native-core/src/native_load.rs": "3908ab527abc4eaa570d4453a58c04a23419530591f8d00d724666b96ca69e78",
        # Also pin the remaining module/call closure: another tuple sort must not silently
        # inherit the version-range bound through reuse of its monomorphized symbol.
        repo / "crates/package-native-core/src/lib.rs": "c341c41f8bffe159494598e91ce078f645fe0e0023fc5a6083dc7b1b9720dcc4",
        repo / "crates/package-native-core/src/native_attributes.rs": "7a85fa9264ef3b937651ffe0a5e8c00ef020cc609a577bbe29ba27cac555aa0c",
        repo / "crates/package-native-core/src/native_elf.rs": "520b2d0c2fd04d6a20cad5fdac8e9fb486fc4e02dc627b9a2519bd271de54586",
        repo / "crates/package-native-core/src/native_profile.rs": "6a06a646703e8b730e12275557b3cdc066ad0fa445387f41d7865b34c59b48b6",
        repo / "crates/package-native-core/src/package_record.rs": "fd604fb2eea488e76fd1198425531f872774d87651b83cfe6a70773fab170fad",
        # The original workspace-policy model/codec now crosses into Shared. Pin its
        # complete module/type/key-bound closure; it introduces no sort or recursion.
        repo / "crates/shared/src/lib.rs": "c9c7259d736383dfb0110926f318162fc989e2885979a55bc93b2ad522acbaa8",
        # Completion record/history codecs use fixed arrays/loops and finite ABI tags,
        # with no sort, allocation or recursive edge. Pin the whole module and binding.
        repo / "crates/shared/src/completion_record.rs": "6f4196a8cc1fd017ca89d11ac20def5f4499d1409eafd43c40e064733faf6c28",
        # M1 VFS CoW codec adds bounded loops only; it has no sort or recursive edge.
        repo / "crates/shared/src/vfs_revision.rs": "b0eb8421f4f5e00ce9dae8eacb307d3bee92195a8dadf585465775c7b42e8816",
        # Whole-object content observations add only fixed codecs and no sort/recursion.
        repo / "crates/shared/src/sealed_object.rs": "6ef61faaac14654cb2b371d0378480aa35bcfb6c1dec48153b715d4d9661da3f",
        # Source factory framing uses fixed eight-word control and at most two descriptor
        # words. Full ABI16 closure re-audit retains every original sort count and descent.
        repo / "crates/shared/src/memory_control_source.rs": "6a434ed09637e4249c7514ccec9e344b73ae1976d954c75bc79ff7dc1a0083ea",
        # The unchanged 1 MiB whole-object ceiling moved to the parent module for pure
        # checker visibility. The operation codec, sort counts and recursion remain unchanged.
        repo / "crates/shared/src/memory_service_source.rs": "9086db6d8afe8c439f3c454f4875ce0e559fed19a274013b2bb37c6d92454d1c",
        # SystemMemory6 changes only interface/opset identity constants here;
        # the original decoder limits, call closure and all sort counts are unchanged.
        repo / "crates/shared/src/memory_service.rs": "691b603d5cd8cc481787cb23ecfae8feca446764e855f2dec3053d726240eedb",
        # Exact Package v3 acquisition is five fixed words with no input attachment.
        # The full codec/module closure adds no sort or recursion; original bounds hold.
        repo / "crates/shared/src/package_catalog_service.rs": "bc29e1bfdfb633fd047a4660638a6f7be1d96379c6b15c9f96298d36b8f42688",
        # Native/headless Assembly byte codecs add no sort or recursion. Pin their full
        # bodies after the original module-closure re-audit; existing bounds stay unchanged.
        # Exact target wrappers reuse original Action/Raw ID/LoadPlan checks, adding no sort
        # or recursion; boot source Action encoding and all existing sort limits remain fixed.
        repo / "crates/shared/src/native_assembly.rs": "997147acd9afef1ffa270e97c74bd0397aa48a2ada6853a83259286d0a394ff9",
        # Journal v2 adds a fixed kind tag and constant-width Selection checks; no sort,
        # allocation, recursion, or changed bound enters this source closure.
        repo / "crates/shared/src/native_assembly_operation.rs": "7c27c9e9f013bbd0f72d6cd1627c6c70d38c6a044f599b247f2f648e1d4b0e67",
        repo / "crates/shared/src/workspace_policy.rs": "875b62bd153a6a975d8466d47f5981a53387ae8c69ca3d97ad3ef89dbde212f0",
        repo / "crates/shared/src/resource_policy.rs": "0af55227b6499bcbb931baa9d8065ae5797bbd3278d5f76edba0b5c61c5645b6",
        repo / "crates/shared/src/native_action.rs": "21fbac2aacd1032dd5569c92b464584005b529ff049a2fb1ff9a5e6858f34d05",
        repo / "crates/shared/src/assembly_data_grant.rs": "be229e883094e8d6d067afdd6f744ccc1b08edbfea7ab422a45d1bc4b0b0d43c",
        # The owned correspondence snapshot retains the original <=64 declarations/roots/nodes
        # and delegates project/declaration_order to the unchanged original bounds. The shared
        # recovery framing walker adds no sort/recursion; all Reader count limits stay fixed.
        # Shared composition modules are outside Package's current profile entry, but their
        # call/type closure must not change unnoticed or reuse an audited tuple sort bound.
        repo / "crates/package-native-core/src/dependency_bindings.rs": "8f219075bd2d7ec8cce1af1c03be276aff38858b77d1b32e4129c0f4178ee98c",
        repo / "crates/package-native-core/src/external_views.rs": "022764df5c2bc07b169cda0ee7f755446c27759f2124718705a9393b52f7a9ed",
        # Initial Namespace grants now accept the existing finite scoped rights set;
        # no sort input, element count or recursive edge changes.
        repo / "crates/package-native-core/src/initial_capability_bindings.rs": "5df3fcfcc63b161ed2e48a1498c5b2d234fa694a89c09fbbff85f7878adcd76e",
        repo / "crates/package-native-core/src/namespace_bindings.rs": "3ae5b6d798fcc76f64285fe25039c2c49df4e879b190ac140c1ea859ea06e415",
        repo / "crates/package-native-core/src/namespace_projection.rs": "4b1ed652f93cb0b651664ce4578fa757c6f40a28eb62aac4e62b589e9a401a21",
        repo / "crates/package-native-core/src/native_capability_bindings.rs": "8a13caac80161a197565ffbea0ac47cafaf3cc4e63e49ee2bede8b3a339486dd",
        repo / "crates/package-native-core/src/native_correspondence.rs": "99a8148597fce1020ff9f308667a06cb9a555527112b0f5dafd87d4b77a8e81e",
        repo / "crates/package-native-core/src/native_deployment_bindings.rs": "a12c8254499b577d7768c69fba891396ea97cbc3f54fc5fa8cbabdc9d67dedc6",
        repo / "crates/package-native-core/src/native_load_plan.rs": "c13c196c9a172f445da1f484ae59537567d962db392d5d6905f4084813af52e7",
        repo / "crates/package-native-core/src/native_selection.rs": "8577a9b8a74b261c9c68e6f5db8515ac2bfe1957004420fac1bbe8fc9d00ab7e",
        repo / "crates/package-native-core/src/native_selection_import.rs": "31f13cd1ca1b1a278cc353e9063b872e6c3d0a8afb84cd3d09344d4f634e3e3d",
        repo / "crates/package-native-core/src/native_service_bindings.rs": "b9eea3e427745ae28aebedaf5f4cc3328f201197d00d62dff6874919c0efa1c0",
        repo / "crates/package-native-core/src/state_bindings.rs": "27d07959bd5d088ac5cde49cc9a4594606816cbbaaaa38370e72d70bcce158d4",
        repo / "crates/shared/src/dependency_forest.rs": "57c3ee470529ee017377fe2091a6394991f23e7ee0a08a07c673f4b919f27160",
        # Native24 golden/rejection assertions change only cfg(test) code; the full
        # production prefix is byte-exact after the original closure re-audit.
        repo / "crates/shared/src/package_manifest.rs": "f76b0b098a49103cfffe8822c968e0b4a7bbf20956eb44f49beff86a88b287e8",
        repo / "crates/shared/src/package_requirements.rs": "a50f92df66e4febed7c0e8778f0ddaa04934677d2816acdb999d0969c5ef1bbb",
        repo / "crates/shared/src/package_service_requirements.rs": "71f148254db46c93fd07c1a7d549e74f32bca582668ed9213575fbd425836177",
        repo / "crates/shared/src/entry_contract.rs": "b3febeb2bcf9089d7c513ed2d8c834af7e56e5f383d0f927bb3c23be4de81238",
        repo / "crates/package-native-core/Cargo.toml": "9b01b148f2dcf45ec94dc4c5d756d744b26125c68fe1430cd6ed6e0f150b86a5",
        repo / "crates/shared/Cargo.toml": "7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d",
        repo / "Cargo.toml": "f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349",
        # Native19 MM retains that same complete checker inside its borrowed plan callback.
        # Full checked image-window counting/placement and fixed framing add no sort or recursion.
        # Paged output uses the existing sorted bound relocations via partition_point,
        # one pre-Begin 4KiB scratch and the original RP slot ceiling; no sort/type,
        # recursion, projection/decoder or element-count bound changes.
        # The metadata helper uses existing recipe/placement checks, bounded windows and
        # boundary jumps; no new sort type, key, recursion or decoder bound is introduced.
        # It does not add a sort or alter the original 64-instance/32-slot, 4096-symbol/
        # relocation or 16384-version limits. Pin the whole new caller/module closure so
        # an unchecked input or alias cannot inherit these unchanged type/key bounds.
        repo / "crates/shared/src/memory_service_ordinary.rs": "dbe07e9315ec3264fec2ff96641066851df65b702d0cdd1490a69ff87bbeb4c8",
        repo / "crates/shared/src/memory_control_ordinary.rs": "d2ece307c515b68cb5f988c5ed77f45d91d61364e838ad51e177aabf919e37a3",
        # Oct20 re-audit: the assembler-only initial locator and loader binding argument
        # add fixed-width codecs and bounded byte loops. The later lc2 workspace/budget
        # fields extend that same fixed-width loop and original-owner value copy only.
        # MM's original prefix and the
        # 64/32, 4096 and 16384 sort ceilings stay unchanged.
        repo / "crates/shared/src/startup_abi.rs": "7f66a53b92bd4ce3b1e6cb9c3662a20c10a52de1d59780a85b66eba3b4782343",
        repo / "crates/shared/src/invocation_policy.rs": "fbffd7780c60980662d680997cff7da627fecb015629130bd4ee2c703df703b5",
        # Oct20 source closure: the default loader core advances a fixed DAG iteratively;
        # assembler configuration reads are capped by the selected immutable length and
        # a 480-byte response, with a bounded binary search over canonical dependencies.
        # New module selection, guest bin, and test-only edits add no sort element/key or
        # recursive edge to the audited Package/PM/MM/Audit paths.
        repo / "crates/system-services/src/lib.rs": "f3287b3ab528c0ef9c57345edd95ef1930a3e477612f94358d8a6ca03570a271",
        # PM custody and the completion journal use fixed row banks and bounded loops only;
        # no sort/allocation/recursive edge was added.
        repo / "crates/system-services/src/pm_ordinary.rs": "6a635fbf31debb340a18ca7d75336af656b68414aee92633bfb2ddee834886f5",
        repo / "crates/system-services/Cargo.toml": "602db380f36271a5e632ddb93be66c709a5f70dc6e51568a4fde50c33b732ad4",
        # The selected-source budget check now accepts the positive machine-pinned
        # lifetime budget; it adds no sort or recursive edge. MM's fixture update is
        # cfg(test) only. The audited sort inputs and count bounds are unchanged.
        repo / "crates/system-services/src/assembler_catalog.rs": "70db1896bb905876d9e5210dc8ce2a6432d4c06a88d5be0f2ca356baea2aea80",
        repo / "crates/system-services/src/mm_ordinary_input.rs": "1d939096096db4ae5728a40820430bda2b5a7de7ec2caf8e06193f16285e4e4a",
        repo / "crates/system-services/src/mm_registry.rs": "d5f6fc4799f60b59cfd0bc525cfa9d7763f20a3c9876ba1af887ee129a32bbe5",
        # Ordinary stack grows from one to four fixed pages; MM reserves the shared
        # object, mapping, and two operation IDs per bounded window before creation.
        # Neither change adds a sort, recursive edge, or unbounded loop.
        repo / "crates/system-services/src/mm_registry_ordinary.rs": "b0ca3a7080c852550a46bd48928d87b6c6b35ccdc07971fa896fda71adb27ab0",
        repo / "crates/system-services/src/mm_registry_ordinary_layout.rs": "61ebdd779a4a08171182afc5764bea1e7405ba141cfd68f0dba94fb5dfbab4e7",
        repo / "crates/system-services/src/mm_registry_anonymous.rs": "5a49a66772878135e636729662fe6067cea7fd9b16aa4ad889683c42fcf45511",
        repo / "crates/system-services/src/mm_registry_source.rs": "2b5f77afd7998e74699b1ac601ec01e9af4bceb7e845d5bfe3519b0b9cf92295",
        repo / "crates/system-services/src/mm_core.rs": "676ded94b489337eabbdc98b06c1a117d80e2e194c1d95cba7b8ad2895a8c923",
        repo / "crates/system-services/src/bin/memory-manager.rs": "9cdb12d2c3514b81daddfb68c4ed09d1dba3c4f82fc2cdc4a274af229fbd5f7c",
        # Actual creating/Prepared caller still has the same complete checker,
        # 14 image windows plus Startup/Stack, and no new sort or recursion.
        # The per-target EntryContract comes from the already checked StartupData;
        # this changes no sort input, count, or recursive edge.
        repo / "crates/system-services/src/mm_registry_ordinary_create.rs": "1be4028b3817e5388526c9c7010aca670b5448c0c488d25626efe28ca8d3c908",
        repo / "crates/system-services/src/assembler_ordinary.rs": "4eb6d4e879ea9d545311629a0949a6f5bf52b50d5bc44ec030f944c1e2973a23",
        # Last-usable publishing adds one bounded required-target scan and the existing
        # journal CAS path. Arg collection stays capped at 256; no recursive sort is added.
        # Oct22 OwnGuard passes the received Namespace Reply into the existing Raw
        # configuration read. The gen63/gen66 graphs retain the exact same 17 recursive
        # symbols, element types and bounded sort callsites.
        # Confirmed loader Completion is dispatched through the existing fixed receive
        # loop. The new owner call adds no sort, recursive edge or input-count change.
        repo / "crates/system-services/src/bin/assembler.rs": "3760badf72be2783e1a4c0fb1c95e7f18e64806e775225bacedb265dce9dd758",
        repo / "crates/system-services/src/assembler_assembly.rs": "0b41fc6dc7e6cf32057ffb4e9b95f4a5d875ea99fb82b36301102932f9dfc1df",
        # The test include now requires its module's original package-verification cfg;
        # production module selection and the original complete checker stay unchanged.
        # Oct19 argv re-audit: bounded codecs, owned canonical input and <=16 Startup pages
        # add no sort/type/key or recursive descent. Pin the independent root selector too.
        repo / "crates/system-services/src/assembler_runtime.rs": "a0a11392a8b8f5bb0c036dab43e1b4bb880c9b1f08a5b3f29953b9144447acb1",
        # The retained node lookup returns signed argv; last-usable checks at most the
        # graph's bounded node count against owner-retained Started/Ready facts.
        # Loader death matches one retained exact process/context and gates readiness;
        # node scans and the original Package sort limits remain unchanged.
        repo / "crates/system-services/src/assembly_runtime.rs": "058842cb27abebf78db904398151d8d193d3a9866d92945407e3ccf7ed3eaa2d",
        # Native25.1/PM3 source-closure audit: fixed Namespace/PM codecs, typed client/provider
        # cursors and completion Fetch/Confirm framing add no sort or recursion. The immutable namespace
        # view retains the original <=65 checked mounts and <=256 object manifests;
        # path walking is iterative, <=480 bytes and <=240 components.
        # Existing element/key/count bounds and Rust descent proofs are unchanged.
        repo / "crates/shared/src/namespace.rs": "52d9043180b4a7d55729901c9da032abec4849868ed0c2767791c5a572e882a0",
        repo / "crates/shared/src/process_service.rs": "9d6de1e91ed76b6d9de22b2e077ee1e58e51028d9a7420fabfd6e71aa7f7bbe2",
        repo / "crates/runtime-native/src/lib.rs": "5978e9780c541014d189bb2f71004ff6bed4bb6831606a8e84b438f3a7cde020",
        # Oct22 Block OwnGuard adds a typed iterative Start wrapper. The generation-67/69
        # system-MM graphs retain the exact same 17 self-recursive symbols and sort bounds.
        repo / "crates/runtime-native/src/trap.rs": "7aa5cf44b1d556e725b7df9bc620b727e0f5ee4a60494dcb6c9979f7db66f604",
        repo / "crates/runtime-native/src/namespace.rs": "6d7de3dae896f916ca13e0f3219e46abdf7070e1e8703007f673f08c7027922c",
        repo / "crates/system-services/src/assembler_namespace.rs": "a0a10616ebea36a6f72361b7154f6ba284c560b16a9ef65065e11cf1f49dbf8e",
        # The completion consumer is now an explicit Assembler callee. Its three fixed Fetch
        # chunks and RawStore key/ref updates are iterative, with no sort or recursive edge.
        repo / "crates/system-services/src/assembler_completion.rs": "b0452b0c69dd462913ba504e729cbce52776348f84d0af4725c43facde623c95",
    }
    for path, expected in fingerprints.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Native sort proof input changed; re-audit bounds: {path}")
    if any(audit_sort_bound(symbol) is not None for symbol, _ in bounds):
        # Pin the whole name-binding closure, including imports, module/cfg selection
        # and Cargo crate identities. Function-only or declaration-only hashes are insufficient.
        audit_fingerprints = {
            # The pre-seal DescribeSession/physical floor check is after prefix selection;
            # select_prefix, its input capacity guard and its sort are unchanged.
            repo / 'crates/system-services/src/audit_persistence.rs': '3760847528a3214696dfdf219c79706c21d0af9f9bea98ed2ed82f2b0c200cbf',
            # Audit may observe physical Raw headroom; the fixed spool and sort input are unchanged.
            repo / 'crates/shared/src/system_boot.rs': '4e97c930b8cc987edc961ea03fb0254ef0195de20efc845955683587f2115d02',
            repo / 'crates/shared/src/lib.rs': 'c9c7259d736383dfb0110926f318162fc989e2885979a55bc93b2ad522acbaa8',
            repo / 'crates/shared/src/completion_record.rs': '6f4196a8cc1fd017ca89d11ac20def5f4499d1409eafd43c40e064733faf6c28',
            repo / 'crates/shared/src/vfs_revision.rs': 'b0eb8421f4f5e00ce9dae8eacb307d3bee92195a8dadf585465775c7b42e8816',
            repo / 'crates/system-services/src/lib.rs': 'f3287b3ab528c0ef9c57345edd95ef1930a3e477612f94358d8a6ca03570a271',
            repo / 'crates/shared/Cargo.toml': '7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d',
            repo / 'crates/system-services/Cargo.toml': '602db380f36271a5e632ddb93be66c709a5f70dc6e51568a4fde50c33b732ad4',
            repo / 'Cargo.toml': 'f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349',
            repo / 'crates/shared/src/audit_record.rs': 'cb7815bcdad3d92116a9597c73c40c982856c7e470dfbe3be351784902c4e6d3',
            repo / 'crates/shared/src/audit_checkpoint.rs': '728441894acfc39ee851deb4bae4857ba7ede6336b3401b9365bf6dec06a1211',
            # The readiness refusal bound only caps ProbeReady retries before MM acquisition;
            # select_prefix, its 2048-record guard, and the sort input type are unchanged.
            repo / 'crates/system-services/src/bin/audit.rs': '10a6ca2f3a969e35f34ede89b3ec80a832441db76fbdb7c7206a3a292e702a98',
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
