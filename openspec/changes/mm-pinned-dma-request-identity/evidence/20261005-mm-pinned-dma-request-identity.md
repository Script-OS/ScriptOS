# MM pinned DMA request identity: implementation evidence (2026-10-05)

## Ownership and bounded lifetime

`MmAddressSpaceLayout` now retains at most `MAX_ROOT_IMAGE_MAPPINGS` pinned DMA admissions for its authenticated root. Each fact binds the complete requester, nonzero request id and profile key; it records only whether MM observed successful op5 publication. The existing layout `request_high_water` advances at admission, before the kernel call. No virtual region, layout operation id, resident page, Preserve charge or Buffer handle is fabricated by MM. The kernel remains the sole owner of pin/source handle/grant and is called again for every exact replay.

An unresolved first call retains its admission and blocks higher requests from that requester. An op5 status alone cannot prove whether a prior backing pin was published or is still prepared, so this change does not roll the high-water back on a typed error, timeout or transport failure. Exact retries can recover through the original op5 journal; a confirmed success marks the admission published. The fact and its per-profile capacity remain until this MM generation is torn down. A profile with a published request cannot be admitted under another id, even if its original source Buffer was later closed or reclaimed. No independent tombstone or request authority was added.

Device and bulk admission, anonymous admission and anonymous Release now consult the same pinned DMA facts before using a new id. Conversely DMA admission checks active/released/aborted layout requests and both anonymous creation and Release ids. Existing device Release continues to use its creation id. A different authenticated root retains its own high-water and slots.

## Verification

| Check | Result |
|---|---|
| `RUST_MIN_STACK=67108864 cargo test --locked --offline -p scriptos-system-services --lib mm_registry -- --test-threads=1` | 14/14 pass (default) |
| Same command with `--features c4-memory-import` | 61/61 pass, including DMA/anonymous creation and Release conflicts |
| `RUST_MIN_STACK=67108864 cargo test --locked --offline -p sos-kernel --lib --features formal-c3,c4-memory-import boot_generation::tests::production_driver_maps_mmio_from_layout_reservation_without_ready -- --exact --test-threads=1` | 1/1 pass; original op5 fixture covers exact source handle/grant recovery and profile rejection |
| Formal Native `scriptos-mm` C4 release build | pass, using the exact `targets/scriptos-rv64.json`, nightly-2026-07-20, `-Z build-std=core,compiler_builtins` and Native codegen flags from `crates/boot/verify-formal-abi.sh` |
| Formal Native MM stack extraction and original `formal-call-graph.awk` / `formal-native-sort-bounds.py` / `formal-call-depth.awk` | `OK _start 20656`, below the 131072-byte root stack bound; temporary extraction files deleted |
| C4 registry capacity fixture | 490800-byte registry, 34816-byte anonymous journal; original import-size assertion passes |
| `openspec validate mm-pinned-dma-request-identity --strict`, change Markdown local links, scoped `rustfmt --check` and `git diff --check` | pass |

The new MM tests exercise device→DMA lower/equal rejection, pending exact retry and higher-request exclusion, profile drift, publication, no placement/charge/operation-id effect, same-profile terminal consumption, per-root capacity and independent requesters. The C4 test covers both directions of DMA/anonymous id conflict and an anonymous Release that must not reach the kernel. The production adapter is target-compiled and now commits MM publication only after op5 success. The kernel's existing production-shaped fixture verifies the original pin and grant path; these host checks do not claim a full Endpoint→MM binary→op5 guest execution or C5 user startup.

Warnings in the focused Rust runs came from existing unused imports/variables and deprecated calls outside this change. The whole-workspace `cargo fmt --all -- --check` still reports existing formatting differences in `crates/apps/tests/line_edit_tests.rs` and `crates/sos-kernel/src/boot_generation.rs`; all four changed Rust files pass scoped rustfmt. No generated Cargo target was added to the commit.
