# Persistent raw store v1.1

> 状态：**versioned normative specification**。本文只固定normal block namespace中的持久格式；
> D123 protected boot prefix不在该namespace内，也不由本文描述或选择。

发布名遵循 [`../versioning.md`](../versioning.md)。页内 `version = 1`、magic 与 digest domain
表示 major family 1；本次命名为 v1.1 不改变磁盘 bytes。当前格式没有 optional wire extension，
任何线级或 mandatory 语义变化都必须进入下一 major。

## 1. Geometry

- 全部整数little-endian；format revision=`1`；page=`4096` bytes；segment=`1 MiB`（256 pages）。
- logical block bytes只能是512/1024/2048/4096且必须整除4096。
- namespace offset 0/4096是Anchor A/B；offset 8192到1 MiB是format-reserved prefix，formatter
  必须写零，mount必须拒绝任一非零byte。segment arena从exact 1 MiB开始，因此每个segment的起点都
  1 MiB对齐；arena尾部不足完整segment的bytes永不分配。
- committed capacity至少16 MiB、按1 MiB segment对齐且不超过live logical namespace capacity；它包含
  第一个1 MiB format prefix，因此`committed_capacity / 1 MiB - 1`恰好是已承诺的完整arena segment数。
  live namespace尾部可以不足一个page或segment，但不得被anchor承诺或分配。
- 所有page/extent pointer都是normal namespace内byte offset，必须4096对齐、checked end不越
  committed capacity，且不能指向anchor pages。每个arena segment的第0页只由其隐式
  `segment_index -> segment header offset`定位；tree/transaction/object header/payload/root pointer
  和allocation cursor均不得落在segment第0页。allocation cursor可等于committed capacity表示无下一页。

## 2. Anchor page

每页exact 4096 bytes，`header_bytes=320`；offset 320..4080必须全零，4080保存CRC32C
Castagnoli(`[0,4080)`)，4084..4088为零，4088..4096是`SOSRCM1!`。

| offset | bytes | field | rule |
|---:|---:|---|---|
| 0 | 8 | magic | `SOSRST01` |
| 8 | 2 | version | 1 |
| 10 | 2 | header_bytes | 320 |
| 12 | 4 | page_bytes | 4096 |
| 16 | 4 | logical_block_bytes | 512/1024/2048/4096 |
| 20 | 4 | flags | bit0 Open、bit1 RecoveredOpen；其余0，二者不能同时置位 |
| 24 | 32 | store_id | nonzero opaque persistent id |
| 56 | 8 | anchor_generation | nonzero，durable commit严格递增 |
| 64 | 8 | session_sequence | formatter可为0；每次Open严格递增 |
| 72 | 8 | clean_session_sequence | Closed时等于session；Open时严格小于session |
| 80 | 8 | unclean_recovery_count | saturating禁止；溢出失败 |
| 88 | 8 | committed_capacity_bytes | §1范围 |
| 96 | 8 | allocation_cursor | next append page offset；不得小于1 MiB |
| 104 | 8 | last_transaction_offset | formatter anchor可0，否则nonzero |
| 112 | 32 | last_transaction_digest | offset为0时全零，否则nonzero |
| 144 | 8 | allocation_root_offset | empty不允许；formatter必须建立allocation root |
| 152 | 32 | allocation_root_digest | nonzero |
| 184 | 8 | object_root_offset | empty可0 |
| 192 | 32 | object_root_digest | 与offset同时零或nonzero |
| 224 | 8 | ref_root_offset | empty可0 |
| 232 | 32 | ref_root_digest | 与offset同时零或nonzero |
| 264 | 8 | receipt_root_offset | empty可0 |
| 272 | 32 | receipt_root_digest | 与offset同时零或nonzero |
| 304 | 8 | charged_bytes | allocation tree全部segment `charged_pages * 4096`的checked精确和 |
| 312 | 8 | reserved | 0 |

选择规则与boot-control相同：一个有效取它；两个有效取唯一较高generation；同generation双有效、双无效、
generation overflow均recovery failure。CRC只检测torn/random corruption，不是认证；metadata/page digest
负责内容闭包。两个anchor都有效时还必须属于同一`store_id`和logical block geometry，较新页的committed
capacity、session sequence、clean session sequence与unclean recovery count均不得倒退；否则不是一条可
证明的旧→新历史，必须整体进入recovery failure。

mount admission必须在选择anchor前分别严格解析两页的自身结构；无效页只能在另一页完整有效时被忽略。
对一个完整有效anchor，还必须拒绝`anchor_generation=u64::MAX`、不按segment对齐的
committed capacity、越界/非page对齐的allocation cursor和charged bytes，以及任何进入format prefix的
transaction/root pointer。`8192..1 MiB`允许分块读取，但验证器必须绑定绝对offset、只接受连续无重叠前缀，
并在exact 1 MiB终点产生完成事实；“某个读取chunk全零”不能替代整个保留区证明。

这里的“无效页”只指page自身的magic/version/reserved/CRC/marker和内部字段闭包无效。选择器必须先在该
结构域内确定最新anchor，再把**已选最新页**与live block size/capacity对账；最新页的committed capacity
超过live capacity或block size漂移时整体mount失败，绝不能把geometry mismatch降格为“该页无效”后回退旧页。

当前authority-free实现边界已经覆盖checked geometry、anchor exact encode/parse/A-B选择、保留前缀流式
证明、四种tree page的单页规则与337项固定journal的anchor-rooted level/range closure。624-byte
transaction parser、selected-anchor双向binding、Allocation/segment inventory、current/base四树物理并集、
Object record/merge、Ref/Object与Receipt/transaction关系、canonical write-set重放及逐segment live/charged
exact也已进入同一共享核心。最终`RawStoreAdmittedGeneration`继续独占生成这些事实的ledger scratch并只导出
authority-free physical closure；BootSession authoring也已只能从这个owner派生：调用方不能提交operation、
generation、root pair、页清单或request digest，只能提供有界Allocation-page metadata scratch。共享核心按
base session唯一选择Open或RecoverOpen，checked生成下一generation/session facts，重写完整Allocation COW
tree并导出严格offset升序的write-set页、独立transaction页和exact inactive-anchor页。该计划仍不产生I/O、
service或mount Ready authority。计划线性消费base `RawStoreAdmittedGeneration`，因此调用方不能一边保留
旧owner、一边提交下一代。正式root现已按该三段接口执行真实Write及两次Flush；第二次Flush成功后才在
private trusted edge消费整个计划，以两遍校验/提交把同一segment ledger原地晋升为proposed generation并
返回新的`RawStoreAdmittedGeneration`。第一遍闭合proposed anchor、transaction、write-set数量、逐segment
fact/claim及live/charged总量，第二遍只提交已经证明不会失败的同一组更新；任何校验错误都会消费plan并由
唯一ledger owner的析构清空完整scratch，不能泄露base owner或half-promoted owner。这个晋升方法本身仍不
执行也不证明I/O，只有正式root的第二次Flush success分支可以调用。promoted owner仍是authority-free data
owner，不是Endpoint或Ready authority；安装长期service runtime以前继续typed fail且不得发布Ready。

## 3. Page digest与pointer

除anchor与raw object payload外，每个metadata/transaction/object-header page都以
`BLAKE3("ScriptOS RawStore Page v1\0" || page_kind_u16_le || exact_4096_bytes_with_digest_trailer_zero)`
寻址。payload保留完整4096 bytes数据，不内嵌trailer，其外置digest为
`BLAKE3("ScriptOS RawStore Page v1\0" || ObjectPayload(8)_u16_le || exact_4096_payload_bytes)`。
parent/header entry保存`(offset,digest)`；root pair保存在anchor。offset相同但digest不同不匹配，因此segment
重用不能复活stale pointer。

`page_kind_u16`固定为SegmentHeader=1、AllocationTree=2、ObjectTree=3、RefTree=4、ReceiptTree=5、
Transaction=6、ObjectHeader=7、ObjectPayload=8；`9..=0xffff`保留并拒绝。tree header中的kind只接受2..5。

所有非anchor pointer都不得进入1 MiB format-reserved prefix。四棵tree page共用96-byte header，page
digest不塞入header，而固定在offset `4064..4096`的trailer；`payload_end..4064`必须全零。header exact布局为：

| offset | bytes | field | rule |
|---:|---:|---|---|
| 0 | 8 | magic | `SOSRPG01` |
| 8 | 2 | version | 1 |
| 10 | 2 | tree kind | Allocation=2、Object=3、Ref=4、Receipt=5；其他拒绝 |
| 12 | 1 | level | leaf=0；最大7，即tree height最多8 |
| 13 | 1 | reserved | 0 |
| 14 | 2 | entry count | nonzero |
| 16 | 2 | header bytes | 96 |
| 18 | 6 | reserved | 0 |
| 24 | 8 | segment generation | nonzero |
| 32 | 8 | self offset | exact page offset，位于arena且在committed capacity内 |
| 40 | 40 | reserved | 全零；v1不保存leaf sibling交叉边 |
| 80 | 4 | payload bytes | 必须等于`entry_count * exact_entry_bytes(kind,level)` |
| 84 | 12 | reserved | 0 |
| 96 | payload bytes | entries | key按§4 tree-specific comparator严格升序、无重复 |
| 4064 | 32 | page digest | §3 domain hash；计算时本trailer全零 |

internal entry固定80 bytes：40-byte separator key、child offset u64、child digest[32]。leaf entry按tree固定：

- Allocation=96 bytes：key=`segment_index u64 + zero32`；value=`segment_generation u64 + state u8 +
  zero7 + live_pages u32 + charged_pages u32 + segment_header_digest[32]`；state值1..5依次表示
  Free/Active/Sealed/Cleaning/Retired，live pages不超过255、charged pages范围1..256；Free/Retired必须
  `live=0,charged=1`，其余状态必须`charged >= 1 + live`。live计selected mount proof持续需要的data-page
  并集：current roots/object records/selected transaction与last transaction的base tree pages；base-only
  object record不形成旧snapshot，也不计live。charged还包含固定segment header及尚未被安全回收的旧
  COW/尾页；
- Object=96 bytes：key=`zero-domain u64 + RawObjectId[32]`；value=`header_offset u64 + payload_bytes u64 +
  record_pages u32 + zero u32 + header_digest[32]`，其中`record_pages=1+max(1,ceil(payload/4096))`；
- Ref=80 bytes：key=`nonzero tree-domain u64 + nonzero key[32]`。base domain范围为`1..2^63-1`，表示
  business Ref，value=`nonzero RawObjectId[32] + nonzero ref_sequence u64`；最高位为1表示对应base domain
  的内部object claim，此时key与value object id必须逐字相同，末尾u64固定为1。它只表示集合成员关系，
  不是业务Ref计数；tombstone/Release删除entry而不是保存零object；
- Receipt=104 bytes：key=`base StoreDomainId u64 + nonzero/non-max operation_id u64 + zero24`；value=
  `nonzero request_digest[32] + operation_kind u16(ObjectPut=1、RefCAS=2或ObjectRelease=9) + zero u16 + provider_status u32 + result0 u64 +
  result1 u64 + nonzero/non-max anchor_generation u64`。持久provider status只允许Success(0)、NotFound(3)或
  Conflict(4)，其中ObjectPut只允许Success；非Success的两个result必须全零。Success要求
  `result0 == anchor_generation`，ObjectPut的result1只允许New=1/Deduplicated=2，
  RefCAS要求`result1 == result0 == anchor_generation`，ObjectRelease要求page-aligned且不超过committed capacity的domain charge；
  所有状态还必须满足`operation_id <= anchor_generation`；违反该关系的旧页、单页parser结果、mount tree
  closure或replay候选一律拒绝，不能把大operation id解释为未来reservation。完整mount还要逐项证明current
  Receipt tree的每个entry满足`receipt.anchor_generation <= current anchor`，base tree满足`<= base anchor`；
  current/base共用同一root时采用较旧的base上界。不能只验证selected transaction所在domain而放过其它domain
  的future receipt；

v1禁止leaf sibling交叉边：root/internal child已经形成唯一Merkle DAG，额外把下一leaf offset/digest写进页
摘要，会使一次COW点更新递归改变全部前驱leaf，退化为前缀全树重写。范围扫描必须保存root-bound parent
path；到达leaf末尾后重新认证最近仍有下一child的parent，再沿该child的最左路径下降。单页parser只完成
header/digest/tail/entry闭包；只有从selected anchor root出发的遍历才能证明完整tree closure。

internal separator key定义为对应child subtree的**exact最大key**。parent给child的合法范围依次为
`(parent lower bound, separator0]`、`(separator0, separator1]`……；child leaf/internal page的全部key必须
落入该范围，且存在upper bound时最后一个key必须逐字等于upper。child level必须等于parent level减一，
page/entry nonempty。由此cycle会因level不可能严格下降而失败，同一page alias到两个branch会因互斥range
或重复separator失败，不需要按磁盘容量建立无界visited set。4 KiB页最多容纳49个80-byte internal entry，
level最大7，因此depth-first pending journal上限固定为`1 + 7 * (49 - 1) = 337`项；超过即格式失败。

DFS通过internal child按key顺序消费leaf，不接受页外导航提示。walker完成时返回的closure绑定tree kind、
root offset/digest、实际page/leaf count和
first/last key；每个成功consume还返回不可由单页parser构造、并绑定exact walk root pair的walked-page
fact，后续tree-specific verifier只接受该fact，避免把未从anchor root到达的局部合法页或另一棵合法树的
页混入closure。它仍须与allocation tree、selected transaction及其他root联合对账后才有mount含义。

## 4. Authenticated COW trees

三棵业务tree与一棵allocation tree均为4 KiB COW B+tree。key严格升序、无重复；internal node每项保存
40-byte separator key、child offset与child digest；root/child level必须每层减一，leaf level=0；高度
上限8。parser拒绝cycle、alias page、越界entry、hidden tail、非零保留导航字段与非canonical空root。

所有key字段仍按全格式规则little-endian编码，但**禁止**直接比较其40-byte编码。唯一comparator按tree类型
解释canonical tuple：Allocation=`segment_index`数值升序；Object=`RawObjectId[32]`byte升序（domain固定0）；
Ref=`(StoreDomainId数值, RefKey[32] bytes)`；Receipt=`(StoreDomainId数值, operation_id数值)`。leaf页内排序、
internal separator、跨页range和全tree first/last必须调用同一comparator；否则little-endian的255/256边界
会产生错误顺序。

- object tree key=`[domain=0 u64, RawObjectId 32]`；value=`header_offset u64 + payload_bytes u64 +
  record_pages u32 + reserved u32 + header_digest[32]`；
- ref tree key=`[StoreDomainId u64, RefKey 32]`；value=`RawObjectId 32 + ref_sequence u64`；
- receipt tree key=`[StoreDomainId u64, operation_id encoded in key[0..8], key[8..32]=0]`；value保存
  request digest、operation kind、provider status、两个result words、anchor generation；同一base domain
  最多一项，且该项就是该domain最新durable terminal receipt，更新operation时以COW替换旧项；持久status
  只允许Success，或RefCAS/ObjectRelease的NotFound/Conflict，其他provider failure不能写入tree；
- allocation tree key=`[segment_index u64, zero32]`；value保存segment generation、Free/Active/Sealed/
  Cleaning/Retired状态、live/charged pages与header digest。

`StoreDomainId=0`只保留给全局object pool/allocation；receipt与transaction只能使用最高位为0的base domain。
Ref tree最高位为1的tree-domain只允许上述内部claim；caller payload永远不能直接选择它。

## 5. Object record

对象payload最大256 KiB（64 pages）。record为一个4 KiB header page加1..64个payload page；空对象仍有
一个全零payload page且`payload_bytes=0`。完整record必须连续位于同一segment的data pages内，不得跨越
下一segment header。header magic=`SOSROBJ1`、`header_bytes=2144`，offset `2144..4064`必须全零，
`4064..4096`保存ObjectHeader(kind=7) page digest：

| offset | bytes | field | rule |
|---:|---:|---|---|
| 0 | 8 | magic | `SOSROBJ1` |
| 8 | 2 | version | 1 |
| 10 | 2 | header bytes | 2144 |
| 12 | 2 | page kind | ObjectHeader=7 |
| 14 | 2 | flags | 0 |
| 16 | 8 | segment generation | nonzero，须与allocation tree对应segment一致 |
| 24 | 8 | self offset | record header exact data-page offset |
| 32 | 32 | RawObjectId | nonzero，须与whole-object digest一致 |
| 64 | 8 | payload bytes | `0..=262144` |
| 72 | 4 | payload page count | `max(1, ceil(payload_bytes/4096))`，范围1..64 |
| 76 | 4 | record pages | exact `1 + payload_page_count` |
| 80 | 8 | created anchor generation | nonzero且非`u64::MAX` |
| 88 | 8 | reserved | 0 |
| 96 | 2048 | payload page digests | 64个32-byte槽；使用槽nonzero，未使用槽全零 |

payload page `i`的offset固定为`self_offset + (i+1)*4096`，不另存pointer；header与全部payload必须留在
同一个segment的data-page范围。payload页不含magic、header或内嵌digest trailer，其外置digest按§3 kind=8
覆盖exact 4096 bytes。最后一页超出`payload_bytes`的tail必须为零；空对象的唯一payload页必须全零。

RawObjectId必须等于`BLAKE3("ScriptOS RawStore Object v1\0" || exact payload bytes)`，不哈希zero padding。
验证顺序固定为object tree leaf的header pair、header envelope/digest/segment事实、按序每个payload的
offset/page digest/zero tail、最后whole-object id；全部完成前不得向caller复制任何字节或把record计入
reachable object closure。相同payload digest不能替代错误物理offset的page。

共享核心现已实现object header exact parser和顺序record verifier：header envelope、64槽使用边界、同segment
连续范围、header digest、每页exact offset/full-page digest、末页zero tail及whole-object id全部闭合，错误页
不推进已验证前缀。返回的object closure仍须与object-tree leaf的id/header pair/payload bytes/record pages、
allocation generation以及transaction write-set逐字对账后才成为reachable fact。

## 6. Transaction page

每次mutation在所有新data/COW page之后追加一个exact transaction page，magic=`SOSRTX01`、
`header_bytes=624`、page kind=6，offset `624..4064`必须全零，`4064..4096`保存§3 page digest。transaction
page自身和A/B anchor不进入write-set；除此之外，本次提交新写且被proposed closure依赖的每一个arena page
都必须恰好出现一次。

| offset | bytes | field | rule |
|---:|---:|---|---|
| 0 | 8 | magic | `SOSRTX01` |
| 8 | 2 | version | 1 |
| 10 | 2 | header bytes | 624 |
| 12 | 2 | page kind | 6 |
| 14 | 2 | operation kind | ObjectPut=1、RefCAS=2、Open=3、RecoverOpen=4、Close=5、Grow=6、CleanSegment=7、ReclaimSegment=8、ObjectRelease=9 |
| 16 | 4 | flags | 0 |
| 20 | 1 | proposed anchor index | 0=A、1=B；base index为其异或1 |
| 21 | 1 | base session state | Closed=0、Open=1、RecoveredOpen=2 |
| 22 | 1 | proposed session state | 同上 |
| 23 | 1 | reserved | 0 |
| 24 | 8 | segment generation | transaction self page所在segment的nonzero generation |
| 32 | 8 | self offset | arena内exact transaction page offset |
| 40 | 8 | base anchor generation | nonzero，且加1不得溢出 |
| 48 | 32 | base anchor digest | §6.1 exact base anchor digest，nonzero |
| 80 | 8 | base session sequence | canonical base fact |
| 88 | 8 | base clean session sequence | canonical base fact |
| 96 | 8 | base unclean recovery count | canonical base fact |
| 104 | 8 | base committed capacity | §1 canonical base fact |
| 112 | 8 | base allocation cursor | canonical base fact |
| 120 | 8 | base charged bytes | canonical base fact |
| 128 | 8 | proposed anchor generation | exact `base+1` |
| 136 | 8 | proposed session sequence | canonical proposed fact |
| 144 | 8 | proposed clean session sequence | canonical proposed fact |
| 152 | 8 | proposed unclean recovery count | canonical proposed fact |
| 160 | 8 | proposed committed capacity | §1 canonical proposed fact |
| 168 | 8 | proposed allocation cursor | canonical proposed fact |
| 176 | 8 | proposed charged bytes | canonical proposed fact |
| 184 | 8 | StoreDomainId | ObjectPut/RefCAS/ObjectRelease必须是base domain；其余必须0 |
| 192 | 8 | operation id | 全部operation均nonzero，exact retry不得换号 |
| 200 | 32 | request digest | nonzero，绑定完整规范化request |
| 232 | 40 | base allocation root pair | allocation root始终nonzero |
| 272 | 40 | proposed allocation root pair | allocation root始终nonzero |
| 312 | 40 | base object root pair | canonical zero/nonzero pair |
| 352 | 40 | proposed object root pair | canonical zero/nonzero pair |
| 392 | 40 | base ref root pair | canonical zero/nonzero pair |
| 432 | 40 | proposed ref root pair | canonical zero/nonzero pair |
| 472 | 40 | base receipt root pair | canonical zero/nonzero pair |
| 512 | 40 | proposed receipt root pair | canonical zero/nonzero pair |
| 552 | 8 | write-set page count | nonzero，且不超过proposed arena page count减一 |
| 560 | 32 | write-set digest | §6.2 canonical digest，nonzero |
| 592 | 32 | proposed anchor intent digest | §6.1 non-circular digest，nonzero |

未知operation、非零reserved/flags、错误domain组合、generation不连续、半零root pair或不合法capacity/cursor/
charged bytes一律拒绝。ObjectPut/RefCAS/ObjectRelease只允许在Open/RecoveredOpen中保持session/capacity facts不变；Open只
允许`Closed -> Open`并把session加1；RecoverOpen只允许`Open|RecoveredOpen -> RecoveredOpen`并把session
和unclean count各加1；Close只允许`Open|RecoveredOpen -> Closed`并令clean session等于不变的session；
Grow保持open session facts、只增加完整segment capacity；CleanSegment/ReclaimSegment保持open session与
capacity facts。所有加法都checked，溢出失败。allocation cursor、charged bytes及root变化再由allocation/
object/ref/receipt联合closure按operation逐项核对，不能仅凭本页字段接受。

### 6.1 Anchor binding digest

base anchor digest固定为：

`BLAKE3("ScriptOS RawStore Anchor v1\0" || anchor_index_u8 || exact canonical 4096-byte anchor page)`。

proposed anchor不能直接保存“完整页digest”：anchor的`last_transaction_digest`引用transaction，而transaction
再引用完整anchor digest会形成不可计算的哈希环。v1因此固定proposed anchor intent digest为：

`BLAKE3("ScriptOS RawStore Proposed Anchor v1\0" || proposed_index_u8 || canonical proposed anchor page)`，

其中输入页必须先通过完整anchor parse/CRC/marker校验，再仅把`last_transaction_digest[112..144]`与由它
派生的CRC字段`[4080..4084]`置零；`last_transaction_offset`、其余全部字段、padding和commit marker均保持
原值。最终selected anchor必须把transaction的exact `(self offset,page digest)`写入last-transaction pair，
并且transaction内proposed fields/root pairs必须逐字等于该anchor。这样双方互相绑定但不存在摘要环。

### 6.2 Canonical write-set digest

write-set不建立额外manifest/Merkle实体。所有pair按unsigned byte offset严格升序、无重复，offset必须是
proposed capacity内arena page且不得等于transaction self offset，digest必须nonzero：

`BLAKE3("ScriptOS RawStore WriteSet v1\0" || page_count_u64_le || concat(offset_u64_le || digest[32]))`。

空集合不合法。commit路径从自己的private append/COW journal流式生成它；mount/recovery从base/new roots、
object records与allocation变化重建同一ordered set后复算。只持有digest而不能给出exact pair序列，不构成
write-set closure，也不能证明某页已flush或reachable。

共享authority-free核心现已严格解析上述字段、八类session transition及operation kind 1–9（含
ObjectRelease），并只在selected anchor的index、last-transaction pair、全部proposed
facts/root pairs和intent digest同时匹配时返回selected-transaction data
fact；write-set verifier要求exact count、严格offset升序、非零digest并排除transaction self page，错误输入
不推进journal。base anchor digest与base facts在runtime authoring时还必须对当前selected base逐字复核；
mount时若旧anchor页已损坏，可使用transaction内受当前anchor引用的base snapshot重建old/new diff，但不能
把该历史snapshot当成仍存活的anchor authority。

写入顺序固定为：先按严格offset升序写完write-set中的全部data/metadata页，再写transaction page并执行
第一次Flush；之后才写exact inactive anchor并执行第二次Flush。第二次Flush是唯一commit point。调用接口
必须把write-set、transaction和inactive anchor分成三个不可混淆的阶段，不能把transaction混进普通page
迭代器后由调用方猜测Flush边界。recovery只接受selected anchor引用且digest全等的transaction；未被anchor
引用的完整或残缺transaction/page都不重放，也不立即视为Free。

client retry规则也是格式提交的一部分：QueueExhausted/Cancelled只有在provider已证明没有设备效果时才可
重试exact同一请求；CompletionUnknown、Flush unknown、device error、非规范reply或无法关闭的已启动调用
都必须停止本次root，保留可由下一次mount选择/判定的介质事实。不得通过重新生成operation id、request
digest、目标anchor或COW页把unknown completion解释成“新尝试”。第二次Flush成功只证明磁盘提交；随后
只能由持有同一线性plan的trusted root把base ledger原地晋升，晋升结果必须绑定同一proposed anchor、
transaction、Allocation facts与逐segment page claims。旧owner已经被plan消费，晋升失败又会scrub唯一
ledger，所以不会出现两个generation owner并存。即使晋升成功，仍必须把这个owner装入长期service state并
完成Ready联合门，不能把authority-free owner直接当成已发布服务。

business request digest固定为
`BLAKE3("ScriptOS RawStore Mutation Request v1\0" || store_id || domain_u64_le ||
operation_u16_le || operation_id_u64_le || operation-specific canonical fields)`。ObjectPut字段依次为
`expected_object_id[32] || total_bytes_u64_le`；RefCAS依次为`ref_key[32] || expected_object_id[32] ||
expected_sequence_u64_le || desired_object_id[32]`；ObjectRelease字段为`object_id[32]`。所有id/hash采用线级
byte顺序，不能对descriptor word的宿主内存表示直接hash。Receipt tree的latest-only规则使current root中
`(domain, 1)` lower-bound lookup唯一得到该domain high-water；相同operation id只有kind与digest全等才可
Replay，较小id或同id漂移均为Stale。更大id还必须满足operation id不是`u64::MAX`，且
`operation_id <= current_anchor_generation + 1`、checked加一结果也不是`u64::MAX`才是Fresh；超过上界
拒绝，不能仅凭“大于domain high-water”预留未来序列。current anchor为`u64::MAX-1`时仍允许读取树并把
`operation_id <= G`分类为Replay/Stale，但不得再生成Fresh。每份durable Receipt另要求
`operation_id <= receipt.anchor_generation <= current_anchor_generation`。该查找结果只是数据fact，
不授予Endpoint或block I/O。
Fresh结果不是裸枚举标签；它固定携带store id、anchor generation、committed capacity、current Receipt
root与canonical mutation intent，并只能由上述root-bound verifier构造。COW author必须线性消费同一代
admitted owner并重新核对全部字段，不能接受调用方重建的“fresh=true”或仅凭operation id开始分配。

ObjectPut不得在生成通用mutation digest后丢弃其语义字段。`RawStoreObjectPutIntent`必须同时保留
expected ObjectId、total bytes与该mutation identity；Begin请求可生成它，Commit/Abort/Chunk不能重新生成。
进入Object COW前，commit staging必须以exact `[[u8;4096]]`稳定借用提交给core：zero-byte对象要求一张全零
payload页，其他对象要求exact `ceil(total/4096)`页、最多64页；最后一页unused tail必须全零。core复算每页
ObjectPayload digest和`BLAKE3("ScriptOS RawStore Object v1\0" || exact used bytes)`，只有与intent ObjectId
逐字相等才返回继续借用同一页集合的verified payload fact。page digest标量或whole-object hash标量都不能
脱离这些bytes单独充当record author输入；该fact本身也不决定placement或产生Write authority。

ObjectPut的current-state判定不是一个可由调用方报告的`deduplicated`布尔值。第一步必须从admitted generation
的current Object root按ObjectId做authenticated lower-bound descent。空Object root只有在current object-record
count为零时才能形成空路径；非空tree必须保留exact root-to-leaf pages与leaf insertion index。exact key命中只
返回current Object entry并清除路径，因为immutable Object不得原地替换；它还必须继续完成record closure验证。
真正缺失才返回可供Object COW消费的typed insertion path。payload长度与exact entry不一致是完整性错误，不得
被重新分类为New。

Object与调用domain的internal
claim都存在时，唯一的no-tree-change source必须联合typed intent、verified staged pages、current generation的
Object/Ref relation closure、exact claim/Object walker facts和完整验证过的object-record closure；store、roots、
ObjectId、payload长度、record页数、header offset/digest、claim sequence以及record的generation/capacity/segment
边界全部重合才成立。该source只允许生成`Deduplicated` Receipt，且新代Object/Ref roots、business/claim计数与
logical charge逐字不变。Object存在而该domain claim缺失仍是Ref insert与新增logical charge，不能走此分支。

“claim缺失”也不是调用方可提供的布尔值。admitted generation必须从current Ref root按
`(domain|2^63, ObjectId)`做authenticated lower-bound descent；空Ref root只有在business/claim计数与global
logical charge同时为零时才能直接形成空路径插入证明，非空tree则必须保留exact root-to-leaf page bytes和leaf
insertion index。若leaf存在exact key，其value必须仍是同一ObjectId且sequence固定为1，并分类为already-claimed；
损坏的claim是格式错误，不得降级为absence。只有真正不存在时，typed path才能继续与verified staged pages、
current Object entry和完整object-record closure联合，派生`record_pages * 4096`及checked-add后的new global
logical charge。该source仍返回`Deduplicated`业务结果，因为全局immutable Object未重写，但必须新增一项internal
claim、令claim count加一并提交Ref COW；Object root、object record与business Ref count保持不变。

只有Object path与claim path都证明absence，且二者的store、generation、Object/Ref roots与同一typed intent逐字
相等，verified payload才能形成`ObjectPutNew` authorization。该线性值必须继续借用exact staged pages，因为后续
object-record author需要写入这些bytes，不能像去重分支一样只保留摘要。它同时保留两条COW path、exact
record charge与checked-add后的new global logical charge。Object absent但claim present没有合法typed transition：
admitted generation的claim-to-current-Object闭包本应更早拒绝这种状态，Commit也不得把它修复或降级为
Deduplicated。该authorization本身仍不决定record offset、tree-page placement或Write authority。

`ObjectPutNew` record placement必须从同一generation的Receipt layout `next_allocation_cursor`派生。完整record按
`ObjectHeader, ObjectPayload[0..n]`连续放置且不得跨segment；当前segment尾部容不下全部`2..65`页时，canonical
start直接取下一segment的data page 1。被跳过的尾部slot保持未声明、未写入，不生成padding page，不进入
write-set page count/digest、Allocation live/charged计数或object record charge；新的allocation cursor从record
末尾继续，因而本append generation不再回填该尾部。若没有下一完整segment，或任一目标slot已被当前物理ledger
声明，必须在I/O前失败。目标Active segment沿用其nonzero generation；目标Free segment只允许从data page 1
进入并采用`old generation + 1`。

record layout的header必须绑定proposed anchor generation、上述segment generation、derived self offset、typed
ObjectId/payload length/record page counts，以及verified staged pages逐页复算的全部payload digest。renderer只能
从仍被layout借用的同一staged page slice产生payload页，header必须重新通过§5 strict parser。该layout不是
write authority；Object entry COW、domain claim COW、Receipt、Allocation、transaction、anchor及physical claim/
write-set closure全部完成前，不得单独持久化record页。

New Object-tree mutation只能把上述record closure编码为一个新leaf entry；没有replace/delete编码路径。leaf
entry的key固定为`zero_u64 || ObjectId`，value固定取record的`header_offset, payload_bytes, record_pages,
zero_u32, header_digest`。Object leaf最多41项，internal最多49项；插入后的canonical split为
`left=ceil(total/2), right=total-left`，所以42项固定21/21。authored顺序固定为leaf outputs、逐层parent
outputs、必要时唯一new root，offset从record末尾继续。新页必须使用与其physical segment一致的generation，
每页重新通过通用tree envelope和Object value parser；caller不能提供entry、child pointer、separator或digest。

非空树的new closure只能按`old page_count - authenticated path pages + authored pages`和
`old leaf_count - 1 + leaf outputs`计算；first key只在插入原全局首项时更新，last key取actual new root maximum。
空Object root首次插入要求mounted current object-record count为零，并固定得到单页、单leaf closure。Object COW
layout仍线性持有record layout与原dual-absence proof；Ref claim COW及generation write-set未关闭前，它不能作为
已提交Object root或被单独写盘。

New claim不得经通用ObjectPut-existing入口伪装，也不得把claim-absence proof交还caller。唯一组合接口消费完整
Object COW layout，并在其内部向common Ref COW author投影只读的exact claim path。对应Ref leaf entry固定为
`domain.claim_tree_domain_raw || ObjectId || ObjectId || sequence=1`，Receipt terminal必须仍为`ObjectPutNew`；
`ObjectPutDeduplicated`不能复用该组合。Ref页的起点固定为最后一张Object COW页之后，最终canonical前缀为
`Receipt pages, complete Object record, Object pages, Ref pages`，跨Free segment时仍只允许从data page 1激活。
组合layout可以逐类render上述页，但不是write set；后续generation planner必须再次核对这些页并一次性派生
Allocation tree、transaction、anchor与Block Write authority。

New durable generation的有序write set固定包含所有新激活的segment header以及
`Receipt, Object record header/payload, Object COW, Ref COW, Allocation COW`，以physical offset全局排序；
transaction和inactive anchor仍分别位于第一次Flush之前及两次Flush之间，不计入该write-set digest。Allocation
leaf对新record页编码`OBJECT_RECORD|CURRENT|MERGED`，对新Object/Ref页编码各自role加`CURRENT`；被Object COW
替换的old path只保留`BASE`，未替换的old Object页保留`CURRENT|BASE`。这些状态不是caller flags，而是由
generation page plan从old claims、exact authenticated paths和new authored offsets重算。

proposed anchor的Object root必须等于Object COW closure，Ref root必须等于claim COW closure；transaction中的
base/proposed四组root、request digest、write-set count/digest、charged bytes与cursor均再次匹配。第二次Flush后
promotion固定令Object record total加一、existing保持原值、new为一，internal claim加一、business Ref不变，
logical charged bytes增加whole-record page charge。任何一项不能checked派生时不得发布新anchor。

同一次admission descent必须把root到目标leaf的exact page bytes复制进caller-owned固定scratch，最大深度为
8页（level 7 root加leaf）。每个child仍由parent separator中的offset/digest选择，并复核level、exclusive
lower bound与exact upper bound；目标大于root maximum时选择最末child，小于minimum时选择首child。Fresh
路径固定leaf内lower-bound index及是否替换同domain旧receipt；Replay/Stale不得留下可交给author的路径。

RefCAS在Receipt admission之后另做一次current Ref root认证下降，但不重复读取同一Ref路径。request fields与
mutation digest保存在同一typed intent；下降按exact `(base domain, ref key)`保留最多8页路径，并由leaf事实
直接分类Ready/NotFound/Conflict。失败清除路径；Ready source若desired非零，还必须绑定同一current Ref root
的exact internal claim与同一current Object root的exact object entry，desired为零则禁止携带这两个fact。
只有完成该绑定的source能进入Ref COW shape，caller不能提供target index、current value或new sequence。

Ref COW shape使用每个old path level的输出页数`0/1/2`和独立root disposition表达，不把空页或unary root
伪装成正常输出。leaf/internal容量均为49；50项固定25/25。删除使某层为0时向父层传播child removal；非root
单child internal保留，最终root单child则collapse到该child，最终0项变empty root pair。root split额外产生
唯一高一级root；除此以外不做borrow、merge或跨层重平衡。shape只消费已经绑定desired claim/Object的source，
仍不决定offset、segment generation、digest或write authority。

Ref COW layout必须以同一admitted generation已经派生的Ref-mutation success Receipt layout为前缀，二者的
typed mutation intent、operation-specific terminal与proposed anchor generation逐字相等。RefCAS terminal只能
是同代success sequence；ObjectRelease terminal只能是其授权闭包派生的new domain charge，不能由调用方另报。
Ref offset只能从Receipt `next_allocation_cursor`继续，
authored order为leaf outputs、逐级parent outputs、可选split root；每页render后重新通过Ref parser核对level、
self offset、segment generation、minimum/maximum key和digest。root collapse可以直接返回旧child pair，empty
结果返回zero pair与`None` closure，二者都不写synthetic Ref page。

若tombstone移除了current全局最左leaf的全部entry且树仍非空，layout必须额外取得新leftmost surviving
subtree的认证first-key fact。该fact从mutation path父页已经认证的exact sibling pair开始，逐层只取entry 0，
每页要求Ref kind、exact offset/digest和严格递减level；最终绑定store id、base generation、current Ref root、
subtree pair/level与leaf first key。separator maximum不得代替这项证明。若原first key不变、new leaf由本次
authoring产生或结果为空，则禁止提供多余fact。new closure按`base pages - old path pages + authored pages`和
`base leaves - 1 + leaf outputs`计算，并以实际new root maximum作为last key。

Receipt COW在任何物理placement之前先关闭terminal与tree shape。terminal输入只能是ObjectPut New/
Deduplicated、RefCAS success(new nonzero sequence)、ObjectRelease success(page-aligned domain charge)、或
RefCAS/ObjectRelease的NotFound/Conflict；RefCAS成功sequence固定取proposed anchor generation，由核心派生
provider status、proposed anchor generation与result words，
不接受调用方直接填写四个线级字段。replace不增加leaf entry；insert使entry count加一。超过leaf 38或internal
49项时按canonical `left_count=ceil(total/2), right_count=total-left_count`分裂，因此39项leaf固定20/19，
50项internal固定25/25；split逐层向root传播，root split新增唯一高一层root。level 7 root仍需split时必须在
分配前失败，不能写出level 8或临时非canonical页。

shape通过后，Receipt COW layout只能由exact admitted-generation owner派生。canonical authored-page顺序为
leaf output从左到右、其parent output从左到右逐级向上，最后才是root split产生的新root；offset从当前
allocation cursor按这个顺序递增，跨segment自动跳过第0页。Active segment页记录当前segment generation；
Free segment必须从data page 1开始，页记录原generation加1，最终整事务另行生成对应的新segment header。
每个internal entry只引用已经完成摘要的更低层新页，因此不存在caller-supplied offset/digest或摘要环。
layout renderer必须重新编码exact 4096-byte Receipt page并交strict parser复验header、entry ordering/value、
self offset、segment generation与digest；任一错误清零本次metadata scratch。

layout不是磁盘reservation、write-set或commit receipt。它只暴露新Receipt root、页数、下一个allocation
cursor以及逐页重放接口，不产生Write authority；完整business mutation author必须线性消费同一owner，逐项
复核layout后从其next cursor继续放置其他业务页、Allocation tree与transaction。Receipt pages在v1统一位于
该business transaction新增data pages的最前部，但实际write-set仍按包含新segment header在内的全体物理
offset严格升序提交。完整plan形成以前，不允许单独写这些Receipt页或据此更新anchor。

v1的`RawStoreReceiptOnlyPlan`统一关闭所有不改Object/Ref事实的business generation，但不统一其语义授权。
RefCAS/ObjectRelease只有NotFound或Conflict可由terminal-failure source进入；ObjectPut只有完整
existing-object/existing-domain-claim authorization可由独立private source进入`Deduplicated`，裸terminal、
调用方布尔值或只有ObjectId的fact都不够。ObjectPut source在构造plan时消费typed authorization，把intent、
current relation、claim、Object entry、完整record与record charge密封进plan；staged bytes已经由该authorization
闭合且此分支不写payload，因此无需跨两次Flush继续借用，但promotion必须重新验证密封事实与current owner完全
一致。author线性消费admitted-generation owner与layout，再次逐页核对layout全部owner-derived placement和
digest事实；从layout的next cursor全量生成Allocation tree，最后分配transaction。transaction必须写入原
intent的nonzero StoreDomainId、operation、operation id与request digest，base/proposed Object和Ref root必须
逐字相同，proposed Receipt root必须等于layout root。new Receipt、new Allocation和所有新启用segment header
组成按offset递增的write set；transaction和inactive anchor不在该write-set page list中，分别位于第一次Flush
前和两次Flush之间。任何预检失败都不得产生可写page或推进owner；Allocation scratch清零并把原owner返回。

该plan的`promote_after_durable`只是第二次Flush之后的线性内存状态推进，不是I/O completion receipt。推进后
上一代Allocation tree和被替换的Receipt source path只保留base claim，仍由new Receipt root引用的旧页保留
`current|base`；上一代transaction不再live，新Receipt/Allocation/transaction成为current。physical charged
pages只增不因不可达旧页回收，live pages则按current+exact base
重新计算。任何Receipt-only结果都不得改变Object/Ref root、session/capacity、business ref/object claim数或
logical charge。

RefCAS、claim-creating ObjectPut与ObjectRelease成功使用同一`RawStoreRefMutationPlan`，不另设“先改Ref、再补
Receipt”的阶段。三者在进入plan前仍保留不同typed authorization proof；入口线性消费exact owner、
operation-matched success Receipt layout和由它继续派生的Ref layout；三者的store/base generation、canonical intent、proposed generation、
Receipt/Ref source roots、source path、逐页offset/segment generation/digest、new roots、tree closure与相邻cursor
必须全部重放核对。Allocation从Ref `next_allocation_cursor`继续全量生成，transaction同时绑定new Receipt root与
new Ref root；ordered write set包含新segment header、Receipt、Ref和Allocation页，仍不包含transaction与anchor。
成功promotion把business Ref sequence固定为proposed anchor generation：insert令business Ref数加一，delete减一，
replace不变。ObjectRelease promotion只令internal claim数减一，business Ref数不变，并采用授权闭包派生的new
global logical charge；ObjectPut claim insert则只令internal claim数加一，采用exact record charge派生的new
global logical charge，并把新claim sequence固定为1。三种operation都保持Object root/object record数不变。
empty delete即使不写Ref页，也必须
提交Receipt、Allocation、transaction与anchor的完整一代，不能把zero-page layout当作无状态成功。

COW轮转按“路径页被替换、旁支仍共享”登记物理可达性。上一代Receipt/Ref source path页只保留base claim；仍由
new root引用的旧sibling/subtree页必须保持`current|base`，新写页只标`current`。不得因为root pair变化就把整棵
旧树统一降为base，否则下一代会把仍可达的共享页当成垃圾。ObjectRelease已经由exact claim删除source进入上述
统一Ref-mutation author。ObjectPut的“Object与本domain claim都已存在”typed source进入无Object/Ref变化的
Receipt-only成功代；“Object存在、claim缺失”typed source进入同一个Ref-mutation author，只增加claim而不重写
Object record/Object tree。其余成功状态仍须等Object/object-record COW author完成后进入同一整代协议，禁止用
裸terminal或调用方报告的去重结果生成成功transaction。

ObjectRelease success source必须绑定同一Fresh intent与current relation closure中的四项证据：目标internal claim
的exact root-to-leaf path、同ObjectId的current Object entry、base domain完整business Ref range中不存在该
ObjectId的闭包、以及internal claim range逐项绑定Object后得到的exact domain charge闭包。缺目标claim生成
NotFound；business range发现引用生成Conflict；Object/claim/root/generation漂移是格式完整性错误。成功shape只
删除`(domain|2^63, object_id)` claim，不能删除Object entry或object record，也不能接受调用方提供new charge。
new domain charge与global logical charge都由已验证旧值减去`record_pages * 4096`派生；claim count减一、business
Ref count不变。它随后与success Receipt layout进入同一Ref-mutation/Allocation/transaction/anchor整代协议；
promotion后Object root逐字不变，只有exact claim path降为base，未改sibling仍保持`current|base`。

所有完整generation plan共享一个无权威持久化表面：有序write-set逐页renderer、transaction page及inactive
anchor page。BootSession和Receipt-only plan不得各自维护一套写盘/Flush实现；生产root对该表面执行唯一的
两次Flush函数。这个统一只消除控制流重复，不合并三个durability phase，也不把Block authority下沉到shared。

## 7. Session与capacity mutation

formatter先把两个anchor及其间的format-reserved prefix清零，再写canonical allocation tree，最后只写
Anchor A generation 1、Closed/session 0与empty业务roots；Anchor B保持全零。NORMAL mount不得创建该状态。

Open、RecoveredOpen、Closed、Grow都是内部StoreDomain操作，也必须经过§6。旧anchor Open时，新session
递增session sequence和unclean count并写RecoveredOpen；旧anchor Closed时写Open。Closed commit仅在全部
外部mutation terminal、block Flush成功后允许。live capacity小于committed capacity拒绝；大于时只把
完整新segment以Grow transaction加入Free set，尾部余数不入账。

Boot mount的Open/RecoverOpen authoring以`RawStoreAdmittedGeneration`为唯一输入。`anchor_generation + 1`
同时作为本次内部operation id；request digest固定绑定operation、proposed generation、当前active-anchor
canonical digest及proposed-anchor intent digest。Allocation tree始终全量COW：保留current generation中除
旧transaction以外的live claim，加入本次新Allocation页和transaction页；charged pages只增加新物理页，
不能因旧页在新root下不可达而提前扣减。append跨segment时只能从该Free segment的data page 1开始，先写
`Free(g) -> Active(g+1)`的新header；此前Active segment在新Allocation view中转为Sealed，最后承载新页的
segment保持Active。任一checked overflow、occupied slot、非canonical cursor、scratch不足或摘要不闭合均在
I/O前失败，不能生成部分提交计划。

## 8. Segment lifecycle

arena中的每个segment第0页是generation header，只能由segment index隐式定位；其余255页承载
record/tree/transaction。任何普通root/child/record pointer落到第0页均为格式错误。状态单向为
`Free(g) -> Active(g+1) -> Sealed(g+1) -> Cleaning(g+1) -> Free(g+1)`；generation溢出永久Retired。
一个transaction可以封存旧Active并激活一个Free，但anchor提交前两者仍按旧allocation root解释。

segment header是immutable generation fact，exact 4096 bytes、magic=`SOSRSEG1`、`header_bytes=96`，
offset `96..4064`全零，`4064..4096`保存SegmentHeader(kind=1) page digest：

| offset | bytes | field | rule |
|---:|---:|---|---|
| 0 | 8 | magic | `SOSRSEG1` |
| 8 | 2 | version | 1 |
| 10 | 2 | header bytes | 96 |
| 12 | 2 | page kind | SegmentHeader=1 |
| 14 | 2 | flags | 0 |
| 16 | 32 | store id | exact anchor store id，nonzero |
| 48 | 8 | segment index | zero-based arena index，必须小于committed segment count |
| 56 | 8 | self offset | exact `1 MiB + index * 1 MiB` |
| 64 | 8 | segment generation | nonzero；1的previous为0，否则previous必须exact `generation-1` |
| 72 | 8 | previous segment generation | 上述exact predecessor |
| 80 | 8 | activated anchor generation | 写入本generation header的proposed anchor generation，nonzero且非`u64::MAX` |
| 88 | 8 | reserved | 0 |

formatter为初始generation 1写`previous=0, activated_anchor_generation=1`。后续只有
`Free(g) -> Active(g+1)`写新header；Active/Sealed/Cleaning/Free状态切换不重写同generation header。
allocation leaf的index/generation/header digest必须与该页逐字一致。header是write-set中唯一允许位于segment
第0页的普通pair；它不能被tree/transaction/object pointer引用。

同一个segment generation内的255个data slot是append-only/write-once：页一旦进入任一已提交write-set，
不得在generation不变时原地改写。只有该segment完成Cleaning/Reclaim并以`Free(g) -> Active(g+1)`写入新
header后，旧offset才可重新分配。这个约束使`(segment index, generation, data-page slot)`成为mount期间的
稳定物理identity；page digest继续负责内容完整性，generation不能替代digest。

共享核心现已严格解析segment header的store/index/derived offset/generation predecessor/activated anchor/
zero tail/page digest，并已把allocation leaf计数规则收紧为上述live/charged语义。allocation verifier只
接收root walker产生、绑定selected allocation root的walked leaf，以41项固定journal逐个请求segment
header，要求index覆盖`0..segment_count`无缺口，并checked汇总live/charged与selected anchor；其输出仍未
证明每一个声明live page都被其他tree/object/transaction closure恰好解释。

完整mount必须另有按committed segment精确分配的易失physical-page ledger。它不落盘，不进入public ABI；
每个data slot至少区分page role与current/base claim，每个segment保存allocation期望generation和live/
charged facts。同一current或base集合内重复claim、跨role alias、segment generation漂移、header slot作为
data page全部拒绝；同generation write-once前提下，current/base可以共享同kind exact COW page并只计一次
live。ledger scratch硬上限为每segment 512 bytes，分配失败就是mount失败，不能用Bloom filter、hash抽样或
跳过旧root验证降级。

除formatter generation 1外，selected transaction的四个nonempty base root都必须完成tree closure。这些
base tree page是write-set差分证据并计live；base object leaf中的record范围只参与与current object entry的
有序merge，不建立可读旧object snapshot。current object entry与base entry的object id、header pair、长度
及页数全等时record为既有，否则其current header/payload全部为new。transaction write-set必须逐项等于
`current tree pages - base tree pages`、new current object record pages及本generation新segment header的
offset/digest并集；transaction自身、anchor和base-only page排除。联合账本最终按segment得到的live并集
必须逐项等于allocation leaf `live_pages`，仅总和相等不构成closure。

当前共享实现已要求allocation verifier取得exact segment-count scratch，并把同一selected-root walk的全部
Allocation internal/leaf page先按offset与generation登记，再逐segment吸收header/inventory facts；漏页由
tree closure page/leaf count拒绝，重复claim和tree/header generation drift由physical ledger拒绝。该
allocation closure是ledger接收selected transaction的硬前置门；transaction必须是selected-anchor binder
签发的fact，其page本身按Transaction/current登记，并一次性固定四个base root。

后续tree登记只接受root walker签发的`walked page`以及与其root/kind/count全等的closure。每个current/base
root各有独立固定进度；同kind exact COW slot可同时带current/base位且live只加一，不同kind或transaction
与tree共享slot一律拒绝。base/current Allocation root完全相同时沿用已经关闭的current closure并补base位，
不进行第二次walk。

current Object leaf的每个entry必须由该walked-page fact派生，不能从局部parser或调用者字段重新构造。ledger
用它逐项绑定一个strict object header；header通过后把header和1..64个连续payload slots原子登记为
ObjectRecord/current。登记只消费header中已认证的offset/digest表，不在mount阶段读取payload；后续对象读取
仍须验证单页digest、末页zero tail与whole RawObjectId。current Object closure关闭且全部leaf entry都有且
仅有一个record登记后，current-record计数才可关闭。

object-entry diff不是调用方布尔参数。共享merge verifier对distinct current/base roots各保存至多一张Object
leaf（总scratch硬上限16 KiB），要求两侧walker fact、root、leaf顺序与最终closure全等，再按RawObjectId
线性推进。exact existing要求object id、header offset/digest、payload bytes、record pages全部相同；同id但
任一value漂移仍是new，base-only不登记record。相同root pair只消费一次current stream并把全部entry分类为
existing。每个分类fact必须恰好消费一次已经登记的current record：existing给同一slots补base位，new保持
current-only，二者都写一次性merged位防重放；existing header的created generation不得晚于transaction base
generation。merge closure绑定两侧root及current/existing/new计数，并与ledger逐项对账。

formatter generation 1与普通generation使用同一physical closure shape，但只能走两个互斥finish门。
formatter要求无transaction与业务root，并编码全零transaction/write-set pair。普通generation要求同一
ledger上的全部current/base tree、object record/merge、Ref/Object、Receipt/transaction和write-set门均已
关闭；final preflight逐项重绑store id、anchor generation、selected transaction offset/page digest、write-set
count/digest，并按segment核对actual live，checked求和charged pages后与anchor charged bytes全等。成功fact
携带这些identity与总量且不授予I/O或mount authority；失败随ledger析构清空caller scratch。

write-set exact diff复用physical ledger的天然offset顺序，不分配第二份manifest。逐segment先判断本generation
新header，再按slot扫描`current && !base`：tree page重读并按role复验digest；new ObjectRecord重读header，
header digest与其payload digest表依次提供连续record pairs，payload内容仍不读取。扫描流直接进入
`RawStoreWriteSetVerifier`；transaction/anchor/base-only/existing record不得出现。Ref leaf的RawObjectId通过
current Object root逐项有界lookup证明存在；每个business Ref的sequence不得大于selected anchor generation，
并且还必须证明同base domain的内部claim存在，
每个内部claim也必须命中current Object root；ObjectPut/RefCAS/ObjectRelease的selected transaction还须在current Receipt
tree命中exact `(domain, operation_id, request_digest, kind, current anchor generation)`。这些关系门和每段
`observed_live_pages == expected_live_pages`全部完成前，不得签发普通generation physical closure。

physical ledger首次接受selected transaction时保存其exact `(self_offset, page_digest)`；后续write-set verifier、
Receipt关系与final closure必须逐项重绑这对ledger-owned identity。selected anchor的last-transaction pair只是
首次admission的必要证据，不能替代ledger对“自己实际消费的是哪一页”的记忆；formatter对应pair必须全零。

共享核心的write-set rescan现已实现：构造时先要求全部tree/object/merge closure与逐段live exact成立；扫描
按segment/slot天然顺序推进，新header直接消费inventory digest，tree请求必须重读exact kind/offset/generation，
new record只重读header并原子消费其header/payload digest序列。请求失败不推进游标，record剩余count不足时不
部分更新hash；完整扫描后仍由transaction内的count/digest作最终相等门。其输出只是后续关系门可消费的
authority-free closure，并绑定store id、anchor generation及exact transaction offset/page digest，不是
mount Ready。

Ref/Object关系门现已进入共享核心。每个Ref leaf由完整root walk签发root-bound typed fact；Object lookup只
接受完整Object tree closure，并沿root/child exact digest与严格递减level读取唯一B+tree路径，最多八页，
不存在时失败而不是接受局部合法leaf。physical ledger按typed Ref key严格升序消费全部fact，要求lookup结果
绑定current Object root且RawObjectId全等，并以current Ref leaf实际entry count关闭无缺口门。每张Ref leaf
在完整tree closure后的第二遍root walk中逐entry完成关系lookup，不缓存全量Ref或对象索引，保持M1最坏
`O(ref_count * tree_height)`和常数额外内存；未来缓存不得改变验证结果。

claim关系使用同一棵Ref tree而不增加第五棵树，也不要求容量级索引。current Ref tree必须先完成一次完整
anchor-rooted closure，关系验证再进行第二次完整leaf扫描：business entry通过closed Ref root对
`(base_domain | 2^63, object_id)`执行exact lookup；internal claim则通过closed Object root执行exact lookup。
两种lookup都严格重放唯一root-to-leaf digest路径，最多八页。ledger按第二遍的canonical key顺序消费每个entry，
拒绝缺claim、跨domain claim、claim/object漂移、重复或漏项；每个claim把Object entry的
`record_pages * 4096`一次性加入checked logical charge。最终relation closure绑定store、anchor generation、
committed capacity、current Object/Ref root、business entry count、claim count和全domain logical charge
总和。per-domain分布由Ref root本身承诺，格式不
新增可漂移charge tree或摘要；运行时查询按domain claim range重算，可丢弃缓存不具authority。空Ref root产生
双零count/charge。该closure完成以前，promoted owner仍只能返回`ServiceUnavailable`，不得发布Ready。
Release时的反向扫描同样以实际business Ref tree为authority，不能用未验证的内存计数绕过。

admitted generation必须继续保存mount时完成的current Object/Ref tree closure，而不只保存root pair。
closure包含exact root、page/leaf count与canonical first/last key，使运行时exact lookup只能从已证明的当前key
区间开始；base tree、调用方拼出的root pair或缺失range的临时fact都不能作为查询输入。BootSession只改
Allocation root时，Object/Ref closure随同唯一ledger原样晋升；后续mutation生成新root时必须由同一COW事务
产生并安装新的完整closure。

按需对象读取先用current Ref closure命中`(caller_domain | 2^63, object_id)`并验证canonical claim，再用
current Object closure命中exact Object entry。entry与header必须在object id、header offset/digest、payload
bytes、record pages及generation范围上全等。v1对象最多256 KiB，所以range读取仍顺序验证全部payload页、末页
zero tail和whole-object id；只把请求交集写入最多64 KiB的provider-private staging scratch。完整验证结束前
不得写调用者Buffer，随后还必须重新验证Buffer mapping/custody，才可一次复制并回复。offset等于对象长度
得到零字节成功，offset大于长度拒绝。`ReadRef`只能把current Ref closure中exact低63位domain的business
entry转成observation；internal claim不属于client-visible Ref。上述fact均不授予I/O、Buffer或Ready authority。

per-domain charge不遍历无关domain，也不增加持久索引。verifier用claim-domain下界从closed current Ref tree
下降到唯一leaf；读完当前leaf仍未越过domain时，使用固定深度parent frame重读exact internal页，选择下一个
child并沿最左路径下降到后继leaf，直到出现更大domain或root-bound cursor耗尽。frame只保存parent
offset/digest、level和已选child index，不缓存页bytes；每次重读仍须验证exact digest与原child绑定。每个命中
的internal claim保持原leaf页借用fact，
调用方在复用I/O Buffer前必须复制该页到4 KiB稳定scratch；随后按claim的RawObjectId从closed current Object
tree exact lookup。verifier对扫描到的claim序列和实际完成Object绑定的序列使用同一domain-separated canonical
digest，最终要求count/digest全等，并核对每个Object entry的root/id及`record_pages * 4096` charge可由
payload长度重新导出。空Ref root或不相交的key range产生零claim、零charge closure。该closure绑定store、
anchor generation、Object/Ref roots和base domain，只是`DescribeCapacity`的当前generation数据fact。

Receipt/transaction关系门也已进入共享核心。完整current Receipt root walk签发root-bound typed entry；
ledger只在Receipt tree closure完成后消费exact一项，并核对selected transaction的domain、operation id、
request digest、ObjectPut/RefCAS/ObjectRelease kind与current anchor generation。current/base Receipt root相同意味着本代
不可能新增当前generation receipt，因此business transaction必须拒绝；相反，Open/RecoverOpen/Close/Grow/
CleanSegment/ReclaimSegment只允许current/base Receipt root全等，不能借系统事务写入业务receipt。
`provider_status/result0/result1`保留为provider业务结果，v1 mount关系门不解释它们，只依赖leaf parser已经
完成的canonical value校验。typed fact重复消费、跨root复用或任一identity漂移都不能关闭最终关系门。

上述关系门现已由普通generation final physical closure统一消费；任何缺门、write-set换绑、transaction换绑、
逐段live缺口或charge总和漂移都不能签发该fact。该结论只完成authority-free磁盘结构闭包，不等于block读取
已经接线，也不等于BootSession已恢复或mount Ready。

host offline formatter必须生成同一v1 canonical bytes，不能定义宽松的“builder格式”。当前
`provision-raw-store`以normal namespace geometry构造generation 1：Anchor A有效、Anchor B和reserved prefix
全零；每个committed segment有generation=1/previous=0/activated=1的header；Allocation tree可按41-entry
leaf、49-entry internal fanout扩展到v1高度上限，全部40-byte导航保留区为零。只有实际
承载tree page的segment为Active，`live_pages=tree pages in segment`、`charged_pages=live+header`；其他segment
为Free且`live=0,charged=1`。allocation cursor跳过segment header并指向下一个data slot，anchor charged bytes
是全部segment header与tree page的checked总和。

输出必须先在未发布的全新文件上通过本章同一shared parser/walker/allocation/formatter closure，再sync并以
不覆盖既有路径的方式发布。host成功不是runtime mount receipt；standalone normal-namespace artifact的machine
composition、设备写入与Flush不属于该fact。

cleaning必须先把所有reachable内容复制并建立新roots；新anchor durable后，后续独立transaction才能把
旧segment转Free。任何root/transaction/reader仍引用旧offset时都不能重用。M1允许只实现分配轮转而不实现
cleaning，但格式parser与状态机必须保留上述约束，不能把Sealed segment静默覆盖。

`charged_pages`是尚由该segment物理占用的页数，不因旧页退出root closure立即下降；只有reclaim transaction
证明旧页不再被root/transaction/reader引用后才能减少。segment header始终占1页，故charged永不为0；
anchor `charged_bytes`是完整allocation tree上全部charged pages的checked总和，不能从allocation cursor估算。

## 9. Failure matrix

必须拒绝wrong magic/version/page/block size、unknown flag、nonzero reserved/padding、CRC/marker、双anchor
同generation、capacity shrink/overflow、root pair半零、pointer进入anchor/越界、tree cycle/alias/order/
level错误、segment generation漂移、transaction base/proposed/anchor/write-set不匹配、object header/page/
whole hash错误、ref悬空、receipt request drift、session counter overflow、Flush unsupported/失败与
uncertain block completion。任一失败不得发布Ready、durable receipt、对象字节、reference新值或Closed。
