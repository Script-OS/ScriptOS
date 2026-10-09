## Context

`capability.rs` 的 terminal unpin 明确允许 observation 继续线性 Move/Close。`route_close_start_permit` 先解析当前 table 的 exact raw，再调用 `close_permit`；只有 lifecycle 侧成功后才机械摘除观察。目标 finalization 的三个 completion commit 都调用 `recycle_permits_of`；Consumed/Aborted 槽不检查外部观察寿命就变为下一代 Vacant/Retired。

因此旧 raw 仍通过本地 HandleTable resolve，但 `locate_permit` 已 stale。协调者 freeze 的 `preflight_coordinator_abort_closure` 和最终关闭的 `preflight_terminal_start_permit_observation` 也重查该旧对象。当前实证仅组合验证 retained source observation 的 Close 与 final-handle terminal preflight；未运行真实协调者自己的后续退出。

## Decisions

1. 启动权在 Commit/Abort 终结后不可恢复；观察释放与目标 Process finalization 是两个提交事件。选择原有界 permit 状态的最小表达，明确两种顺序：先 Close 后 target finalize，以及 target finalize 后 Close。不能把 Process completion ACK 当作观察已释放的证明。
2. observation 仍存在时，必须保留足够的 exact terminal 事实支持 typed Close 和 holder D90；保留需要容量时沿原 arena 背压。禁止新建全局观察索引、无界历史表，或扫全部进程作为回收旁路。若确需新状态字段，说明唯一所有权、容量、预算和释放线性点。
3. 原 draft/staged budget、launch reservation、Thread/AddressSpace 与 observation 各自只释放一次。终态观察可 Move；snapshot/reservation/escrow 中的唯一观察也纳入原闭包。Prepared、BootReserved 和 BootServiceSet 的联合 abort/revocation 仍由原 typed authority 处理。
4. 旧 raw 关闭后按原 HandleTable generation 返回 stale。若 permit arena 可复用，旧观察的清理不得操作新一代 permit/process；不能将任意 stale 一律解释为 terminal success。原 exact completion 和 ACK 重放语义独立保留。

## Validation

将本轮错误现状观察改为修正验收：真实 typed completion 后、ACK 前后都能关闭原观察，表槽恰好释放一次，原 completion 不变。覆盖反向顺序、Consumed/Aborted、最后一次 Move、未交付 reservation/escrow、协调者 freeze/final close、permit/Process slot 再占用、MAX generation 退休和容量背压。

BootRoot 必须保留 canonical generation final-release 和 PM 首先关闭 child observations 的组合回归；普通 production consumer 由 C5 项目单独接线验收。当前 9 项既有 host tests 与 1 项观察不能代签 QEMU、硬件清零、PM DeathJournal 或登录/shell/`/app`/`/deps` 可用。

## 实施结果

`Consumed`/`Aborted` 在原 bounded permit slot 中记录 observation 是否还在，以及 target 是否已 finalization。普通 permit 在 StartPrepare 时拥有一条线性观察；BootRoot 只有 Reserved/Published observation 才标记存活，Unissued 不虚构 holder。typed Close 机械摘除 exact raw 后关闭观察；holder D90 的 final-handle commit 和 BootRoot 专用 Close 走同一释放点。target finalization 只归还原 draft budget 与 launch reservation 一次，若观察仍在则保留 terminal slot；两个事件都完成后才推进 generation 或在 MAX 代退休。

完成后的旧 observation 可 Move/Close 或由 D90 收口；仍持有 exact Consumed observation 时，StartCommit 按当前 ABI14 继承的 v13 合同返回原 StartFact 的 epoch/sequence，不重新发布目标或获得启动权。错误 raw 仍先在 HandleTable 返回原 exact 错误，错误 permit generation 不借 stale 旁路成功。单槽容量在观察未关时背压，关闭后重用下一代；Process slot 先复用也不改变旧 observation 的身份。原[实施证据](evidence/20261005-terminal-observation-fix.md)保留当时 finalized 后返回 StalePermit 的历史实测；该偏离合同的分支由独立 [consumed-permit-finalized-replay](../consumed-permit-finalized-replay/design.md) 修正。
