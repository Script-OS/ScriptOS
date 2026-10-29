# Boot Resident Gateway v2.1

> 状态：**versioned normative specification**。本规格只定义 formal SoS kernel 与 HiveBase
> 之间的 machine-private resident operation wire；它不是 Native ABI、SBI、IPC 服务协议或 capability
> 格式。唯一 Rust wire source 是 `crates/shared/src/boot_resident_gateway.rs`。

发布名遵循 [`../versioning.md`](../versioning.md)。wire 中的 `revision = 2` 和 message/receipt
domain `v2` 表示 major family 2。

该wire尚未进入可用系统或对外发布，项目也不承诺内部boot wire后向兼容；本页的280-byte body是v2唯一
canonical形态，不接受此前开发期272-byte草案或v1 wire，也不设置dual parser或revision fallback。

## 1. 调用边界

Resident gateway 复用 `SBH1` extension（`a7 = 0x53424831`），但使用独立 function
`ResidentExchange = 1`。已有 boot source handoff 保持 `Exchange = 0`。两者共享 control backing，
不共享 codec magic、状态机、operation ledger 或 retry tombstone。

调用时 `a6 = 1`，`a0..a5 = 0`。request 位于 control backing 的首个 4KiB mailbox；HiveBase
必须从当前 formal trap frame核对 decision hart、workspace generation、current `hgatp` 与
`KernelBootstrapExecutionRecord`，不能从寄存器或 page body接受这些 provenance。成功或结构化拒绝均把
response 原子写回同一 mailbox，随后 `sepc += 4`。无法认证 provenance、无法安全读取/写回 mailbox或
内部权威不变量破坏时，整个 boot attempt fail closed，不返回可伪装的普通错误。

只有 SoS kernel-private adapter 可发起调用。VU、PM、MM、driver、普通 SBI dispatcher 与 legacy
`GuestContext/run_rotation` 都不可达此 function。wire value与其digest均不授予resident、GPA、HPA或
backing operation权威。

## 2. 共享页与scratch数据面

request/response page固定4096 bytes、little-endian、未列出的字节必须为零。动态生成的import page bytes
不塞进控制消息：SoS先把完整4096-byte image写入
`BOOT_PRIVATE_CONTROL_SCRATCH_BASE = 0xC4001000`，不足一页的尾部显式清零，执行release fence后再提交
`Initialize(Transport)`。scratch在VS-stage仅为`U=0,RW,NX`，不进入普通AddressSpace。

HiveBase从HS-owned control backing读取scratch，重算请求中的`source_digest`，复制或清零exact resident
backing，关闭写窗口，再清零scratch，最后才发布response。semantic root image copy不经过scratch；
HiveBase从仍live的authenticated boot source按root/mapping/page、source digest/offset/bytes定位并复制。

`Initialize(Transport)`的scratch摘要固定为BLAKE3：domain
`ScriptOS BootResidentGatewayScratch v1\0`，随后依次输入`source_bytes`的little-endian `u32`和完整4096
bytes scratch；`source_bytes`必须在1..=4096，且其后的tail必须全零，否则摘要无定义、请求被拒绝。初始化成功后的
`content_digest`固定为BLAKE3：domain `ScriptOS BootResidentGatewayContent v1\0`，随后输入完整canonical
Initialize request page（4096 bytes；其中408 bytes为canonical内容，其余为已校验的零tail）和最终exact
4096 resident bytes。scratch/content摘要继续覆盖各自完整的4096-byte数据。三个算法都只是可复算完整性，
不认证调用者，也不能单独导入typed receipt。

## 3. Canonical page布局

magic为`SOSBRG02`，version为2，header bytes为128，body bytes为280，page bytes为4096。字段408之后的
3688字节必须全零；解析器先检查此保留尾，再验证digest。

| offset | bytes | 字段 |
|---:|---:|---|
| 0 | 8 | magic |
| 8 | 2 | version |
| 10 | 2 | header bytes |
| 12 | 4 | page bytes |
| 16 | 2 | owner：HiveBase=1，SoS=2 |
| 18 | 2 | operation：Acquire=1，Initialize=2，Seal=3，Scrub=4，AbortAcquire=5 |
| 20 | 2 | status：Request=0，Success=1，InvalidRequest=2，Stale=3，WrongState=4，Conflict=5，ResourceExhausted=6，Failed=7 |
| 22 | 2 | page kind：Semantic=1，Transport=2 |
| 24 | 2 | content policy：None=0，ZeroPrivate=1，CopyPrivate=2，CopySealed=3，ImportBytes=4 |
| 26 | 2 | flags，v2必须为0 |
| 28 | 4 | body bytes |
| 32 | 8 | nonzero monotonic operation id |
| 40 | 8 | exact target backing operation；不使用时为0 |
| 48 | 32 | correlation digest；request为0，response等于request message digest |
| 80 | 32 | domain-separated message digest |
| 112 | 16 | reserved=0 |
| 128 | 8 | BootGenerationId raw |
| 136 | 8 | source lease epoch |
| 144 | 8 | SoS WorkspaceId raw；transport为0；这是semantic claims选择器，不是HiveBase资源workspace |
| 152 | 4 | ResidentPageId slot |
| 156 | 4 | ResidentPageId generation |
| 160 | 4 | semantic root index |
| 164 | 4 | semantic mapping index |
| 168 | 4 | semantic object-page index或transport window page index |
| 172 | 4 | transport AddressSpaceId slot |
| 176 | 4 | transport AddressSpaceId generation |
| 180 | 4 | source bytes |
| 184 | 4 | semantic MemoryObjectId slot |
| 188 | 4 | semantic MemoryObjectId generation |
| 192 | 8 | semantic object page index |
| 200 | 8 | root-image source offset或import-stream byte offset |
| 208 | 4 | whole-window page count；只用于Seal |
| 212 | 4 | reserved=0 |
| 216 | 8 | Acquire success GPA；其他形状为0 |
| 224 | 8 | Initialize/Seal success seal epoch；不适用时为0 |
| 232 | 8 | error response failure reason；request/success为0 |
| 240 | 32 | transport binding digest；semantic为0 |
| 272 | 32 | root image/source page digest；不适用时为0 |
| 304 | 32 | whole import transfer digest；只用于Seal |
| 336 | 32 | Initialize success content digest；其他形状为0 |
| 368 | 32 | Success receipt digest；request/error为0 |
| 400 | 8 | `Acquire(Semantic)` success中的packed HiveBase `WorkspaceResourceIdentity`；其余形状为0 |
| 408 | 3688 | reserved=0 |

message digest使用`ScriptOS BootResidentGatewayPage v2\0`域，计算时把80..112视为全零并覆盖408
canonical bytes。success receipt digest使用`ScriptOS BootResidentGatewayReceipt v2\0`域，计算时把
receipt digest字段和message digest字段均视为零，并覆盖408-byte canonical response。它们只提供完整性与
等值重试绑定，不认证调用者。

## 4. 身份分型

所有operation必须绑定nonzero BootGeneration、source lease epoch与operation id。operation id由SoS
kernel-private adapter在当前gateway session内单调铸造；耗尽后拒绝新operation，不回绕。

Semantic page必须带nonzero SoS WorkspaceId、ResidentPageId generation和root/mapping/page identity；
AddressSpace与binding digest必须为零。Transport page必须带ResidentPageId generation、
AddressSpace generation、window page index与nonzero binding digest；Workspace/root/mapping必须为零。
slot、root、mapping及page index本身允许0，因为0是合法数组位置；generation和权威epoch不允许0。

两个workspace namespace不得混同：request的`workspace`由materializer从semantic MappingRecord claims推导；
success的`resource_workspace`只能由HiveBase从已经认证的formal trap provenance取得，并以
`WorkspaceResourceIdentity(slot,generation)` packed形态返回。SoS adapter必须解析该generation-aware身份并将
它与GPA/backing operation一起导入typed backing receipt，不能使用默认workspace、request workspace或当前
用户workspace代填。Transport Acquire不进入普通workspace charge/DMA语义，因此该result必须为0。所有request、
error response和非Acquire success也必须为0；success receipt与message digest均覆盖该字段。

Acquire/Initialize处理单页；Seal不携带ResidentPageId，只绑定generation/source epoch、binding digest、
page count和transfer digest。Scrub/AbortAcquire绑定exact page identity与旧backing operation，但不重复
携带旧content bytes。任何unused字段非零、未知enum、非零reserved、错误分型或大于4096的单页source
均被codec拒绝并使formal boot fail closed，不得按“忽略未来字段”继续。`InvalidRequest` response只用于
已经通过canonical解析、但未通过HiveBase动态owner/range/ledger检查的请求；不可用它宽容接纳畸形page。

## 5. 操作状态机

每个physical 4KiB slot只有一条HiveBase记录：

```text
Vacant
  -> Acquire -> BackingLive
  -> Initialize -> ContentLive
  -> Scrub -> Scrubbed tombstone
  -> higher Acquire -> BackingLive(next ResidentPage generation)

BackingLive -> AbortAcquire -> Aborted tombstone
```

- `Acquire`：target operation、object和content字段为0。semantic不带source范围；transport绑定该页的
  stream offset与1..4096 source bytes。Success新增4KiB-aligned GPA与receipt digest；semantic还必须新增
  trap-derived HiveBase resource workspace，transport必须保持该字段为0。HPA不在线上。
- `Initialize(Semantic)`：target为exact acquire operation，并绑定MemoryObject generation与object-page。
  `ZeroPrivate`没有source；`CopyPrivate/CopySealed`绑定nonzero root-image digest与1..4096 bytes。
  Success返回nonzero content digest；只有`CopySealed`返回nonzero seal epoch。
- `Initialize(Transport)`：policy只能是`ImportBytes`，target为exact acquire operation，并绑定scratch
  page预期digest、stream offset/bytes。Success返回nonzero content digest与seal epoch；HiveBase必须在
  response前擦除scratch。
- `Seal`：只允许Transport，绑定whole-window page count、binding digest与transfer digest。HiveBase必须
  从page 0重读stream revision、logical word count、root/object/resident actual counts、BootGeneration、source
  epoch与bundle digest，证明actual bytes向上取整恰为page count，并按page index唯一收齐同一AddressSpace/
  binding的全部ContentLive页，再使用Boot Memory Import v2算法重算canonical aggregate。header内嵌digest、
  request transfer digest与重算结果必须三者全等；Success返回nonzero source seal epoch。
- `Scrub`：只在SoS已证明PTE清除、all-resident-hart fence与attachment closure后调用。HiveBase清零
  exact backing并关闭target operation，whole 2MiB extent及G-stage megapage仍存活。
- `AbortAcquire`：只允许尚未进入content/VS binding的BackingLive。它清零并关闭target operation，不能
  代替已发布PTE后的Scrub。

上述 materialization 操作只在 source session 为 `Bound` 时准入。`Frozen` 已经关闭 source，
但保留原 binding、resident ledger 与 control/resident mapping，因此仍允许 `Scrub/AbortAcquire`。
它们从冻结回执取出原 generation/source epoch/bundle digest，不读取或重新映射 source bytes；
清零前必须验证 source leaves 已关闭且 control/resident mapping 仍属于当前 owner。
`Frozen` 后的 `Acquire/Initialize/Seal` 在查找旧成功响应之前即 fail closed，不能借 exact retry
重新取得 materialization 权限。`Presented/Failed` 不开放 resident exchange。

同一operation id与完全相同request message digest重试必须返回相同terminal response；同id任一字段
不同必须`Conflict`或fail closed。content拒绝保留BackingLive；原operation重试仍返回原拒绝，调用方只能在
同一backing/identity上以更高operation id提交纠正后的Initialize，不能分配第二页。Scrubbed/Aborted
tombstone至少保留到SoS消费response并开始更高generation Acquire；复用后旧
重试只能`Stale`，不能重新产生旧receipt。

operation id是当前binding的全局单调序列，Frozen清理沿用同一序列，不是per-slot计数。成功的`CopySealed`、
`Initialize(Transport)`与whole-window `Seal`直接使用各自operation id作为nonzero seal epoch；因此成功
response重放不会另铸epoch，也不需要第二个计数authority。generation达到`u32::MAX`并完成Scrub/Abort后，
该slot永久Retired；operation id达到`u64::MAX`后整个session不再接受新operation。

M1的拒绝历史同样有界：每个slot最多保留一条当前generation的结构化拒绝，另有一条不归属合法slot/
whole-window的全局拒绝。它们允许一次失败content请求在保留BackingLive的同时用更高operation id纠正，且旧
错误仍可精确重放；同一作用域出现第二条不同拒绝表示trusted kernel-private adapter已经偏离状态机，整个boot
attempt fail closed，不以无界error log承受恶意请求。进入更高ResidentPage generation后，旧slot拒绝与旧成功
tombstone一起变为`Stale`。

## 6. Request/response规则

request固定`owner=SoS,status=Request,correlation=0,failure=0`，且所有result字段为0。response固定
`owner=HiveBase`并完整回显operation输入字段：

- Success：`correlation=request.message_digest`、failure=0、operation-specific result有效，并带可复算的
  success receipt digest；
- error：`correlation=request.message_digest`、failure reason非零，GPA/seal/content/receipt全部为0。

SoS必须先验证完整message digest与correlation，再从当前pending typed request全等复核每个输入字段，
最后由kernel-private constructor导入operation-specific receipt。仅解析出同值struct、只看status=Success、
只看GPA或只比较unkeyed digest都不能产生权威。

`failure_reason` v2稳定编码为：1=wrong binding，2=slot out of range，3=stale generation，
4=generation gap，5=wrong state，6=identity mismatch，7=target operation mismatch，8=semantic source
invalid，9=scratch invalid，10=whole-window aggregate invalid，11=operation/generation retired，
12=rejection budget exhausted，13=operation id conflict，14=operation id stale。12所代表的预算耗尽在生产
dispatcher中直接升级为boot-attempt fail closed，不保证还能安全写回第二条结构化错误。

本v2不提供兼容fallback。任何字段或operation语义变化必须提升独立gateway version并原子切换两端；不得
在同一function里按宽松parser猜测版本。
