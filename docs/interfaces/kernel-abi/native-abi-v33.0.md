# ScriptOS Native kernel ABI v33.0

Native revision 33 硬切，未改条款继承 [v32.0](native-abi-v32.0.md)。旧 NarrowSystem wire 不保留兼容路径。

## SYSTEM issuer held lifetime

LaunchAuthority op2 `NarrowSystem` 的 80-byte descriptor 保持原六个 u64。word2/word3 仅当两者同时为零时表示 `InheritIssuerDeadline`；Kernel 从调用者持有的真实 SYSTEM issuer 读取 absolute deadline，并在同一次窄化操作中用该 deadline 创建 child。半零组合无效。非零期限仍必须属于同一 ClockEpoch、尚未到期且不超过实际 issuer deadline。

成功 payload 为 `[child LaunchAuthority, effective_deadline_ticks, effective_clock_epoch]`。零哨兵返回 issuer 的实际 absolute deadline；显式非零期限返回经 Kernel 验证的 child deadline。Assembler 的短 RPC deadline只约束 SnapshotControlBuffer 与 Narrow 调用，不作为 child authority 生命周期。

M1 SYSTEM 与 NORMAL Source 的 initial-grant `max_lease_ticks` 是相对 duration，必须精确等于 `shared::system_boot::CREDENTIAL_BULK_DEADLINE_WINDOW_TICKS`。这个 source contract 不生成 absolute expiry；实际 SYSTEM child 仍受 provider seed 在 Kernel 中保存的 issuer deadline 约束。User Move 继续受真实 provider UserScope expiry 限制。

## 普通 User Action

Namespace interface revision2、operation-set `0x534f534e53500002` 增加 Lookup10、Launch11、Observe12、Stop13。Lookup需要原READ权限；后三者需要显式USER_ACTION（bit6），不扩大默认Namespace权限。

Launch沿原Namespace Borrow携带只读target/argv Buffer，以及Move的stdin、stdout、stderr和cwd Directory引用。未知Launch回复只用同一真实Namespace和caller Process/generation查询原request key，不重复启动。Observe返回原operation/epoch及已确认的只读CompletionRecord；本轮没有向Shell转移原来固定在Assembler的Process coordinator。

PM的Terminal、Shell和File Actions初始附件由各自Entry与CoreInitialPlan共同选择，分别使用既有dispatch-key字段的10、18、19。RPC期限与initial grants的存活期限分别校验，均不得超过实际持有权限。
