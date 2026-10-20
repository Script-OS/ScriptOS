# 服务协议

> 状态：**规格索引**。已定稿的协议在本目录独立固定编码；未列出的接口仍不得从POC或服务私有常量
> 推导默认wire。
> - 目标：每个 `InterfaceId/InterfaceRevision/OperationId` 的 schema（request/reply、attachment、inline 上限、错误集、幂等要求）以独立规格存在；调用语义（Invoke/Send/Stream）见 [`architecture/kernel/ipc.md`](../../architecture/kernel/ipc.md) §2.16.5。
> - 当前目标主线候选为 [Namespace Interface v1.1](namespace-v1.1.md)：只固定首个 SYSTEM ordinary Native consumer 的 exact-view immutable Read 与两个 metadata intrinsic；实现/运行仍待验证。POC `vfs_protocol` 使用命令号、路径文本和调用者共享块的 HPA/offset/length；`blk_protocol` 使用命令号、`disk_id`、LBA 和调用者共享块位置。两者都仍依赖旧 Message/PID/裸地址模型，只是迁移事实，不产生目标协议权威。正式规格必须改为 typed File/Directory/Volume/Buffer handles、内核盖章 CallContext、明确 attachment、deadline、错误和幂等语义。
> - 剩余定量默认值待定 → [`architecture/index.md`](../../architecture/index.md) §5 未决问题 8/11/12。

## 当前规范候选

- [`Namespace Interface v1.1`](namespace-v1.1.md)：Native25 首 profile 的 Read/metadata wire、双 Borrow typed bridge、480-byte path 与 status/result custody；**实现候选/待验证**。
- [`Process Manager interface v3.0`](process-manager-v3.0.md)：PM 32项 RAM DeathJournal 的完整记录、Kernel exact ACK 后，由 Assembler 经 RawStore durable consume、PM Fetch/Confirm、typed Close 与行复用；**正常首 ordinary 有限实现与 Guest 验收已交付**，见[实施证据](../../../openspec/changes/c5-native-application-launch/evidence/20261020-ordinary-completion-consume.md)；task174 真实 profile 日志满/完整 Unhealthy 尾与 M1 仍开放。KernelABIRevision 仍为25。

## 已定稿

- [C4 SystemMemory v6 ordinary Prepared](../kernel-abi/native-abi-v20.0.md#prepared-与-backing-owner)：原 MM Endpoint operation14/15/16、完整232B Header/七 phase；Finalize 成功按序 Move 唯一 AS 与 metadata Snapshot。Guest、target mapping/Prepared/Process 联合门仍按原 OpenSpec 验收。

- [`Audit immutable batch/Head v1.0`](audit-checkpoint-v1.0.md)：SYSTEM Audit 192字节批次头、64KiB/99条记录上限、原Raw持久提交与exact ack/冷恢复；native/guest/持续预算仍按A2/A3验收，NORMAL通道归B3。

- [`ByteSource / ByteSink I/O wire v1.0`](byte-stream-v1.0.md)：Native ABI v11 的
  nonblocking Read/Write 请求、typed 结果与 WaitCore sequence 传递；当前只固定
  shared codec，匿名通道的受权创建和 production/guest 消费仍在原 C1 项目中。

- [`Identity recovery interface v1`](identity-recovery-v1.0.md)：C4只读DescribeRecovery与
  ResolveCreation，原Head/完整历史resolver、104..880-byte响应及当前来源边界；assembler
  客户端已按独立expected_store重绑DescribeRecovery，不调用ResolveCreation。assembler
  五槽Entry与离线producer已固定Identity client槽；调用本接口仍待machine expected交付。用户写入/认证接口仍待后续协议。

- [`Package catalog 与不可变输入接口 v3`](package-catalog-v3.0.md)：原两页窗口的五项范围读取及完整对象 Source acquisition，
  独立 CatalogBinding/publication、完整 record/content/provenance 与 current-trust 原 owner 验证；
  query 字节/调用/deadline 门固定。Native memory lifecycle、完整 composition 和 M1 仍开放。
  [v1](package-catalog-v1.0.md) 与 [v2](package-catalog-v2.0.md) 保留历史协议；ordinary AS/Start 与真实死亡/Guest 联合门仍开放。

- [`RandomInterface v1.1`](random-interface-v1.1.md)：SYSTEM Entropy Service的状态查询、
  non-idempotent RandomFill、HMAC_DRBG/health/reseed定量profile、Buffer custody、quota和VERIFY隔离。

- [`Credential security profile v1`](credential-security-v1.0.md)：临时§145固定Argon2id参数、
  UTF-8输入边界、失败退避/上界、秘密资源及会话时长；CredentialRecord codec已实现，实际
  KDF、Attempt journal、全局尝试门与session/SecretBuffer运行路径尚未接线。

需建立的身份规格：IdentityInterface、CredentialInterface、SecretBuffer、
AuthenticatedSession、WorkspaceAdmission/WorkspaceCreate permit 与 prepared receipt 的
wire schema 归属本目录；语义权威为
[`architecture/system-services/identity-and-credentials.md`](../../architecture/system-services/identity-and-credentials.md)
§2.25。password verifier、限速和session lifetime的定量profile已由上述安全规格固定；
持久journal与完整IPC/SecretBuffer合同仍属架构问题15和5.1。entropy source health已由
RandomInterface规格收口，其余值不得由服务私有常量形成事实ABI。
