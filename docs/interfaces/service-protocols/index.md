# 服务协议

> 状态：**规格索引**。已定稿的协议在本目录独立固定编码；未列出的接口仍不得从POC或服务私有常量
> 推导默认wire。
> - 目标：每个 `InterfaceId/InterfaceRevision/OperationId` 的 schema（request/reply、attachment、inline 上限、错误集、幂等要求）以独立规格存在；调用语义（Invoke/Send/Stream）见 [`architecture/kernel/ipc.md`](../../architecture/kernel/ipc.md) §2.16.5。
> - 当前 POC 的 `vfs_protocol` 使用命令号、路径文本和调用者共享块的 HPA/offset/length；`blk_protocol` 使用命令号、`disk_id`、LBA 和调用者共享块位置。两者都仍依赖旧 Message/PID/裸地址模型，只是迁移事实，不产生目标协议权威。正式规格必须改为 typed File/Directory/Volume/Buffer handles、内核盖章 CallContext、明确 attachment、deadline、错误和幂等语义。
> - 剩余定量默认值待定 → [`architecture/index.md`](../../architecture/index.md) §5 未决问题 8/11/12。

## 已定稿

- [`RandomInterface v1.1`](random-interface-v1.1.md)：SYSTEM Entropy Service的状态查询、
  non-idempotent RandomFill、HMAC_DRBG/health/reseed定量profile、Buffer custody、quota和VERIFY隔离。

需建立的身份规格：IdentityInterface、CredentialInterface、SecretBuffer、
AuthenticatedSession、WorkspaceAdmission/WorkspaceCreate permit 与 prepared receipt 的
wire schema 归属本目录；语义权威为
[`architecture/system-services/identity-and-credentials.md`](../../architecture/system-services/identity-and-credentials.md)
§2.25。实现前还必须固定 password verifier、限速和session lifetime（架构未决问题15）；entropy
source health已经由RandomInterface规格收口。其余值不得由服务私有常量形成事实ABI。
