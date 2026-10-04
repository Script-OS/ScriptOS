# Network virtqueue publication evidence

## Source and target ordering

The existing legacy Version=1 transport writes features=0, so it does not negotiate event-index. The retained RX/TX split rings use queue 0/1. The driver now places a device-visible `fence w,w` before each avail.idx update, observes a new used.idx before `fence r,r` and any completion metadata or payload read, places `fence w,r` before used.flags, and places `fence rw,o` before QueueNotify. QueuePFN is written after the queue headers have been initialized. Initial RX notification follows the successful DRIVER_OK readback; every successful `recv` refill uses the same suppression check. No completion does not notify.

`cargo build --locked --offline --release -p net --target riscv64gc-unknown-none-elf` passed with the stable rustup compiler and a dedicated target. `riscv64-elf-objdump -dr` of the resulting `libnet` object confirms `fence w,w` in `tx_enqueue`, `refill_rx_all` and `rx_reap`; `fence r,r` in `rx_reap` and the inlined TX reap; `fence w,r` and `fence rw,o` on both `send` and `recv` notification paths and in `init`. `service-net` passed `cargo check --locked --offline` for the same RV64 target.

## Host behavior

`cargo test -p net` passed 29 tests. New fake MMIO/DMA regressions check initial RX notification, `QUEUE_CAP + 3` RX `recv`/refill/notification cycles, used.flags bit 0 suppression, no notification without a completion, and `QUEUE_CAP + 3` TX enqueue/notification/completion cycles. The sentinel mock checks the exact queue number and distinguishes a missing notification from a queue-0 write. These host tests verify driver call paths and ring wrap, while the target disassembly verifies that the ordering instructions actually reached RV64 code.

## Boundary

No mainline guest packet exchange was run. `legacy-boot-image-hpa-overlap` records an independently confirmed kernel ELF/service-HPA conflict and an isolated QEMU failure before `service-net` can start. This change does not claim a measured hardware reorder, guest packet 129, or NET-1 acceptance. The host test target and RV64 build/check targets were cleaned after inspection.
