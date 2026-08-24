# 空间可见性与配额（原 §2.13.4）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.13.4 空间可见性与配额

workspace 存储默认 thin-provisioned，不为每个 workspace 创建磁盘分区或固定文件系统容量。HiveBase 维护逻辑 quota/reservation 和实际 block/object allocation；grow/shrink 改变账本额度，不执行传统 filesystem resize。

这里必须把**设备物理容量事实**和**workspace 容量授予**分开。前者由 D121/DEV-1
要求在 M1 完成：block driver 从当前设备 config 读取完整 capacity/logical block size，
block service 覆盖全部合法 LBA，storage ledger 得到绑定 device/resource revision 的可信
physical capacity。后者是策略事务：用户选择扩大某 workspace 的 quota/grant 后，账本
才允许它承诺更多空间。识别到更大的 QEMU backing image 不自动改变任何 workspace
grant，也不触发 filesystem resize。

在未额外限制硬件信息时，workspace 可以感知脱敏后的整盘总量，但只能看到：

- `system`：HiveBase、boot generations、Package Store、全局不可变对象池、metadata/恢复预留等系统占用的聚合值；
- `others`：其他 workspace 的聚合占用，不展示名称、数量、用户或对象细节；
- `own`：当前 workspace 的 data/safe/staging/snapshot 等详细逻辑量与实际分配量，并可继续按 UserId、`@workspace` 和 PackageId 展开。

`statfs` 返回当前 grant、workspace quota、系统 reserve、已承诺 reservation 和物理余量共同约束下的“实际可再分配量”，不能直接把裸盘 free blocks 报给应用。不可变包对象物理上计入 system pool，同时向 workspace 展示其 reference/logical size；共享或 grant 不转移对象计费所有权。可选 user/package 子预算从 workspace quota 派生，仍不形成分区。

M1 只要求容量事实可信、当前 grant 可见、system/others/own 统计正确；“发现新增物理余量
后向用户提供 workspace 扩容选择”及其授权、持久提交、失败恢复和审计属于后续任务，
不能反向成为 M1 block 容量识别的前置条件。
