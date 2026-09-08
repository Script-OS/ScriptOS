# D131 AuditStream Native 6 wire design

> **已完成2.7机制与公开接线。** Native major 6、InitialHandlePlan v4、generation-scoped
> AuditStream、Drain/Wait和七根工件已通过正式门与真实运行；2.8消费者停顿场景及C3整体仍在验证。
> `audit-record-v1.1` 保持独立 codec 版本；完整正式门和真实七根运行结果通过前不标记生产完成。

本文与 [D131](../../../docs/decisions/D131-startup-audit-collection.md)、
[IPC 启动审计正文](../../../docs/architecture/kernel/ipc.md#启动审计收集d131) 和
[audit-record v1.1](../../../docs/interfaces/kernel-abi/audit-record-v1.1.md) 一致。
记录 codec 继续使用固定 656-byte LE 编码；本文件只固定它如何被 typed capability
安全地交付。

2026-09-09验证补充：v52/formal67沿现有实现补齐真实partial-store故障与原请求重试；
32字节写出后cause15由原uaccess恢复，source/Wait保留，同一656-byte record完整重试通过，
随后RawStore Ready及299条Drain继续通过。受控CPU SUM注入、外部harness重试及证据边界见
[临时§71](decision-review-2026-09-08.md#71-audit-drain-的真实-partial-store-fault)。这不代签
C3其它出口、Audit服务自身恢复或durable交接。§72追加非空Terminal下容量拒绝保留source、
真实AuditCapacity首因完整资源收尾，以及当前v52无注入mount/CryptoReady/301条Drain，
完成2.7逐项核对；2.8消费者暂停而其他producer持续运行仍是独立待验证项。

## 1. Native 6 类型和接口常量

Native ABI revision 从 5 hard-cut 到 6。`HandleType::AuditStream = 33`，并在
`HandleType::from_tag` 中成为唯一可解码的 tag 33。21..31、34..63 仍然是 unknown，
不能产生占位对象。该值不能与 boot-plan storage 中的 source kind 混用。

shared ABI 中登记以下固定常量；接口 ID 使用现有 ASCII/domain 约定：

```text
AUDIT_STREAM_INTERFACE_ID          = [0x534f_5341_5544_4954, 0x0000_0000_0000_0001]
AUDIT_STREAM_INTERFACE_REVISION   = 1
AUDIT_STREAM_OPERATION_SET_ID     = 0x534f_5341_5544_0001
AUDIT_STREAM_OPERATION_DRAIN      = OperationId(1)
AUDIT_STREAM_RIGHT_DRAIN          = 1 << 0
AUDIT_STREAM_RIGHT_WAIT           = 1 << 1
AUDIT_STREAM_READABLE             = 1 << 0
AUDIT_STREAM_RECORD_BYTES         = 656
```

`OperationId` 仍是按 target type/interface 解释的 `u32`。`Drain=1` 不进入
`0xffff_ff00..=0xffff_ffff` 的 universal meta operation 区间；不增加 generic
operation extension、provider endpoint 或另一套调用类别。

新增 `HandleType` 后，Native ABI 的 shared decoder、kernel production/formal
dispatcher、ABI witness、签名 profile 和所有带 `kernel_abi_revision` 的 artifact 必须
一起重生。旧v5 reserved-tag结果只留作历史证据，不保留运行期旧decoder；v6测试验证tag33的
wire形状，并由typed机制测试验证完整object/generation/grant授权。

## 2. `cap_invoke` Drain

`Drain` 是 kernel-local object operation，不生成 Invocation，不读取 payload，不调用
provider。它只取当前 generation 中 EventId 最小的一个已完成 Terminal，复制一条完整
`audit-record-v1.1` 记录到当前 Audit 进程 AddressSpace 的固定可写范围。

输入寄存器沿用现有 `CapInvokeRequest` 和 `TakeResult` immediate-copy 形状：

| register | value |
|---|---|
| `a0` | 目标 `AuditStream` RawHandle |
| `a1` | `CapInvokeControl(DRAIN, Receive, inline_count=2, attachment_count=0)` |
| `a2` | `0`；Drain 不等待 |
| `a3` | `0`；Drain 不等待 |
| `a4` | 当前调用者 AddressSpace 中的 `local_va` |
| `a5` | **恰好 `656`** |
| `a6` | `RawHandle::INVALID` |
| `a7` | `0` (`cap_invoke`) |

shared decoder 和 typed preflight 必须共同拒绝非 `Receive`、非两字 inline、任何
attachment/descriptor、非零 deadline、`a4 == 0`、`a5 != 656`、溢出范围以及不属于
当前调用者 AddressSpace 的地址。目标必须有 `AUDIT_STREAM_RIGHT_DRAIN`，并通过当前
handle slot/generation、generation identity、grant deadline/revocation、Audit root
绑定和固定写权限检查。

返回值沿用 immediate-copy 的已复制字节数约定，使用现有 `TrapResultWords`：

```text
成功（完整复制并消费一个 source）：a0=Success,       a1=656, a2=0, a3=0
空 source：                         a0=WouldBlock,     a1=0, a2=0, a3=0
其余失败：                          a0=<KernelStatus>, a1=0, a2=0, a3=0
```

`InvalidUserBuffer`、`StaleHandle`、`OperationDenied`、`AuditUnavailable`、
`ResourceExhausted` 等失败在 source mutation 前返回。fault-safe copy 可能留下部分
目标字节，但这些字节不构成交付，消费者必须忽略并在重试时覆盖整 656 bytes。成功
copy 后才进入同一不可失败 commit：消费 exact source slot、把记录责任交给 Audit
spool；只有当该 generation 已无其他可交付 Terminal 时，才按当前 Wait source 的 exact
level 清除可读状态。若仍有记录，source 保持 `(sequence, READABLE)`，无需伪造第二次
publication。用户不能提交count、digest或“已收到”标志来推进source。

空 source 使用 `WouldBlock`，不把它伪造成成功的零条 batch；若 generation 已因额度、
spool 或 Audit owner 故障进入不可用状态，返回 `AuditUnavailable`。没有 batch count、
cursor 或管理型 `Describe` operation。

## 3. WaitOne

Audit 使用现有 `wait_control` 的 `WaitOne=4`，不新增 Audit 专用 wait opcode。输入
仍为：

```text
a0 = WaitControlWord(WaitOne, spec_count=0)
a1/a2 = 当前 clock epoch 下的 future absolute deadline
a3 = AuditStream RawHandle
a4 = low32: AUDIT_STREAM_READABLE；high32: 0
a5 = expected readiness sequence
a6 = RawHandle::INVALID
a7 = 1
```

`a4` 只能包含 `AUDIT_STREAM_READABLE`，未知 interest、零 interest、错 target、非零
spec count 或非零 `a6` 在 registration 前拒绝。目标必须同时拥有
`AUDIT_STREAM_RIGHT_WAIT`；Wait resolver 复用 `WaitObjectAccess::resolve_wait_source`
和同一 `WaitCore` 的 source generation、revocation、deadline、两次 poll、registration
预留及 terminal-CAS。

WaitOne 成功返回现有 Wait ABI 形式：`a0=Success`、`a1=0`、`a2=observed sequence`、
`a3.low32=0`、`a3.high32=observed readiness level`。失败时 `a1..a3` 全为零。
sequence 改变而 readiness 为零仍可产生合法观察；消费者必须带新 sequence 重试，不能
把 readiness 观察当成 Drain authority。

只有无Terminal到有Terminal的转换发布`READABLE=1`；已经可读时不追加事件，
每个新Terminal至多推进一次Audit source sequence。Drain 后仍有记录时保持当前 `(sequence, READABLE)`；只有
最后一个成功 Drain 才使用现有 `consume_readiness_exact(source, sequence, READABLE)`，
把 level 清为 0，**不增加 sequence**。因此 Drain 的 0/1 往返不会产生额外 sequence
消耗，也不会在 source 已有 sequence 时制造伪事件；下一个 Terminal publication 才按
WaitCore 的正常规则推进 sequence。

Audit source 从安装时绑定到整个 BootGeneration，而不是随 Audit 进程退出立即
`destroy_source`。Audit 进程退出或 handle revoke 时，先 freeze/revoke 用户 grant、
终止其 Wait registrations；不允许同代补发 handle 或替换 consumer。kernel 仍保留
未交付 Terminal source，使其余 root 的 Terminal 能继续发布并进入既有 D90 终局。
C3没有已发布代复用，source随本代kernel保留至重启，不在各root或PM的D90尾段销毁；
D90 ledger termination不依赖Audit consumer、Drain或新的普通capsule。

## 4. sole consumer、关闭和转移

同一 generation 只有 Audit root 的一个 InitialHandle observation。AuditStream 只能
拥有 Terminal 读取和 Wait 权限，不拥有 Cancel、policy 修改、source 容量、payload 或
普通 IPC 权限。

Universal meta wire shape 仍由 Native 6 保留，但 AuditStream 的 typed capability gate
必须拒绝：

- `META_OPERATION_CLOSE`、`RESTRICT`、`DUPLICATE` 的用户 capInvoke；均返回
  `OperationDenied`，不摘 slot、不释放 source、不改变 generation。
- `Move`、`Delegate`、`DelegateExact`、`Borrow` 和任何 attachment transfer；不允许
  同代替换 consumer、跨代复用或把 stream 绑定到另一个 Process。

Audit 进程销毁时由 generation/D90 lifecycle 走内部撤销和最终 cleanup；这与用户可见
meta Close 分开。HandleTable 的进程最终 `close_all` 仍可机械释放已撤销 observation，
但不能因此提前销毁 generation-owned Audit source。

## 5. InitialHandlePlan 和启动生产链

InitialHandle storage schema 从 v3 hard-cut 到 v4，在现有 64-byte intent record 中
增加：

```text
BootHandleSourceKind::AuditStream = 10
```

这个storage值独立于`HandleType::AuditStream = 33`。沿用kernel-local MemoryControl的
intent形状：`source_root_index=NO_ROOT_INDEX`、`resource_key=0`，interface ID/revision
必须恰为上表值，rights恰为`DRAIN|WAIT`，operation budget非零，delegation depth和resource
units均为零。Audit source由kernel签发，不把Audit自身误写成来源provider，也不另造resource key。
canonical七根producer再核对该intent只属于index2的Audit；generation来自既有绑定事实，
不是磁盘提供的新authority。operation budget沿用通用grant规则，不代替累计记录额度。
不存在v3兼容解析或v5 fallback。

生产链保持现有唯一 InitialHandle owner：

```text
signed InitialHandlePlan v4
  -> InitialHandlePlanView::parse / validate_handle_shape
  -> boot_materializer typed Audit producer
  -> PreparedBootInitialHandle
  -> lifecycle StartCommit
  -> Audit root InitialHandleTable
```

producer 必须在同一 generation authority 中核对 Audit root、Process/AddressSpace
generation、BootWired spool capacity、interface/revision、grant/revocation 和 plan/profile
digest；不能由用户态自报 root index、generation 或 RawHandle。Audit object 的普通
capability constructor 不能绕过该 typed producer。

C3 根集合一次性 hard-cut 为 canonical 七根：

```text
PM / MM / Audit / block / rng / raw-store / Entropy
```

因此需要同步更新 `shared/system_boot.rs` 的 root count/index/dependency masks，
`packaging/src/c3_system_boot.rs`、`c3_profile.rs`、`boot_root.rs`、`boot_layout.rs`、
`boot_generation.rs`、`boot_generation_ledger.rs`、`boot_materializer.rs`、`boot_policy.rs`、
`formal_bootstrap.rs` 的 profile、digest、initial permits、cleanup 和 signed artifacts。
Audit 的 Collecting Ready 位于 MM Ready 之后、block/rng 之前。当前六根 artifacts、v3
plan 和 Native v5.1 运行证据不能代签本设计。

## 6. 有限容量与 sequence 安全证明

令 `S` 是 generation 在 BootWired 中真实预留的 Audit spool 字节数，令

```text
C = floor(S / AUDIT_STREAM_RECORD_BYTES)
```

并在唯一 Invocation create gate 中要求累计 admitted invocation 数不超过 `C`；额度
耗尽在下一次 effect 前返回 `AuditUnavailable`，abort/Drain/Close/slot reuse 不退款。
这是累计 generation budget，不是 64 个并发 capsule 的别名。

每个已准入 invocation 至多产生一个 Terminal publication，因此 Audit source sequence
增量至多为 `C`。Drain 只执行 `consume_readiness_exact`，不增加 sequence；失败 copy、
stale、空source和重复Drain都不推进sequence。既有checked `C * 656`检查已蕴含
`C <= floor(u64::MAX / 656) < u64::MAX - 1`，无需另设sequence预算。于是source sequence不会
回绕或触及 WaitCore 为 terminal publication 保留的 `u64::MAX`；若任何独立检查仍发现
sequence/resource overflow，必须在 invocation effect 前 fail closed，不能回绕或换代重置。

根的D90 TerminationFact使用独立BootGenerationLedger槽；清理既有Invocation时仍须
提交其Audit终局及必要的可读边。安装时预留的内部source、累计条数上界和原capsule预留使
这个尾段无需新分配，也不会耗尽sequence。已提交的Terminal事实仍保留；Audit consumer退出只撤销观察权，
不删除 kernel 未交付 source，也不制造同代第二个 consumer。

## 7. 实施验收边界

本设计完成前不得声称 AuditStream 已激活。实现切片至少需要：

1. Native 6 shared decoder、typed production/formal dispatch、精确 Drain copy/consume
   transaction 和 WaitCore source 接线；
2. v4 InitialHandle plan、Audit source kind 10、七根 profile/bundle/artifact 重生；
3. Drain 失败保持 source、重复 Drain 不重复交付、Terminal/Drain readiness 和 sequence
   行为、Audit 进程退出后 source/D90 行为的 host/formal/QEMU 证据；
4. `C * 656 <= S` 的真实 BootWired/spool receipt、累计 admission 与 overflow proof。

持久化、hash-chain、C5 durable checkpoint 和审计递归 self-accounting 仍是独立硬门，
不由本 Native 6 Drain/Wait wire 自动完成。

## 8. C3 spool配置与现有机制接缝

采用首个C3配置2048条，`2048 * 656 = 1,343,488 bytes = 328`个4KiB页。这是有限工作量
准入策略，不保证1GiB合法metadata和全部retry组合均能成功启动。当前已核对的formatter 1GiB
正常路径至首次CryptoReady为1345条；实际producer还须计入Audit自身行为，不用该局部计数
代签所有输入。C5普通用户负载仍受durable门约束。

spool作为Audit真实ELF中的页对齐、zero-file-byte、RW/NX load mapping，使用专用symbol定位
并由producer验证exact大小；沿用ZeroedPrivate、BootWired和原materialization owner，不添加
物理extent owner、MM bulk window或第二个control mapping。Audit可以直接把Drain目标设为
下一个spool record，不必另加656-byte临时用户缓冲。

当前认证六根仍是477 semantic pages、35个MemoryObject、3个bulk window，import30页，
联合507/1024。设Audit实际增加`p_A`页、`m_A`个mapping，则新增import words恰为
`19 + 55*m_A + 27*p_A`，总预算为
`477 + p_A + ceil((14999 + 19 + 55*m_A + 27*p_A)*8/4096)`。
仅作布局下界示例：一个code页、328个spool页、1个startup页、16个stack页，`p_A=346,m_A=4`，
共872页；真实code/rodata必须用构建后的RootImagePlan重算。只有实际联合预算及backing receipt
通过才可安装2048额度，不把这个下界当成已物化证明。

当前`prepare_current_user_range`沿用control buffer的480-byte上限，尚不能承载656字节。
接线时保留原480-byte入口及公开descriptor限制，为Audit增加固定656-byte Write预检入口，
底层共用同一canonical range、current execution、satp、mapping权限和resident检查。最多两页
的既有permit与uaccess byte loop已足够，不扩容permit、不扩大control buffer ABI，也不暴露
用户可选任意copy上限。该入口仍只是访存证明，Audit handle/generation/grant授权须先完成。

安装需穿过`commit_production_residents`的真实root物化、initial handle producer/staging与
resident receipts边界。WaitSource预检要进入外层共同准备，在不可失败提交中安装source与
admission；不得等其他publication已生效才首次尝试可能失败的source分配。最终安装位置还须
核对Frozen/Published及未发布rollback边界，在首次Invocation之前生效；本设计不提前安装数值。
