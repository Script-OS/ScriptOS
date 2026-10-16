# Tasks: VFS与环境持久化

> 当前ActiveBatch仍是C5-FIRST-USER-ACTIVATION。E1纯codec前置可独立推进；下方E1父项未完成，其他后置项仍按[implementation-plan.md](implementation-plan.md)前置门执行。设计清单及host codec不能代表typed VFS/Env、真实consumer、guest或M1完成，不得据此归档。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐4个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. E1 — CoW格式与typed VFS/Env codec

- [x] 2.1 固定唯一[vfs-revision-v1.0](../../../docs/interfaces/storage-formats/vfs-revision-v1.0.md)节点/Head线格式，交付`shared::vfs_revision`无分配decoder及先预检encode，host正反例见[evidence](evidence.md)。这是E1格式前置子切片。
- [ ] 2.2 实现并验证真实B+树split、path-copy、range/closure、稀疏/truncate及读深度；按实际raw operation测路径最坏写放大、保留和失败边界。
- [ ] 2.3 固定并实现typed VFS/Env wire，接真实consumer及持久Head/恢复；完成E1验收后再向E2/E3/H交接。
