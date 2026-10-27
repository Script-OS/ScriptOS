# ScriptOS Native kernel ABI v34.0

Native revision 34 硬切；未改条款继承 [v33.0](native-abi-v33.0.md)。ProcessSelf v5、AuditStream v2 和原 pairing page v3 不保留兼容路径。

## 首次启动 checkpoint

ProcessSelf interface revision **6**、operation-set `0x534f535052430006` 新增以下 Blocking、无附件、无 descriptor 操作，均使用当前 ClockEpoch 的有限 absolute deadline。

| 操作 | inline | 成功 payload | 授权 |
|---|---|---|---|
| BootCheckpoint=11 | 当前必需服务 Ready：0 或 1 | 固定 cut（未请求为0）、当前 ack cursor、当前 Ready | exact live BootRoot Assembler 的 ProcessSelf、原 DescribeBootContext right |
| ObserveInteractiveGate=12 | 无 | SYSTEM cut、NORMAL cut、当前 channel generation | 当前 ProcessSelf、显式 ObserveNormalWorkspace right |

Assembler 只在原 Namespace `ReportNodeReady` 的 ReplyCommit 成功终结之后、原 owner 观察到所有必需目标 Ready 时发布1。SYSTEM 还须完成原 LastUsable 提交；NORMAL 使用 machine-approved support Source 的原 StartedLoaderNode。首次1固定原 InvocationArena 当前 `next_event_sequence - 1`；重复1或后续维护调用不推进 cut。发布0撤回当前服务可用事实，保留原 cut。默认 ProcessSelf grants 不扩大。

AuditStream interface revision **3**、operation-set `0x534f534155440003` 保持 Drain1、ReadProgress2、SealPrefix3、AcknowledgePrefix4，增加 ReadBootCheckpoint5。其 wire 与 ReadProgress 相同：Blocking、inline1=exact BootGenerationId、无 deadline/descriptor/附件，使用原 Drain right；成功 payload 为固定 cut（未请求为0）、当前 ack cursor、当前服务 Ready。只有原 Audit owner 可读。`BootCheckpointObservation` 是唯一结果 codec。

同一 durable Audit consumer 在原闭合前缀已覆盖请求 cut 时，允许短批；大 cut 仍分成原有限批次。每批仍经过原 Raw Object/Head 持久提交，再 exact Ack。早期 Pending 或未 Drain Terminal 仍阻止 seal。维护后缀不移动首次业务 cut，未知持久效果沿原停止/恢复语义。

## 当前两侧交互门

原 protected pairing page revision **4** 在原 KernelInstance 身份范围内携带本侧固定 cut 和当前 ack cursor。HS 只从受保护、已准入的原 kernel handoff 接受这些观察，使用原配对与失效/清理 owner；未增加导出、请求队列或 receipt handle。无当前服务 Ready 时撤回该观察。

ObserveInteractiveGate 重验当前 ProcessSelf grant、原 StartFact/layout、Active generation 和 live exact SYSTEM/NORMAL pair；两侧均有非零 cut 且各自当前 ack cursor >= cut 才成功。SYSTEM 还须有当前真实 Raw provider publication。缺任一侧、持久化未完成或原配对不可用返回 WouldBlock，旧代标量或普通 RPC payload 不能开门。`InteractiveGateObservation` 只携带无权限事实。

Terminal 先提交原服务 Ready、等待该调用终结，再单独查询此门；成功后才显示登录提示并收集认证输入，空闲时继续复核门。它不等待包含自身 Pending 触发调用的 cut，不授予新的 admission。两侧首次启动 Guest、关机业务 cut、A3 持续压力及 A5 TerminationFact 持久交接仍须独立验收。
