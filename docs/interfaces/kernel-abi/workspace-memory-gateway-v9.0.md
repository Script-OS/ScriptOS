# WorkspaceMemoryGateway v9.0

> Versioned normative specification。HiveBase 与受信 SoS 内核之间的私有工作空间内存事务；
> 不属于 Native KernelABIRevision，也不授予 Native caller 内存释放权限。
> 状态/关闭顺序依 [D122](../../decisions/D122-native-runtime-heap.md) 与
> [memory-service](../../architecture/system-services/memory-service.md) 的 commitment 和 H4 契约。
> 唯一 wire source：`crates/shared/src/workspace_memory_gateway.rs`。

## 权限与提交

请求沿原私有 handoff 页发送。HiveBase 必须先核对当前 stopped workspace、原 hgatp owner、
InventoryFrozen 和 bound generation；页面 digest 只验证完整性，不代替这些授权。
workspace quota、extent lease、resident bitmap 与 operation 终态来自原 HS journal。
调用者不能用 receipt 铸造 quota，也不能以 payload 中的 GPA 或计数选择待释放 backing。

这里的 `Release` 是 HS 私有 gateway action；Native ABI11 的 public `Release` 仅作用于
Reserve。gateway `Release` 使用原 Committed 或 Sealed operation 的完整请求作为 exact key。PreserveCommit 的 Release
只选择该 source 当前仍拥有的页，owner tag 为原 operation slot + 1；已经转移给其它 source
的页（包括后来 recommit 的页）不受影响。VirtualReserve 仍关闭原 range 与 guards。
参数漂移、部分 range、跨 generation/workspace/object/mapping、Prepared 或 Aborted operation
均不能 Release。SoS 必须在 Release 前完成完整 VS PTE、fault、attachment、TLB 和共享借用
关闭；否则保持原关闭事务，不得发送 Release。

`Decommit` 是 method tag 3，沿用完整 request 布局，但使用新的 operation_id，并固定
object、mapping 与 exact 4KiB-aligned range；range 可以跨多个 source。Prepare
必须在同一串行 owner 锁内验证请求覆盖范围的每一页都由 Committed Preserve source 拥有，
且 source 的 mapping/workspace/object/generation 全等；存在 pending decommit overlap、
非 Committed source、缺页或 ledger 不一致时整体拒绝。该范围锁同时拒绝其中页的
Materialize，以及实际 owner 页与之重叠的源 Release。Prepare 成功只发布 `Prepared` 与锁，
不清零数据、不撤销 backing。

Decommit Commit 是该 decommit 的完成终态，先完成全范围数据面清零/返还，再发布
`Committed`；跨多个 source 时按各页当前 owner 处理，不能清除其它仍有 owner 的页。
SoS 必须在 Decommit Commit 前完成完整 VS PTE、fault、attachment、TLB 和共享借用关闭。
被影响 source 在不再拥有任何页后发布 `Released`；Decommit 自身保留 `Committed` 终态。
Decommit Abort 只解锁并发布 `Aborted`，不触碰数据面、resident 或 commitment。Prepare/
Commit/Abort/Observe/Acknowledge 是 Decommit 允许的 action，Materialize/Release/Seal/Write/Read 以及 Released
状态均拒绝。重放已 Committed 的 Decommit 只返回原终态，不再次清零、返还、扣账或改变
后来 recommit 的 source。

`CacheResident` 是 method tag 4，实际 backing 复用原 HS journal、extent owner tags 和
FrameLedger lease；不增加 Preserve commitment。Prepare 只在原 Committed VirtualReserve
的 object/mapping/exact range 全等、base_page=0 时准入。该对象不能同时有其它 live
Preserve/CacheResident operation；反向 Preserve 请求也受此门约束。resident demand 包含
原 journal 所有 backing operation 的未物化 owned pages，不能只比较已发布 resident。
Prepare 先保留实际 extent，Commit 后 Materialize 才发布原 resident 费用和 RW/NX leaf。
VirtualReserve 仍计原 virtual 额度；CacheResident 本身不重复计 virtual 或 Preserve。
Prepared CacheResident 的 Abort 清除其原 owner tag，无剩余 owner 时归还 exact lease，
然后发布 Aborted。此时尚无 resident 或 Preserve 费用，不能制造对应退款。

`Seal` action 8 仅接受原 Committed CacheResident 的完整请求。216 字段是 execute=0/1，
224 字段必须为0；base_page 必须为0。所有 range 页必须实际 resident，各 extent 只能
含该 operation 的 owner tag。HS 在第一笔权限写入前核对所有 exact lease、owner、
resident bit 和当前 RW leaf；缺页、混合 owner 或任一 leaf 漂移时不作部分 seal。
随后将实际 G-stage leaf 改为 R 或 R|X（均无 W/D），完成 translation fence；执行权限
另完成 instruction fence，最后才发布 Sealed。源 Package 的 hash、完整对象校验和 Native
执行策略由原可信 producer 先完成；HS Sealed 仅证明机械权限变化，不认证内容。
SoS 在发送 Seal 前必须撤销构建者的 writable VS aliases，关闭相关 install/borrow，并
完成所需 all-hart fence。execute 位不能替代 Package/Native 内容授权。

Sealed 期间原 lease 与 resident 费用保持不变。Seal 重放须重验实际 R/R|X leaf；Commit、
Prepare、Observe 和已 resident 的 Materialize 重放保留 Sealed，不能降回 Committed，
也不能再清零或开放写权。Sealed 不允许 Abort 或 Acknowledge。Decommit 只作用于
Committed Preserve source，不能丢弃 cache。CacheResident 的 Release 仍须先关闭 VS
PTE/TLB、映射与所有借用；HS 对全对象原 owner 与当前 leaf 作联合预检，随后撤销 leaf、
fence、scrub 全部原 extent、归还 exact lease，只减实际已物化页的 resident 费用并
发布 Released；未物化页没有 resident 费用可退。没有
Preserve 费用可退款。释放后才可 ACK 原记录；可重建 cache 的驱逐策略仍属于 Package/MM。

上述关闭必须覆盖 all-hart TLB、fault/install、resident/lifecycle attachment 和 device/DMA/
share 借用。等待和未知结果期间保留原关闭事务，禁止安装、重新暴露或复用范围。该权限
来自内核完成的关闭事实，不来自 MM 的“空页”布尔值。

HiveBase 先检查整个请求范围的原 lease、owner ledger、G-stage 和最终额度减法，全部通过后才提交。
同一 extent 中其它 operation 的 range 必须保留。没有剩余 resident 时，先撤销该 G-stage
leaf 并 fence；有其它 resident 时保留 leaf，只清零本次关闭的 4KiB range。最后一个 owner tag
清除前先完成整个 2MiB extent 的 scrub，再归还原 move-only workspace lease。随后才减少
Preserve/resident 额度；Release 发布 Released，Decommit 发布 Committed，并终结已无 owner
的 source。VirtualReserve 必须等同对象/
mapping 的所有 Preserve/CacheResident operation 已 Aborted/Released、没有 Prepared Decommit 且无剩余
extent，才减少 virtual 额度并发布 Released。

此 HS 提交在同一序列化 owner 内完成，不跨可恢复的设备 I/O。可失败检查全部位于提交前；
提交期间违反内部不变量必须 fail-stop，不能返回部分成功。回复丢失时，重复 Release 或
Observe 返回同一 Released 事实，不再次清零、归还新 lease 或扣账。Released 的 Prepare/
Commit/Abort/Materialize 必须拒绝，object slot/mapping id 再用于 VirtualReserve 时必须
推进相应 generation/epoch。原有 bounded journal 在没有 ACK 时继续保留终态；容量不足
拒绝新 Prepare，不能覆盖旧 operation。owner tag 为原 Preserve/CacheResident operation slot + 1，
Decommit 自身不持有页 owner。

Acknowledge 是原 journal 的退休动作，四种 method 均可请求。已知精确记录只有 Aborted、
Released 或 Committed Decommit 可以退休；Prepared、Committed Virtual/Preserve/CacheResident 和 Sealed 均拒绝。
删除前检查所有 extent 的 lease、owner tags 与 resident 一致性，任何页引用该 slot 都
必须拒绝，不能只扫描同一个 object。ACK 不调用 scrub、不退 quota、不归还 lease。
Acknowledged 是临时回复，不能写入 journal，也不能由 Observe 返回。

D90 MemoryControl recovery 先要求终态 HS Acknowledge 成功，再要求全部原始 operation slot
为空，才可解除外层退出门。未知 ACK 保留原槽并继续阻挡退出；不能用临时 Acknowledged
回复代替这个顺序。

请求完整 binding 通过验证后，已经不存在且 id 不大于 last_operation_id 的 ACK 返回
Acknowledged，只证明该 id 不能重执行；它不证明已遗忘请求的 target 或原终态。
未知未来 id 拒绝，不推进水位。上游只能在自身已确认终态且完成引用/记账后使用 ACK，
不能靠此回复推断 Commit/Release 或退款。ACK 回复丢失时，继续用同一原键重试。

last_operation_id 跨 ACK 保留。Virtual identity 高水位也独立保留：新的 object 按
`(slot, generation)`、mapping 按 `(id, epoch)` 做字典序比较，且都须严格递增，原 live
identity 冲突门仍适用。slot 与 mapping id 由 MM 的全局分配器推进；generation 与 epoch
分别来自可复用 object slot 和各 owner 的 mapping/layout 生命周期，不能把后两者放在
前面，否则不同 owner 的较低 epoch 会错误拒绝全局新 locator。
仅成功 Prepare 推进 HS 水位；Abort/Release/ACK 不回退水位。因此 journal slot 可复用，
旧 operation 或 object/mapping 不能随已删除 tombstone 复活。

## cache 字节写入

本节约束 source operation 的写入。当前交付的是原 private gateway、resident intent 与
HS 物理 copy/zero；Package checked allocation 到该 facade 的实际 source factory 调用
仍按原 OpenSpec 联合接通，page digest 本身不认证 Package 来源。

Write 仅供原 source operation 使用。SoS 在原 resident 槽中先保存
Writing(payload_bytes, payload_digest)，再 release-publish 原独占 scratch 页并发送控制页。
body 为同一实际 checked object 的一页 prefix；源 allocation 保持 live，不接受第二次
Raw read 或 caller window 的重新解释。digest 为
BLAKE3(`ScriptOS Cache Page Write v1\0` || payload_bytes:u64-le || prefix bytes)。
它证明此次实际复制的 bytes，不替代完整 Package ObjectHash/current provenance 准入。

HS 必须在当前 stopped-workspace/InventoryFrozen gate 内取得 disjoint scratch snapshot，
核原完整 operation 为 Committed CacheResident、该 page 已实际 materialize、原 owner tag、
exact FrameLedger lease/GPA 和 current mutable G-stage leaf，再核 prefix digest。全部
预检通过才复制并将该页剩余 bytes 清零，release fence 后回复；发送回复前擦除 scratch。
Write 不分配 frame、不改变 resident/Preserve/virtual 账目。Sealed/Released/ACK 后拒绝
Write；它不能通过重新 materialize 或参数漂移恢复可写权限。

只有完整 authenticated echo/correlation 回执可让原 kernel 页进入 Written。unknown
保留 Writing 与 backing；重试只准同一个 length/digest/body，不能换内容或退款。实际
producer 仍须核全部所需页的 Written、尾长与完整对象绑定，之后才能 publish source。
单独 Written 或 HS Sealed 不是 Package keeper、public source handle 或映射授权。

## sealed cache 字节读取

Read=10只接受同一Sealed CacheResident完整operation、范围内page_index和原exact
resident GPA/lease。请求payload_bytes/digest为零。HS沿原stopped workspace/hgatp/
InventoryFrozen/bound generation gate检查原operation、owner tag、resident bit、
FrameLedger lease和当前R/R|X leaf；任一漂移均拒绝，且不改journal、page、lease或quota。
在同一serialized owner内从原lease复制完整4096-byte页到原disjoint scratch snapshot。
内容来自原cache owner，不能从请求GPA派生host pointer。成功状态固定Sealed，reply完整
echo请求并给出payload_bytes=4096及BLAKE3(`ScriptOS Cache Page Read v1\0` || 整页)。
read digest仅绑定此次实际复制，不代替完整ObjectHash/provenance与caller authority。

HS在success时release-publish原scratch及控制回复；错误/parse失败清零scratch，不发布
上次payload。VS在原唯一同步gate内acquire-copy scratch，核完整request/page/resident/
lease/correlation、Sealed/4096及实际read digest后，才使用typed Source批准的对象内
范围。共享scratch与kernel work page在所有返回前同步清零；清零失败不能返回VU。
Read不分配frame，不改变G-stage、journal phase、引用或resident/Preserve/virtual费用。
unknown可按同一live引用重试，不能授权退款/physical closure/ACK。后续真实MM完整
checker/ordinary mapping与借用关闭仍由原OpenSpec联合验收。

## 私有页初始化与逐页确认

InitializePrivatePage=11 只处理原 Committed PreserveCommit operation 的已 Materialize 页，
absolute page_index 必须从原 range.base_page 顺序推进。HS 重验原 operation、owner tag、
resident bit、FrameLedger extent lease、exact GPA/epoch、实际 mutable G-stage 与 scratch
prefix 内容摘要。内容摘要为 BLAKE3(`ScriptOS Private Page Initialize v1\0` || prefix)。
完整 preflight 后，原 op 记录唯一当前 canonical Init message digest 意图，再沿原数据面
copy prefix、zero tail、fence，最后记 Applied；不新建 allocator、每页 hash 表或关闭 journal。
原 Cache Write=9 仍只接受 CacheResident，不能通过更换 method 写 Preserve 页。

Applied 下同 Init 请求重放只返回原成功，不再次 copy；任何 page/lease/length/digest
变化均拒绝。ACK=12 携同一完整 operation、absolute page、exact resident 与原 Init 的
message digest；它自身回复的 correlation 必须绑定 ACK 自己的 message digest。仅 Applied
的同页同 nonce 可以推进单调 cursor。ACK 失答可精确重放；确认后旧页的任何 Init 一律
拒绝，下一页必须等于 cursor。Intent 是不可失败 copy 前的保守状态，不得当成 Applied；
该状态只能原关闭收尾，Host fail-stop 测试不代表 production panic 可恢复。

逐页 ACK 成功仍返回 Committed，既不退款、释放 backing，也不退休原 Preserve operation。
取消在 Idle/Intent/Applied/已逐页确认任一状态均可经原 exact Release/scrub 和终局
Acknowledge=7 关闭；不要求先逐页 ACK。Release/终局 ACK 后拒绝 Init/逐页 ACK。
未知结果保留原 operation、页、lease、意图及 charges，不能重新分配或猜测已关闭。

HS 不知道 Building、LA 或 VS PTE 状态。Kernel 的原 retained creator 必须独占目标 AS，
重验 current MM/assembler/LA/key/mapping/page 与最终不可变 bytes，在逐页 ACK 认证前不
绑定 initialized RP/发布 PTE；未知 Init/ACK 分别保留原精确请求，不能回退重写已确认页。
ZeroedPrivate/Stack 继续沿原 Materialize 零化事实。当前 Native19/MemoryControl7 没有
私页数据初始化入口；anonymous op7 明确拒绝动作11/12，不能以本私有协议扩张其权限。
本后端尚不构成完整 loader、creator witness、Prepared/AS Move 或 M1 运行验收。

## 编码

小端，单页4096 bytes；header128、body176、canonical304 bytes。所有未列出字节必须为零。
不接受 v8 或更早的 magic/version，也不做兼容协商。v9 保持页大小和既有字段位置，
新增 PreserveCommit 专用 InitializePrivatePage/逐页 AcknowledgePrivatePage；既有 Cache Write/Read 与终局 ACK 语义保持。私有上下层必须一起切换，不由 Native ABI revision 推断版本。

| offset | bytes | 字段 |
|---|---:|---|
| 0 | 8 | ASCII `SOSWMG09` |
| 8 | 2 | version=9 |
| 10 | 2 | header bytes=128 |
| 12 | 2 | body bytes=176 |
| 14 | 2 | MBZ |
| 16 | 2 | 原 ResidentGatewayOwner：SoS 请求 / HiveBase 回复 |
| 18 | 2 | action：Prepare=1、Commit=2、Abort=3、Observe=4、Materialize=5、Release=6、Acknowledge=7、Seal=8、Write=9、Read=10、InitializePrivatePage=11、AcknowledgePrivatePage=12 |
| 20 | 2 | 原 ResidentGatewayStatus |
| 22 | 2 | state：请求/错误为0；Prepared=1、Committed=2、Aborted=3、Released=4、Acknowledged=5、Sealed=6 |
| 24 | 8 | MBZ |
| 32 | 32 | correlation：请求为0，回复等于请求 message digest |
| 64 | 32 | message digest |
| 96 | 32 | MBZ |
| 128 | 8 | 原 operation_id |
| 136 | 8 | machine_policy_epoch |
| 144 | 8 | boot_generation |
| 152 | 8 | logical_workspace_id |
| 160 | 8 | logical_workspace_generation，高32位MBZ |
| 168 | 8 | 原 WorkspaceResourceIdentity packed |
| 176 | 8 | MemoryObject slot低32位 / generation高32位 |
| 184 | 8 | MappingId |
| 192 | 8 | MappingEpoch |
| 200 | 8 | base_page |
| 208 | 8 | page_count，非零 |
| 216 | 8 | VirtualReserve 的 guard_low_pages；CacheResident 的 execute（0/1）；其它 method 为0 |
| 224 | 8 | guard_high_pages，仅 VirtualReserve |
| 232 | 8 | method：VirtualReserve=1、PreserveCommit=2、Decommit=3、CacheResident=4 |
| 240 | 8 | absolute page_index，仅 Materialize/Write/Read/InitializePrivatePage/AcknowledgePrivatePage |
| 248 | 8 | materialized GPA：成功 Materialize；Write/Read/InitializePrivatePage/AcknowledgePrivatePage 请求/回复均为原 exact GPA |
| 256 | 8 | exact lease epoch：成功 Materialize；Write/Read/InitializePrivatePage/AcknowledgePrivatePage 请求/回复均为原 exact lease |
| 264 | 8 | payload_bytes：Write/InitializePrivatePage为1..4096；AcknowledgePrivatePage为0；Read成功回复为4096，其余Read为0 |
| 272 | 32 | payload_digest：Write/InitializePrivatePage请求/回复为原内容digest；AcknowledgePrivatePage为原Init请求message digest；Read仅成功回复为实际整页read digest |
| 304 | 3792 | MBZ |

message digest 为 BLAKE3(`ScriptOS WorkspaceMemoryGatewayPage v9\0` || 完整4096-byte页面)，
其中64..96的 message 字段按全零计算。correlation 参与回复 digest。标识/代际、页范围和
guard 加法须验证非零约束及溢出；workspace identity 必须经原 packed decoder。

Materialize 只接受 PreserveCommit 或 CacheResident、原范围内的 page_index；成功必须为
Committed，或 CacheResident 的 Sealed 重放，并带
对齐 GPA 与非零 lease epoch，GPA 在原64个2MiB runtime resident window内。Write 同样绑定范围内 exact page_index、GPA 与 lease；Read也绑定原范围内exact页、GPA与lease；InitializePrivatePage/AcknowledgePrivatePage同样绑定原Preserve绝对页与resident；其它 action
的 page_index、GPA、lease epoch均为零。

请求必须是 SoS/Request/state0/correlation0。回复必须是 HiveBase/非Request，correlation
非零。错误回复不带 state；Write/InitializePrivatePage/AcknowledgePrivatePage 仍完整 echo 原 resident/length/digest；Read echo resident但payload length/digest为零，其它错误不带 resident。Success 的 action/state 组合严格如下：

| action | 允许的成功 state |
|---|---|
| Prepare | Prepared / Committed / Aborted（原请求重放）；CacheResident 另可 Sealed |
| Commit | Committed；CacheResident 已 seal 时保持 Sealed |
| Abort | Aborted |
| Observe | Prepared / Committed / Aborted / Released；CacheResident 另可 Sealed |
| Materialize | Committed；CacheResident 重放另可 Sealed；均带完整 resident |
| Release | Released |
| Acknowledge | Acknowledged |
| Seal | Sealed，仅 CacheResident |
| Write | Committed，仅 CacheResident；echo exact resident/length/digest |
| Read | Sealed，仅 CacheResident；echo exact resident并带4096/payload digest |
| InitializePrivatePage | Committed，仅 PreserveCommit；echo exact resident/length/digest |
| AcknowledgePrivatePage | Committed，仅 PreserveCommit；echo exact resident/0/原Init请求message digest |

Decommit 的 Success 矩阵单独收窄为：Prepare → Prepared/Committed/Aborted；Commit →
Committed；Abort → Aborted；Observe → Prepared/Committed/Aborted；Acknowledge → Acknowledged。它不接受 Released，
也不接受 Materialize 或 Release。其 range 是请求中的完整 exact range；不存在独立的
page_index、GPA 或 resident 字段。

[Native ABI11](native-abi-v11.1.md) 的 MemoryControl op7 公开三种 method 的 ACK，
以及仅 Reserve 的空 Virtual Release。私有 Preserve Release 继续供 D90 使用，不能被
误删或改成 Native 公共动作。Native 材料化仍由原 FaultReply 路径定位当前 owner。
上下层分别保留各自未知结果；ACK 只退休已确认且无引用的原记录，不能替代关闭证据。
真实 VS→HS/all-hart 执行与 client grants 的开放仍由 OpenSpec 生产验证门决定。

Native ABI19 的匿名 MemoryControl op7 继续拒绝 Seal=8、Write=9、Read=10、CacheResident=4、Sealed=6，
并明确拒绝 InitializePrivatePage=11 与 AcknowledgePrivatePage=12。本私有 v9 切换不登记公开
Source tag 或私页写入口，不代替 creator/MM/Guest 验收。Observe 的 Committed 也不携带
初始化 cursor/nonce，不能据此确认某页已初始化或清除未知 Init/ACK。
