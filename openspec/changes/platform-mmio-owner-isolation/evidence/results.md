# Platform MMIO owner-isolation evidence

## Implementation

`PlatformInventory::validate` now checks each enabled UART and virtio-mmio exact range against all enabled ranges after computing its checked 4 KiB rounded mapping window. A conflict with enabled RAM, `ReservedRam`, `FirmwareReservation`, or another node's MMIO range returns `MmioIsolationConflict` before the parser publishes the inventory. Same-node MMIO ranges remain one owner; disabled ranges do not participate. No FrameLedger or device grant mechanism was added.

The device consumer reads the exact inventory byte window (`describe_uart` / `describe_virtio_transport` and `single_mapping_window`) and later rounds it for mapping. RAM/reserved owner facts are projected by `frames::init` into the original FrameLedger; that ledger intentionally excludes MMIO and cannot repair an admission mistake downstream.

## Verification

- Host source harness compiled the current `platform.rs`, `frame_ledger.rs`, and `workspace_memory.rs` by path with the workspace `shared` source. `platform::tests::` completed **21 passed, 0 failed**. This includes the new test across UART/virtio: exact RAM overlap, exact-disjoint rounded-page RAM overlap, firmware memreserve and reserved-memory overlap, clean disjoint admission, checked page-rounding overflow, and the existing other-MMIO same-page rejection.
- The new parser test builds the original FrameLedger with the two RAM ranges and five legacy reservations used by `frames::init`; it confirms the high RAM extent remains allocatable there, then confirms parser admission rejects a device placed in that range. This is a value-only test; it does not publish runtime `POOL` or touch physical memory.
- `frame_ledger::tests::reservations_round_to_extent_without_becoming_free_on_runtime_release`: **1 passed**.
- With `SCRIPTOS_QEMU_DTB` explicitly set to the existing exported `qemu-virt-256M-1.dtb`, `platform::tests::externally_exported_dtb_uses_the_same_parser_when_requested`: **1 passed**.
- `openspec validate platform-mmio-owner-isolation --strict`, `rustfmt --check`, and scoped `git diff --check` passed.

The root `cargo test -p hivebase --lib` command cannot compile on the installed Apple host because its unconditional `sbi-rt` dependency contains RISC-V inline registers. The source harness avoids that unrelated target assembly while compiling the actual parser and ledger files. These tests do not execute device adoption, volatile MMIO, PTE/CSR, a guest grant, or boot/runtime QEMU; the real exported DTB check is parser-only.

## Cleanup

All Rust build products were written under `/tmp/codex-platform-mmio-owner-isolation-target` and removed after verification. The temporary harness was also removed. The shared workspace `target` tree was read-only input for the existing exported DTB.
