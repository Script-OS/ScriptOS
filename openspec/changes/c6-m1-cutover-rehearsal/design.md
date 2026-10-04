# C6 M1 完整闭包验收与切换排练 — 设计

## Status

PROPOSED；现有权威继续有效。建议在对应架构/规格门关闭前不能作为生产实现授权。

## Context
权威：[closed-world §15](../poc-to-target-cutover/milestones/closed-world-cutover.md)、[testing](../../dev/testing.md)、[M1](../../../docs/roadmap/milestones/m1.md)、[D121](../../../docs/decisions/D121-dtb-resource-adaptation.md)。
入口为C5出口，不要求长期任务VERIFIED，因为旧runtime尚未C7删除。

## Decisions
- 一次验收固定Git SHA、toolchain、所有kernel/root/app ELF、generated profile、manifest/catalog/trust policy、signed raw摘要、QEMU版本/参数、磁盘初态、harness版本。跨输入证据不可拼贴。
- T0为冻结POC可复现对照，若原harness因地址变化不可用须修复外部输入或明确替代断言，不能假称通过；T1机制/T2cross与ELF/T3正常/T4对抗/T6持久重启逐层独立。
- 最小RAM由真实C5完整工件求得，和256MiB/512MiB/1GiB、smp1/2/4、多block capacity构成资源测试。若某点低于已证明最小量，按D121范围明确拒绝并解释，不静默加RAM、改guest常量或删harts。
- 同一build/boot内容适配支持容量，raw正常区几何依既有物理capacity合同生成可复现磁盘载体，不能手改OS容量或用C4资源profile冒充C5。
- 每个资源case核enabled/online/schedulable集合、RAM分类/commitment/reserve守恒、LBA边界。每CPU跑normal实际负载，只有online打印不算调度证明。
- 跑真实enroll/login/apps/env/cwd/symlink/pipeline/更新/snapshot/rollback/fork/exit/shutdown；用原持久盘重启恢复。harness可输入测试口令，但不能注入UserId/session/admission或直接改kernel结果。
- 故障注入只用独立test generation capability或平台harness，覆盖用户/根/transport死亡、copyout/满池/满盘、unknown写结果/每持久点断电和无熵。记录精确观察边界，不把host disk模型当任意sector撕裂证明。
- debt scan输出exact targets和旧断言→新测试映射，每行写owner、替代证据、C7删除范围。已有审计修复各自闭合；文档冲突按现有change同步，历史原始日志不改写。
- C6全绿节点作为C7回退对象；预演整个切换变更的Git回滚，再由clean checkout复现C6。回滚不在release留下feature开关或legacy bridge。

## Validation
证据包含每条命令/exit、failed/ignored原因、原日志和artifact索引；既有已完成证据按适用输入引用而不伪造本轮执行。抽取到新目录/clean checkout实际复验，确保必要输入不只在将清理的target或本机临时路径。

## Implementation handoff

D139固定本change跨组件工程选择，详见[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)。[逐片实施方案](implementation-plan.md)给出J1, J2, J3的前置、模块、提交/失败和验收。Target语义已闭合；wire字节布局/实际profile数值在首个规格/工件切片产出，当前没有运行完成证据。
