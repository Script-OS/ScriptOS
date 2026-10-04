# Credential 当前合同与证据分层（2026-10-05）

本项只修正 [security profile](../../../../docs/interfaces/service-protocols/credential-security-v1.0.md)、[CredentialRecord](../../../../docs/interfaces/storage-formats/credential-record-v1.0.md)及[身份架构 §2.25.3](../../../../docs/architecture/system-services/identity-and-credentials.md)的过期当前句。原格式、授权、预算、实现及 C5 apply 均未改变。

## 定量合同

- [`system_boot.rs`](../../../../crates/shared/src/system_boot.rs) 的 `CREDENTIAL_READY_CONTRACT_DOMAIN` 是 `ScriptOS Credential Recovery ReadyContract v2\0`；原 Entry、grant revision 1、五个初始槽和两类 MM 窗口保持。`CREDENTIAL_CALL_DEADLINE_TICKS=100_000_000_000` 已按 §422/§438 仿真缩放，`CREDENTIAL_IDLE_SLEEP_TICKS=1_000_000` 未放大。
- [`credential_runtime.rs::finish`](../../../../crates/system-services/src/credential_runtime.rs) 对原 Invocation 的 terminal/cleanup 传入同一 `CREDENTIAL_CALL_DEADLINE_TICKS`，没有另造业务调用或延长其 deadline。[正式 Entry](../../../../crates/system-services/src/bin/credential.rs) 使用调用窗口，Ready 后用独立 idle sleep。

## 接线与验收层级

- [Credential 审计](../../poc-to-target-cutover/reviews/20261003-credential-recovery.md) C13–C21 核对正式 Entry、raw domain 3 只读操作、两页 MM 窗口和 Credential 专用 Secret/Ordinary 联合门。34 项不同的既有 host tests 覆盖格式、合成非空历史、窗口和终态/擦除；另有一项 formal ELF case 被忽略，不能计为通过。源码接线及 host 测试不等于真实非空 secret guest 或完整 D90 分类回收。
- [原 C4 出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)保留同链新盘、同盘重启、十一根及故障回收的 guest 证据；Credential 消费是无用户空库恢复，没有默认密码、用户或登录权限。该出口也不证明 C5 KDF、attempt/rotation、session、admission 或普通用户应用。
- 完整 Secret 生命周期仍须覆盖可信采集、原 raw provider 的下游 I/O 暂存、实际分类回收和故障路径。本轮没有新增 host、ELF、签名或 QEMU 运行，故仅同步既有证据的当前投影。
