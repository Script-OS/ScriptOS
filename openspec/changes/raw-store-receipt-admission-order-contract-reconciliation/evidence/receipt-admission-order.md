# Receipt admission 顺序证据

本 change 调和的是 admission 自身读取 Receipt metadata 与 Fresh 分类后读取业务树之间的边界。

- 架构 §5.2 将 shared Receipt verifier 的 current-root 分类放在 business-tree 读取之前：Replay 只经 canonical validator 返回原 terminal，Stale 不写盘，Fresh 才沿 current Ref tree 查 exact internal claim。§6 据此禁止分类完成前的 caller payload Buffer 读取、business-tree 消费、COW authoring/分配和持久 Write/Flush；分类所需的 authenticated Receipt metadata Read 是准入本身的输入。[架构 §5.2/§6](../../../../docs/architecture/storage/persistent-raw-store.md)
- 正式 `walk_mutation_admission` 从 mounted owner 调用 `begin_mutation_admission`，逐个消费 verifier 的 `next_request()`，并以 `read_runtime_page_core(geometry, read_buffer, page.offset(), deadline)` 读取 exact Receipt path 页面；读取结果在下一次 block 调用之前交给 verifier 消费。[Runtime admission](../../../../crates/system-services/src/bin/raw-store.rs)
- ObjectRelease 与 RefCAS 的调用者先完成该 walk，再分支处理 Replay/Stale/Fresh。Replay 调用 operation-specific typed replay helper 后返回；仅 Fresh 分支调用对应 business claim walker。[Runtime branches](../../../../crates/system-services/src/bin/raw-store.rs)
- 原审计 R26 已记录 §6 的“任何 Buffer/block I/O以前”与 §5.2/runtime 必须读取 authenticated Receipt metadata 的措辞冲突，并将修复范围限定为允许必要 metadata Read、保留 business/caller payload/COW/Write 门。[R26 审计](../../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md)
