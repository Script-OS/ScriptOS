# C5 受权关机与持久关闭 — 设计

## Status

[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)已确认M1最小关机保证。D139固定停止依赖与异步触发/数据关闭边界，I1/I2产出wire和实现，生产实现未开。

## Context

权威：[关机正文](../../../docs/architecture/lifecycle/shutdown-and-reboot.md)、[raw store](../../../docs/architecture/storage/persistent-raw-store.md)、[D136](../../../docs/decisions/D136-bounded-asynchronous-audit.md)。D135默认加载器协调服务停止，原owner/D90完成回收，HiveBase保有全机关闭权。

## Decisions

1. 受权关机先由HiveBase提交原ShutdownOperation，关闭新业务准入。实际provider在各自入口消费关闭事实；已提交操作有界收尾，尚未提交的按原合同取消。
2. 默认加载器/assembler协调普通服务退出，PM与各owner完成D90。保留必要的完成、清理、flush和审计交付资源，不新增通用事务或supervisor。
3. 必要数据与选定业务审计批次完成持久化，再关闭raw/block，最后由HiveBase停止执行并poweroff/reboot。存储和基础资源须存活到依赖它们的收尾完成，不能机械逆转启动StartAfter。
4. 盘上Clean仅证明对应session的数据关闭条件已经持久满足；最后审计维护与退出尾部允许易失，不保证reset前每一步健康，也不要求额外持久reset witness。
5. 关闭未完成、flush失败或必要receipt缺失时不写成成功。若关闭已持久后才故障，原Closed仍只证明此前的数据关闭；运行期观察到的forced/故障按Unclean处理，下次照常核查存储并做必要恢复。不要求已失效存储补写末尾失败记录。
6. 有界超时后沿原forced路径收束，未确认资源不能交给仍在运行的实例复用。HiveBase保有唯一SRST权限；ResetCommit后不再调度guest，SBI返回则halt。应用可利用停止通知保存状态，但不保证未提交RAM内容全部持久。

## Interface Gate

复用原Power/CloseEpoch/BootSession与raw receipt，固定单normal workspace和SYSTEM依赖的最小通知、停止次序、审计批次选择及超时出口。必要授权、持久结果和资源回收依原owner，不增加全局事务或最后一瞬间见证。

## Validation

正常poweroff/reboot与同盘恢复；必要保存失败/超时/receipt缺失不得假报持久关闭；Closed前后断电分别依据实际持久事实恢复；最终退出审计可失；guest不能直接SRST，未确认资源不提前复用。关键并发覆盖关闭与已有提交的竞争，不以穷举所有故障组合或完整自愈作为M1前置。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出I1, I2, I3的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
