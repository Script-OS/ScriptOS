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

## 2026-10-09 补充：既有32KiB profile与历史决议

上文第2条及64KiB调优段保留2026-08-25的原始profile选择，当前实现值由提交
`58421b942df05508dbcc9a06553dca54981bf930` 的32KiB调优取代。现行 `mem::PAGE` 为
32KiB，一页对应8个4KiB VS页，一个2MiB extent对应64个AllocationPage；这是allocator
内部profile，不改变4KiB MM操作或原Reserve alignment_log2=16，也不是ABI常量。
既有实现与有限host、producer/资源验收见
[B1证据](../../openspec/changes/c5-normal-workspace-runtime/evidence/20261008-b1-allocation-page-profile.md)，
现行算术见[memory-service §2.19.4](../architecture/system-services/memory-service.md)。
B1不代签实际Installed/physical backing、普通应用容量、guest、并发或完整H3–H6。
历史64KiB测量按原profile保留；后续workload调优仍依本决议的分层和验收边界。

## 理由与取代关系

page-local sharding 把常用分配限制在小工作集并为 remote free 提供有界并发路径；
first-class heap 与 ScriptOS Process/operation lifecycle 的 bulk closure 自然对应；延迟 purge
则只有接入 commitment、resident attachment、TLB 和 HiveBase extent 后才真正释放系统资源。
因此复制一个假设 `mmap`/OS page provider 的 allocator 会制造第二内存权威，而只保留当前
全 heap free list 又无法得到 mimalloc 的局部性、并发和安全收益。

D122 不取代 D13 或 D93–D98 的三层内存权威，而是在其下补齐此前未定义的 Native block
allocator 层。它取代 `crates/mem` 旧 README 中“只借三个思想并停止”、8-byte header 和
single-hart/caller-arena 作为长期边界的描述；这些只可作为当前实现历史，不能约束目标。

## 2026-10-09 补充：有限 helper 的确定终局 Close

本补充将权威手册中历史Package helper的“最多64次单syscall poll”总上限取代为
**64次普通poll，加至多一次已确定终局的原Invocation Close；syscall总上限65**。
每次普通poll仍至多一条syscall。完整合同见
[`memory-service.md` 的终局收束上限](../architecture/system-services/memory-service.md#native-heap-helper-的终局收束上限2026-10-09d122-补充)，
实施与验收归[c5 A3 2.3d.10](../../openspec/changes/c5-durable-audit-delivery/implementation-plan.md#a3-23d10--heap业务预算与已确定终局收束)。

理由是确定reply已经Take成功时，原client仍须Close其Invocation才可交付Completed，
完成或撤销allocator的exact backing change。预算恰好落在Take末端不应阻止这一步有界
收束。额外调用仅由原client持有的Close phase、有效Invocation、已闭descriptor、
matching cached definitive reply与无poison状态准入；不使用diagnostic数字作生产授权。
Pending或未知效果没有资格，Close失败保留原custody并立即返回，不能扩大重试预算。

allocation尾部只从已committed storage分配，不可再prepare/begin Commit；
finish-pending只完成进入时的exact request。原request high water、deadline、mapping、
quota、D90与未知效果quarantine合同保持。本补充定义目标行为，历史64poll验收不追认
为65call验收，也不代表Ready后query容量恢复、真实Native Heap恢复或全局压力已通过。

## 2026-10-09 补充：Own query 的原子 MM 准入

Ready 后 query 的 heap backing 操作沿原 Own 调用计账。原 Reply USE 只作为
InvokeStart 的准入约束，复用 immutable descriptor context 与 IPC prepare/final
commit，不借用 delegation 的预算、origin 或 depth。规范见
[Native ABI v14](../interfaces/kernel-abi/native-abi-v14.0.md)。原 query 取消先提交则
拒绝新 Start，包括临时对象 Drop 的 Decommit；Start先提交则只能有限收束原请求。

有限1.2b保留既有 pending/quarantine/fatal 出口。拒绝本次 Start 不证明同 request
较早的 unknown MM 效果不存在，不能据 Invocation INVALID 回退 backing 或推进更高ID。
即使新 request 从未成功 Start，当前拒绝仍会使 Package走原fatal；这是明确的可用性
缺口，不能宣称取消后服务复用。确定无effect退休/描述符关闭/本地清理与复用由同一
OpenSpec的独立1.2c处理，完整1.2保持开放；容量恢复2.2独立验收。

## 2026-10-10 补充：query 未开始请求的本地退休

1.2c 复用原 Pending 的整个 request Start 历史，任何成功形状或歧义在 handle 解码前
即锁定可能有 effect，跨 Close/重试保留。规范拒绝与前次 INVALID 均不能擦除此历史。
仅 guarded query 的 exact Commit/Decommit、无任何可能 Start 且 owned snapshot Close
成功，才可退休 request 并 abort 原 local prepared change；high_water 不回退，不伪造
provider reply。原 MM 允许更高 ID 的空档。旧 unknown 与 Close 失败继续 quarantine/fatal。

snapshot Close 的错误保存操作来源；即使返回 DeadlineExceeded 也不是 query 到期准入
拒绝。query driver 立即返回且不再试 Close，bootstrap None 的原 bounded retry 不变。

allocation 的64普通poll之外，至多一次已确定终局 Invocation Close或本次未开始请求
的 snapshot Close；两种资格互斥，总上限仍65。仅实际退休后的 cancellation/expiry
可由 Ready query 在 quiescent 点返回 null，epoch/身份/协议失败仍沿原出口。
query Drop 使用原 allocator free，保留已 committed backing供后续 query复用，不发新
Decommit；query外显式维护不变。这不表示 commitment/resident 已返还 MM，完整 Native
Buffer/句柄与后续同 provider 服务仍由 OpenSpec 2.2/2.3 实际验收。
