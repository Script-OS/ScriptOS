# ScriptOS Native kernel ABI v12.0

> Versioned normative specification。`KernelABIRevision=12`，所有 ELF requirement、
> descriptor、StartPrepare/Commit 与 trap dispatch 必须 exact 12；不解码旧 major，不协商或回退。
> 本代新增普通目标的 ProcessSelf producer。未改写条款继承
> [v11.1](native-abi-v11.1.md)，其中 Received Envelope v3、FaultEnvelope v2、AuditRecord v2.1
> 的独立格式与身份配对不变；格式继承不允许 ABI 11 executable/descriptor 运行回退。

## 1. StartPermit 的普通 target-self 来源

StartPermit 的 operation 1=StartStageHandles、2=StartCommit；本代分配
`3=StartStageProcessSelf`。它只向同一 ordinary Prepared Process 的不可见初始表生成
ProcessSelf observation，沿原 staging、StartCommit 和 D90 事务发布/取消。不新增持久 self
对象，不提升 StartPrepare 返回的零 rights/零 budget ProcessHandle，也不转交父 ProcessSelf。

请求采用 Blocking，inline_count=0、attachment_count=0、inline words 全零，有有限 request
absolute deadline，descriptor 是已有 Buffer。descriptor 使用当前 ABI 12 的 canonical
InvocationDescriptor，五个 u64 words，无 attachments：
其 flags=0、context_handle=0；DELEGATED/Reply parent 属于 InvokeStart 合同，不能传入本 operation。

| word | 字段 | 精确约束 |
|---|---|---|
| 0 | target_slot | u32，现有初始表容量内、当前 Vacant |
| 1 | rights | 0 或 `PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER=1`；其他位拒绝 |
| 2 | initial grant deadline ticks | 非零、非 u64::MAX，严格晚于 trusted now，不晚于 LaunchAuthority ceiling |
| 3 | initial grant clock epoch | 非零 u32，等于 trusted now/authority epoch |
| 4 | operation budget ceiling | 非零 u64 |

delegation_depth 固定为 0。request deadline 限制本次调用；initial grant deadline 限制发布后的
self 引用，两者独立。合法新初始槽的 choice/ceiling、EntryContract 完整性仍须由原 assembler
从已批准不可变 Assembly 核对；这个 mechanism 不认证 Assembly、machine scoped grant、
User admission、Namespace 或 MM Prepared 来源。

kernel 由 exact StartPermit 取得目标 Prepared Process、lifecycle epoch、issuer、subject、
workspace、assembly/package、LaunchAuthority generation/revocation；普通 User/System 共用
同一检查。BootServiceSet/BootRoot 拒绝。首次成功 staging 与现有转交一样绑定唯一 coordinator
及其 exact local permit observation、pin Move；全部 outstanding draft 的 staged budget 同源计账。
在槽位/预算/授权/时钟校验完成前无 mutation；失败不得改变既有 staging。

## 2. 提交、取消与审计

target-self staging 没有 caller source 或 Move/Delegate reservation，也不调用外部 object
retain/release。其 Process/lifetime 归原 lifecycle/D90 owner。未提交 raw handle 不可解析，不能经
普通 Close/IPC finalization 绕过启动事务。Commit 在首个 publication 前重验 exact 目标 Process、
lifecycle revocation、窄 rights、预算和 deadline，再与 Move/Delegate 一次性转成 Occupied，
之后发布 Process/Thread；不在 Commit 另建 self 对象。

Commit terminal abort、Close-before-commit 或 coordinator D90 必须清除同一 permit 的所有
self staging，原 Move 恢复 exact raw/generation，Delegate reference 按原 hook 归还，staged
budget 只结算一次。self observation 不归还 draft budget；draft/final resource 仍须原 D90
finalize。Commit 后 Close(StartPermit) 仅关闭 coordinator 的观察，不能撤回目标 self grant。
目标死亡沿同一 Process/lifecycle revocation 和 D90 处理。

InitialGrantDigest 保留既有 v1 域、目标 slot 升序和 grant 字段；source/transfer byte 为
`4=生命周期 target-self`、既有 `0=Borrow`、`1=Move`、`2=Delegate`、`3=DelegateExact`。
普通 initial transfer 仍只接受 Move/Delegate；保留枚举编码不开放 Borrow/DelegateExact。
Boot typed producer 沿既有 Move byte；它不是这个普通 target-self source。
此 byte 只记录本次 kernel 生成来源，不是授权或从磁盘重建 capability 的入口。
