# Native runtime heap 与 mimalloc 借鉴边界（D122）

> 状态：**已确认**（2026-08-25）。完整规范见
> [`memory-service.md` §2.19.4](../architecture/system-services/memory-service.md)，实施切片见
> [`plan.md` 的 MEM-HEAP-1](../../openspec/changes/poc-to-target-cutover/plan.md)。

## D122：mimalloc 只作为 Native block allocator 的算法输入

ScriptOS 不移植 mimalloc 作为系统内存管理器。mimalloc 的 page-local sharding、每页
allocation/local/remote free list、first-class heap、temporal cadence、延迟 purge 和安全
加固用于重构**每个 Native 进程内部的 runtime heap**；SYSTEM MM、kernel 与 HiveBase
继续分别拥有 MemoryObject/commitment policy、PTE/resident mechanism 和 HPA extent。

裁决如下：

1. runtime heap 的 arena 是 SYSTEM MM anonymous `MemoryObject + MappingRecord` 的 reserved
   range；allocator block 对 kernel/HiveBase 永远不可见。
2. M1 使用 64KiB class-exclusive `AllocationPage` profile；它不是 ABI 常量。每页采用
   allocation/local deferred/atomic remote 三 list、out-of-band descriptor 和
   `ThreadId + OwnerEpoch`，取代当前 mixed-class/global-list/in-band-header 原型。
3. reserve/commit/decommit/release 经已有 MM Endpoint capability，引用 exact
   `MemoryObjectId + ObjectGeneration + MappingId + MappingEpoch`；ID 只作 caller-bound live
   record locator。不新增公共 `HeapHandle` 或 HandleType，也不让 allocator 获得
   GPA/HPA/PTE/page-authority 权限。
4. empty-page purge 是跨层事务：runtime 请求丢弃自己的 exact private anonymous range，
   SYSTEM MM 决策，kernel 闭合 PTE/TLB，resident authority 闭合 attachment，HiveBase 完成
   scrub/revoke/extent 回收。任一步失败都不得部分释放 commitment 或 backing。
5. Process D90 对 heap 做 bulk closure，不逐 block 扫描；Thread 退出由同一 Process 内的
   controller 以 OwnerEpoch 接管，禁止建立全局 abandoned-page authority。
6. range-first validation、metadata 隔离、pointer encoding、cookie、quarantine、guard 和
   cross-security-scope scrub 是正式安全要求；它们不承诺在无硬件 tagging 时消除所有
   stale-pointer ABA。secret 仍使用 `SecretBufferHandle`，不能由 hardened malloc 代替。
7. BootRootMaterializer、kernel typed generational arena、MappingRecord index、WASM linear
   memory、shared buffer 与 DMA memory 明确不使用该 block allocator。

WASM engine 的普通 host-side bookkeeping 可以使用 Native runtime heap；上条排除的是 guest
可见、具有独立 grow/commit 语义的 linear memory，不是要求 WASM runtime 再造一套 malloc。

64KiB page、size-class table、retention、purge delay、large threshold 与 locality policy
必须由 ScriptOS workload 的 fragmentation、tail latency、resident/extent reclaim 和故障注入
结果决定。mimalloc upstream 是参考，不是规范依赖；上游实现与 ScriptOS authority/事务
冲突时，以本系统手册为准。

## 理由与取代关系

page-local sharding 把常用分配限制在小工作集并为 remote free 提供有界并发路径；
first-class heap 与 ScriptOS Process/operation lifecycle 的 bulk closure 自然对应；延迟 purge
则只有接入 commitment、resident attachment、TLB 和 HiveBase extent 后才真正释放系统资源。
因此复制一个假设 `mmap`/OS page provider 的 allocator 会制造第二内存权威，而只保留当前
全 heap free list 又无法得到 mimalloc 的局部性、并发和安全收益。

D122 不取代 D13 或 D93–D98 的三层内存权威，而是在其下补齐此前未定义的 Native block
allocator 层。它取代 `crates/mem` 旧 README 中“只借三个思想并停止”、8-byte header 和
single-hart/caller-arena 作为长期边界的描述；这些只可作为当前实现历史，不能约束目标。
