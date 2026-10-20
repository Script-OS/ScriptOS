# ScriptOS Native kernel ABI v13.0

> Versioned normative specification。`KernelABIRevision=13`，ELF requirement、装配、
> StartPrepare/Commit 和 trap dispatch 必须 exact 13；不解码旧 major，不协商或回退。
> 未改写的 wire 条款继承 [v12.0](native-abi-v12.0.md)。格式继承不允许运行 ABI 12
> executable/descriptor。Received Envelope、FaultEnvelope、AuditRecord 的独立版本不变。

## 1. StartCommit 的确定结果

operation 仍为 `2=StartCommit`。请求仍是 Blocking、零 inline/attachment、descriptor absent，
并携带有限的 request absolute deadline。BootServiceSet 请求只有 PM-local StartPermit；
generation、root index、role、Foundation 分类及依赖图均从 kernel 保留的批准事实取得。

成功传输的 `a0=Success`；三个 payload words 的唯一解释如下：

| a1 | a2 | a3 | 观察 |
| --- | --- | --- | --- |
| `1=Started` | 非零 lifecycle epoch | 非零 StartCommit sequence | 原 StartFact 的启动观察 |
| `2=TargetFailed` | 非零 lifecycle epoch | canonical、非 Success 的 KernelStatus | 已认证的 BootServiceSet 目标 StartFailed |

未知 tag、零 epoch、Started 的零 sequence，以及 TargetFailed 的 Success、未知 status 或
非 canonical 高位均拒绝。旧 `[epoch, sequence, 0]` 不解码。结果是无权威观察，不能作为
StartFact、CompletionRecord、启动授权或退款凭证。

三个 Started encoder（普通 lifecycle、SYSTEM MM、post-MM BootRoot）使用同一布局。
Consumed permit 的 exact retry 返回原 epoch/sequence；它不重新发布目标表、producer、
Started/Ready 位或 Wait readiness。错误 raw handle、wrong type、未知 operation、descriptor、
request deadline 或 PM 自身 grant 在目标事务之前以外层 KernelStatus 拒绝。
Aborted permit 的重复 StartCommit 返回 StalePermit，不重开目标事务。

TargetFailed 只由 post-MM BootServiceSet 联合事务产生：目标没有 Started；原 lifecycle
StartFailed、ledger TerminationFact、unpublished detach 和 fault rollback 必须精确绑定同一
root、Process、epoch、AddressSpace、context、status。仅有错误 status、Unhealthy 或资源不足
不足以编码 TargetFailed。普通 assembler 路由仍按原 lifecycle terminal-abort 错误合同处理。

## 2. PM、依赖和终态观察

PM 只对其已认证 startup roster 中的 WorkspaceSeed TargetFailed 继续消费独立 seed。
Foundation 目标终态、PM 调用错误、非 canonical 回复及未知结果仍进入原 PM failure 路径。
内核使用原 machine-approved blueprint 的 Foundation 分类；不从 PM 请求或角色字符串猜测。

seed 失败保留原诊断与历史 Started/Ready。当前不可用集合由 exact termination 和批准的
依赖图推导；新的 Start/Ready/service effect 不得以失效依赖的历史 Ready 作为可用凭据。
独立 seed 继续按原 DAG admission。Foundation 或 AuditCapacity 失败保留首个全代失败原因。

Wait-terminal 的 blocked Prepared root 必须通过原 typed abandon 达到 StartFailed 后才能
关闭观察；已经 Aborted/Consumed 的 permit 仅释放原观察。Close 成功的 payload 仍全零。
permit 只在目标完成且观察已关闭时推进 generation。观察关闭、目标完成、Wait source
销毁是各自原 owner 的操作，不能互相替代，也不能重复回收或退款。
Foundation 冻结后的 PM terminal route 仅另准 StartPermit 的历史 StartCommit 观察和终态
Close；Prepared permit 不在 Unhealthy 重新启动或 abandonment，剩余目标由原 PM D90
清理。终态观察仍要求 exact PM-local raw、保留的 ledger 身份和原观察所有权。

局部 D90 复用原 selected-process freeze、资源闭包、HS scrub/fence、typed final、Life/ledger
completion 与双 ack。后续整代清理使用 exact retained ledger completion 跳过已完成根；
MM control、registry 和 source 的全代退役仍须原终局条件。

## 3. Assembler BootRoot provisioning

StartupData header revision 仍为 2。`kind=2` 的 assembler provisioning 固定前缀
现为 408 bytes：前 104 bytes 是原 CatalogBinding，后 272 bytes 是 source selection；
后段全零表示 preparation-only，否则只接受 `SOSBSRC1`、version 1、size 272 的完整
canonical record。偏移 376..408 是独立的初始 Blueprint Selection Raw ObjectId；全零表示
无初始选择，非零值仅定位须由 assembler 验证的对象。其后紧接当前 provenance trust preimage。
旧 376-byte 前缀的 assembler 输入拒绝。MM 仍使用原 376-byte 前缀；Package provisioning
与普通 application StartupData 不变。

| selection offset | bytes | 内容 |
| --- | --- | --- |
| 0 | 8 | SOSBSRC1 |
| 8 / 10 | 2 / 2 | version=1 / size=272 |
| 12 | 4 | reserved zero |
| 16 / 24 | 8 / 4 | WorkspaceId / 静态 WorkspaceGeneration |
| 28 | 4 | reserved zero |
| 32 / 40 | 8 / 8 | assembler Raw business domain / exact source length |
| 48 | 16 | 原 EntryContractId |
| 64 | 112 | 原 NativeActionReference，首片仅 SYSTEM realm |
| 176 | 88 | 原 ResourceLimits 的 11 个 u64，按其原字段顺序 |
| 264 | 8 | reserved zero |

source 长度为 8..=256 KiB，ObjectId 使用原 RawStore content digest。
M1 assembler 编译 metadata 硬切为 M1ASM002 / 496 bytes，追加完整 selection；sealed
StartupData、实际编译输入、root context 和批准的 root image bytes digest 必须一致。
ProcessBootContext 的 boot_generation:u64 不等于静态 WorkspaceGeneration:u32。
source-bearing Ready v9 绑定完整 selection；它只证明这个 bootstrap consumer 的有限职责，
不代表 ordinary Assembly、LaunchAuthority、MM Prepared 或普通 application Ready。

源 bytes 必须由原 checked Native deployment 和 Action/load-plan checker 导出，再与独立
machine pre-ELF input 的 workspace/generation/domain/ObjectId/Action/EntryContract/resources
比较。源对象在 assembler 实际 Raw domain 持有 claim 与 direct persistent Ref；ObjectId
和该 Ref 不自动递归保留 Package closure，不改变 bootstrap PreparationHead 的含义。
Raw 原 authenticated origin/domain 门不因物理 store 相同而放宽；NORMAL source 接入仍需 B3。

## 4. 实现证据

本 wire 合同不证明实际 SYSTEM9/NORMAL4 producer、原生 ELF、完整资源核算或双 VM guest
已完成。OpenSpec B1 2.5 的联合实现与运行验收记录是独立证据；仅修改 decoder 或 PM mock
不能关闭该任务。

## 5. 未交付审计记录的临时背压

InvokeStart/Send 的审计累计窗口检查通过，但有限的未交付 capsule 槽均已占用时，
返回 `WouldBlock(10)`。该拒绝在 Invocation、charge reservation、wait source、队列和
附件效果前发生，不分配 EventId、不改变累计窗口，也不发布 `AuditCapacityFailure`。
调用方只能沿同一 deadline 和已有有限重试预算等待；Audit 成功 Drain 可释放 capsule
槽位，Drain 不确认持久提交，也不退款累计窗口。

累计窗口真正耗尽仍返回 `AuditUnavailable(20)`，保持精确容量失败事实及 generation
失败处理；未绑定、失效或不一致的审计准入状态同样不变。普通 Invocation/Send 成功、
Terminal、custody close、Seal/Ack 和 D90 合同不因临时背压改变。
