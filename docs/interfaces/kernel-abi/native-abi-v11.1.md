# ScriptOS Native kernel ABI v11.1

> Versioned normative specification。`KernelABIRevision=11`，不兼容旧 major；ELF
> requirement、装配、StartPrepare/StartCommit 与 trap dispatch 均要求 exact revision 11，
> 不存在 revision 10 decoder、协商或运行时回退。
>
> 本版在普通启动身份与相关 canonical wire 上增加 `ExecutionSubject::System`。未在本文件
> 改写的 Native ABI 条款沿用 [v10.0](native-abi-v10.0.md) 及其明确引用的
> [v9.1](native-abi-v9.1.md)；这只是规范继承，不允许旧 revision 的可执行回退。Received
> Invocation Envelope v3 与 [AuditRecord v2.1](audit-record-v2.1.md) 各自独立版本化。
>
> wire 定义不证明 machine grants、immutable Assembly producer、MM Prepared 或 guest execution
> 已交付。相关生产证据仍由各自 OpenSpec 验收记录决定。

## 1. Received Invocation Envelope v3

`Endpoint Receive` 的信封仍使用 192-byte header 与最多 400-byte 总长度；inline words、descriptor
words、attachments、FIFO copyout 和提交顺序继承 v9.1 §4.2.2。唯一身份变化是信封 revision 固定为
3，且 `ReceivedSubjectKind::System=2`。旧 v2 不得作为 decoder 或协商回退。

每个 56-byte `ReceivedCallerIdentity` 保持原布局：Process slot/generation、subject kind、issuer kind、
reserved、workspace generation、subject primary、subject role、workspace id、package instance id、issuer
revision。canonical 配对如下：

| Subject | issuer | primary | role | 额外约束 |
|---|---|---|---|---|
| User=0 | Assembler=0 | UserId | 0 | 沿用既有 User identity 校验 |
| BootRoot=1 | BootServiceSet=1 | BootGenerationId | RootRoleId | `primary == issuer_revision`，role 非零 |
| System=2 | Assembler=0 | AssemblyRevision | PackageInstanceId | `primary == issuer_revision`，`role == package_instance_id` |

所有整数仍为 little-endian，Process generation、workspace generation、workspace id 与 package instance id
遵循既有非零约束；subject 与 issuer 组合不在表中时拒绝。System 的 assembly revision 和 package instance
是既有 nonzero `u64` ID，不因 wire tag 增设实体或从 caller bytes 铸造 authority。身份只从 sealed
CallContext 投影；复制、保存或回送信封不能取得 capability。delegation 保留 origin，并把
current_sender 更新为直接上游。

## 2. 普通 System 启动身份

普通 `StartPrepare` 仍由 Assembler issuer 的 `LaunchAuthority` 发起并绑定；它不能由 BootServiceSet
创建。其 sealed `ExecutionSubject::System { assembly, package_instance }` scope 精确绑定 target
`AssemblyRevision` 与 `PackageInstanceId`。StartPrepare 在任何状态修改前同时要求：descriptor
assembly 等于 System assembly、layout seal assembly；descriptor package instance 等于 System package
instance。InitialPagerMode 必须为 `ServicePager`；`BootWired` 仍只可由专用 BootServiceSet generation
事务建立，普通 System 身份不得借用它。

StartCommit 在现有单一 lifecycle gate 内再次核对 sealed `ExecutionContext` subject、permit 中由
StartPrepare 固定的 descriptor assembly/instance、authority issuer 与 layout seal 的 exact 绑定。任一绑定漂移时，该 permit 进入 terminal abort，按现有
StartFailed 路径处理，不能留在 Prepared 重试或换值修复。request deadline 与 kernel-owned
BootMonotonic snapshot 必须同 epoch 且严格满足 `now < deadline.ticks`；等于 now 已到期，只拒绝本次
请求，不得因此 terminalize 一个仍有效的 permit。有效 permit 的内在 authority deadline 同样严格要求 `now < scope.deadline.ticks`；达到该期限或
authority/seal 失效后，Commit 按既有 terminal start failure 处理。

系统身份对应的普通 `ChargeOwner` 必须同时满足 `System.package_instance ==
ChargeOwner.package_instance_id`。MappingSet canonical digest 的 `charge_subject_kind` 新增
`System=2`；subject primary 编码 assembly revision，root-role 槽编码 package instance。该字段和
common `charge_package_instance_id` 必须一致。它们只固定已选 charge owner：实际批准的 typed charge
plan 仍必须来自 SYSTEM MM/HiveBase，System 标签本身不授予额度或授权。

## 3. SYSTEM MM FaultEnvelope v2

FaultReceive 仍 copyout 固定 192 bytes；结构、reply capability 与 terminal 语义沿用 v9.1 §6.2，
revision 精确为 2，FaultOwner 的 `subject_kind` 新增 `System=2`。40-byte owner 的 subject id、subject
generation、workspace、package instance 字段布局不变。System owner 编码为 `id=package_instance_id`、
`generation=assembly_revision`，且 owner 的 subject id 必须等于同一 owner 的 common
package instance。User=0 与 BootRoot=1 保持原编码和校验；未知 kind 拒绝。旧 revision 1 不得回退解码。

Fault owner 是本次 fault 的 canonical 观察，不是回复 authority。reply capability 仍按 live fault 槽、
route 与 epoch 重验；复制 envelope 或 owner bytes 不产生权限。

## 4. AuditRecord v2.1

Invocation terminal record 从 revision 1 提升为 revision 2，长度仍为 656 bytes，字段 offsets、reserved
要求与 terminal 语义沿用 [AuditRecord v2.1](audit-record-v2.1.md)。四个 sealed identity（包含 charge owner）
复用 Native v11 的唯一 56-byte canonical identity checker，接受 User、BootRoot、System 三类；各自仍须
满足对应 issuer 配对。record revision 1 不作为 v2 decoder 的回退。

## 5. 身份与证据边界

UserRecord/Membership schema 1 继续显式只接受 User 与 BootRoot；不能以本 ABI 的 System wire tag 推断
System 持久身份已创建或可登录。未来由普通 SYSTEM issuer 创建用户或授予 membership 时，须先固定相应持久记录版本、
创建授权与恢复合同；本次 wire 观察不能代替该合同。

BootRoot 与 BootServiceSet 的现有专用 gate、generation/role scope 和 BootWired 启动路径保持原语义；本版
普通 System 路径不代替它们。新 wire、codec 或 host fixture 不能证明 immutable Assembly producer、
machine-approved grants、MM Prepared、signed raw image 启动或 guest end-to-end 证据已经完成。
