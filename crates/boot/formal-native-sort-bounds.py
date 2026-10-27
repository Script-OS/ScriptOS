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


def service_configuration_sort_bound(symbol):
    if ("24scriptos_system_services17assembler_catalog" not in symbol
            or "15CollectedLaunch21service_configuration" not in symbol
            or "4sort" not in symbol):
        return None
    if ("6shared16service_bindings20ServiceClientBinding" not in symbol
            or "20sort_unstable_by_keyTmAhj20_tmE" not in symbol):
        raise ValueError("unaudited service configuration sort element/key: " + symbol)
    # The original checked deployment has <=64 instances with <=32 slots each.
    # Each ServiceClient slot resolves once to exactly one provider; collecting a
    # provider subset cannot exceed the original 2048 client slots in total.
    count = 64 * 32
    if "8unstable9quicksort9quicksort" in symbol:
        return 2 * count.bit_length() - 1
    if "6shared5pivot11median3_rec" in symbol:
        count //= 8
        frames = 1
        while count >= 8:
            count //= 8
            frames += 1
        return frames
    raise ValueError("unaudited service configuration sort recursion: " + symbol)


def checked_bounds(graph, sysroot, repo):
    recursive = set()
    for line in graph.splitlines():
        words = line.split("\t")
        if len(words) == 3 and words[0] == "CALL":
            caller, callee = (word.split(".llvm.")[0] for word in words[1:])
            if caller == callee:
                recursive.add(caller)
    bounds = [(symbol, sort_bound(symbol) or audit_sort_bound(symbol)
               or service_configuration_sort_bound(symbol))
              for symbol in sorted(recursive)]
    bounds = [(symbol, bound) for symbol, bound in bounds if bound is not None]
    if not bounds:
        return []
    rust = sysroot / "lib/rustlib/src/rust/library/core/src/slice/sort"
    # Native26 UART/Clock/MM closure re-audit: the 13-word plan scans at most six extras;
    # Clock filtering and the fixed 192-byte factory attestation add no sort or recursion.
    # The original checked candidate supplies the source ID/ordinal through bounded owner
    # lookups. UART checks six exact slots and moves three extras; PM's exact rule has five
    # attachments. Byte/Endpoint wrappers are fixed encoders, and UART keeps fixed buffers,
    # at most three wait specs and a constant I/O cap. MM retains <=16 initial regions in
    # its existing 32-slot layout bank. All original sort element/key/count and descent
    # bounds remain unchanged; the Package checker and Rust sort inputs remain byte-exact.
    # C3 adds an ordinary Terminal with five fixed slots, a static blocked banner, one
    # fixed input buffer and at most two wait specs. Module/bin registration and the
    # original UART-peer Move add no sort or recursive edge. The checked six-package
    # source remains inside the same instance/slot and Native symbol/relocation bounds.
    # ABI27/Source8 re-audit: 19-word plans keep <=6 extras; typed endpoint codecs,
    # source/client rows, and the optional single-page bulk projection are bounded
    # scans. The checker retains the original 64 instances/32 slots, 4096 symbols
    # and relocations, and 16384 version entries. Actual SYSTEM MM adds exactly
    # the two ServiceClientBinding sort recursions above to the original 17.
    # The publication sort added in mm_registry_ordinary.rs is test-only.
    # D1/D2 re-audit: SourceSelection v7 keeps <=4 memory rows and <=5 bulk
    # rows; initial seals still have the same two sorted
    # fixed bulk slots use bounded scans, not library sort. MM keeps the original
    # checked deployment limits, image-window bank and checker; ordinary anonymous
    # accounting and provider placement add no recursion. Argon2's caller-owned
    # module and dependency are outside the Package/MM/Audit sort call closure.
    # ConsumeOnAnyTerminal extends only the finite attachment/codec tag checks;
    # the shared Assembler dependency constant changes no Audit prefix bound.
    # Anonymous publication/last-close ACK extends existing fixed MM banks, not the
    # checker or its sort inputs. ProcessSelf NORMAL observation and checked plan
    # opt-in rights add scalar operations only. Credential/Identity codecs use
    # fixed arrays and bounded scans; their KDF/transaction owners remain outside
    # the thirteen boot-root sort call closure. All original type/key/count and
    # recursion bounds remain unchanged.
    # ABI33/User/NORMAL Audit re-audit against the exact gen166 pinned sources:
    # User Source construction passes the original complete Catalog checker and
    # NativeCapabilityBindings/NativeDeploymentBindings checks (one User instance).
    # Rc shares immutable packages; it changes ownership, not checked row counts.
    # Core plans now carry <=7 extras, still within the checked 32-slot ceiling.
    # EnvBlock is one <=4096-byte RO page; MM's 16-window bank is unchanged.
    # ServiceClientBinding still sorts the same (u32,[u8;32],u16,u32) key and
    # cannot exceed 64*32 checked client slots. The 4MiB/128-page heap changes
    # only allocator page bitmaps, not any sort element/key/count or recursion.
    # NORMAL Audit selects the same select_prefix over <=2048 original records;
    # workspace/domain selection and Ready/Probe loops add no sort or recursion.
    # New Root caller helpers below use fixed codecs, bounded byte/page scans and
    # statically dispatched trap callbacks. None adds a library sort or descent.
    # ABI34 final delta: G3 stores a scalar ForegroundEpoch and scans/collects
    # existing StartedLoaderNode rows; no sort or recursive descent is added.
    # A4 checkpoint/status calls are fixed scalar codecs. Audit still gives the
    # unchanged select_prefix the same <=2048 records, with closed_cut restricted
    # to min(progress.cut, requested_cut) while the business checkpoint is pending.
    # CaptureView filters the original canonical Map through bounded key scans;
    # its readonly ControlSnapshot uses the existing NoBulk shape. Checker row
    # counts, ServiceClientBinding keys, Rust sort algorithms and all bounds below
    # remain unchanged. Terminal CGU1 adds no source-level sorter or count proof;
    # the producer still independently checks the resulting ELF graph and stack.
    # ABI35 re-audit: env is a thirteenth approved Catalog package but each User
    # launch still checks one instance through the original complete Source checker.
    # Its sparse nine slots and seven extras remain below 64 instances/32 slots;
    # context9 reuses the original six-attachment launch and PM phase19 shape.
    # The Environment v3 Session codec, source/Entry selection and endpoint7's one
    # fixed bulk page use bounded scans/arrays, not sorting or recursive descent.
    # Pin the shared env Entry/spec helper because Assembler/MM/PM call it; the
    # ordinary env runtime is outside the thirteen boot-root sort call closure.
    # Original element/key/count, ServiceClientBinding and Rust descent bounds stay
    # unchanged. ELF graph/stack verification remains a separate producer gate.
    # Oct25 Peer Source re-audit: fixed eight-word request/three-word offer codecs and
    # the original MM Source journal's optional sequence/common Begin allocation add only
    # bounded field checks/scans. The registry.rs delta is test-only. No sorted element,
    # key, count, Native checker limit or recursive edge changes; keep all bounds below.
    # Oct26 Namespace call-end re-audit: DescribeGrant adds one scalar deadline to its
    # existing three-word reply; Native cursors select it without adding sort/recursion.
    # Trap and MM ordinary deltas are Host-test-only (actual Source13/entry geometry).
    # All existing element/key/count and descent bounds remain unchanged.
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
        repo / "crates/shared/src/lib.rs": "2040688f59f4a7853543b2167426e8f0d1ff6728ad9ff794133fd43c5f66fd86",
        # Completion record/history codecs use fixed arrays/loops and finite ABI tags,
        # with no sort, allocation or recursive edge. Pin the whole module and binding.
        repo / "crates/shared/src/completion_record.rs": "6f4196a8cc1fd017ca89d11ac20def5f4499d1409eafd43c40e064733faf6c28",
        # M1 VFS CoW codec adds bounded loops only; it has no sort or recursive edge.
        repo / "crates/shared/src/vfs_revision.rs": "b0eb8421f4f5e00ce9dae8eacb307d3bee92195a8dadf585465775c7b42e8816",
        # Whole-object content observations add only fixed codecs and no sort/recursion.
        repo / "crates/shared/src/sealed_object.rs": "6ef61faaac14654cb2b371d0378480aa35bcfb6c1dec48153b715d4d9661da3f",
        # Source factory framing uses fixed eight-word control and at most two descriptor
        # words. Full ABI16 closure re-audit retains every original sort count and descent.
        repo / "crates/shared/src/memory_control_source.rs": "8d5acfd797daa5d436890b63384c7d84e3f6905e24eb3c8056d1e2d74dfd848d",
        # The unchanged 1 MiB whole-object ceiling moved to the parent module for pure
        # checker visibility. The operation codec, sort counts and recursion remain unchanged.
        repo / "crates/shared/src/memory_service_source.rs": "9086db6d8afe8c439f3c454f4875ce0e559fed19a274013b2bb37c6d92454d1c",
        # SystemMemory6 changes only interface/opset identity constants here;
        # the original decoder limits, call closure and all sort counts are unchanged.
        repo / "crates/shared/src/memory_service.rs": "691b603d5cd8cc481787cb23ecfae8feca446764e855f2dec3053d726240eedb",
        # Exact Package v3 acquisition is five fixed words with no input attachment.
        # The full codec/module closure adds no sort or recursion; original bounds hold.
        # Catalog actions may share Package nodes. Comparing action_count with the existing
        # MAX_ACTIONS changes one scalar bound only, with no sort, allocation or recursion.
        # The 64 KiB transfer window reuses the existing bounded channel payload; it changes
        # copy geometry only, not descriptor width, sorting, allocation or recursive descent.
        repo / "crates/shared/src/package_catalog_service.rs": "6974ae15c35b8fc0365852a7d3e496247585eb8438d3121bf5ea4a88df0c3527",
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
        repo / "crates/package-native-core/src/initial_capability_bindings.rs": "8b49243577c9606ad0b5b990b623e19358a5a0bf77de7b5df11a9bfbaa5b35bf",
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
        repo / "crates/shared/src/memory_service_ordinary.rs": "ff0eaf1009410a0ea0bfd54ac5a133d646f7b544ecead9e78faaa481c80ed347",
        repo / "crates/shared/src/memory_control_ordinary.rs": "98c649281fb376753107d1db7cbead13dfe26931be188bf10f57e9e2cc7037cb",
        # Oct20 re-audit: the assembler-only initial locator and loader binding argument
        # add fixed-width codecs and bounded byte loops. The later lc2 workspace/budget
        # fields extend that same fixed-width loop and original-owner value copy only.
        # MM's original prefix and the
        # 64/32, 4096 and 16384 sort ceilings stay unchanged.
        repo / "crates/shared/src/startup_abi.rs": "cf8dee9109bca77164643b2ad87cfc9c40ad8a83d2ec519fe010d5393685c421",
        # MM has ten fixed phases in its 25 canonical rules; PM shape selection uses
        # operation plus phase to distinguish the existing 9/10 discriminators.
        # These checks scan fixed records and add no sort or recursive edge.
        repo / "crates/shared/src/invocation_policy.rs": "dd04444dc2267582e895f8daf0037917f5fc8d2dda1c01dc469f8ff5caf2a974",
        # Oct20 source closure: the default loader core advances a fixed DAG iteratively;
        # assembler configuration reads are capped by the selected immutable length and
        # a 480-byte response, with a bounded binary search over canonical dependencies.
        # New module selection, guest bin, and test-only edits add no sort element/key or
        # recursive edge to the audited Package/PM/MM/Audit paths.
        repo / "crates/system-services/src/lib.rs": "72b464514815a2115d713831057ce38b713831ef498ca40754942b9998e4b8fd",
        # PM custody and the completion journal use fixed row banks and bounded loops only;
        # no sort/allocation/recursive edge was added.
        repo / "crates/system-services/src/pm_ordinary.rs": "6a635fbf31debb340a18ca7d75336af656b68414aee92633bfb2ddee834886f5",
        repo / "crates/system-services/Cargo.toml": "eda9cd7ce0737296f2d154a78be0eb268045c08e564b7f298d5248897655b640",
        # Package readiness retries only a refused Start after descriptor Close, sleeping
        # under the original checked end. Accepted invocations are never replayed; this
        # iterative wait changes no checker sort input, element count or recursive edge.
        # Oct25: the same pre-acceptance wait also covers ResourceExhausted (Endpoint
        # queue backpressure); all sort keys/counts and accepted-call custody remain unchanged.
        # Terminal's exact checked slots retain their same producer bindings. Its MM
        # NamedGrant now follows the existing Endpoint branch as UART already does;
        # key/interface/rights checks and all sort bounds remain unchanged.
        # User core-only contracts add two existing choices; the other supported contracts
        # retain nine slots. Complete catalog/graph sorts and their bounds are unchanged.
        repo / "crates/system-services/src/assembler_catalog.rs": "c4adeebde660f242b69958143b3137060db8f3db38556398628824c86ce99efc",
        repo / "crates/system-services/src/mm_ordinary_input.rs": "45e3bc8e4cc0872cf0b53b2e295ad4e622c069627101365bfea3371f5081a63a",
        # Peer bulk and ordinary caller lookup reuse the fixed 32-slot layout registry;
        # retained checked limits/regions add bounded scans, with no sort or recursive edge.
        repo / "crates/system-services/src/mm_registry.rs": "b4f9ed3c6be27178d38cad30d70155fca086c22d08751454cc6c2f2a708ce296",
        # Ordinary stack grows from one to four fixed pages; MM reserves the shared
        # object, mapping, and two operation IDs per bounded window before creation.
        # Neither change adds a sort, recursive edge, or unbounded loop.
        # Successful AS publication now drops the five construction Vecs through the
        # existing allocator free path; no sort input/count or recursive bound changes.
        repo / "crates/system-services/src/mm_registry_ordinary.rs": "f55ed5e6c4ecc63b7de21463958e321fc43f26444c3b6270a681810e52ff3a75",
        repo / "crates/system-services/src/mm_registry_ordinary_layout.rs": "b8c6578bd9ba788d0c1d1c9ef8f6a3764b828cd1867200e51661391795e1d6f5",
        repo / "crates/system-services/src/mm_registry_anonymous.rs": "27b7771a3cc649b9b90dfea47dcdb66fe231d835bd409ae91c4cc7207cec2fb3",
        # Peer import progress selects one existing fixed journal record per Receive round;
        # no sort element/key/count or recursion changes. Its tests are not Native code.
        repo / "crates/system-services/src/mm_registry_source.rs": "0401d887eb822297c713176605c17b44cde142f7a74f6a6c8be515c829157344",
        repo / "crates/system-services/src/mm_core.rs": "52894e0ad4e32a5e9ec4fdd028ff935b161039403cfdffcc4181e174803ec1e9",
        repo / "crates/system-services/src/bin/memory-manager.rs": "537b4258eb286c40d5766945c68d443768702d3b4f724201df9ca377d06de207",
        # Actual creating/Prepared caller still has the same complete checker,
        # 14 image windows plus Startup/Stack, and no new sort or recursion.
        # The per-target EntryContract comes from the already checked StartupData;
        # this changes no sort input, count, or recursive edge.
        repo / "crates/system-services/src/mm_registry_ordinary_create.rs": "74f6290240a5f20274632691af3edba0a1c19e1b75638bc2108b18f3b5425600",
        repo / "crates/system-services/src/assembler_ordinary.rs": "390077c04b9d31229cb217de218af28dde06c863e7a69f75b5af06576bab40c5",
        # Last-usable publishing adds one bounded required-target scan and the existing
        # journal CAS path. Arg collection stays capped at 256; no recursive sort is added.
        # Oct22 OwnGuard passes the received Namespace Reply into the existing Raw
        # configuration read. The gen63/gen66 graphs retain the exact same 17 recursive
        # symbols, element types and bounded sort callsites.
        # Confirmed loader Completion is dispatched through the existing fixed receive
        # loop. The new owner call adds no sort, recursive edge or input-count change.
        # Entry keeps one parsed-fact tuple while preparation and Ready/runtime execute
        # in separate nonrecursive phase frames; heap/checker and sort bounds are unchanged.
        # Public action lookup uses the same catalog checker; terminal custody closes four
        # existing moved handles in a fixed loop, without a new sort or recursive edge.
        repo / "crates/system-services/src/bin/assembler.rs": "915b42f0fff7b74cbe877079bcb86f5efea896783a610362b578a69107c3afa1",
        repo / "crates/system-services/src/assembler_assembly.rs": "140ba6e1190f2711bbcbb6d263ab3ca6855d05bf686835f79f30a1dea64e18b4",
        # The test include now requires its module's original package-verification cfg;
        # production module selection and the original complete checker stay unchanged.
        # Oct19 argv re-audit: bounded codecs, owned canonical input and <=16 Startup pages
        # add no sort/type/key or recursive descent. Pin the independent root selector too.
        repo / "crates/system-services/src/assembler_runtime.rs": "a0a11392a8b8f5bb0c036dab43e1b4bb880c9b1f08a5b3f29953b9144447acb1",
        # The retained node lookup returns signed argv; last-usable checks at most the
        # graph's bounded node count against owner-retained Started/Ready facts.
        # Loader death matches one retained exact process/context and gates readiness;
        # a late Ready checks that same terminal fact before touching the node.
        # Node scans and the original Package sort limits remain unchanged.
        # Terminal takes one retained UART peer pair after bounded node/dependency scans;
        # the same owner clears custody once, without a new sort or recursive edge.
        repo / "crates/system-services/src/assembly_runtime.rs": "d01b6e2d3cf121459cf843d320353ca8438a3fa9a68b31d7589ddf7d3adc6d24",
        # Native25.1/PM3 source-closure audit: fixed Namespace/PM codecs, typed client/provider
        # cursors and completion Fetch/Confirm framing add no sort or recursion. The immutable namespace
        # view retains the original <=65 checked mounts and <=256 object manifests;
        # path walking is iterative, <=480 bytes and <=240 components.
        # Existing element/key/count bounds and Rust descent proofs are unchanged.
        repo / "crates/shared/src/namespace.rs": "690557e1e24faaf7d4588ce46793bfe31cdb73cfe598756846e0b1e99f8719fe",
        repo / "crates/shared/src/process_service.rs": "3aa191d144c173d6b5ed6f83df55f0f3e9f3e76f4050f679c1c240d059c25912",
        repo / "crates/runtime-native/src/lib.rs": "5978e9780c541014d189bb2f71004ff6bed4bb6831606a8e84b438f3a7cde020",
        # Oct22 Block OwnGuard adds a typed iterative Start wrapper. The generation-67/69
        # system-MM graphs retain the exact same 17 self-recursive symbols and sort bounds.
        # Two fixed ByteSource/ByteSink call encoders and one peer Buffer Describe
        # wrapper add no sort or recursive edge.
        # StageHandles now encodes the existing bounded attachment count; no sort,
        # recursive edge, input bound or stack buffer changes.
        repo / "crates/runtime-native/src/trap.rs": "38028581e28f7ad000750404e95e832cf10ad2306c458a2e9f1c9a65320cf326",
        repo / "crates/runtime-native/src/namespace.rs": "418a18b2790fc308f218c5325acd4191f57c2270762e1b7599fbc5559613cc81",
        repo / "crates/system-services/src/assembler_namespace.rs": "080e5c86c459b6cade27a7ba482e54628ed90287e390f754474fd7e6ec704869",
        # The completion consumer is now an explicit Assembler callee. Its three fixed Fetch
        # chunks and RawStore key/ref updates are iterative, with no sort or recursive edge.
        repo / "crates/system-services/src/assembler_completion.rs": "68b92c1c06d83007dd8e3f83f71d3dfdfc7b5c5e5c3eaae7a5ae76144124cc7c",
        # Complete ABI27 service value/type closure; these codecs do not recurse.
        repo / "crates/shared/src/boot_native_source.rs": "dde8d93bd6b3dfb84789009c36b484841f8c4c9cb351853df5d3637f7bfe1ee0",
        repo / "crates/shared/src/caller_source.rs": "77791de3b5e817ae0d3f92621665f1a04f882757bf58afcdb8c87e9e00141d1a",
        repo / "crates/shared/src/ordinary_endpoint.rs": "9f40f9d2d961cd56c5251ce894aa72aad57cc353d1226a78262092cc61be16b1",
        repo / "crates/shared/src/raw_store_caller_bindings.rs": "2edcff18b8369ca40944f81f8c73dad73cf093e7ea3393dc2fadc945406aeb23",
        # New live User/Env/Terminal caller closure; full bodies are pinned so a
        # future aliased tuple sort cannot inherit an existing Native count proof.
        repo / "crates/shared/src/shell_entry.rs": "09624907c0818bbee0049ee13d7d30d5a95e9191bf52ad7d74abd867ba034152",
        # ln adds one fixed command branch; the same nine initial slots, sort inputs
        # and recursive bounds are unchanged.
        repo / "crates/shared/src/file_actions.rs": "50d78a347463ec84a4bbe70abb194daa5eae24b6fd051bb24169216d071c45dc",
        repo / "crates/shared/src/caller_user_scope.rs": "d69e9e7d023a9eca1500ba6961b54bdb5990d04d6b138ac1594b57b825db1bba",
        repo / "crates/shared/src/environment_actions.rs": "8f00376a60ef47bf2c60322e2a83485b97a4abfb984cf44426e3ab671b592cda",
        repo / "crates/shared/src/environment_service.rs": "d423159716be739ba6cd927e152bdebcebeb460512a652d7ef6172e93292f6ea",
        repo / "crates/shared/src/namespace_user_actions.rs": "dfdfc9e84f4d3da5a1d66f1ef87d43b18c2d9ccc7f4bc1ff9a6424ebc8dcaa68",
        repo / "crates/system-services/src/environment_launch.rs": "5bb1a4177f051edb6e7aed6a7e92e83633ae58515b8b421a7a537952284f99b2",
        repo / "crates/system-services/src/terminal_client.rs": "598d04500526ec2697d04a97595e8c5a14cdc360ef388b39a99ae306586f4d34",
        # Static AllocationFailure dispatch replaces the runtime function pointer.
        # The original NativeHeap calls and sort/recursion bounds are unchanged.
        repo / "crates/system-services/src/native_allocator.rs": "2c5838857d59e0a84bca192394e934a1c7788326dd11a2d5fb44d5fbc7ce245b",
        repo / "crates/shared/src/service_bindings.rs": "3e1c63802750e333d956f4c97605cf9547b7a396ebf9087df93790b70411ad88",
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
            # Recovery-only pre-acceptance admission Sleep and tail Drain keep the same
            # select_prefix input, key and count; sealed persistence keeps its original driver.
            repo / 'crates/system-services/src/audit_persistence.rs': 'e246873e38dbde11219a3152af70739002ebc516f72e8ae802866e4cf9be2dd6',
            # The current SYSTEM/NORMAL selector chooses the original local Audit
            # domain and the same 2048-record prefix owner. Heap/slot/Ready constants
            # add no sort or recursion; select_prefix and record bytes are unchanged.
            # Audit uses the original Raw object limit through its unchanged transfer window;
            # prefix sorting still receives at most the original 2048 spool records.
            # Block/Raw transfer windows now batch at most 15 physical pages;
            # Audit prefix sorting retains its original 2048-record bound and implementation.
            repo / 'crates/shared/src/system_boot.rs': '793236e118c19cc3e31b3be4299994e0f497cd2516332d8d4f6968e282d10df2',
            repo / 'crates/shared/src/lib.rs': '2040688f59f4a7853543b2167426e8f0d1ff6728ad9ff794133fd43c5f66fd86',
            repo / 'crates/shared/src/completion_record.rs': '6f4196a8cc1fd017ca89d11ac20def5f4499d1409eafd43c40e064733faf6c28',
            repo / 'crates/shared/src/vfs_revision.rs': 'b0eb8421f4f5e00ce9dae8eacb307d3bee92195a8dadf585465775c7b42e8816',
            repo / 'crates/system-services/src/lib.rs': '72b464514815a2115d713831057ce38b713831ef498ca40754942b9998e4b8fd',
            repo / 'crates/shared/Cargo.toml': '7fbbb73d8f9b555f9b33c559fce096dbb69bd7d52f9e7c61b7e9c96e575bab9d',
            repo / 'crates/system-services/Cargo.toml': 'eda9cd7ce0737296f2d154a78be0eb268045c08e564b7f298d5248897655b640',
            repo / 'Cargo.toml': 'f50a988843ddcbf2ef4fdbfbcf7defde1587c2ea6016569d2d28e79f7cd0e349',
            repo / 'crates/shared/src/audit_record.rs': 'cb7815bcdad3d92116a9597c73c40c982856c7e470dfbe3be351784902c4e6d3',
            repo / 'crates/shared/src/audit_checkpoint.rs': 'ceecc056cef6d33325908b02f8bd33f1d66846e844ae98a4ad649d12496924df',
            # ProbeReady waits for the provider lifecycle instead of a refusal-count wall.
            # A known, closed Start refusal before SealPrefix returns to the original collector
            # loop; select_prefix, its 2048-record guard and sort input type remain unchanged.
            repo / 'crates/system-services/src/bin/audit.rs': 'e1b3039b911a7be749145c94ee25d3f5ae02ab492c20c853213fa2a9d26c44d2',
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
