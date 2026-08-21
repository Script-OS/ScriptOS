# mem — ScriptOS size-class heap

Crate-local architecture for Task MEM. Global status lives in `docs/roadmap/plan.md`.

## Constraint

This is **not** a port of [microsoft/mimalloc](https://github.com/microsoft/mimalloc).
mimalloc is ~15k LOC, thread-local, page-sharded, and assumes `mmap`. ScriptOS is
`no_std`, single-hart, and has no anonymous mapping. We take three ideas and stop:

1. **Size classes** instead of a single first-fit list (cuts internal fragmentation
   for the small objects that replace hardcoded buffers).
2. **Per-class free lists** (O(1) reuse; no walk on the hot path).
3. **Header in front of the user pointer** (8 bytes: size + class + magic).

Not in this crate: thread-local shards, `mmap`/`sbrk` backing, multi-hart.
MEM-8 takes 64 KiB pages (small arenas stay one page).

## Boundary

- **Input**: caller-owned arena (`*mut u8` + length). The crate never asks the
  OS for memory.
- **Output**: 8-aligned user pointers inside that arena, or `None` on OOM /
  oversize.
- **Does not**: manage HPA 2 MiB regions (that is `hivebase::alloc`), map pages,
  or replace the MM service block pool.

Workspace grow/quota/shrink (syscall 12 op 7/8/9) are *consumers* of the MEM
line but live in hivebase: they resize the guest HPA region, not this heap.

## Invariants

- `no_std`, zero dependencies, no `alloc` crate.
- Header magic `LIVE`/`FREE` makes double-free a no-op, not a panic.
- Size 0 → `None`. Classes cover 16..=1024; larger objects bump + first-fit
  large list. MEM-7 coalesces address-adjacent large frees (size-class
  lists stay per-class).
- Exclusive owner of the arena for the `Heap` lifetime (caller contract).
- FS-RAM：`crates/fs` ramfs 的 8KiB 内容区也走本堆（不并进服务 1MiB 堆）。
- Header is 16 bytes (MEM-2): user pointers are 16-aligned so `GlobalAlloc`
  in `sos-services::bump` can recycle Vec/String without a second pad layer.

## Consumers

- **MEM-1**: library + host tests only.
- **MEM-2/3/9**: `sos-services::bump::BumpAllocator` wraps this heap over a
  **1 MiB + 64 KiB** `.bss` arena (store + vfs `#[global_allocator]`；MEM-3
  撤销 N3 的 1.75 MiB 泄漏扩容；MEM-9/10 为 `/bin` 物化各 +1 页)。
- **MEM-4**: tmpfs 文件内容走独立 8 KiB `Heap`（ENOSPC 契约仍 8KiB，
  不并进 1MiB 通用堆）。
- **MEM-7**: 大对象相邻 free 合并；hivebase HPA 记录同样合并。
- **MEM-8**: 64KiB 页。arena < 64KiB 单页共 bump；≥128KiB class 从低、large 从高。空页回收给别的 class。
