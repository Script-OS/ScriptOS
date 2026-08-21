# 空间可见性与配额（原 §2.13.4）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

### 2.13.4 空间可见性与配额

workspace 存储默认 thin-provisioned，不为每个 workspace 创建磁盘分区或固定文件系统容量。HiveBase 维护逻辑 quota/reservation 和实际 block/object allocation；grow/shrink 改变账本额度，不执行传统 filesystem resize。

在未额外限制硬件信息时，workspace 可以感知脱敏后的整盘总量，但只能看到：

- `system`：HiveBase、boot generations、Package Store、全局不可变对象池、metadata/恢复预留等系统占用的聚合值；
- `others`：其他 workspace 的聚合占用，不展示名称、数量、用户或对象细节；
- `own`：当前 workspace 的 data/safe/staging/snapshot 等详细逻辑量与实际分配量，并可继续按 UserId、`@workspace` 和 PackageId 展开。

`statfs` 返回当前 grant、workspace quota、系统 reserve、已承诺 reservation 和物理余量共同约束下的“实际可再分配量”，不能直接把裸盘 free blocks 报给应用。不可变包对象物理上计入 system pool，同时向 workspace 展示其 reference/logical size；共享或 grant 不转移对象计费所有权。可选 user/package 子预算从 workspace quota 派生，仍不形成分区。

