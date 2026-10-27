# Audit immutable batch and RawStore Head v1.0

> D136/D139、C5 A2。此文件固定唯一 shared `audit_checkpoint` codec 和 Audit 原始 RawStore consumer 的持久表示；[AuditStream checkpoint](../kernel-abi/audit-checkpoint-v1.0.md) 仍是唯一 kernel seal/ack wire。源码、host 边界验证不代签 native custody、设备 Flush、真实回读/重启或 A3 持续预算。NORMAL sink 由 B3 独立交付。

## Scope and authority

SYSTEM Audit 消费同一 M1 machine-approved RawStore profile 的 `SystemAudit` row。当前 QEMU domain 5、mask `0x05f7`：DescribeSession=1、ReadObjectRange=2、ReadRef=3、BeginObjectPut=5、WriteObjectChunk=6、CommitObjectPut=7、AbortObjectPut=8、CompareExchangeRef=9、ProbeReady=11。DescribeCapacity=4 与 ReleaseObject=10 不开放给 Audit。ProbeReady 请求为零 inline、零 descriptor、零附件；仅在 provider 已挂载且通过原 caller/domain 授权后成功，回复两个 inline word 均为零。错误回复仍无业务标量。它不扫描域、不声明容量或创建持久事实。原九个 domain、staging owner、存储回执、MM Buffer custody 与 kernel grant owner 不变；此 codec 不产生授权。

Entry 的 compiler input 由原 `M1RawStoreRootBuildProfile` 生成，其200字节 `.elf_metadata()` 位于 SYSTEM Audit ELF 的只读 file-backed `.rodata`，符号 `__scriptos_m1_audit_build_profile`。离线 producer 在签署前逐字节匹配同一 profile。SYSTEM 使用 Audit Entry v2、五个初始槽：ProcessSelf=0、Clock=1、AuditStream=2、Raw client=3、MM client=4；ProcessSelf 支持原 DescribeBootContext 和 SnapshotControlBuffer。MM 只开放 AcquireBulkBufferWindow，原 WriteTransferred profile 指定唯一16页、64 KiB Ordinary owner window。2048×656字节记录 spool 保留，另预留一页承载192字节 header。NORMAL 仍为三槽 collector，没有这些 SYSTEM 权限。

Ready 表示 collecting，不等待 RawStore sink。SYSTEM Audit 先发布 collecting Ready 并 Drain，再通过 ProbeReady 等待 Raw 的真实成功回复；此操作无 Buffer，也无 claim 扫描。只允许等待该探测在原 Start 阶段的 canonical OperationDenied/WrongState，且 descriptor close 已成功、未取得 Invocation。探测成功后取得 MM owner window，随后恢复 Head。后续 terminal、非 canonical Start、未知 custody/效果不得伪装为未开始，不换 ID 或重放写入。

旧端点图要求所有非 PM client 的 provider 是 StartAfter 祖先，旧 MM bulk 只接受 pre-Ready owner；这与 Foundation Audit collecting Ready 先于 Raw 的合同冲突。A2 只将 machine-approved Audit v2 的 canonical Raw slot 3 作为 post-Ready sink edge：唯一 local provider、完整 interface/revision/key/queue 和 sealed profile 仍须一致；MM slot 4 仍为普通 StartAfter 依赖。仅 exact Audit v2 owner 在 collecting Ready 后取得此16页 window，旧 Audit 和其他 root 的 bulk 初始化仍要求 pre-Ready。provider 必须实际 Published、Live，并通过原 Ready、Endpoint ObjectRef、resident、layout、grant 和 custody 联合门；sink edge 本身不发布 provider 或扩大普通 client 准入。NORMAL collector 不适用。

原 materializer 以 exact Audit v2 profile 选择329页 spool（328页记录加1页 header），旧 collector 仍按328页验证；实际 Anonymous/RW/private resident reservation 和唯一对象 mint 仍是原路径。运行期 AuditStream 绑定保留原 StartFact 与 initial table snapshot；正常 IPC 会改变当前 table 的其他槽，不能再用整张启动快照校验 runtime。每次操作仍解析 canonical live Stream handle，核唯一 ObjectRef、原 generation/root/role/process/epoch/address-space/StartFact/initial snapshot、admission/WaitSource 和当前 rights、grant、deadline、revocation。初始发布的整表校验与 Ready 原门继续负责启动阶段。

## Immutable batch

全部整数 little endian。magic `SOSACB01`、revision 1。header 192字节，完整对象上限复用RawStore原262144字节对象容量、最多399条完整记录；399条时261936字节、64载荷页，经原64KiB owner window分四段传输。记录使用唯一 [InvocationTerminal record v2.1](../kernel-abi/audit-record-v2.1.md) 原656字节编码，不另造简化事件。

| Offset | Bytes | Meaning |
|---|---:|---|
| 0 | 8 | magic |
| 8 | 2 | revision=1 |
| 10 | 2 | header bytes=192 |
| 12 | 4 | exact total object bytes |
| 16 | 32 | actual DescribeSession StoreId |
| 48 | 8 | machine-approved Audit domain |
| 56 | 8 | actual ProcessSelf workspace |
| 64 | 8 | actual local Audit root role |
| 72 | 8 | actual BootGeneration |
| 80 | 8 | actual Raw mount session sequence |
| 88 | 8 | previous acknowledged cut, zero on a new stream |
| 96 | 8 | exact sealed cut |
| 104 | 4 | delivered record count |
| 108 | 4 | withdrawn-before-dispatch count |
| 112 | 32 | previous committed batch ObjectId or zero |
| 144 | 8 | previous exact Head Ref sequence or zero |
| 152 | 40 | reserved, all zero |
| 192 | count×656 | canonical records in strictly increasing creation sequence |

Store/domain/workspace/Audit role/BootGeneration/mount sequence 均非零。前批 ObjectId 与 Ref sequence 必须同时存在或同时为零；已有 sequence 不能为 u64::MAX。`cut = base + delivered + withdrawn`，非空闭合范围最多2048个位置。对象长度必须等于192+delivered×656。每条 record 的 event epoch 非零、sequence 严格递增且在 `(base, cut]`。缺失位置只能由 exact seal 的 withdrawn 数解释，不能越过 Pending/TerminalUndelivered。未知版本、保留字节、尾部残留、长度/计数/顺序不符全部拒绝。

Drain 可能按2、3、1到达。Audit 先在原有有界 spool 内按创建序整理，再根据原 ReadProgress 的 closed cut 选择最多399条记录的子前缀；不能用最大已读ID推断闭合。原 SealPrefix 返回的cut/counts必须与实际选择一致。后续已 Drain 记录保持在 spool，直到对应精确持久确认，不能覆盖或丢弃。

## Publication and acknowledgement

Head 是该 domain 的原 Raw Ref，key 为 `BLAKE3("ScriptOS Audit Checkpoint Head v1\0")`。Head 直接指向最后一批不可变对象，不增加第二种 Head 对象或事务层。ObjectId 复用原 RawStore 对整批完整字节的命名合同。

串行流程为 ReadProgress→DescribeSession核当前物理余量→seal→ReadRef校验当前Head→原Begin/Chunk/Commit→原exact CompareExchangeRef→final ReadRef→exact AuditStream ack。DescribeSession session observation revision 2 为264字节，offset 256 的 `u64` 是当前 anchor 尚可分配的页字节数，不是预约。seal 前须至少留足同一 committed capacity 下完整399条 Audit ObjectPut加Head CAS 的保守物理上界；不足则不 seal、不发布新 Head，并沿原 fail-stop 路径报告。RawStore 在每笔非 Audit 写入的实际 proposed anchor 上保留该上界；Audit 自己的写入仍会消耗余量。这只约束物理写入链，未预约 kernel 创建序窗口，也不证明持续净回收。

Put operation ID 取实际 session anchor+1；CAS取实际Commit anchor+1，期望原Head的 exact ObjectId/Ref sequence，发布新ObjectId。成功CAS的anchor/Ref sequence须一致，final Ref须等于刚发布的pair。只有这条原始 durable 成功链能产生实现内部的 `Committed`；解析批次或看到孤立对象均不能产生。kernel不解析磁盘，仍只信任唯一授权 Audit 对 exact sealed cut 的确认。

热路径不增加逐页完整对象回读；原 ReadObjectRange 每次都会验证整个对象，其调用放大会吞噬审计窗口。durable依据仍是原Commit和CAS合同；真实回读在冷恢复及T3/T6验收完成。canonical Chunk provider拒绝且原 custody 已恢复才允许Abort；transport、进度不符、未知效果不能额外访问页面、Abort、改变operation ID或重放当前写入。失败沿原fail-stop/D90合同收尾。

Ack必须返回同cut、相同delivered/withdrawn、无in-flight。此后才删除该前缀的spool字节并保留已排序suffix。新一批写入所产生的真实Invocation都属于后缀、照常审计。A2当前按完整闭合批次推进，短维护尾部保留有界；A3仍须验证实际净回收量/长Pending/压力暂停，A4另接业务cut触发与首次激活门。

## Recovery and limits

新Raw mount从真实DescribeSession获取新的session sequence，即使签署BootGeneration重复也建立新stream。读取本domain Head后，逐段通过原64KiB owner window回读完整对象；使用增量Verifier验证header、每条完整record和原Raw ObjectId，不分配第二份大批次，也不让owner页borrow跨IPC。每段总长必须一致、拷贝数必须精确，再次ReadRef必须仍是原pair。旧批的store/domain/workspace/Audit role须匹配，旧mount sequence必须小于新mount，前批Ref sequence必须小于当前Head sequence。孤立对象不算checkpoint。

Head已durable但旧kernel尚未ack不丢失持久事实；新stream从base0开始，不复活旧handle/operation ID/未确认RAM额度，不回放业务、不推算精确丢失数。恢复失败不能声称已持久或当前额度已恢复。

最大批的完整冷Range回读包含16次Raw请求，原Range→Block读取下界304，Raw+Block下界320，加DescribeSession/两次Head查找下界325。这些均是下界，不是预算上界；实际树深、完整验证、COW、重试与并行业务由A3按真实工件/guest核算。不得把spool常量调大、认证减弱或维护绕审计当作净额度证明。D90 TerminationFact无权限持久投影独立列为A5，Invocation Head/ack不代签其持久化。
