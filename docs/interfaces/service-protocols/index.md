# 服务协议

> 状态：**规格归属页，定量规格尚未建立**。本页只指向已有语义，不产生任何编码默认值。
> - 目标：每个 `InterfaceId/InterfaceRevision/OperationId` 的 schema（request/reply、attachment、inline 上限、错误集、幂等要求）以独立规格存在；调用语义（Invoke/Send/Stream）见 [`architecture/kernel/ipc.md`](../../architecture/kernel/ipc.md) §2.16.5。
> - 历史：vfs/blk 路径 IPC 协议定义见已归档的 `../../archive/fs-arch-2026-08-19.md`（API/Interface Changes 节）与 `crates/sos-services/src/lib.rs`（`vfs_protocol`/`blk_protocol`）。
> - 剩余定量默认值待定 → [`architecture/index.md`](../../architecture/index.md) §5 未决问题 8/11/12。

