# C5 raw store 有限空间回收 — 设计

## Status

PROPOSED / M1后置。D137已确认当前M1不要求physical cleaning；以下为后续候选，不是fork交付前置。M1逻辑删除与满盘拒写沿原owner处理，空间不可提前退款。

## Context

权威为[raw架构](../../../docs/architecture/storage/persistent-raw-store.md)、
[raw格式](../../../docs/interfaces/storage-formats/raw-store-v1.1.md)及[D75容量](../../../docs/architecture/storage/capacity-accounting.md)。
raw不解析上层Merkle子引用；上层未释放的direct claim即保留要求。Release成功不等于物理退款。

## Proposed Decisions

1. 原raw owner执行维护。候选选择与空间重排是私有机制，不接受caller指定offset/free bool，
   不另设owner持有磁盘索引或完整反向引用表。索引派生缓存可丢弃，不能成为释放authority。
2. 先证明所有domain均不再持有目标object claim，再在COW Object index中删除对应项并提交新anchor。
   删除业务Ref或释放一个domain claim不证明全局对象可删除。旧anchor/base/reader仍保护原record。
3. victim segment仍有live record时先复制并验证内容，以新Object/metadata roots保持相同内容身份和
   授权事实；成功flush与anchor提交前旧位置继续有效。未知写效果沿原raw协议fail-stop/恢复，
   不能在运行期盲目重新搬一份并退款。
4. 新root已经发布不意味着旧segment立即可用。只有current/base/in-flight transaction和reader
   都不再引用旧offset，才以独立reclaim transaction发布Free及新复用代际；generation防ABA。
   维护progress须可从已认证roots/journal恢复，未提交复制最多留下可识别孤立bytes。
5. 后续回收候选先采用有限维护窗口：收紧新mutation admission、settle已有事务、保留或等待reader结束，
   每轮页/CPU/IO有限，整体受几何和profile预算约束。是否与普通读写并行须另外证明，不能顺带开放。
6. 维护空间来自真实保留额度，足以容纳最坏live搬迁、COW索引、事务和anchor。不能以即将释放的
   空间支付其尚未完成的释放；无可回收对象或预算不足返回结构化结果。
7. logical claim charge只随原claim事务改变；physical charged只随真实reclaim改变。阶段性统计
   同时反映未回收旧页，禁止提前退款。上层不因周期性trim获得其他domain明细。

## Interface / Format Gate

核定既有CleanSegment/ReclaimSegment的可执行状态转换、Object removal、claim全集证明、
reader pin/epoch、maintenance admission、进度恢复、reserve算法与错误/重放矩阵。格式若不足须按
D129硬切，不借reserved字段默默启用。不存在精确规格前不分派生产实现。

当前规格与 shared core 有一处必须在 1.2 解决的格式门：系统事务的 Receipt root
必须与 base root 逐字相同（`raw-store-v1.1` §8；
`raw_store_receipt_relation_initially_closed`）。因此，若选中 segment 含当前 Receipt
tree 的页，现有 `CleanSegment` 不能把这些页搬到新 offset，同时通过 mount 的
Receipt/transaction 关系门。只挑不含 Receipt 页的 victim 不能证明有限空间最终可回收。
现已确认 v1.1 的 operation/closure 不能表达此迁移；1.2 选择按 D129 设计下一 major
`raw-store-v2.1`，不把新语义塞进 v1.1 reserved 字段或静默放宽 v1.1 mount。下一代仍由
原 owner 使用 `CleanSegment` 完成 live 页搬迁，不另增“Receipt 搬迁”operation：仅该
maintenance operation 可在不产生业务 receipt 的条件下改变 Receipt root，前提是从
authenticated base/current root 完整遍历后，按 canonical key 顺序逐项证明 Receipt
key/value 字节完全相同、两棵树分别满足各自 anchor generation 上界，并将所有新页纳入
同代 write-set、Allocation/physical ledger 与 anchor closure。页 offset/tree digest 可以
改变，任一 entry 新增、删除或改值都拒绝。旧 Receipt 页在 base/reader pin 解除前仍受保护。
`ReclaimSegment` 和其它非业务系统事务继续要求 Receipt root 精确不变；业务事务仍按原
operation-matched receipt 关系证明，不得借 `CleanSegment` 制造 terminal。

这是**格式方向裁决**，不是已发布的 v2.1 格式或 1.2 完成：下一步必须把上述逻辑等价
证明与 page/transaction/anchor 版本、writer 状态机、failure/replay、reserve 和 reader pin
合成唯一完整规格，再同代修改 shared parser、mount 与 runtime。当前 v1.1 生产路径继续
严格拒绝不同的 system Receipt roots。
这个问题只属于本后置回收 change，不修改当前 M1 的 raw producer/consumer 或
`ObjectRelease` 语义。

## Validation

已无claim对象与仍跨domain共享对象并存；current/base引用同页；reader跨维护存活；
全活victim/全死victim/满盘/无reserve；每个Write/Flush/anchor/reclaim点故障；旧generation
读者不能访问复用页。重复“写入→snapshot/修改→删除最后保留→回收→重启”并核对实际可再分配页。
回收只移除已无owner持有的内容，不能把保留政策当作垃圾识别算法。
