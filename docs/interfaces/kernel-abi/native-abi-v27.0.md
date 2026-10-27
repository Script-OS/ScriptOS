# ScriptOS Native kernel ABI v27.0

本版将 Native kernel ABI 硬切至 revision 27。ELF notes、manifest、SDK、PM、formal route 与 machine profile 使用同一 revision；不保留 revision 26 decoder。未改条款继承 [Native ABI v26.0](native-abi-v26.0.md)。wire 定义不代表服务已完成启动验收。

## Invocation 与初始能力计划

通用 Invocation descriptor 最多 24 words；ReceivedInvocationEnvelope 最多 464 bytes。原 480-byte Control Buffer 上限不变。

`CoreInitialPlan` revision=3，共 19 个 little-endian `u64` words：words0–6 保持原字段，words7–12 保持六个可选 slot/kind/rights 紧凑值，words13–18 为各 slot 的完整 `operation_budget`。已用预算必须非零，未用 slot 与预算均为零。ProcessSelf/Namespace 的原固定预算仍为1，delegation depth仍为0。

预算从 checked `GrantLimits` 保留到该计划、Duplicate restriction、PM Move attachment 和 target staged grant。内核核对完整值。Entropy RandomFill 的机器 operation cost仍为16；其已批准 client grant与Credential初始 Move预算为16。

CreateNamespace 使用独立固定 codec：32-byte header、provider raw、launch selector、19-word plan、5-word checked Source/instance，共240 bytes、26 words；不受通用 descriptor 的24-word上限。PM Start descriptor为header32、plan152与40-byte Move records；实际Identity五附件384 bytes，Credential六附件424 bytes。

## StartPermit CreateEndpoint

StartPermit新增Blocking operation6。它消费当前Assembler的不可变112-byte Control Buffer，含version、target slot、interface id/revision、operation set、queue capacity、client rights、policy VA和rule count。policy为原304-byte canonical rule，最多23条；内核在同一caller/AddressSpace gate内同步读取，各次uaccess不超过480 bytes，不增加上传事务。

成功返回`[provider_raw, client_raw, 0]`。Endpoint与publication绑定真实Prepared Process及原StartPermit；provider作为原PM Move初始句柄。原StartCommit发布后再进入Live；失败沿原permit回滚publication、Endpoint与源引用。稳定checked Source/instance/slot与issuer选择原policy set；Process和permit各自保持代际绑定。

## Reply DescribeCallerSource

Reply新增Blocking operation2，写出48-byte CallerSource v1：bytes0–7为magic，8–9为version1，10–11为长度48，12–13为canonical instance，14–15为零，16–47为checked SourceObjectId。来源必须是该Reply绑定Invocation的真实current sender，再关联当前Live Start与已消费NamespaceBirth；不接受payload自报身份。

Raw和Entropy用机器批准的只读Startup service配置比较该来源。Raw的domain/operation mask仍由批准行选择；Endpoint client grant不携带或继承Assembler的Raw身份。

## Startup与Source

Startup provisioning kind4为通用service配置区域。普通Identity使用六个真实初始句柄；当前Credential recovery consumer使用七个，不声明未消费的provider。配置来自同一checked Source，MM独立重建并比较；consumer可具有own Source事实和零条incoming clients。

BootNativeSourceSelection v6（`SOSBSRC6`）保留四条80-byte NamedGrant来源行，记录原source slot、kind与完整interface contract身份。Assembler按checked binding选择原Clock/MM/Raw/Entropy client，经Duplicate与原PM Move交付。Source中的instance使用canonical deployment顺序，不使用声明输入ordinal。

NamedGrant区后保留8-byte header及至多四条80-byte ordinary bulk行：SourceId、canonical instance、profile key、owner member/offset、页数、Endpoint client slot、mode、memory class、完整operation budget及deadline window。MM从同一checked NamedGrant或ServiceClient绑定解析provider；前者指向真实导入来源，后者保留provider的canonical CallerSource/slot。Kernel用owner实际client slot的Endpoint解析Live provider，不接受自报root索引或ObjectRef。

随后是8-byte header及至多四条56-byte ordinary memory行：bytes0–31为SourceId，32–33为instance，34–35为image member，36–39为页数，40–47为页对齐offset，48–50分别为image范围、stack、anonymous security class，51–55为零。行按(SourceId, instance)严格升序，并与selection的SourceId一致。未覆盖image页为Ordinary；范围必须完整落在真实RW/NX private image页内，不覆盖readonly输出或空洞。MM独立checked输入与Kernel machine policy投影使用同一批准值；Startup业务配置、Entry名称和包名不授予security class。

MemoryControl Ordinary Window仍为15 words，word12为闭合MemorySecurityClass，words13–14为零。OutputRO/OutputRX只接受Ordinary；PrivateImage、ZeroedPrivate和Stack将class保留到原MappingRecord和resident claims。

MemoryControl Ordinary SealLayout仍为15 words。words10–13携带至多两条(key, packed)记录：key为profile key；packed为`owner_offset | (backing_slot + 1) | (owner_member << 5)`。backing slot为0–15，member为0–15，offset页对齐，bits9–11必须为零；空记录两word全零，已用记录为前缀且key严格升序，word14为零。Kernel从每个原retained backing slot解析真实MappingId，将mapping/member/offset/key纳入InitialLayoutSeal v7 digest。PublishBulk仍为原6 words。

同一MM接口包含ReserveAnonymous、CommitAnonymous、DecommitAnonymous、ReleaseAnonymous。Commit和Decommit使用原两word页范围descriptor；普通调用者必须关联已批准的Source/instance及原Live Process/AddressSpace，scope由Kernel从原sealed stack mapping导出。四项操作与bulk Acquire共用同一递增request-id流；未知结果保留原journal和完整费用，Decommit/Release沿原HS scrub、终态ACK和resident owner结算。64MiB工作区不进入初始ELF全驻留集合。
