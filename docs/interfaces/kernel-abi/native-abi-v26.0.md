# ScriptOS Native kernel ABI v26.0

本版将 Native kernel ABI 硬切至 revision 26。ELF、manifest、Requirement、SDK、formal route、PM 与 machine profile 必须使用同一 revision；不接受 major25 或更早的 decoder。本版继承 [Native ABI v25.1](native-abi-v25.1.md) 的未变条款，并为 ProcessSelf 增加受权 ByteChannel 创建操作。

## ProcessSelf v3

ProcessSelf 的 InterfaceId 不变，`InterfaceRevision=3`，`OperationSetId=0x534f_5350_5243_0003`。原 operation 1–7 保持原语义和请求/结果形状。

| 操作 | OperationId | 调用 | inline | descriptor / attachments | 成功结果 |
|---|---:|---|---|---|---|
| CreateByteChannel | 8 | Blocking | 0 words | 无 / 无 | `[source_raw, sink_raw, 0]` |

请求的 deadline ticks、clock epoch、两个 inline word 和 descriptor 全为零。调用以 exact ProcessSelf capability 为 target，必须具有单独授予的 `PROCESS_RIGHT_CREATE_BYTE_CHANNEL=1<<3`。内核使用固定 profile 预算选择通道容量与 atomic write limit，不接受调用者提供容量或预算；创建与双端 handle 签发在同一 authority gate 内原子完成。成功返回的第一个 handle 必须是 `ByteSource`，第二个必须是不同的 `ByteSink`，保留结果 word 必须为零。

新增 bit 不扩大任何现有 ProcessSelf 初始 grant：原默认 grant rights 仍为 `0x3`。具体创建权限只能由原启动/策略 owner 在明确的初始能力计划中选择授予；缺少该 bit 时操作拒绝。PM 的 `CoordinateReclaim=1<<2` 仍为独立目标协调权，不属于 ProcessSelf 的普通初始权限。

ByteSource/ByteSink 的读写与 readiness sequence 继续遵循 [ByteSource / ByteSink I/O wire v1.0](../service-protocols/byte-stream-v1.0.md)。本操作只创建本地双端对象，不为任意 caller 提供容量选择或通用对象注册入口。

本文件固定 wire，不代替生产创建者、WaitCore publication、读写 copyin/copyout、D90 清理、资源预算或 guest 互传的实现与验收。

## Ordinary 初始能力计划 revision 2

`CoreInitialPlan` 固定 13 个 little-endian `u64` words。它记录同一 target 的授权形状。Namespace、Endpoint 与 Byte 两端由同一 PM Start 的 Move attachments 承载；Clock 由内核按已封存计划为 target 创建。

| Word | 内容 |
|---|---|
| 0 | revision=2 |
| 1–2 | EntryContractId 的低/高 64 bits |
| 3 | ProcessSelf slot（低32）与 Namespace slot（高32） |
| 4 | ProcessSelf rights（低32）与 Namespace rights（高32） |
| 5 | 共同 absolute deadline ticks |
| 6 | clock epoch（低32）与 extra count 0..6（高32） |
| 7–12 | 每项 extra：slot（低32）、HandleType（bits32..39）、rights（bits40..63）；未用项为零 |

extras 只接受 Clock、Endpoint、ByteSource 或 ByteSink；每项 slot 唯一且不同于两个核心 slot。Clock 至多一项，rights 固定 ReadNow=1，并明确表示 kernel-produced slot，不占 Move attachment。每项使用共同 deadline、operation budget ceiling 1 和 delegation depth 0。ProcessSelf 默认仍是 SnapshotControlBuffer=1；只有原启动 owner 明确选择的创建者增加 CreateByteChannel=8。Namespace rights 由原选定的有限 profile 固定。

CreateNamespace 的 factory Control Buffer 固定 192 bytes：32-byte header、provider raw、original launch selector、13-word plan，最后为可选 checked target 的5 words。它是该 intrinsic 专用 codec：header word_count=20、无 attachments、flags/context 为零；通用 Invocation descriptor 仍限16 words。bytes152..184为 SourceObjectId，bytes184..192为 little-endian `instance ordinal + 1`；None 时40 bytes全零，Some 要求 SourceObjectId 非零且 ordinal 可表示为 u16。

checked target 是 trusted RootAssembler 对原 checked candidate SourceObjectId 和实际选定实例序号的 policy attestation。Kernel 先认证同代实际 RootAssembler，再对 UART plan 精确比对机器批准来源和实例序号，并将此事实与原 permit 已封存的动态 AssemblyRevision/PackageInstance 在同一 factory gate 绑定。弱 birth receipt 保留这些事实，不另持对象引用。权限仍来自 actual Root、approved Source 和原 permit；序号、Entry 字符串或调用者自报字段均不单独授权。非 UART plan 可使用 None。

PM service Start descriptor 为 216..456 bytes：header32、plan104，随后 StartPermit、Namespace 与 0..6 个 extras 的 Move records。PM 在原 Prepared target 一次 stage Namespace 与 Endpoint/Byte extras；ProcessSelf intrinsic stage 同时创建并隐藏 stage 计划中的 Clock。Clock 使用原 machine-facet arena，绑定该 permit、target Process/lifecycle epoch、原 plan 和本代 ClockEpoch；StartCommit 的原 auxiliary 在 Thread Ready 前激活，abort 与 D90 释放同一引用。root-bound Clock 的 retain 与跨 Process 读取规则保持不变。StartCommit 检查全部 typed slots 和共同 grants。未知结果保留原 Invocation；未 Receive 的失败释放同一 request reservation 内的全部引用，已 Receive 的启动失败先恢复 PM 原 Move source，再逐项关闭。
