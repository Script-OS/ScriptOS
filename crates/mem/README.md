# mem — ScriptOS Native runtime heap migration core

本 crate 是 `MEM-HEAP-1` 的迁移实现，不是 [microsoft/mimalloc](https://github.com/microsoft/mimalloc)
的移植，也不是 ScriptOS 的 SYSTEM MM、页表或物理帧分配器。长期权威契约见
[`memory-service.md` §2.19.4](../../docs/architecture/system-services/memory-service.md)，实施状态与
验收门见 [`plan.md` 的 MEM-HEAP-1](../../openspec/changes/poc-to-target-cutover/plan.md)。本文件只描述当前代码，不能
覆盖权威架构。

## 当前实现

当前 `Heap` 包装 caller-owned arena，不向 OS 请求映射或 commitment：

- 13 个 size class，payload 为 16..=1024 bytes；更大对象走 large first-fit list；
- 每个 class 一条全 heap free list，不是 page-local free-list sharding；
- block 前有 16-byte in-band header，用户指针 16-byte aligned；
- arena 足够大时以 64KiB page 从低端服务小对象，large object 从高端分配；
- 一个 64KiB page 可以混合多个 class；空 page 只在本 arena 内复用；
- large free 支持相邻合并，但 first-fit 不切分过大的 free block；
- single-hart、`&mut Heap` 串行访问；没有 TLS/per-Thread frontend、remote free 或 CAS；
- 没有 MM reserve/commit/decommit、resident 回收、workspace quota 或 D90 接线。

这只是替换早期 fixed bump buffer 的原型。代码中的 `PAGE=64KiB`、class table、header 和
caller arena 都不是 ABI，也不构成长期 allocator backing 模型。

## 当前安全边界

arena 在 `Heap` 生命周期内必须由调用方独占。`MAGIC_LIVE/MAGIC_FREE` 只能发现部分
immediate double free，不能防止 stale pointer 在同一地址被重新分配后的 ABA，也不能替代
allocation bitmap、generation/cookie、free-list encoding 或硬件 memory tagging。

当前 `dealloc` 在验证指针属于 arena 以前会定位并读取 in-band header；因此“foreign pointer
是 no-op”不是可依赖的安全保证。`MEM-HEAP-1 H1` 必须先实现 range-first validation 和对抗测试，
再把接口用于不受信任输入可能影响的路径。

## 迁移目标

目标仍在本 crate 内演进为 class-exclusive `AllocationPage`：每页具有 allocation、local
deferred-free、atomic remote-free 三条 list，以及 out-of-band descriptor、bitmap、
`ThreadId + OwnerEpoch`。进程 runtime 只管理 block；SYSTEM MM 管理
`MemoryObject + MappingRecord`、commitment 与 resident；kernel 管理 PTE/TLB/attachment；
HiveBase 管理 2MiB physical extent。

不得为 allocator 新增公共 `HeapHandle`。slow path 经已有 MM Endpoint capability，引用
`MemoryObjectId + ObjectGeneration + MappingId + MappingEpoch`，并使用不依赖本 heap 的
fixed-size control storage，避免 OOM/fault 时递归分配。
WASM linear memory、DMA/shared buffer、kernel typed generational arena 与
`BootRootMaterializer` fixed-capacity journal 不使用本 allocator。

## 当前消费者

- `sos-services::bump::BumpAllocator` 以静态 `.bss` arena 包装本 heap，供 store/vfs 原型使用；
- ramfs 的固定容量内容区使用独立小 arena，ENOSPC 语义仍由 ramfs 自己定义。

消费者数量、arena 容量与历史 MEM 编号不是架构承诺。接入动态 backing 前，任何新增消费者
都必须明确其 OOM、生命周期和固定容量上限，不能把扩大 `.bss` 当作内存管理完成。
