# Persistent raw store

> **M1新profile（D139）**：raw作为SYSTEM固定WorkspaceSeed在block后启动；Foundation仅PM/MM/Audit。caller域为SYSTEM的Package/Identity/Credential/assembler/Audit及normal的assembler/Audit/VFS/Environment，共九个逻辑domain，ID由profile生成。normal调用通过本机typed通道重验，不能伪装SYSTEM root。下文C3/C4 root-only caller与四domain是已有代合同；B/F须将生产者、MM grant和raw验证同代迁移。上层引用与提交见[M1组成](../lifecycle/m1-runtime-composition.md)，不改变raw opaque对象/Head及D138关闭语义。

> 状态：**权威架构**。磁盘线级格式见
> [`raw-store-v1.1.md`](../../interfaces/storage-formats/raw-store-v1.1.md)，普通块设备边界见
> [`device-and-resource.md`](../system-services/device-and-resource.md)，启动顺序见
> [`boot-and-initialization.md`](../lifecycle/boot-and-initialization.md)。

## 1. 职责与非职责

persistent raw store 是 normal block namespace 上唯一的持久对象与引用原语。它负责：

- 不可变 byte object 的内容寻址、去重、读回校验与有界流式写入；
- 按持久 `StoreDomainId` 隔离的 reference head、CAS、operation receipt 与空间计费；
- durable `Open / RecoveredOpen / Closed` BootSession；
- live namespace capacity 复核、只增不减的持久扩容与显式 shrink failure；
- COW metadata、flush 后 anchor 提交、掉电恢复与后续 segment cleaning 的唯一磁盘事实。

它不理解 PackageRevision、用户、凭据、workspace 文件、AssemblyRevision 或 VFS 路径。Package
Store、Identity、Credential、assembler、VFS 等服务各自把完整的业务记录编码为不可变对象，再以自己
domain 下的 reference head 发布。raw store 不因为保存这些字节就取得相应业务 authority，也不能把多项
服务事务合并成一个“系统数据库”。

raw store 不是 boot protected store owner。HiveBase 仍独占 D123 control/A/B ranges；block driver
交给 raw-store root 的 LBA 0 已经是 normal suffix 的第一个逻辑块。raw store 永远看不到
`normal_block_start_lba`、physical capacity、slot LBA 或 boot-control bytes。

## 2. 唯一 authority 与 root 拓扑

C3 canonical root index 4、role 5 是唯一 raw-store root，direct `StartAfter(block)`。默认 initial
handle table 固定为：

1. `ProcessSelf`；
2. `SOSRAWST/v1` provider Endpoint；
3. `BootMonotonic` Clock；
4. block resource client Endpoint；
5. SYSTEM MM memory-projection client Endpoint。

root 不持有 DeviceHandle、MMIO、DMA、physical lease、MemoryControl 或 HiveBase gateway。启动时它先验证
BootMonotonic Clock，再以自己slot 0的`ProcessSelf::DescribeBootContext`取得并封存exact
`(BootGenerationId, raw-store RootRoleId, SYSTEM WorkspaceId)`；role不是raw-store立即fail-before-Ready。
随后才按machine-approved profile key向SYSTEM MM取得两枚owner-local Buffer，并从block Endpoint取得
logical namespace observation：

- block-read Buffer：owner RW，调用 block `Read` 时 provider 获得 exact `WriteTransferred` RW
  projection；
- block-write Buffer：owner RW，调用 block `Write` 时 provider 获得 exact `ReadBorrowed` RO
  projection。

两枚 Buffer 分别绑定 raw-store root 中两个独立、完整、RW+NX、`ZeroedPrivate` mapping，以及 exact
block Endpoint/provider generation。它们不是 DMA window，不带 `BindDma`，不能换绑另一个 Endpoint，
也不能由调用方提交 GVA、provider、access 或 page list。SYSTEM MM 只接受 profile key，并从已导入的
BootServiceSet policy、live Process/AddressSpace、InitialHandlePlan 与 MappingRecord 导出全部事实。

## 3. Block namespace observation

block interface revision 1 追加 `DescribeNamespace`。请求为 direct Own Start、零 inline、零 descriptor、
零 attachment；只有 exact raw-store BootRoot caller 可达。成功回复固定为：

```text
[normal_capacity_blocks, logical_block_bytes]
```

两项非零，块大小只能是 `512/1024/2048/4096`。该 observation 只描述当前 provider generation 的逻辑
namespace；它不是 Device capability，也不允许反推 protected prefix。driver reset 后若 live geometry
变化，driver fail-stop，不在同一 generation 滚动 observation。provider restart 由 Endpoint/Process
generation 换代，raw store 必须重新 mount，不能把旧 observation 当作新设备事实。

Read/Write/Flush 的成功与失败回复继续 scalar-free。`DescribeNamespace` 使用独立 typed reply decoder，
不能让任一 I/O completion 携带容量，也不能让失败回复泄漏 stale geometry。

## 4. Store domain 与调用身份

`StoreDomainId` 是格式化时/机器 provisioning 固定的持久非零标识，不是 RawHandle、RootRoleId、PID、
package hash或workspace quota。C3 raw-store是mount-only profile：其machine-approved binding集为空，
`ReceivedCallerIdentity`不能解析出任何domain。这是一个合法的closed-world Ready形状，不需要
dummy role或future client；任何Receive都在读取业务树或建立mutation stream前返回
`NotAuthorized`。

raw-store长期service owner必须保存启动时由内核返回的BootGeneration与SYSTEM WorkspaceId，不能从
StartupData、environment、机器常量、首个caller或业务payload取得这些值。每次Endpoint Receive以后，
domain resolver只接受Receive信封中的kernel-authenticated origin，并要求其
`BootRoot/BootServiceSet kind + generation + issuer revision + SYSTEM workspace + root role`与owner保存的
启动域和machine-approved binding逐项一致。当前sender与origin不同、未知role、User subject或任一字段漂移
都在读取业务树、绑定Buffer、建立mutation stream以前返回`NotAuthorized`。

base domain只使用`1..2^63-1`；最高位为1的值从不分配给caller，而是同一base domain在Ref tree中的内部
object-claim namespace。C4以新的raw-store PackageRevision、ReadyContract和machine profile原子引入
Package→1、Identity→2、Credential→3、bootstrap assembler→4的exact mapping；它和root role
不是同一个数值域。resolver同时核对BootRoot/BootServiceSet kind、当前BootGeneration、
SYSTEM WorkspaceId和RootRoleId，不能因为某次role数值恰好等于domain就直接转换。
C3不保留domain 1至4的运行时绑定，也不把future binding编进服务二进制；C4及后续
normal workspace的domain admission必须由当代exact profile明示授权。

业务 payload 不能提交 `StoreDomainId`。未来 normal workspace 接入时，由 assembler/MM 生成的 exact
Endpoint client与 sealed workspace identity 决定 domain；不得退化为调用方传 workspace number。

每个 domain 同时最多一个 mutation。`StoreOperationId` 在 domain 内严格递增；相同 id + 相同 request
digest 返回持久 receipt，相同 id + 不同请求拒绝，较小 id 为 stale。M1 每个 domain 只需持久保存最新
terminal receipt，因为收到更新 id 已证明调用方不再需要更旧结果；不能以进程内缓存代替该持久事实。

`StoreOperationId` 还受全局 generation 上界约束。`0`与`u64::MAX`永远不是canonical operation id，
anchor generation同样不允许`0/u64::MAX`。对current anchor generation `G`，Fresh admission必须同时证明
`domain_high_water < operation_id <= G + 1`，其中加一必须checked且结果不能是`u64::MAX`；因此
`G == u64::MAX - 1`仍允许读取Receipt并把`operation_id <= G`分类为Replay/Stale，但不再允许Fresh。
任何 durable Receipt 都必须满足
`operation_id <= receipt.anchor_generation <= current_anchor_generation`。因此 current
`RawStoreSessionObservation.anchor_generation` 是全部 domain durable operation id 的可信上界；服务
重启后可以从 `anchor_generation + 1` 安全建立短期、domain-local 的顺序 cursor。它不是持久 lease、
capability或第二份 Receipt authority。多个 domain 可以并行选择相同候选id，单 domain 仍必须由其
唯一writer串行；未来若允许同 domain 多writer，必须整体硬切为provider分配的sequence/lease，不能把一次
read-only observation当作并发reservation。`DescribeCapacity`只属于容量语义，禁止拿来分配operation id。

调用方不得预留大段id或用hash生成child id。新候选只从最近一次可信session/terminal anchor checked加一；
其它domain在两次本domain mutation之间推进全局anchor时，本domain自然出现的间隔不是预留或伪terminal。
同一root incarnation对效果未知的mutation仍不得换号；跨BootGeneration只能在mount后按上层canonical
object/ref/journal事实完成语义恢复，再从新session重新seed。ObjectPut的Begin/Chunk属于易失进度，不消费id，只有durable Commit
或持久terminal failure才推进high-water。Staging Abort返回`[0,0]`时没有Receipt，同一候选仍可安全复用；
非零Abort replay表示该id已经durable，调用方必须采用receipt并推进。unknown completion仍只能fail-stop，
不能靠换id越过不确定效果。

这条“只保留最新”是v1的canonical tree约束，不只是空间优化：Receipt tree中同一base domain恰好最多一项，
其operation id就是该domain的durable high-water。mutation admission必须从长期owner保存的closed current
Receipt closure对`(domain, 1)`做唯一认证下降；空项为Fresh，request id大于high-water为Fresh，小于则为
Stale，相等时只有operation kind和canonical request digest也全等才是Replay，否则同样拒绝为Stale。
Replay直接采用该root-bound receipt，不重新观察业务树；Fresh后才允许建立易失in-flight owner。任何RAM
high-water或active-operation表都只是当前进程内的互斥/加速状态，不能在Receipt读取失败时替代持久裁决。
Fresh不能退化为布尔值：verifier返回的typed fact必须绑定store id、anchor generation、committed capacity、
current Receipt root和完整mutation intent，且字段不能由调用方构造。后续COW plan只接受线性消费的同一
`RawStoreAdmittedGeneration`与逐字段相等的Fresh fact；Replay/Stale不产生可用于规划写入的替代fact。
该verifier同时完成一次canonical Receipt root-to-leaf下降，并将沿途最多8个authenticated page复制到
caller-owned scratch；即使目标domain位于current key range之外，也必须下降到实际首/末叶，不能根据closure
范围直接伪造插入点。Fresh返回值借用这条私有路径并固定leaf entry index与insert/replace判定；Replay/Stale
清除已捕获路径。后续author只能消费该路径，不能再次接受caller提供的offset、digest、child index或entry index。

operation id窗口错误属于authenticated client的请求/容量错误，不是store完整性损坏：零值、`u64::MAX`或
越过`G+1`的请求返回canonical `InvalidRequest`；已经到达最后可表示generation而要求Fresh时返回
`ResourceExhausted`。这些结果不得让required Raw Store root fail-stop。只有已经从受认证Receipt/tree读出的
future anchor、同号不同请求、格式/closure漂移等持久事实矛盾才进入integrity failure；客户端参数不能借错误
映射杀死系统服务。
路径进入placement前还要形成placement-free shape：只接受按operation区分的terminal语义，核心自行派生
status/result/next generation；从leaf向root计算replace/insert后的entry count、逐层split bit、authored page
总数和proposed root level。分裂采用左侧ceil-half、右侧余数的唯一规则；旧root处于level 7且仍需split时
无副作用失败。这个shape不含offset、segment generation或write authority，必须由同一admitted owner的后续
author核对后才能进入实际位置计算，不能被误当作已提交root。

Receipt placement继续分成无副作用预检和整事务线性提交两层。预检只接受同一个
`RawStoreAdmittedGeneration`的只读借用、上述shape和调用方提供的最多17项`EMPTY` metadata scratch；它先
逐字段核对store/generation/capacity/current Receipt root以及owner中该树已经closed，再从owner唯一
allocation cursor按“replacement leaf或leaf pair → 逐级copied parent → 必要时new root”的bottom-up顺序
机械分配offset。所有页因此在物理上连续递增并自动跳过segment header；进入既有Active segment沿用已认证
segment generation，进入Free segment只能从data page 1开始并使用`generation+1`，非Active/Free、occupied
slot、generation/capacity overflow或scratch不足全部在I/O前失败并清零整个metadata scratch。每层页都由
保留的旧page entries、核心生成的terminal entry和已经算出的child digest重新编码，再交同一strict parser
复验；39项leaf必须重新得到20/19和两项新root，不能只相信先前shape中的split bit。

该结果称为Receipt COW layout，仍然只是可重放、authority-free的物理提案：它不预留offset、不修改ledger、
不消费owner、不生成segment header/Allocation tree/transaction/anchor，也不能直接交给block Write。未来完整
business mutation plan固定先采用这组Receipt pages，再从其`next_allocation_cursor`继续放置operation-specific
Object/Ref/object-record pages，最后放置Allocation tree和transaction；只有这个完整plan线性消费owner并再次
核对layout的exact fresh/root/offset/segment facts，才关闭同代write-set。允许从同一owner产生多个无副作用
layout用于容量预检，但只有一个完整plan能消费owner；这不是并行reservation或双提交入口。

第一个完整business plan是所有“不改Object/Ref事实”的`RawStoreReceiptOnlyPlan`。它接受两类不可互换的private
source：RefCAS/ObjectRelease的`NotFound/Conflict`，或“Object与本domain direct claim都已存在”的typed
ObjectPut authorization。前者不是“错误所以不写盘”的旁路，后者也不能由裸`Deduplicated` terminal进入；两者
都必须推进该domain的Receipt high-water，并按
`new Receipt pages -> full Allocation COW -> transaction -> inactive anchor`关闭完整一代。ObjectPut source在
进入plan时消费verified-payload authorization并密封其intent、relation、claim、Object entry、record和charge；
由于此分支不会写入payload，plan不继续借用staging pages，但之后的planning与promotion仍逐项重验密封事实。
入口线性消费admitted owner和exact Receipt layout，并重放核对fresh intent、base root、逐页offset、segment
generation、page digest、new Receipt closure和next cursor；随后从该cursor继续放置Allocation tree与transaction。
scratch/capacity/placement在I/O前失败时必须清零本次Allocation metadata scratch并返回原admitted owner，
不得迫使服务重挂载，也不得留下半消费owner；Receipt layout本身仍不成为reservation。

第二个完整business plan关闭所有已授权的Ref mutation成功，目前包括RefCAS、只新增domain claim的ObjectPut与
ObjectRelease。三者在授权阶段保持不同typed proof，只有在得到exact Ref edit source后才汇入同一个
`RawStoreRefMutationPlan`。它线性消费
同一owner、已经核对的success Receipt layout与紧随其后的Ref layout，从Ref next cursor继续生成Allocation tree与
transaction；成功一代的唯一物理顺序是
`Receipt -> Ref(可为0页) -> Allocation -> transaction`，跨segment时把新header按实际offset并入ordered write
set。transaction同时承诺new Receipt/Ref roots，inactive anchor只能在第一次Flush之后发布。planning失败清零
Allocation scratch并归还owner；第二次Flush前不得promotion、回复Success或让下一mutation观察新generation。

promotion按source proof的真实entry class更新relation：RefCAS create加一、tombstone减一、replace不改business
Ref数，sequence由proposed anchor generation唯一派生；ObjectPut claim insert只加一项internal claim、sequence
固定为1、business Ref数不变，并把完整record的page charge加到global logical charge；ObjectRelease则做严格
相反的claim/charge更新。三者都保持Object root和object record数不变。
物理claim不能按“整棵旧树已替换”粗略轮转：只有Receipt/Ref认证source path页降为base，仍被new root引用的旧
sibling/subtree页继续是`current|base`，new COW页是`current`。root collapse复用的旧child也属于后者；empty root
则没有current Ref页。这个区分由owner内的exact source path决定，不接受caller提交retained-page列表。

完整plan将持久化动作分成明确的三类数据形状：按物理offset严格递增的write set（新segment header及本次涉及的
Receipt/Ref/Object/Allocation等页），独立transaction page，以及独立inactive-anchor page。受信raw-store runtime只能执行
`Write(write set + transaction) -> Flush -> Write(inactive anchor) -> Flush`；shared plan不持有Block endpoint、
不执行I/O，也不能证明Flush发生。只有第二次Flush成功边才能消费plan调用`promote_after_durable`，把内存
physical ledger推进到新代；此前旧owner不能与plan并存。promotion重新绑定transaction的domain/operation id/
request digest、base/proposed四棵root、write-set digest和anchor intent，并把上一代完整Allocation tree与被
替换的Receipt path从current降为exact base、移除旧transaction、登记新页为current。Receipt-only promotion
不得改变Object/Ref roots、业务ref/claim计数或logical charge。RefCAS、claim-creating ObjectPut与ObjectRelease
成功共用上述Ref-mutation plan，但不能互换terminal：RefCAS只接受success sequence，ObjectPut只接受
`Deduplicated`且必须携带absence path与existing-object authority，ObjectRelease只接受authority派生的new
domain charge。ObjectPut必须先关闭current Object存在/缺失与调用domain claim存在/缺失的四态；只有
Object与该domain direct claim都已经存在并被同代authenticated roots和完整磁盘record联合证明时，
`Deduplicated`才是合法的无Object/Ref变化成功。其余成功状态仍需要对应的Object record、Object tree或Ref claim
COW，不能借Receipt-only plan伪装成功。

BootSession、Receipt-only以及后续成功型business plan必须实现同一个authority-free durable-generation
表面，只暴露上述write-set renderer、transaction offset/page与inactive anchor offset/page。生产raw-store只保留
一个泛型commit函数消费这个表面；禁止为不同operation复制Flush顺序、建立第二条anchor发布路径，或让trait
本身持有Block endpoint。这样“先数据后事务、第一次Flush、再anchor、第二次Flush”只有一份生产实现。

三类业务plan还各自提供同构的`recover_before_device_effect(self)`可信边界，而不把恢复权放进上述公共
durable-generation trait。它只取回plan线性持有、尚未被磁盘效果取代的原`RawStoreAdmittedGeneration`；
shared core和plan本身都无法观察外部Block I/O，所以这个方法与`promote_after_durable`一样不是自证authority，
只能由正式raw-store root的唯一writer控制流调用。合法调用边严格限定为：本次plan创建后没有任何一笔Block
`Write`返回typed `Success`，且第一笔write尝试返回provider明确保证尚未发布设备效果的`Cancelled`或
`Unavailable`；单看`Unavailable`状态码或“没有收到Success”均不是该保证，阶段约束见[Device §6.1](../system-services/device-and-resource.md)。`QueueExhausted`只能在原invocation absolute deadline内重试同一请求；kernel transport/delivery
错误、malformed reply、`DeviceError`与`CompletionUnknown`都不能作为恢复证据。成功恢复后，root必须先把
mounted空槽填回原owner，再清零Receipt/Object/Ref/Allocation authoring scratch，最后凭exact commit ticket把
stream从`CommitPrepared`退回`Staging`并返回对应普通失败。这个方法不得出现在BootSession plan，也不得在
任何成功Write、transaction写入、Flush或anchor写入之后调用；一旦首个Write成功，后续失败只能fail-stop，
由下一次mount选择最后durable anchor并清理未引用尾部。裸`into_admitted_generation`、可复制rollback token或
把“尚未发生设备效果”作为调用方布尔参数传入都会扩大伪造面，禁止采用。

这里的operation deadline不能被provider内部滚动续期。首次等待到期或ClockEpoch失效后，root可以只为同一个
已经发出cancel的Invocation申请一次有界cleanup/reap grace，用来观察其唯一terminal、取得结果并关闭本地
Invocation引用；这个cleanup deadline不进入Block request/descriptor，不允许发起新的Invoke、Write、Flush或
`QueueExhausted`重试，也不能改变原operation deadline。cancel与完成竞争时，可以在cleanup grace内接收该原
Invocation已经形成的typed终态以完成资源回收，但一旦进入cleanup阶段，该结果不得重新暴露成业务`Success`或
`QueueExhausted`：只读操作向上返回原deadline终态，任何已经发出的Write/Flush按效果未知fail-stop。若这一次
grace仍到期、epoch再次失效或终态无法规范取得，同样fail-stop并由Process生命周期回收剩余Invocation，禁止
再次读取Clock生成第二个grace。原deadline终态也只能在terminal已观察、result已Take、Invocation handle与
control snapshot都已成功Close后返回；其中任一步失败都属于custody不完整并必须fail-stop。由此“晚收割既有
结果”不会被解释为“延长业务I/O期限”。

运行时对author/layout/complete-plan失败的分类也必须闭合：只有在所有输入都来自同一authenticated owner、
typed authorization和core派生的next cursor以后，由placement返回的`InvalidAllocationCursor`表示本代没有足够
committed data slot，可以在零I/O下清scratch、恢复owner与ticket并返回`ResourceExhausted`。`CapacityOverflow`、
`TreeWalkCapacity`、`AllocationWrongState`、generation/root/digest/identity/layout不一致以及所有其他
`RawStoreFormatError`都表示实现或mounted closure漂移；即使typed planning failure能机械归还owner，也必须先
把owner放回唯一mounted空槽并显式scrub，再fail-stop，不能把它们降格成容量不足或普通重试。

domain charge与anchor中的physical charged bytes是两本账。前者按该domain持有的distinct object claim计算：
`record_pages * 4096`，包含一个header页和至少一个payload页；同一domain重复put同一object不重复计费，另一
domain命中全局去重仍须建立自己的claim并承担同样logical charge。Ref tree内部claim key使用
`(base_domain | 2^63, exact RawObjectId)`，value重复同一RawObjectId并把末尾u64固定为1；普通
`ReadRef/CAS`永远只在base domain中操作，不能伪造内部claim。`ReadObjectRange`和business Ref指向nonzero
object前，都必须证明同一base domain的claim已经存在；tombstone只删除business Ref。业务Ref的
`ref_sequence`不是leaf内自增计数，而是最近一次成功RefCAS的exact anchor generation；因此删除后重建即使
再次指向同一object也会得到更高sequence，不需要在Ref tree保留零object tombstone，也不会形成ABA。
Release必须扫描该domain的实际business Ref集合，证明没有entry仍指向目标后才能删除claim。实现可以维护从已验证claim/ref
重建的反向缓存，但缓存、计数或摘要都不是释放authority；这样不会制造一份可能和Ref tree漂移的第二真相。

mount同样不建立持久计费索引。current Ref tree先完成一次anchor-rooted全树关闭，使root、separator range和
first/last key成为完整事实；随后第二遍按key顺序扫描leaf。每个business Ref都以已经关闭的同一
Ref root执行exact lookup，要求存在`(base_domain | 2^63, referenced_object_id)`；lookup路径最多八页，
返回的claim必须与business Ref属于同一base domain并逐字绑定同一object。每个内部claim只计一次，必须命中
已经关闭的current Object root，logical charge使用Object leaf中已经验证过的`record_pages * 4096`。
最终relation closure绑定store、anchor generation、committed capacity、exact Object/Ref root、business Ref数、
claim数和所有domain的logical charge总和；
root pair已经承诺每个domain的精确分区，不再另存一份可漂移的domain charge摘要。运行时
`DescribeCapacity`按调用domain的连续claim区间重算，可保留可丢弃缓存，但回答与Release判断始终以当前
Ref/Object root为authority。M1 mount最坏读取复杂度为`O(ref_count * tree_height)`，额外内存保持常数级。

## 5. `SOSRAWST/v1` 最小接口

本节固定wire与durable semantics，但不自动授权caller。C3保留同一不变的codec/
receipt格式以挂载既有store，其domain binding集为空，因而下述全部业务handler对C3均不可达。
C4的新raw-store PackageRevision只能在四个domain、bounded staging、machine policy和十根
BootGeneration同时hard cut后开放这些operation；不存在C3只开放只读子集或保留隐藏
mutation capacity的兼容profile。

接口只使用 direct non-delegated Start。所有 hash/key 是四个 little-endian descriptor words；所有未用
word、attachment、reserved bit 必须为零。bulk Buffer 的 local mapping由kernel密封，provider对每次
调用都在副作用前观察、dispatch前重查、发布前/回复前终查。

revision 1 的request shape固定如下；`operation`是domain内非零`StoreOperationId`，不是Endpoint调用号或
调用方可选的domain。表中`RW Buffer`表示Borrow且最大rights为`Read|Write`，`RO Buffer`表示Borrow且最大
rights为`Read`。provider仍须从kernel observation取得实际mapping/range/custody，不能只信RawHandle tag。

| operation | inline words | descriptor words | attachment |
|---|---:|---:|---|
| `DescribeSession` | 0 | `buffer_offset` | 1 RW Buffer |
| `ReadObjectRange` | 0 | `object_id[4], object_offset, requested_bytes, buffer_offset` | 1 RW Buffer |
| `ReadRef` | 0 | `ref_key[4], buffer_offset` | 1 RW Buffer |
| `DescribeCapacity` | 0 | 0 | 0 |
| `BeginObjectPut` | `operation, total_bytes` | `expected_object_id[4]` | 0 |
| `WriteObjectChunk` | `operation, object_offset` | `chunk_bytes, buffer_offset` | 1 RO Buffer |
| `CommitObjectPut` | `operation` | 0 | 0 |
| `AbortObjectPut` | `operation` | 0 | 0 |
| `CompareExchangeRef` | `operation` | `ref_key[4], expected_object_id[4], expected_ref_sequence, desired_object_id[4]` | 0 |
| `ReleaseObject` | `operation` | `object_id[4]` | 0 |

`object_id/ref_key`不能全零；CAS只有`expected=(ZERO,0)`表示create，zero object与nonzero sequence或反向组合
都不是canonical请求；`expected=(ZERO,0), desired=ZERO`是不产生状态变化的伪CAS，同样拒绝。
`ReadObjectRange/WriteObjectChunk`单次长度非零且不超过64 KiB，所有offset+length必须
checked可表示；Begin允许zero-byte object但expected id仍是其完整nonzero内容摘要。unknown operation、
delegation、origin/current sender漂移、尾部脏word和错误Buffer类型在业务状态查询前拒绝；Session/Ref输出
offset加固定observation size也必须checked可表示。

provider status固定为`Success / InvalidRequest / NotAuthorized / NotFound / Conflict /
StaleOperation / ResourceExhausted / Cancelled / Unavailable`。它没有`CompletionUnknown`业务回复：一旦
mutation的设备效果无法证明，root必须fail-stop并保留Open session让下一次mount恢复，不能给client一个看似
terminal的结果。当前reply schema revision为2；mutation-id policy revision、两个observation的exact size和全部operation id一起进入
`ReadyContractDigest`；任一wire语义改变都必须形成新的contract。所有失败回复严格为零inline、零result
attachment；成功回复按原request operation唯一解释：

| provider status | value |
|---|---:|
| `Success` | 0 |
| `InvalidRequest` | 1 |
| `NotAuthorized` | 2 |
| `NotFound` | 3 |
| `Conflict` | 4 |
| `StaleOperation` | 5 |
| `ResourceExhausted` | 6 |
| `Cancelled` | 7 |
| `Unavailable` | 8 |

| operation | success inline words |
|---|---|
| `DescribeSession` | `anchor_generation, 256` |
| `ReadObjectRange` | `total_object_bytes, copied_bytes` |
| `ReadRef` | `ref_sequence, 56` |
| `DescribeCapacity` | `committed_capacity_bytes, domain_charged_bytes` |
| `BeginObjectPut` / `WriteObjectChunk` | `accepted_prefix_bytes, total_object_bytes` |
| `CommitObjectPut` | `anchor_generation, New(1) / Deduplicated(2)` |
| `AbortObjectPut` | volatile stream已取消时`0, 0`；已耐久时原`anchor_generation, New(1) / Deduplicated(2)` |
| `CompareExchangeRef` | `anchor_generation, new_ref_sequence` |
| `ReleaseObject` | `anchor_generation, domain_charged_bytes` |

同一组inline数值只能结合产生它的原request解释，result attachment始终为零；request中的Borrow Buffer通过
原Invocation journal归还，不作为reply attachment再次发送。client decoder必须持有完整原request，而不能只
传一个operation id：`ReadObjectRange`只接受`copied=min(requested,total-object_offset)`且
`object_offset<=total`；Begin回复的total必须等于请求；新chunk的Write回复prefix必须等于
`object_offset+chunk_bytes`，已写范围的exact retry则返回当前更大的accepted prefix；Abort的零/非零二态必须
分别满足两字全零，或合法generation加commit disposition。Ref CAS成功必须满足
`new_ref_sequence == anchor_generation`且严格大于request的
expected sequence。CAS的desired object id允许按§5.3取ZERO表示tombstone，expected sequence不得为
`u64::MAX`。这些检查发生在任何业务结果被上层采用
之前。

provider侧的Buffer范围只能由完整decoded request与kernel-minted `BufferLocalWindowObservation`联合形成
不可复制的`RawStoreBoundBufferWindow`。该authority-free fact绑定exact provider-local handle、原request、baseline
observation、checked local address和本次最大transfer bytes；RW输出必须观察到exact `Read|Write`，RO输入必须
观察到exact `Read`，scalar operation、范围越界、地址溢出或访问模式漂移都不能生成fact。后续重查只能把
fresh observation与baseline逐字段全等比较；重查消费旧fact，只在全等时返还，不能用fresh GVA/length/access
刷新既有fact或在失败后继续使用旧GVA。它不持有Buffer、
Invocation或copy authority；生产root仍须从同一live envelope保留handle与deadline，并且只描述fact给出的
exact handle。

`DescribeSession`写入exact 264-byte little-endian `RawStoreSessionObservation`：

| offset | bytes | field / invariant |
|---:|---:|---|
| 0 | 8 | magic=`SOSRSES2` |
| 8 | 2 | observation revision=2 |
| 10 | 2 | encoded size=264 |
| 12 | 2 | session state：Open=1，RecoveredOpen=2；Closed不可发布 |
| 14 | 2 | zero |
| 16 | 4 | logical block bytes：512/1024/2048/4096 |
| 20 | 2 | raw-store format revision |
| 22 | 2 | zero |
| 24 | 32 | store id |
| 56 | 8 | live capacity bytes |
| 64 | 8 | committed capacity bytes |
| 72 | 8 | physical charged bytes |
| 80 | 8 | anchor generation |
| 88 | 8 | session sequence |
| 96 | 8 | last clean session sequence |
| 104 | 8 | unclean recovery count |
| 112 | 32 | current Allocation root digest |
| 144 | 32 | current Object root digest；空树为zero |
| 176 | 32 | current Ref root digest；空树为zero |
| 208 | 32 | current Receipt root digest；空树为zero |
| 240 | 8 | live page count |
| 248 | 8 | charged page count |
| 256 | 8 | 当前 anchor 的 remaining allocatable bytes，4 KiB对齐；不是预约 |

它不包含root offset、LBA、segment或物理设备信息。`ReadRef`写入exact 56-byte
`RawStoreRefObservation`：offset 0为8-byte magic `SOSRREF1`，8为u16 revision 1，10为u16 size 56，
12..16必须全零，16..48为nonzero object id，48..56为nonzero ref sequence。成功inline中的anchor/ref
sequence必须分别与解析后的observation全等；reserved byte非零、长度漂移、失败携带scalar、Success携带不符合
原request的数值或observation/inline漂移，client都按非规范reply拒绝。共享ABI和Native runtime只提供这一套
typed decode/commit路径；commit helper再次核对原request本身canonical且reply绑定同一operation，不提供临时
兼容编码。

C3 machine/root contract固定canonical root index 4、五槽InitialHandlePlan和两个不同
bulk profile：profile 1把block-read mapping以`WriteTransferred`交给block provider，profile 2把
block-write mapping以`ReadBorrowed`交给provider；两者都绑定slot 3的exact block client且各为一页。
profile helper本身不构造Buffer或选择mapping，只有root ELF producer证明两个不同的
完整`ZeroedPrivate RW+NX` mapping后，BootServiceSet policy才能接纳它们。C3 producer
只接受`__scriptos_raw_store_read_buffer_start`与
`__scriptos_raw_store_write_buffer_start`两个互异的唯一global absolute symbol；两者必须分别
命中不同的exact一页zero-file-byte load mapping。C3 ELF不存在staging symbol或第六个
`PT_LOAD`，formal gate固定五个`PT_LOAD`和两条zero-file-byte RW mapping的exact形状。
正式entry按以下fail-before-Ready顺序执行受权bootstrap：

1. 校验EntryContract并读取BootMonotonic；通过slot 0的exact `ProcessSelf v2.1` handle取得sealed boot
   context，只接受当前raw-store role并把generation/SYSTEM workspace保存进唯一长期owner；
2. 以不同的nonzero request id和profile key向SYSTEM MM申请read/write Buffer；Pending、调用deadline与
   clock epoch换代只在D131的4次attempt总预算内重试同一request，其他失败终止本root；
3. 逐枚要求typed success返回的Buffer handle、owner GVA和长度分别精确等于producer验证过的两个mapping
   与一页长度；返回另一种MM结果、交换/合并GVA或大小漂移全部按ABI错误失败；
4. 通过slot 3的exact block Endpoint发起无descriptor/attachment的`DescribeNamespace`，只接受typed
   success，并用`RawStoreGeometry`执行块大小、checked容量乘法与16 MiB最小容量门。

两枚Buffer Rust对象保持ELF-local，linker只发布用于offline producer的absolute start/end marker。
formal ABI门同时检查System V OSABI、PIE、零重定位、两条bulk映射与package重建。
bootstrap之后，
正式entry以live geometry把每个4 KiB绝对offset checked换算为
logical LBA与block count，用read Buffer的canonical Borrow descriptor逐页执行block `Read`。每次页面只有在
Invocation terminal、typed scalar-free Success、TakeResult和Close全部完成、`WriteTransferred` custody回到
owner后才可观察；timeout/cancel/QueueExhausted只可在归还后重试同一只读页。Anchor A/B先分别复制到独立
4 KiB栈页再做strict newest selection，避免复用Buffer覆盖选择输入；随后`[8192, 1 MiB)`恰好按254个递增
4 KiB页流式通过`RawStoreReservedPrefixVerifier`，任何缺页、越界、乱序或非零byte均失败。

完成reserved-prefix后，正式entry先执行1 GiB committed-capacity machine门，再用ELF静态ledger的exact
segment前缀和唯一静态337项tree journal驱动selected Allocation root。walker的每个request都经同一受权
block `Read`闭合；每个walked internal/leaf page先登记物理role，leaf随即逐项请求全部segment header并核对
连续index、store/generation、header digest、live/charged count，最后只有tree closure与inventory同时完成才
返回仍持有exact scratch的physical ledger。walker在每次返回前重置；ledger完成或丢弃时清零segment前缀。

formatter generation 1只能再经独立`finish_formatter`关闭全零transaction/write-set形态。其他generation则
读取selected anchor声明的last-transaction页，用active A/B页而不是调用者重建数据执行
`bind_selected_raw_store_transaction`，并且只在Allocation closure已经关闭后把transaction page登记进同一
physical ledger；transaction offset/digest、目标anchor slot、全部proposed anchor facts、base roots和write-set
摘要任一漂移都会在Ready前失败。transaction绑定后，若base Allocation root与current不同，entry会用同一
静态walker完整读取并登记base Allocation；同根形态由physical ledger把已证明current claim原子升级成
current/base共享，不重读也不重复计
live page。随后Object current/base root进入两个独立337项DFS journal：空root直接闭合，同根只走current一遍，
异根则按`RawStoreObjectMergeVerifier`的双leaf窗口交错推进，不能先读完整一侧再缓存全量entry。每个current
leaf entry只有在base有序前缀足以判定existing/new后才签发merged fact；entry声明的header页经受权block
`Read`、strict `RawStoreObjectHeaderView`校验，再用同一header同时登记current record的header/payload物理槽和
existing/new merge归属。mount阶段不预读payload：header内逐页digest和完整object id留给真正对象读取校验，
但record的连续性、segment generation、created generation、跨role alias与逐段live预算已经闭合。

current tree关闭且实际header数与leaf entry数全等后才能关闭current-record门；base tree也走到closure、全部
current entry完成分类后，merge closure才进入同一physical ledger。随后current Ref tree逐页复制到唯一4 KiB
栈scratch再交walker，因而leaf fact在复用block Buffer执行lookup期间仍然稳定。每个current Ref entry都必须以
已经闭合的current Object tree closure创建`RawStoreObjectLookupVerifier`，从root开始重读最多八层exact
offset/digest path并返回同一object id的root-bound entry；不存在、越界、路径摘要漂移或把base-only object
冒充current对象都会失败。只有current Ref tree closure和实际entry lookup数全等后才关闭ref-binding门；base
Ref异根随后只为physical current/base union完整遍历，同根由current walk一次关闭双方。

Receipt采用相同的一页稳定副本遍历current tree，但业务transaction的receipt fact必须延迟到完整current tree
closure之后提交。walker只暂存与`(store_domain_id, operation_id)`精确匹配的一条root-bound entry；B+tree key
唯一性与本地duplicate门排除第二条，ledger随后再核对request digest、operation kind、anchor generation及
current/base Receipt root确实发生了业务提交要求的变化。非业务transaction不消费receipt entry，只接受共享
核心已固定的current/base root不变关系；base异根仍需完整遍历并最终会在联合finish失败。当前entry在Ref和
Receipt关系闭合后，非formatter generation直接以仍持有segment scratch的同一physical ledger创建
`RawStorePhysicalWriteSetVerifier`，不能另建manifest或接受调用方提交的页清单。verifier严格按segment与页内
offset升序扫描：本generation激活的segment header沿用Allocation阶段已经重读并绑定的header digest；所有
`current && !base` tree page再次经受权block `Read`核对exact kind、offset、segment generation与page digest；
所有new object record再次读取header，核对连续record slots后从该header的已认证digest table原子加入header与
payload pairs。payload bytes仍按前述策略留给真正对象读取，不在mount阶段伪称已读回。selected transaction、
anchor和base-only页不进入write-set。只有扫描到完整物理集合、transaction声明的count/digest逐项全等，且同一
ledger再次核对全部tree/record/ref/receipt门与每段live/charged exact，`finish_generation`才签发
`RawStoreAdmittedGeneration`；它内含可复制的`RawStorePhysicalPageClosure`，但继续独占原exact segment
ledger，供下一代allocation COW/session authoring使用，不能清掉后再走第二套全盘恢复。formatter generation 1
同样只由`finish_formatter`产生这个owner，其closure使用对应的零transaction/write-set pair。任一失败或owner
最终drop都会清零exact segment scratch，不能留下部分可复用mount事实。

当前entry已经从保留exact ledger的`RawStoreAdmittedGeneration`生成唯一BootSession Open/RecoverOpen COW
计划，并用write Buffer的`ReadBorrowed`投影执行真实block提交：严格offset升序写全部write-set页、写
transaction、第一次Flush、写exact inactive anchor、第二次Flush。每次Write/Flush只有typed Success才推进；
仅provider明确返回QueueExhausted或Cancelled时重试同一请求，CompletionUnknown、device error、malformed
reply、snapshot/invocation关闭不确定或其他kernel错误均在当前阶段失败，不换slot、generation、operation id或
request digest。若control snapshot关闭失败但Invocation已经创建，root会先等待、TakeResult并关闭该
Invocation，再报告失败，不能丢弃一个可能产生设备效果的调用。

**D131启动重试预算**：上述Ready前的每个MM请求、单页Read、单页Write和Flush最多4次attempt，
含首次调用；每次使用既有有限request window，总预算不随新的Invocation或Clock读取重置。
同一逻辑操作保持原request id/profile/page/请求内容；每次完整失败清理后才可继续已有的retryable分支。
第4次仍需重试时直接按当前bootstrap stage报告ResourceExhausted/ReadyFailed，不再发Invoke或yield。
Write/Flush的CompletionUnknown、非规范回复、未闭合custody/handle仍立即失败；4次预算不增加重试资格。
ReadyContract v2编码这一固定attempt ceiling，生成的machine profile必须重建；Ready后的original-deadline
规则不变。该上限只约束attempt倍数，整个mount逻辑I/O与审计spool仍需独立资源证明。

BootSession计划现在会线性消费base owner。第二次Flush成功后，正式root才在private trusted edge消费整个
计划并原地晋升同一physical ledger：先完整预检proposed anchor/transaction/write-set、每段header/state/
claim和live/charged总量，再把已经证明不会失败的结果提交回唯一ledger，最后返回绑定新generation的
`RawStoreAdmittedGeneration`。所以旧owner不会在plan旁边继续存活；预检或提交错误会drop计划并清零完整
segment scratch，也不会留下half-promoted owner。需要注意，`promote_after_durable`本身仍是authority-free
机制，它不知道Flush是否真实发生，只有root的第二次Flush typed success控制流提供这个时序事实。

C3 entry把晋升后的唯一owner装入长期服务状态时，同时密封空domain
binding、零长put arena与零长stream table。`publish_ready_and_serve`线性消费该owner：
Ready失败先显式drop并清理owner，Ready成功则立即进入唯一receive/reply循环；任何caller
都在resolver边界得到`NotAuthorized`，不会触发只读、mutation或staging路径。C4必须以新
PackageRevision/ReadyContract把十条operation、四domain和四槽staging一次性装入同一owner；
不增加第二mount owner、只读过渡profile或双dispatcher。

正式切换只能由完整`RawStoreServiceOwner`线性消费自身进入`publish Ready -> serve`：Ready以前完成owner构造、
全部字段复核和所有可能失败的初始化；`boot_root_ready`成功以后下一条控制流只能进入这个owner的串行
wait/Receive循环，不能再分配运行时状态、重新mount、替换owner或安装第二套dispatcher。Ready提交失败时仍属于
pre-Ready，root先显式销毁并清理完整owner，再报告typed Ready failure；Ready已经成功后，任何完整性漂移或
未知设备效果都只能走正式`ProcessExitDeclare`并保留Open session供重启恢复，不能再报告Ready失败。

每轮服务固定为`wait(Endpoint.RequestAvailable) -> Receive -> identity/domain -> decode -> dispatch -> Reply`。
wait和Receive可各自使用`RAW_STORE_RECEIVE_WINDOW_TICKS`生成短控制面deadline；一旦Receive成功，全部业务处理、
下游block调用、Buffer观察与终查都只能继承同一信封中的absolute deadline。root在同一栈帧保留exact Reply
handle与完整kernel-decoded envelope，先要求`origin == current_sender`并只经owner的resolver取得domain；失败时
不得读取tree、绑定Buffer、修改stream或触碰mutation scratch。随后才解码request，并把同一个decoded request
保留到Reply commit，禁止handler分别接收可漂移的operation、caller、deadline或Buffer selector。

非规范请求的失败回复不能伪造一份canonical request。Receive信封中的operation只有属于ReadyContract固定十项
时，才可与shared构造的scalar-free `InvalidRequest`或`NotAuthorized` failure一起进入专用窄Reply helper；
该helper拒绝Success、非零result或operation漂移。未知operation若穿过machine Endpoint policy到达provider，
表示BootServiceSet policy或kernel dispatch闭包已经损坏，root必须fail-stop。正常success以及decoded request后
产生的普通失败仍使用完整request-bound Reply helper，使operation与result逐字配对。

Reply没有第二个业务deadline。Reply赢得terminal后结果正常发布；deadline、Cancel、`StaleHandle`或
`AlreadyCompleted`先赢时，root只接受这个终态并继续持有当前promoted owner，不能回滚已经durable的mutation，
也不能撤销已经完成的caller Buffer copy。丢失mutation reply由同operation的Receipt replay恢复；copy后的唯一
后继仍是Reply，不能再执行可能普通失败的检查。其他Reply错误、missing Reply handle、非规范Receive success或
owner处于空槽都表示运行时边界损坏并退出进程。

当前authority-free核心已经固定base/claim domain类型、claim leaf canonical marker、
`ReleaseObject` request/reply/transaction/receipt编码、十项operation顺序及磁盘Receipt的
closed status/result形状。这些格式与mount/recovery证据不等于C3已授权业务caller，也不等于
C4 runtime-ready。在C4新generation的exact domain binding、staging、production adapter、回复丢失/
first-publication闭包、signed producer与QEMU fault matrix同时到位以前，Object/Ref业务路径仍是
不可达实现输入，不得宣称Package Store或normal workspace可用。

### 5.1 只读操作

- `DescribeSession`：一个 RW Borrow Buffer，写入 canonical `RawStoreSessionObservation`。内容包括
  store id、format revision、logical block bytes、committed/live capacity、anchor generation、session
  sequence、Open/RecoveredOpen、unclean recovery count、root digests和空间统计；不含physical LBA。
- `ReadObjectRange`：descriptor=`object_id[4] + object_offset + requested_bytes + buffer_offset`，一个 RW
  Borrow Buffer。单次最多64 KiB；provider先从长期generation owner保存的current Ref/Object tree closure
  分别完成同domain internal claim与Object entry的exact lookup，再把entry绑定到exact header。即使只请求
  一个区间，也必须顺序验证对象全部payload page digest、zero tail与whole-object id；最多把命中的64 KiB
  暂存在provider-private transfer scratch，全部验证成功并再次核对调用者Buffer local window以后才一次复制。
  transfer scratch是长期owner独占的exact 64 KiB普通private BSS，不占用四个ObjectPut staging slot，也不新增
  mapping、Handle或持久格式；互斥的只读结果、Receipt path下降和Chunk输入快照顺序复用同一块scratch，绝不
  并发借用。range verifier、各操作终结或owner销毁时必须清零已经暂存的字节。任何复制前失败都不得改变
  调用者Buffer。`object_offset == total_object_bytes`成功复制0 bytes，超过末尾则是
  `InvalidRequest`。回复`[total_object_bytes, copied_bytes]`。知道全局content hash本身不授予跨domain读取权。
- `ReadRef`：descriptor=`ref_key[4] + buffer_offset`，一个 RW Borrow Buffer。成功写入固定
  `RawStoreRefObservation(object_id, ref_sequence)`，回复`[ref_sequence, observation_bytes]`。lookup key固定为
  `(caller domain, ref_key)`；返回fact必须绑定长期owner的current Ref root并且是低63位business domain，
  internal claim永远不能通过这个接口投影。该generation的完整relation closure已经证明每个business Ref都有
  同域claim，读取路径不得用可漂移反向缓存替代这个closure。
- `DescribeCapacity`：零 attachment，成功回复`[committed_capacity_bytes, charged_bytes]`。调用方只能
  看到自己domain的charge；system/others/own聚合由上层空间服务生成。provider从已关闭的current Ref
  closure对`caller_domain | 2^63`的最小key做一次认证root-to-leaf descent；读完leaf仍未越过domain时，
  通过固定深度parent path重读exact internal页并下降到后继leaf。越过domain立即结束，空区间返回0。每个claim再从current Object
  closure exact lookup并按`record_pages * 4096`checked累加。区间扫描发现的canonical object-id集合与完成
  Object绑定的集合分别摘要，count/digest必须全等，调用层不能跳过中间claim或拿另一domain的对象补数。

长期generation owner必须保留mount时已经关闭的current Object/Ref tree exact closure，包括root、页/leaf
计数与canonical首尾key；运行时lookup不得由root pair临时伪造一个缺失range证据的closure，也不得重用base
tree。closure、entry、header、payload与staged bytes都只是authority-free data fact，调用者身份、Buffer
custody、I/O Endpoint和最终Reply仍由同一个长期service owner联合持有。纯读取事实本身不发布Ready；正式实现
只有在十条operation全部装入该owner以后才通过同一Ready联合门开放Endpoint，不能从任一lookup helper旁路发布。

运行期的下游block调用继承Receive信封中的同一个absolute deadline；为block descriptor建立
ControlBuffer snapshot时也必须使用这个deadline，不能在provider内部重新读取Clock并得到一个更晚的窗口。
只读路径遇到`QueueExhausted`只能在该deadline内重试同一请求；typed Cancel、deadline耗尽或ClockEpoch失效
返回raw-store `Cancelled`。`DeviceError / CompletionUnknown / Unavailable`发生在结果仍只位于provider-private
scratch、尚未触碰caller Buffer时，可以丢弃scratch并返回`Unavailable`；它们不等价于mutation未知效果。
block拒绝已经sealed的raw-store owner、reply非规范、页身份/摘要/树关系漂移或owner内部range不可能成立，都
表示authority或持久闭包损坏，root必须按正式ProcessExitDeclare路径退出，不能降级成`NotFound`、空结果或
新的Ready失败报告。

需要在清理owner-private scratch后才能退出的调用链，不得让底层block helper直接执行no-unwind fail-stop。
底层必须把普通provider终态与transport/protocol/authority损坏分成typed结果，逐层交回仍持有verifier、path、
payload或authoring scratch的最外层owner；该owner先显式丢弃borrowed facts并清零对应scratch，再分别返回普通
失败或调用正式退出路径。只读路径与mutation路径可以在最外层采用不同terminal策略，但不能为此复制Block
调用循环，也不能依赖Rust `Drop`替代显式清理。

只读结果发布的唯一可失败终查位于复制之前：provider先消费旧window fact，以同一request deadline重新取得
exact handle/GVA/length/access observation并全等revalidate，然后在Endpoint仍持有caller Buffer custody时执行
一次`copy_nonoverlapping`。复制之后不得再发起可能返回ordinary failure的service检查；下一步只能提交同一
Invocation的typed Reply。这样deadline或revocation不会在caller bytes已经改变以后被伪装成“零副作用失败”。
Reply与cancel竞争仍由IPC terminal-state machine裁决，不能靠第二次Buffer describe回滚已经复制的字节。

range walker返回的leaf view只借用provider-private稳定页；root在复用block-read Buffer执行Object lookup前必须
先把该leaf复制到独立4 KiB scratch，并在处理完view后才能覆盖。M1不保存per-domain charge表；未来允许缓存
上述closure，但缓存只按`(store id, anchor generation, Ref/Object roots, domain, claim-set digest)`命中，丢失
后必须能从current roots重算，且不能成为授权或Release判定来源。

### 5.2 不可变对象流

对象最大256 KiB，地址固定为
`BLAKE3("ScriptOS RawStore Object v1\0" || exact payload bytes)`。上层对象类型必须在payload自身做
canonical domain separation；raw store不维护第二套可扩展kind registry。

- `BeginObjectPut(operation, expected_object_id, total_bytes)`：`total_bytes <= 256 KiB`，建立唯一
  in-flight append owner，不产生durable成功；
- `WriteObjectChunk(operation, object_offset, bytes, buffer_offset, ReadBorrowed Buffer)`：offset必须等于
  当前前缀，单次最多64 KiB。相同offset/length/content digest重试返回同一前缀，漂移拒绝；
- `CommitObjectPut(operation)`：完整长度、whole-object hash、每4 KiB payload digest、zero tail与磁盘
  读回全部一致后，构造object header、COW object index、operation receipt和transaction page。只有
  data/metadata flush成功且inactive anchor再次写入并flush后才回复
  `[anchor_generation, disposition]`，其中disposition只允许`New`或`Deduplicated`；
- `AbortObjectPut(operation)`：仅关闭未提交owner。已经durable的operation返回原receipt，不能删除对象。
- `ReleaseObject(operation, object_id)`：只释放调用domain的direct claim。对该domain的完整business Ref
  范围做有界扫描后仍发现引用时返回`Conflict`且零修改；成功删除claim、扣减exact logical record charge，并持久回复
  `[anchor_generation, domain_charged_bytes]`。全局Object record只有在cleaner证明所有base domain都无claim、
  没有current/base/in-flight引用后才可回收；Release本身不伪称物理空间已经同步缩小。

正式raw-store owner必须从decoded `ReleaseObject`与provider-selected domain直接派生并保留完整typed release
intent，不得只留下generic request digest。Receipt admission仍先于business tree读取：Replay只经shared canonical
validator返回原terminal，Stale不写盘，Fresh保留Receipt path后才下降current Ref tree中的exact internal claim。
claim不存在必须提交耐久`NotFound`；claim存在则保留其唯一delete path，并完整扫描同一base domain的business
Ref range。只有full-scan closure可以宣称未引用；发现任一指向target的entry时销毁delete source并提交耐久
`Conflict`。这两个失败都保持零result scalar，不得返回current Ref、charge或Object细节。

无引用后，runtime从同一admitted generation取得target Object entry，并完整扫描该domain的internal claim range
重算logical charge。claim-range verifier返回的leaf view借用稳定页；在嵌套Object lookup复用read-side bulk page前，
root必须先把该leaf复制到当前没有Block Write在途的唯一owner-private write-side页，并让本leaf内全部claim逐项绑定
exact current Object entry后才允许覆盖。target claim已存在但target Object缺失、任一claim/Object value漂移、
closure/root/domain/generation不一致或charge无法checked派生均是完整性失败，不能降格为`NotFound`。这一步复用
现有两枚bulk页与串行owner，不新增release scratch、charge cache、反向索引或第二份授权事实。

`authorize`必须一次消费claim delete path、target Object、完整无引用closure与完整domain-charge closure，并由
core唯一派生new domain/global charge。随后沿通用Ref-mutation流水线形成Receipt layout、必要的left-boundary
实际读取、Ref layout、完整generation plan与唯一two-Flush提交；terminal携带的success charge只能来自上述
authorization。finalizer只用promoted owner的generation与authority-derived charge构造reply，replay仍只验证
Receipt，不重扫business trees。promotion只删除internal claim并更新claim/charge计数，Object root、Object entry
和record physical claims保持不变；物理回收继续属于独立cleaner生命周期。

`BeginObjectPut`解码后必须立即生成并保留typed ObjectPut intent，把exact expected ObjectId、total bytes与
Receipt mutation identity放在同一个值里；active stream不能只保存通用request digest，再在Commit时从第二份
descriptor或调用者状态恢复语义。`WriteObjectChunk`如何分段不进入durable identity，但provider-private staging
必须在整个stream期间保持稳定，且不能把尚未形成完整generation的临时payload页当成current store数据。

Commit进入任何Object/Ref COW前，shared core只接受该typed intent与完整immutable staged page slice。空对象仍
恰好提供一张全零payload页；非空对象页数必须等于`ceil(total/4096)`且不超过64。verifier逐页检查unused tail
全零、复算payload page digest，并只对exact used bytes按顺序计算whole-object BLAKE3；最终ObjectId必须与intent
逐字相等。成功fact继续借用同一组页，使后续record author不能把已经验证的identity与另一组bytes拼接；它仍
不授予offset、block Write或generation publication authority。C4/M1 business profile必须使用下述staging custody与chunk
retry表，不能以裸全局BSS或提前写磁盘代替该边界。

C4/M1 staging是长期service owner内部的显式arena，不是磁盘临时对象，也不能因为底层字节
位于zero-file-byte private mapping就把BSS本身当authority。owner绑定exact mounted store id；
当代机器业务policy发布多少个互异base domain，service owner就为每个已发布domain固定一枚
256 KiB slot。domain只能占用自己的slot，一个不结束的上传最多阻塞自身，不得耗尽其他
domain的stream capacity。slot metadata与payload arena由同一不可复制owner联合管理；
RawHandle、caller GVA、workspace id和Buffer attachment均不得存入跨调用状态。

C3 exact profile发布零个base domain，因而`RawStoreServiceOwner`的arena与stream table长度
也恰为零，RootImagePlan不带staging mapping。这不得用一枚隐藏scratch slot、dummy domain
或编译期future binding替代。C4的新raw-store PackageRevision则一次性发布四个boot-sealed
base domain：Package、Identity、Credential与bootstrap assembler；新ReadyContract同时绑定
每slot 64页、总计256页/1 MiB、exact staging mapping和canonical domain order。
通用上限16不意味着C3或C4可预留未发布的slot。stream table消费严格数值升序的业务domain集合，
其长度必须恰等于slot数；boot caller的role/domain/operation-mask表继续只由Receive授权门消费。
M1业务域来自同一checked九caller raw policy，SYSTEM三个BootRoot授权行只是其中的subset，
不能替代九域stream/staging roster。该业务值投影先于ELF构建，不包含最终kernel批准值；
实际M1 ELF、Ready、grants与staging资源仍须由唯一机器provisioning共同批准并对账。
M1 RawStore root 的编译输入绑定同一九caller policy及实际provider/Audit/Package/Assembler role，
只由其中三个SYSTEM boot role派生授权行；九域各64页共576页，zero-file-byte Secret scratch tail
必须由实际ELF/linker bounds精确重建。新的M1 Ready digest域绑定原common facts、三boot行、
576页、actual provider role及九caller完整semantic/domain/operation mask。生成源码不含最终
kernel或全机摘要，后置从final topology重发逐字节对账；typed完整artifact builder同时核对
新Ready、角色、初始grant/Bulk与staging。此编译/工件值检查不授权普通SYSTEM/User请求。
编译端将同一`PROFILE.elf_metadata()`保留在原readonly/NX load的`.rodata`中；producer要求唯一
`__scriptos_m1_raw_store_build_profile` symbol及200字节完整相等，不新增mapping。其显式LE布局为：
8字节`SOSMRW01`、u16 revision1及6字节零保留、provider/Audit/Package/Assembler四个u64 role、
u32 caller count9及4字节零保留，再按semantic order排列九个16字节行（u8 caller、u16 mask、
5字节零保留、u64 domain）。它是Native源码/provenance批准范围内的编译值，不能独立成为authority。
M1 Ready v6为`BLAKE3(domain || common_digest || provider_role:u64LE || caller_count:u32LE ||
nine(caller:u8,domain:u64LE,mask:u16LE))`，其中common digest沿原RawStore资源与操作事实的
preimage使用同一v6 domain、三boot行和576页。C3/C4 Ready v4/v5保持原独立合同。

root只在BootSession第二次Flush与generation promotion完成后，才一次性消费promoted
generation owner，并把sealed boot context、live geometry、两枚exact block Buffer、受证明的唯一可变页
slice、本profile的arena/stream table、mounted store id及canonical domain集合装入同一个不可复制
`RawStoreServiceOwner`。构造会重核raw-store role、Buffer type/非别名、anchor block size与
committed-capacity上界；任一失败由既有Drop路径清空segment ledger、stream metadata与staging bytes，
不存在half-installed service state。这个owner暴露的`resolve_domain(ReceivedCallerIdentity)`是正式
Receive loop唯一caller→domain入口：kernel-authenticated `origin`必须先与`current_sender`全等，再由sealed
boot context投影domain，随后才允许解码request、接触tree、绑定Buffer或借用mutation scratch。Ready成功后
owner只在该串行循环内存活，不能重新mount或被第二个dispatcher替换。

slot只允许`Empty -> Staging -> CommitPrepared -> DurableReplay`。Begin必须先经current Receipt high-water
分类：Fresh才可把exact typed intent装入Empty或替换已经被更高operation覆盖的DurableReplay；同intent重试只
返回已有prefix，其他同domain Begin返回Conflict。Replay不恢复staging bytes，而是从authenticated Receipt安装
DurableReplay；Stale不触碰slot。generation在别的domain提交后会变化，因此Begin时的Fresh只是buffer-effect
前置门；slot记录见过的generation floor，之后不得用更旧Fresh倒退。Commit仍须针对届时current owner重新执行
一次admission，并把那次下降保留为Receipt COW source。

Commit request本身只有domain与operation，因此只能先从live slot取回此前保留的exact typed intent，再用该
intent对current Receipt root执行admission。stream owner不提供只收可复制`FreshMutation`的弱入口，而只消费
完整`RawStoreMutationAdmission`：Fresh生成的prepared值同时线性持有verified payload、exact Receipt COW path
和一次性ticket；Replay必须核对原Receipt并在generation不倒退后清零staging、安装同一DurableReplay；Stale
清零并删除已经不可能提交的Staging流。CommitPrepared或既有DurableReplay与这些结果不一致时属于service state
drift，不能用新的admission覆盖。由此Receipt path不会在payload冻结与generation planning之间变成调用约定。

长期service owner对admitted generation的持有是线性空槽，不是普通optional cache。稳定态下
`mounted` 必须为`Some(owner)`；只有Fresh Commit已完成Receipt readmission、payload冻结与
Object/claim四态授权，且马上要调用会消费generation owner的plan API时，才允许一次
`Some -> None`。这个None只能存在于同一单线程invocation的短事务内：pre-I/O planning的明确
容量失败必须从typed planning failure取回原owner，先做`None -> Some(original)`，再凭exact
ticket把stream退回Staging；完整plan已经成功形成、但第一笔Block Write收到上述typed no-effect终态时，
则只能消费plan的`recover_before_device_effect`取回同一个original owner，并按同样顺序恢复空槽、清scratch、
resume ticket；第二次Flush成功后只能用`promote_after_durable`得到新owner并填回空槽。任何其他路径观察到
None、试图覆写Some、丢失planning failure或pre-effect recovery中的owner，或在第一次成功Block Write之后
还原旧owner，都是authority损坏并必须fail-stop。不允许通过clone/copy、重挂载或第二个mount owner绕过这个
线性边界。

C4的read/write物理页、transfer/path暂存及服务栈统一为SystemSecret；raw必须在业务domain已知前
读取整页，不能在读入后按domain临时选择内存class。read/write两页均以WriteTransferred/RW转交block，
原TakeResult与Close成功前不得复用。公开CONTROL/RECEIVE/RESULT仍在Ordinary mapping，纯key/digest/
ledger authoring状态不包含object payload。scratch容量由实际ELF段和签名plan绑定，栈可随实际调用深度
增大。原0页ObjectPut staging仍是当前未激活四domain的事实，不能把新scratch当作staging权限。

Credential读取自己的持久记录时，原key 1/slot 2的MM窗口也必须保持Secret。临时§165把该窗口
接到exact raw provider，复用原WriteTransferred/RW与terminal归还检查；Credential到Identity的
key 2/slot 4仍为Ordinary公开响应页。分类来自完整root工件与MM sealed profile/live mapping，
请求payload不能指定或修改class。raw原Receive的role/domain/operation授权仍先于读取和输出，
四domain授权表与十一根整代启动继续C4联合投影，不由这个局部映射门代替。

Commit也不能复用上述64 KiB transfer scratch。最宽的`absent Object + absent claim`Fresh路径需要
同时保留Receipt、Object和claim三条各8页的authenticated root-to-leaf path，以及Receipt、Object和
Ref三类各最多17页的COW authoring metadata。这些内存由唯一service owner的exact mutation scratch
提供；C4按临时§164将原mutation/transfer合入一个独立Secret ZeroedPrivate段。mutation含非零
EMPTY哨兵，必须在入口完成类型初始化后才形成唯一可写借用，不能把NOLOAD零字节直接当有效Rust值。
Allocation authoring仍线性复用mount时已有的exact metadata scratch。它不新增
Handle、mapping或磁盘格式，不借用其他StoreDomain的staging slot，也不把三条borrowed path压回同一
buffer。scratch在owner构造的任何可失败检查前先清零；pre-I/O早退必须先丢弃所有借用值，
显式清零已访问path并把authoring page复位为`EMPTY`；owner销毁时再整体scrub。Begin的单条Receipt
high-water下降仍可与transfer scratch顺序复用，但它的borrow不得跨越invocation，也不得进入Commit plan。
verifier构造、步进、consume或finish检出完整性损坏时也必须在fail-stop之前显式scrub；ScriptOS的
`ProcessExitDeclare -> entry_contract_failure`是no-unwind路径，不能把Rust `Drop`当成清理证据。

Write先把caller Buffer的exact范围复制进provider-private至多64 KiB snapshot，并在复制前后逐字重查同一个
local-window observation；只有稳定snapshot才交给stream owner。`offset == accepted_prefix`时追加；
`offset + length <= accepted_prefix`时只与已经staged的同范围逐字比较，相等返回当前prefix，不相等拒绝；
部分覆盖prefix或跳跃写入一律拒绝。这样chunk边界无需进入durable digest，也不需要无界retry journal。
arena slot在首次占用、Abort、durable promotion和owner drop时完整清零；CommitPrepared之后禁止Chunk/Abort，
只有typed planning failure或完整plan在首个成功Write前取得的上述no-effect recovery，才可以凭exact commit
ticket退回Staging。第一次成功Write之后出现任何失败仍按全服务fail-stop处理，不能借stream状态伪造可重试。

Chunk snapshot复用上述64 KiB transfer scratch，而不是直接把caller GVA交给stream table。provider先用原
baseline fact终查，复制后再以同一deadline取得fresh observation并消费bound fact做第二次全等核对；第二次
核对完成以前不能改变accepted prefix或arena。无论第二次核对、stream append、exact retry还是typed拒绝如何
结束，本次snapshot prefix都必须在返回前清零。Begin的Receipt high-water下降只复用其中前exact八页；
`finish_object_put_begin`和所有ordinary I/O失败同样先清零path再返回。三种用途由单线程owner互斥串行，不能
为了复用这片内存让任一borrow跨Invocation存活。

完整prefix经whole-object verifier后，stream owner签发一次性commit ticket并冻结slot。只有同一ticket持有的
verified pages完成Receipt/Object/Ref/Allocation plan、两次Flush和generation promotion以后，slot才清零并保存
`(intent, anchor_generation, New|Deduplicated)`为DurableReplay。reply丢失时同domain的Commit或Abort可以返回这份
原terminal；进程重启后则从Receipt重新安装同一terminal。Abort一个Staging流返回`[0,0]`；Abort已耐久操作
返回原`[anchor_generation, disposition]`且绝不删除对象。没有active metadata的Chunk不能仅凭operation id重建
intent或字节，调用方恢复流程必须先重放Begin或查询durable Receipt。

Commit的current-state分类先从admitted generation的current Object root按ObjectId做authenticated lower-bound
descent。非空tree必须保留exact root-to-leaf pages与leaf insertion index，空root还要求current object-record
count为零。exact key命中返回current Object entry并清除path；真正不存在才返回Object COW可消费的typed
insertion path。调用方不能提供`object_exists`，也不能用普通lookup的NotFound替代absence path。exact entry的
payload长度若与typed intent漂移属于完整性错误，不能把已有immutable Object当成New重写。

若current Object与调用domain的direct claim已经同时存在，no-tree-change授权还必须把上述verified staged
bytes与同一代`RawStoreRefRelationClosure`、current Ref root下的exact internal claim、current Object root下的
exact Object entry以及完整读回并校验payload的`RawStoreObjectClosure`绑定。四者必须在store、roots、ObjectId、
payload bytes、record页数、header offset/digest和generation/capacity边界上逐字一致；claim sequence固定为1，
record不得跨segment或越过committed capacity。该typed fact只证明本domain已经承担这份对象的logical charge，
因此后续`Deduplicated`一代只能改变Receipt/Allocation/transaction/anchor，Object/Ref roots、计数和logical charge
必须保持不变。只有Object存在而claim缺失时仍须新增claim并计费，不能复用这个无树变化授权。

若current Object存在而该domain direct claim缺失，absence必须由admitted generation对current Ref root的
`(domain|2^63, ObjectId)` lower-bound descent证明。非空tree保留exact root-to-leaf page bytes与leaf insertion
index；空tree只在Ref计数和global logical charge均为零时形成空路径。若exact key存在，只允许canonical
`ObjectId -> ObjectId, sequence=1`并转入already-claimed分支；错误value/sequence是存储完整性错误。absence path
随后必须与同一typed intent、verified staged pages、current Object entry和完整object-record closure联合，
由record页数派生exact charge并checked-add到global logical charge。成功仍返回`Deduplicated`，因为系统没有重写
全局对象；但这一代必须执行Receipt+Ref+Allocation+transaction+anchor协议，新增一项internal claim并令claim
count加一。Object root、object record数和business Ref数逐字不变。此路径不得伪装为Receipt-only成功，也不得
为了复用代码构造一个假的RefCAS request；它只在typed proof闭合后汇入同一个Ref COW author。

若current Object与该domain claim都不存在，只有两条absence path绑定同一store、generation、Object/Ref roots
和typed intent后才能形成New authorization。该值继续借用verified staged pages，并保留Object path、claim path、
exact record charge与checked-add后的new global logical charge；它不携带caller-selected offset或Write authority。
Object缺失而claim存在没有修复型分支：mount admission的每项internal claim必须已经命中current Object root，若
运行时仍观察到这一组合就是完整性失败，不能提交New或Deduplicated Receipt。后续ObjectPut-New author只能线性
消费这份dual-absence authorization，再一次性关闭object record、Object COW、Ref claim COW、Receipt、Allocation、
transaction与anchor；在完整plan落地前不得先写staging pages或单独发布任一新root。

New record的物理布局已经固定为Receipt之后的第一段operation-specific数据。author先重放核对同一owner派生的
`ObjectPutNew` Receipt layout与dual-absence authorization，再从Receipt的`next_allocation_cursor`尝试放置完整
`header + 1..64 payload pages`。record必须连续且完全位于同一segment；若当前segment尾部剩余data slots不足，
游标直接前进到下一segment的data page 1，未使用尾部保持unclaimed、unwritten且不计入write set/charged bytes，
不引入padding page。由于record最多65页，每次这种对齐最多放弃64个尾部slot；v1 append generation不回填这些
空洞，空间复用只由后续segment cleaning/reclaim完成。若下一完整segment不存在、目标slot已占用、segment状态不是
Active/Free或generation溢出，布局在I/O前失败。

`RawStoreObjectPutNewRecordLayout`继续线性持有exact staged pages与两条absence path，只派生header offset、
segment generation、created anchor generation、header digest和next cursor。header逐项写入所有payload digest，
每次render再经strict object-header parser复验；payload renderer只能复制先前验证并仍被该layout借用的exact页。
它仍不是reservation或durable generation，不能单独交给Block Write。下一Object COW/Ref COW author必须消费这个
layout，并把record全部页纳入同一generation的physical claims和ordered write set以后才可形成提交计划。

Object index的New变更只有一种合法shape：消费上述record layout和其中仍被保留的authenticated Object
absence path，插入由record closure唯一编码的Object entry。不存在replace/delete入口；immutable ObjectId exact
命中早已转入dedup分类，不能在这里覆写。Object leaf容量为41项，internal容量为49项，split仍固定采用左侧
ceil-half；因此满41项leaf插入后必须形成21/21，若它原本是root则再生成唯一两项level-1 root。逐层split传播、
level-7溢出和最多17张authored metadata页都在placement前关闭。

Object COW页从record `next_allocation_cursor`按`leaf outputs -> copied parents -> optional split root`继续递增
放置，Active/Free generation、data-page-1入口、occupied slot与capacity规则和Receipt一致。每张leaf的新entry只
接受record layout的ObjectId、header offset/digest、payload bytes与record pages；internal child只能引用已经完成
digest的低层新页或保留的authenticated sibling。renderer随后交strict Object-tree parser复验。new closure按
`base pages - exact old path + authored pages`、`base leaves - 1 + leaf outputs`派生，empty root首次插入固定得到
一页一leaf。`RawStoreObjectPutNewObjectCowLayout`继续拥有record与dual-absence authority；它虽可重放record/
Object页，但仍不形成write authority，必须再完成同一claim path的Ref COW与完整generation plan。

New的claim insertion不能把第二条absence path重新导出成独立authority。Object layout只能被消费为一个
`RawStoreObjectPutNewRefCowShape`；其中私有Ref-author projection只借用原claim path的authenticated bytes和
derived index，不能单独构造、返回或替换Object owner。它复用与RefCAS/ObjectRelease相同的一套Ref COW
shape/encoder，但terminal固定为`ObjectPutNew`，新entry固定为
`(domain|2^63, ObjectId) -> (ObjectId, sequence=1)`，business Ref计数不变、claim计数加一。

Ref authored页从Object COW的`next_allocation_cursor`继续，而不是从Receipt重新起算；所以New的唯一前缀顺序为
`Receipt -> whole Object record -> Object COW -> Ref claim COW`。每次组合时core重新验证record与Object layout
均属于同一admitted generation和Receipt，再由common Ref algorithm重建root/closure。组合layout仍只是
authority-free bytes plan；Allocation、transaction、inactive anchor和physical claim/write-set全部闭合前，四段
中的任意一段都不得单独提交给Block服务。

完整New generation只由`RawStoreObjectPutNewPlan`消费上述组合layout与同一Receipt形成。唯一generation page
plan按offset合并segment activation headers、Receipt、whole record、Object、Ref和Allocation；record header与
payload的digest直接从仍被owner持有的verified staging重建，不接受caller提交的page fact。transaction同时绑定
新的Object/Ref/Receipt/Allocation四root、ordered write-set digest与exact ObjectPut request，inactive anchor仍只在
第一次Flush覆盖全部write set和transaction之后写入，并经第二次Flush后才允许promotion/Success。

promotion时旧Object authenticated path只保留`base`，旧Object tree中未被替换的sibling/subtree继续
`current|base`；新Object页为`current`。新record全部页为`current|merged`且不伪装成base，旧record继续
`current|base|merged`。Object record count与object-merge closure精确加一，其中existing count保持不变、new
count固定为一；Ref总项与internal claim count加一、business Ref不变，global logical charge只能采用先前由
record page count派生的值。promotion随后发布new Object/Ref closures并保留exact old current trees作为base；
任何计数、root、placement、write-set或transaction漂移都在内存ledger更新前失败。

Release success authority按固定顺序闭合，不能由一个“引用计数为0”标量代替：Receipt先签发Fresh；current Ref
root再对`(domain|2^63, object_id)`做exact lookup并保留删除所需的认证path，缺失得到durable NotFound；命中的
claim必须继续绑定current Object root的exact Object entry与record charge。随后从同一current Ref closure完整
扫描base domain的business Ref范围，任何value等于目标object都得到durable Conflict；最后完整扫描该domain的
internal claim范围并逐项绑定Object entry，得到旧domain charge。四项事实必须在store/base generation、Object/
Ref roots、domain、target object上逐字相等，才形成不可伪造的release source。claim/Object不一致、漏扫或摘要
漂移属于mounted generation完整性故障，不能降格成NotFound/Conflict。

成功COW只从Ref tree删除上述exact internal claim；Object root、Object entry与object record保持current，物理页
不在本事务回收。new domain charge和全局logical charge都由旧闭包减去target record charge checked派生，object
claim count减一，business Ref count不变。Receipt、Ref、Allocation、transaction和inactive anchor仍组成同一
two-Flush generation；第二次Flush前不得回复Success。cleaner后续只有在所有generation/base与in-flight authority
都不再引用该record时，才可另行回收物理页。

Begin/Chunk回复只描述当前provider incarnation内的易失进度，不是持久receipt。同一incarnation内仅回复
丢失时，调用方必须保留并重放exact operation id；不得因结果未知换号。required raw-store root或driver真正
死亡会使M1 BootGeneration失败，不支持原代热重启。下一BootGeneration完成mount并清除旧易失stream以后，
上层只能先从selected object/ref/journal事实判定旧语义效果，再用新session的合法候选重新Begin或跳过已经
durable的步骤；不能把“进程重启了”伪装成旧operation已经terminal。

### 5.3 Reference CAS

`CompareExchangeRef` descriptor固定为
`ref_key[4] + expected_object_id[4] + expected_ref_sequence + desired_object_id[4]`，inline只携带非零
operation id。`expected=(ZERO,0)`表示create；`desired=ZERO`表示tombstone。非零desired必须已经存在于
同一committed object index。成功把COW ref tree、operation receipt和anchor作为一个事务提交，并回复
`[anchor_generation,new_ref_sequence]`，其中两者必须相等；这个全局单调generation同时是该key的新sequence，
删除entry后也不丢失ABA防护。CAS conflict不返回当前值；调用方经`ReadRef`重新观察，避免失败
路径形成数据side channel。

RefCAS的request digest不能替代其语义字段。provider必须把canonical mutation intent、ref key、expected
object/sequence和desired object封装成同一个authority-free typed fact，再由长期admitted-generation owner
开始current Ref root的唯一认证下降。下降同时保留最多8页exact root-to-leaf bytes和leaf lower-bound位置；
present但expected为ZERO或value/sequence不等返回`Conflict`，absent且expected非ZERO返回`NotFound`，两种
失败都清除路径，只有compare成功或合法create才交出COW source。调用层不得在lookup后另传一个插入位置。

这个source仍不能直接写Ref页。desired非ZERO时，必须另外从同一current Ref root得到
`(domain|2^63, desired_object)` exact claim，并从同一current Object root得到desired object entry；两者和
source的store/generation/root/domain/object逐项相等后，才产生authorable source。desired为ZERO时只允许
两个supporting fact都缺省并执行删除。找不到desired claim或Object entry是`NotFound` terminal，不允许把
全局content hash知识或其他domain的claim当作授权。

Ref COW在placement前采用唯一的稀疏B+tree规范形态。Ref leaf与internal页上限都为49项；insert得到50项时
固定分成25/25并向父层传播，root split才新增高一级root。replace不改变entry数。tombstone从leaf删除entry；
某层删到0项时不写空页，而是从父层删除对应child并继续向上传播。非root internal只要仍非空就不做borrow/
merge，也允许保留单child，因为跨层折叠会破坏同级child level；root若最终只剩一个child则直接把该child
提升为new root，不另写unary root，root最终0项则使用empty root pair。这样删除可能产生零张新Ref页，但仍须
和Receipt、Allocation、transaction、anchor组成完整一代；旧Ref页只是在new root下不可达，不能提前改写或
回收。level 7 root需要继续split时在分配前失败。

Ref layout固定排在同一代Receipt layout之后，不能接受调用方提供的起始offset。admitted-generation owner先
逐页重放并核对Receipt layout，再从其`next_allocation_cursor`按leaf到root、同层从左到右的顺序放置0到17张
Ref页；root collapse到旧child或整棵树变空时可以不放置Ref页。每张页的offset、segment generation、entry
slice、child pair和digest全部由已认证source path及更低层已完成摘要派生。layout只返回new Ref root、可选
tree closure、next cursor和逐页renderer，不预留磁盘，也不能脱离完整Ref-mutation generation执行Write。

删除全局最左leaf且该leaf变空时，原mutation path只认证了父页中的下一个child pair；父separator证明的是
该subtree的最大key，不能证明新树的`first_key`。因此core只在这个边界生成一次额外的leftmost-descent请求，
从该exact sibling pair按level逐级读取第0个child，直到leaf后签发绑定store/generation/current Ref root/
subtree pair的first-key fact。布局必须消费这项fact；缺失、错代、错root或不同subtree一律失败。其他replace、
insert、非最左删除，以及删除后原leaf仍非空，都不得多读这条路径。由此new closure的page/leaf count和first/
last key均来自实际新旧页事实，不从separator猜测，也不为方便而把closure降级为不完整摘要。

正式raw-store owner的RefCAS success流水线固定为一条线性路径：保留Fresh Receipt path与compare成功的Ref
path；非零desired先从同一个admitted generation的current Ref/Object closures依次取得exact internal claim和
Object fact，再由Ref path消费二者完成授权，ZERO desired则只能以`None/None`授权tombstone；随后派生Ref
shape和success Receipt shape，完成Receipt layout，仅在Ref shape明确要求时驱动额外leftmost descent，再从
Receipt的next cursor完成Ref layout。上述步骤都只是只读认证或无副作用布局，mounted owner必须仍在唯一slot；
只有两份layout已经闭合后才能take owner并依次进入`plan_ref_mutation`、唯一runtime durable-generation
executor与`promote_after_durable`，最终回复中的anchor generation与new sequence都只能取自promoted owner。

supporting lookup必须保留`Present / AuthenticatedAbsent / ProviderFailure / IntegrityFailure`四类内部结果，不能把
它们压成一个普通provider status。非零desired的claim或Object出现authenticated absence时，Ref success source
必须先被销毁，再沿仍保留的Fresh Receipt path提交耐久`NotFound`，从而推进operation high-water；禁止直接返回
一个没有Receipt的临时`NotFound`。读阶段provider failure仍是零设备效果普通失败，丢弃全部borrowed facts并
清除scratch后可由同一operation重试；fact/root/domain/value不一致属于完整性失败。Receipt/Ref layout或完整plan
形成前的`InvalidAllocationCursor`是唯一可返回的`ResourceExhausted`，其他格式漂移fail-stop；完整plan形成后只有
首次成功Write以前的明确无效果provider终态可以归还并恢复owner，首次成功Write起继续沿§6的未知效果边界处理。
runtime可以抽取无权威的exact-lookup、left-boundary walker和通用Ref-mutation commit glue来复用既有ObjectPut/
后续ObjectRelease路径，但这些helper只能传递core签发的typed facts、borrowed shapes与opaque operation-local
context，不能接受caller提交的absence、sequence、tree位置、generation或result scalar；operation-specific
finalizer仍负责解释RefCAS terminal并生成规范reply。

## 6. 持久事务与线性化点

每个mutation都遵守同一短事务：

```text
Prepared(base anchor + domain + operation + request digest)
  -> Appending(private segment pages / COW paths)
  -> TransactionPageWritten
  -> DataFlushed
  -> InactiveAnchorWritten
  -> AnchorFlushed        # 唯一持久线性化点
  -> DurableReceipt
```

transaction page绑定base anchor完整页digest/generation、base/proposed session/capacity/cursor/charge、
old/new roots、canonical ordered write-set digest、domain、operation、request digest和预期inactive anchor。
proposed anchor不能反向保存“完整页digest”造成`anchor -> transaction -> anchor`哈希环；它使用专用intent
digest，只把最终anchor中的transaction digest与派生CRC置零，其余字节和目标A/B槽位全部纳入摘要。
write-set也不制造没有持久leaf清单的伪Merkle实体，而是对count和严格offset升序的全部`(offset,digest)`
做域分离流式摘要；transaction自身与anchor排除。data flush之前不能写anchor；anchor flush之前不能回复
success、推进内存root或复用旧segment。write completion、host cache、used ring、transaction page本身都
不是提交点。

失败时旧anchor保持唯一权威。无法证明的Write/Flush先经block reset/unknown-effect规则终结；raw store不得
换inactive anchor、重算operation id或用RAM backend继续。Commit回复丢失后，相同request从receipt tree
返回同一结果，不执行第二次写。

运行期只允许一条operation-neutral durable-generation executor。它只接收已经完整闭合的generation plan、
原Invocation absolute deadline以及由具体operation持有的不透明completion context；它只负责严格重放
ordered write set、写transaction、第一次Flush、写inactive anchor、第二次Flush，并在零设备效果的typed
终态从plan取回原admitted-generation owner，或在第二次Flush成功后从promotion得到新owner。executor不得理解
ObjectPut ticket/disposition、RefCAS expected/desired、ObjectRelease charge，也不得接收游离的generation、
provider result word或request字段。pre-effect普通失败只能返回恢复后的exact owner与原样context；durable成功
只能从promoted owner读取generation并连同原样context交给operation-specific finalizer。ObjectPut finalizer据此
完成stream ticket，RefCAS/ObjectRelease finalizer则只解释各自typed terminal；任何路径都不得复制第二套
Write/Flush/anchor控制流。

持久Receipt的重放同样留在shared语义核心。运行期必须把authenticated Receipt与该request派生的exact typed
mutation intent、current anchor generation及committed-capacity边界一起交给canonical replay validator；validator
逐项核对domain、operation id、operation kind、request digest、非未来的anchor generation、provider status和terminal result shape后，
才返回operation-bound reply。RefCAS success要求`result0 == result1 == anchor_generation`，ObjectRelease success
要求`result0 == anchor_generation`且charge按页对齐并不超过committed capacity；NotFound/Conflict必须是零result
failure。生产runtime不得直接读取两个result word再拼装回复，也不得因重放而重新读取business tree。

business request digest统一绑定store id、base domain、transaction operation、domain内operation id及完整
规范化语义字段：ObjectPut绑定expected object id和total bytes；RefCAS绑定ref key、expected object/
sequence与desired object；ObjectRelease绑定object id。chunk边界和Buffer handle不进入ObjectPut digest，
因此同一内容可以改变分块重试；payload内容由expected object id和commit时whole-object复算闭合。Receipt
admission可以读取从current Receipt root验证所需的authenticated metadata pages；这些Read使用
mounted owner派生的exact Receipt path、固定provider read Buffer及原request deadline。分类完成前
仍禁止读取caller payload Buffer、访问business trees、进行COW authoring/分配或发出持久Write/Flush。
只有Success以及已经读取current roots才能确定的
terminal `NotFound/Conflict`写入新Receipt并推进high-water；InvalidRequest/NotAuthorized/StaleOperation和
未产生效果的Cancelled/ResourceExhausted/Unavailable不写Receipt。AbortObjectPut只对易失stream执行关闭并
返回`0, 0`；operation已经耐久时不删除对象、不回退磁盘transaction，而是精确重放原
`anchor_generation, disposition`。

## 7. Mount、recovery 与 BootSession

未知magic、全零介质或旧`LORE_DISK_MAGIC`一律进入`Unformatted/Unsupported` recovery；NORMAL root绝不
自动format。格式化只允许离线builder或持maintenance authority的独立recovery generation执行。

mount顺序固定为：

1. `DescribeNamespace`并验证块大小、最小容量和checked字节换算；
2. 分别严格解析两个anchor，选择唯一最高generation；同generation双有效、双无效、digest/marker错误
   均失败；
3. 要求live capacity不小于committed capacity；shrink直接失败；
4. 验证last transaction、allocation root及object/ref/receipt metadata tree的完整可达闭包、排序、指针
   digest、segment generation、bounds和无环；非formatter generation还必须遍历last transaction保存的四棵
   base tree，并完成current/base物理页集合差分；object payload按需验证，不在Ready前全盘读取；
5. 忽略旧anchor未引用的尾部/partial pages；它们不进入free set，直到同一恢复事务安全回收；
6. 若旧session为Open，记录unclean recovery并完成metadata恢复；若live capacity更大，在同一受控阶段
   持久加入完整新segment；
7. 提交新的Open或RecoveredOpen anchor，flush成功后才发布BootRoot Ready。

步骤6–7的authoring没有第二套恢复数据库或caller-defined mutation。共享核心只接受仍独占本generation
physical ledger的`RawStoreAdmittedGeneration`和有界metadata scratch，并机械导出：

1. Closed base唯一变为Open；Open或RecoveredOpen base唯一变为RecoveredOpen，并checked递增session及
   unclean recovery count；anchor generation严格加1并作为内部operation id；
2. request digest绑定operation、proposed generation、当前active-anchor canonical digest和proposed-anchor
   intent，调用方不能选择或覆盖这些字段；
3. 从已验证allocation cursor依次分配完整Allocation COW tree和transaction页，跳过segment header，拒绝
   occupied slot、非canonical Free-segment入口、容量不足与任何整数溢出；
4. 新Allocation view保留current中除旧transaction外的live页，加入新tree/transaction；charged统计保留
   全部既有物理占用并只增加新页。跨segment时先生成`Free(g) -> Active(g+1)`header，此前Active segment
   在proposed view中Sealed，最后承载新页的segment保持Active；
5. 对所有新header和Allocation页生成严格物理offset升序的canonical write-set；transaction自身和anchor
   明确排除。完整transaction页与exact inactive-anchor页由同一计划分别导出，不能由调用方重组root、摘要
   或目标A/B槽。

该计划是authority-free data plan，不持有Endpoint、Buffer、StoreDomain或publication authority。真实root
只能按三个显式阶段消费：先顺序写write-set页，再写transaction并第一次Flush；随后写inactive anchor并
第二次Flush。前一阶段未成功或效果未知时不得进入后一阶段；只有第二次Flush成功才形成durable
Open/RecoveredOpen receipt。离线formatter verifier会在单leaf与多leaf镜像上完整构造并复验该计划，但这只
证明算法闭包，不替代目标设备上的Write/Flush。M1 1 GiB package-bound上限对应1023个segment、25个
Allocation leaf和1个internal root，因此正式root只预留exact 26项authoring metadata scratch；该计数进入
Ready contract digest，不能退化成按segment数过量预留或无界分配。

authority-free mount admission核心只负责上述第1步的checked geometry、第2步的两页strict parse/选择，
以及第一个1 MiB中保留前缀的流式全零证明。它接收调用方已经读取的bytes并返回data fact，不持有Endpoint、
Buffer、block session或Store authority；因此不能自行重读、选择设备、自动format、发布Ready或把CRC当成
metadata真实性。真实root必须继续用block Endpoint和两枚sealed bulk Buffer驱动I/O，并在完成第4步全部
tree/transaction可达闭包后才允许消费该fact。离线formatter可以复用同一anchor encoder，但不能把host
文件写入成功当成runtime mount receipt。

历史状态（2026-08-28早期mount admission切片）：Anchor A/B与reserved prefix已从slot 3的authorized
Endpoint读取，并复用slot 3绑定的profile 1 read Buffer；当时共享核心只消费已完成I/O后的bytes，
正式root尚未完成步骤4闭包。该记录只描述当时切片，不代表当前root状态。

当前正式入口由 `initialize_raw_store` 按顺序调用 `verify_mount`、`commit_boot_session` 并构造唯一
`RawStoreServiceOwner`；`verify_mount`完成selected transaction、current/base tree与allocation、
object、ref、receipt关系及write-set闭包，启动session耐久提交成功后，`publish_ready_and_serve`才发布
BootRoot Ready并进入Receive。受限C4签名profile已有guest验收：新盘、同盘重启、Package/assembler两个
真实consumer及指定根退出/Block终态故障矩阵均按其归档范围验证。该证据只覆盖当代C4四个授权domain和
已验路径，不表示普通用户调用或C5闭环完成；Grow、受权Close、持续cleaning/物理回收以及真实硬件
掉电持久性仍未完成。STORE-1保持ACTIVE。

同一共享核心现已能把单个Allocation/Object/Ref/Receipt tree page收束为局部data fact：页类型、level、
segment generation、self pointer、全零导航保留区、payload、key顺序、tree-specific value和BLAKE3 trailer必须完整
闭合。这个fact没有携带“reachable”含义；mount层仍须从selected anchor的四个root pair开始，按expected
kind/digest与严格下降level遍历。internal separator是child exact最大key，child range互斥且page nonempty，
所以cycle/alias由level/range证明直接拒绝，无需按磁盘容量分配visited set；固定337项DFS journal已经覆盖
v1最大fanout/height。按序leaf只由internal child DAG给出，不能用页外导航提示绕过root路径。该walker现已
进入共享格式核心并返回绑定root、实际page/leaf count及first/last key的closure；每个成功页另返回只有
root walk才能产生、且绑定该次exact root pair的walked-page fact，tree-specific verifier不能接受任意局部
page view，也不能混入另一棵合法树的walked page。这些仍只是后续mount联合验证的输入，不是可缓存的Ready
或读对象authority。

transaction也遵循同一分层：共享核心现已验证624-byte exact page、八类session transition及operation
kind 1–9（含ObjectRelease）、selected anchor的last-transaction/proposed facts/roots/intent双向
binding，以及count-bound ordered write-set digest；它只
产生data fact。实际root仍须把write-set中的每一页与old/new tree diff、allocation generation/live charge、
object header/payload及receipt逐项对账，才可发布mount Ready。历史base snapshot用于重建差异，不恢复旧
anchor的写authority。

clean shutdown必须先停止新调用、等待in-flight mutation terminal、flush block路径，再提交Closed
anchor；Power coordinator只能消费该durable close receipt。close尚未成功时的超时、driver death或flush
uncertainty保留Open，下一boot按unclean recovery处理，不能伪造Closed。按[D138](../../decisions/D138-minimal-orderly-shutdown.md)，
已持久Closed只证明数据关闭，不证明之后到reset的全过程健康；下次仍执行原mount完整性检查，
不要求raw为最后的服务退出或硬件异常另造持久见证。

## 8. 容量、扩容与回收

两个4 KiB anchor与其后的format-reserved prefix合计占用第一个1 MiB；segment arena从1 MiB边界开始，
其后空间按1 MiB segment管理。anchor只承诺完整segment组成的
`committed_capacity_bytes`；live namespace尾部不足一个segment时保持不可分配但计入物理可见容量。增长
只新增Free segment，不移动已有offset；shrink不支持且fail closed。

每个segment第0个4 KiB页固定为generation header，只能从segment index推导，不进入普通pointer空间；
tree、transaction、object record与allocation cursor只能使用其余255页。object record必须完整连续留在
单一segment内。payload页保留完整4 KiB对象数据，摘要只存于object header/write-set，不以内嵌trailer
侵占最后32 bytes。

segment header绑定store、index/self offset、当前/previous segment generation与写入它的anchor generation；
allocation leaf必须与之逐字一致。`live_pages`只统计当前root closure可达data pages，`charged_pages`还统计
header和未安全回收的旧COW/尾页，因而Free/Retired仍各占header一页。anchor charge是全allocation tree的
checked总和，不能因页面暂时unreachable或cursor前移而提前返还容量。

segment header parser和allocation leaf局部计数门现已进入共享核心；完整allocation closure仍必须证明segment
index从0到committed count无缺口、每个header identity/digest匹配、charge求和不溢出且所有其他tree/object/
transaction页的segment generation与live归属能被反向解释。

其中前半段inventory closure现已完成：固定41项leaf journal串行核对全部segment header、连续index、store/
generation/activated-anchor与checked charge，并绑定selected allocation root。剩余联合门是把每个root-
reachable tree/transaction/object page按物理segment分类，证明其header generation匹配且数量与各leaf的
`live_pages`恰好相等；inventory fact本身不发布Ready。

这里不能继续依赖单棵tree walker的固定337项journal。单棵树可以用level/range证明自身无cycle/alias，
但是四棵current tree、last transaction保存的四棵base tree与object record之间仍可能把同一个物理页重复
解释。mount因此必须建立一个**本generation私有的physical-page ledger**：按committed segment分配固定
metadata，并为每个255个data-page slot保存有界claim状态。ledger至少记录segment generation、allocation
声明的live/charged count、物理role以及current/base归属；同一epoch内重复claim、不同role alias、错误
generation和落入header slot全部拒绝。current与base共享的同kind COW page允许出现两次，但只计一个live
page；这个例外依赖同segment generation内data slot write-once，不能允许同offset原地改写后继续冒充共享页。

这个ledger是raw-store进程自己的`ZeroedPrivate`、RW+NX mount scratch，不是新`HandleType`、持久格式或
可转交authority。它的大小只由已验证的`committed_capacity_bytes` checked导出，当前设计是一字节级的
per-data-slot claim加固定per-segment facts，硬上限不得超过每segment 512 bytes（也就是每GiB store最多
512 KiB scratch）。M1 root package没有通用private heap/pager，因而先把1 GiB committed capacity作为
BootGeneration/package机制上限：ELF内预留由零文件字节产生的静态`ZeroedPrivate` ledger backing，实际mount
只把`(committed_capacity - 1 MiB) / 1 MiB`导出的exact前缀借给verifier，尾部保持不可达全零。这个上限、
1023个segment entry、每entry 312 bytes及319,176-byte静态ledger都进入raw-store ReadyContract digest；
live block namespace仍完整观测，只有selected anchor的committed prefix超过1 GiB时以`ResourceExhausted`
显式拒绝，不能把未提交
磁盘尾部误报为损坏。1 GiB不是raw-store v1磁盘格式、workspace容量模型或Native ABI上限；后续SYSTEM MM
受控private paging进入root contract后，可原子替换静态backing并提高machine policy，不能在不改变package/
ReadyContract的情况下静默扩大。无论静态或动态实现，都不能省略alias检查、改成概率集合或借用block I/O
Buffer。正常完成或可返回的校验失败由ledger `Drop`清零exact前缀；I/O/IPC fatal failure直接提交root失败并
由D90进程地址空间回收销毁整个private mapping，不能让服务在带残留scratch的状态继续运行。
所以“tree walk不需要capacity-sized visited set”只描述单棵B+tree证明，不代表跨root联合mount可以没有
显式、受预算约束的物理页账本。

`live_pages`的精确定义也在这里收口。它统计selected mount proof持续需要的data-page并集：current四棵
tree、current object record全部header/payload、selected transaction，以及该transaction四个nonempty
base root可达的tree page。base object leaf的外部record只作为current/base object-entry merge的历史比较
事实，不形成可读旧snapshot，也不让base-only payload继续计live；current object entry只有与base中的
`(object id, header offset/digest, payload bytes, record pages)`全等时才算既有record，否则整段current
record都是new page。formatter generation 1没有transaction/base集合；其他generation缺少selected
transaction或任一base closure都不能挂载。

write-set复算直接消费同一ledger，而不是建立第二套manifest：所有`current && !base`的tree page、所有
current object merge判定为new的record page，以及`activated_anchor_generation == current generation`的
新segment header必须与transaction中的严格offset升序pair集合逐项全等。selected transaction页、两个
anchor页和仅base可达页不进入write-set。这样write-set既不能夹带unreachable private append，也不能遗漏
已经由current root发布的新页；上一generation的base tree在下一次transaction替换以后才退出live并转为
charged garbage，后续仍要经过reclaim transaction才能返还charge。

共享核心已把ledger推进到tree集合闭合。调用方必须提供与committed segment count全等的scratch，每个
segment entry保持在512-byte硬上限内；allocation verifier消费绑定selected root的每一个walked Allocation
page，把实际offset/generation/role写入ledger，再与全部segment header和逐段live count闭合。它完成后还会
以同一tree closure关闭current Allocation进度；在此之前，ledger拒绝吸收transaction，不能把只见过若干
allocation page的中间态当成可信current root。

非formatter generation随后只能提交`bind_selected_raw_store_transaction`产生的selected-transaction fact。
ledger先核对该fact仍绑定自身selected anchor，再把transaction页登记为current live page，并从transaction
建立四棵base root的固定进度。其他current/base tree只能用同一anchor-rooted walker签发的walked-page fact
登记，并且必须用对应tree closure逐一关闭；root pair、tree kind、实际page/leaf count任一漂移都不能推进
进度。同一kind的current/base COW page允许在第一次物理claim后增加另一侧scope而不重复计live，不同role
复用同一slot则失败。若base/current Allocation root pair全等，已经闭合的current walk可原子升级为双方共同
closure，无需也不允许重读整棵树制造第二次current claim。

重复同scope claim、scratch长短漂移、tree/header generation漂移、transaction/tree role alias与逐段live
缺口都会失败，且不能只靠全局总数抵消。generation 1 formatter因此可以产出独立physical-page closure；
非formatter generation现已闭合selected transaction与current/base tree集合。object walker还会从每个
current Object leaf签发root-bound entry fact；ledger只接受与该entry的object id、header pair、payload
bytes和record pages逐项全等的已解析header。header通过后，其自身及digest表描述的连续payload slots作为
ObjectRecord/current一次性登记，整个batch先完成generation、边界、role alias和逐段live预算预检再推进，
不会因中途slot冲突留下半条record。这里不预读payload内容：payload digest与whole object id仍在真正读取
对象时按需验证，mount账本只证明这些已认证offset属于当前可读record。

每个被ledger观察的current Object leaf都会把entry count加入固定计数，只有current Object tree closure已经
关闭且所有entry都各自完成一次header/record登记，current-record阶段才可关闭。重复entry、伪造局部header、
transaction/tree/record跨role alias或created generation晚于selected anchor都失败。

current/base object-entry merge也必须由共享核心执行，调用方不能自行给record贴“new/existing”标签。两个root
不同时，mount并行推进两个root walker，merge verifier各自最多复制一张41-entry leaf，以RawObjectId严格
升序做线性合并；它的固定scratch小于16 KiB，不随store容量增长。base-only entry只推进历史游标，不触碰其
record；current-only、同id但任一header pair/length/page count漂移都输出new；只有六项逐字全等才输出
existing。两个root pair全等时利用immutable COW事实，只走current一次并把全部entry归为existing，不读取
第二份同树页面。empty current/base分别按空流处理。

每个merge输出仍须回到同一physical ledger并重绑current/base root与同一strict header。每个current record
的slot带一次性merged位：new保持current-only，existing在不增加live count的情况下补base位；重复merge、
跳过record后用别的new record重放、existing header的created generation晚于base generation都会失败。
object merge closure最后逐项核对current总数、new/existing计数、两侧tree closure与全部current-record登记。
至此current/base object物理集合已经闭合；剩余门是canonical write-set重建以及ref/receipt语义关系，
所以仍不能发布一般mount Ready。

write-set闭合不再引入第二个容量相关manifest。physical ledger的segment/slot数组本身已经按物理offset
全序排列；object merge完成后，mount从segment 0开始只读扫描一次：`activated_anchor_generation ==
current anchor generation`的segment header直接使用inventory保存的header digest；`current && !base`的tree
slot按role重读对应page并重新验证envelope/digest；`current && !base && merged`的ObjectRecord先重读header，
header pair本身入流，其后payload pair直接取header内已认证的digest表，不读取payload bytes。transaction、
anchor、base-only tree与existing record全部跳过。由此产生的pair天然严格offset升序，可直接输入既有
`RawStoreWriteSetVerifier`并与transaction count/digest全等比较；任何ledger声称应出现但无法按role重建的
pair，或transaction夹带ledger未标记的pair，都使mount失败。

共享核心现已实现这条唯一重建路径。verifier只接受已经关闭current/base四棵tree、current object records、
object merge且逐segment `observed_live == expected_live`的同一physical ledger；新segment header由已核验
inventory直接入流，tree page要求按ledger给出的exact offset/kind/generation重读，new ObjectRecord则只
请求header并从其认证digest表原子加入整段record。错误page不消费pending request，record page count超过
transaction剩余额度时也不会留下半段hash状态。扫描完整结束且既有write-set verifier的count/digest同时
相等后，只产生绑定store id、anchor generation、selected transaction offset/page digest和write-set
count/digest的中间closure；它不是mount Ready，也不能绕过后续Ref/Object与Receipt/transaction关系门。

ref/receipt也不建立全量反向索引。current Ref leaf逐entry用current Object root执行有界B+tree lookup，证明
RawObjectId存在；这是固定深度scratch、最坏`O(ref_count * tree_height)`的M1选择，后续缓存只能优化I/O，
不能改变证明结果。共享核心现已实现这条路径：lookup只接受完整Object tree closure，从exact root
offset/digest开始，每层按typed key comparator选择唯一separator并要求child level严格减一，最多读取八页；
成功只签发绑定同一Object root的entry fact。physical ledger同时统计全部current Ref leaf entry，按
`(StoreDomainId, RefKey)`严格升序逐项消费root-bound Ref fact与Object lookup fact，要求target id全等、数量
无缺口，并且Object record/header merge已经关闭；Ref walker每产出一个leaf即可立即完成这些lookup，不要求
保留全量entry或再走第二遍。跳过、重放、跨root fact或悬空target都不能关闭关系门。

ObjectPut/RefCAS/ObjectRelease transaction还必须在current Receipt tree找到同domain/operation id的
exact request digest、operation kind与current anchor generation；系统级Open/Close/Grow/Clean/Reclaim不
伪造业务receipt。完成这些关系门、write-set摘要与逐segment `observed_live == expected_live`以后，普通
generation才有资格产生physical-page closure，之后上层mount状态机才能继续session recovery/open，而非
直接把该closure当Endpoint或Ready authority。

共享核心现已闭合这条Receipt关系。Receipt entry只能由anchor-rooted完整tree walk签发为绑定root的typed
fact；physical ledger必须先关闭current Receipt tree，再接受该fact，并把它与selected transaction的
`StoreDomainId + operation_id + request_digest + operation kind + current anchor generation`逐项全等核对。
business transaction的current Receipt root必须区别于base root；重复消费、跨root fact、字段漂移或空root都
不能关闭关系门。Open/RecoverOpen/Close/Grow/CleanSegment/ReclaimSegment只有在current/base Receipt root
完全相同时自动关闭，任何系统事务修改Receipt root都会使最终physical closure失败。`provider_status/result*`
仍是上层provider的业务结果，本格式门只验证其canonical编码，不在mount core中发明第二套状态语义。

普通generation的final physical closure现已实现为physical ledger的唯一封存门。它重新核对同一selected
anchor/transaction、全部current/base tree closure、Object record/merge、Ref/Object与Receipt/transaction
关系门，以及write-set closure内的store id、anchor generation、transaction offset/page digest、page count/
digest；随后逐segment要求inventory存在且`observed_live == expected_live`，并把checked charged-page总和换算
为bytes与anchor `charged_bytes`全等。成功owner中的closure同时携带store id、generation、exact transaction
pair、exact write-set pair和live/charge总量；owner继续持有ledger，下一代COW计划必须线性消费它，并在
durable commit后原地返回新代owner。计划失败、回滚或service teardown才由析构清空caller scratch。
generation 1沿同一fact shape使用全零transaction/write-set pair，但
只能走独立formatter finish门。两条路径都不拥有I/O、Endpoint或mount Ready authority，上层不得用
“physical closure已完成”跳过BootSession恢复与真实block transport。

这里的“同一selected transaction”不是“后来传入的transaction也能和anchor对上”。physical ledger在首次
`observe_selected_transaction`时必须保存exact transaction offset/page digest，之后write-set rescan、Receipt
关系门与final closure都直接和这对已保存identity比较；formatter要求该pair严格全零。ledger不能只保存一个
`selected=true`布尔值，再依赖调用方重新提供相似对象完成换绑。BootSession durable promotion生成新transaction
时也必须把ledger中的pair原子替换为新offset/digest，不能继承上一代identity。

离线provisioning现由独立host-only `provision-raw-store`完成，输出是一个exact normal-namespace artifact，
不与protected boot-slot builder、legacy lore store或运行时recovery root合并。调用方显式给出capacity blocks、
logical block bytes、nonzero store id和全新输出路径；工具按geometry的最大整segment committed capacity构造
generation 1、只发布Anchor A、保持Anchor B与`[8192,1 MiB)`全零，生成每个segment的immutable generation
header以及可跨多leaf/internal page的canonical Allocation B+tree。tree page按arena data-slot顺序放置且跳过
每段header，allocation leaf据实际tree page落点形成逐段live/charged事实，anchor cursor、root pair和charged
bytes由同一布局checked导出。

provisioner从不覆盖已有输出。全部bytes先写入同目录临时新文件，然后从该文件重新执行shared geometry、A/B
selection、reserved-prefix、anchor-rooted tree walk、allocation/header join和formatter physical closure；只有完整
复核成功才sync并原子发布。这个host验证既不产生runtime receipt，也不说明目标设备、normal namespace映射或
block Flush已受权；把standalone artifact装入machine image/设备必须由后续显式composition与真实root读取路径
完成，NORMAL仍不得自动format未知介质。

B+tree key不能对little-endian原始40 bytes直接做字典序；统一使用tree-specific tuple comparator：数值字段
按解码后的u64、opaque id/key按bytes比较。页内排序、separator与walker range共享同一实现，确保segment或
operation跨越255/256时不会把合法顺序误判或接受反序。

object header固定为96-byte facts加64槽payload digest表；payload offset由header位置与page index唯一推导，
不再建立第二套extent pointer表。读取时先验证header pair/envelope，再按物理offset顺序验证每个完整4 KiB
payload digest和末页zero tail，最后只对真实payload bytes复算RawObjectId；整个closure完成前不得向调用方
泄露部分对象字节。

上述header/record verifier现已进入共享格式核心并保持失败零推进；它返回绑定header offset/digest、segment
generation、object id、actual payload/page count与created generation的data fact。mount physical ledger已经
把Object entry、header record slots、Ref/Object有界存在性、Receipt/transaction关系及transaction write-set
联合起来，并已产出普通generation final physical closure。在上层真实I/O state machine消费该fact并闭合
BootSession恢复之前，仍不能发布对象可读或mount Ready。

object/ref/receipt/index page均按domain与record计费。immutable object可被多个domain ref共享，但物理
bytes只计一次SYSTEM object pool；各domain另计logical retained reference。用户UI的system/others/own
视图由Space/Workspace服务在授权后聚合，raw store不泄漏其他domain明细。

segment cleaning使用同一COW transaction：复制仍live的object/metadata、切换全部root，并完成所需的
两次Flush与anchor提交；current/base/in-flight transaction和reader均不再引用旧offset后，旧segment才从
`Cleaning(g)`变为`Free(g)`，此转换不递增generation。之后只有`Free(g) -> Active(g+1)`写入新的immutable
segment header；该activation提交后才能复用data-page offset。parent/anchor保存的page digest必须与offset、
segment generation共同防ABA。M1首个root至少实现Free->Active->Sealed轮转和out-of-space；GC/compaction未完成前
不得把容量回收或长期可使用性标为VERIFIED。

## 9. 旧实现边界

`lore-store::DiskBackend`、`SectorIo`、half claim、512-byte superblock、自动写magic、内存Vec索引和
legacy PID/Message store服务只保留host机制证据。它们不解析raw-store v1，不接production block
Endpoint，不进入raw image，也不作为兼容fallback。正式root可以复用lore的FastCDC/上层对象语义，但
磁盘authority、session、transaction、index和wire只能来自本章与raw-store v1格式。
