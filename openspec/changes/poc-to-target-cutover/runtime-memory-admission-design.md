# H3 运行期内存准入：额度由谁记，容量由谁担保

> 2026-09-13，C4 tasks 5.3 / MM-2 / PAGER-2 / MEM-HEAP-1 H3。
> **已确认（2026-09-13）**：用户已批准下述运行期记账权威分工并授权继续实现。
> D122 已批准的 allocator、匿名内存、4KiB commitment 和关闭顺序继续有效；
> 本文的批准不等于接口已接通，冻结 C3 仍在十一根 generation 联合切换前保持原契约。

## 当前执行位置（2026-09-13，review §254）

当前 Native ABI10、WorkspaceMemoryGateway v5、C4 SystemMemory revision3 已接终态 ACK
和空 Virtual Release。较低终态匿名请求的 replay 由调用者更高匿名 request 显式放弃；
原 live Virtual/source 与未决记录继续持有真实资源。下面带 review 编号的段落保留各阶段
证据，当前线级规范以 ABI10/v5 为准。完整 allocator empty/drain、Native heap 和真实
VS→HS/all-hart 运行尚未闭合，H4/5.3 与十一根整代不勾选。

## 已确认的边界

由 **HiveBase 保存 workspace 额度与全机可靠容量的实际账，SYSTEM MM 保存
workspace 内 user/package 或 BootRoot 的逻辑额度账**。同一份额度不在两层分别铸造；
MM 对 workspace 的观察只能来自 HiveBase receipt，不能以本地 ceiling 代签。
SYSTEM roots 的显式额度来自现有 machine-sealed BootServiceSet root policy；它们不
借用虚构 UserId，也不能因为位于 SYSTEM workspace 就取无限普通 pool 或恢复 reserve。

这一分工沿已有三层职责，把父子额度的运行期真值、SYSTEM heap 拨款输入和联合
提交点落实到同一协议，作为 MM/HiveBase journal 与 receipt 的实现依据。opcode、
canonical 字布局、实现容量和本代具体页数由实现及资源测量确定，不作为额外架构问题。

## 已批准的输入和当前缺口

| 事实 | 已有来源 | 当前实现边界 |
| --- | --- | --- |
| 三类页额度分别计量，父子 ceiling 可重叠，实际占用必须共同扣账 | [resource-policy-design](resource-policy-design.md)、`shared::ResourceLimits` | ordinary 持久选择已有完整输入；尚未运行期消费 |
| Preserve 首次可写前必须有可靠容量承诺，成功后合法 fault 不得普通 OOM | [memory-service §2.19.4](../../../docs/architecture/system-services/memory-service.md#2194-reservationcommitment-与-resident-是三笔账) | MM core 只有本地四态计数；HiveBase 尚无运行期 commitment receipt |
| boot root 没有 UserId，页 charge owner 已绑定 execution subject/workspace/package | `lifecycle::ExecutionSubject` / `ChargeOwner`、[D125](../../../docs/decisions/D125-machine-generation-manifest.md) | 可复用 exact BootGeneration/RootRole，不能借 ordinary user 额度 |
| inventory 不是 quota；恢复 reserve 不能由 ordinary caller 选择 | [D121](../../../docs/decisions/D121-dtb-resource-adaptation.md)、resource-policy-design | formal machine profile 尚无匿名页额度或可消费的恢复 reserve 事实 |
| 物理 frame 唯一占用账、workspace exact lease、resident arena owner | review §224–225 | 已接通现有 4MiB arena；不构成 Ready 后获取权限 |
| MM runtime control 必须来自 exact Active MemoryControl capability | [D127](../../../docs/decisions/D127-memory-control-authority.md) | 当前只有 device/DMA/bulk；新匿名操作必须明确扩展契约 |

## 单一来源与准入

沿 D125 的唯一编译期 machine manifest，为 C4 的 BootServiceSet 显式提供 workspace
及每个有需求 root 的 virtual/preserve/resident page ceiling，纳入同一 policy digest。
不给 SYSTEM roots补 user 行；沿既有 BootGeneration/RootRole/PackageInstance charge
关系记账。普通激活以后消费原 `ResourceLimits` 的 workspace/user/instance 层次，
两种执行主体共用资源机制，不能各自取得一份 workspace 总额度。

machine/workspace/pager/reclaim reserve 由受保护 profile 明确声明，预算实际 backing、
控制存储及元数据后才能准入。HiveBase 从 InventoryFrozen 和唯一 FrameLedger 重建
可靠容量，不能从 DTB 总字节数或 MM 自报 ceiling直接返回成功。计量以4KiB页表达，
物理 backing及对齐成本按真实2MiB extent另行核算，不能用少数逻辑页掩盖整extent占用。

新 promise 必须同时满足剩余额度与可兑现容量。现有 boot Wired/root stack、页表、
resident arena、未关闭 workspace lease、隔离帧和恢复保底必须逐类对账，既不能遗漏，
也不能因同一页已 resident又为其重复消耗一份 Preserve 容量。没有实现并证明可驱逐
路径的 cache，不能提前计为可靠可回收容量。具体 ceiling/reserve 数值由5.6的真实
工件、控制区和最小运行需求测量给出，内存不足拒绝准入，不扩大生产栈或伪造预算。

## 两层 journal，一次联合提交

MM 的原对象/映射 registry保存 caller Process/lifecycle、MemoryObject generation、
MappingId/MappingEpoch、exact aligned range、逻辑子额度和请求终局。HiveBase 在同一
workspace资源 owner下保存 workspace扣账、可靠容量承诺、物理lease及HS操作终局。
二者职责不同；FrameLedger继续只保存物理owner，不加入用户、allocator block或第二份
commitment计数。kernel保留 exact control/target、PTE、fault及attachment的机械事实。

请求 identity沿用 caller request → kernel资源operation → HS operation的现有分域原则。
同一层重试复用原 operation及全部参数；接口 method的`OperationId`编号不能直接当
幂等请求号，boot reservation epoch也不能当 workspace物理lease epoch。MM死亡后的
记录仍由该generation的关闭路径处置，不在新MM实例重置id或再扣账。

commit的顺序：

1. MM从可信Receive与live registry确定对象、范围及逻辑charge owner，prepare原子
   扣子额度并登记请求；caller不能提交workspace、UserId、GPA、resident页或receipt。
2. kernel从当前HandleTable重验Active MemoryControl、MM binding和目标lifecycle，
   把同一请求交给已绑定的HiveBase workspace owner。HiveBase同时prepare workspace
   额度与可靠容量，返回绑定exact operation/range的receipt；重复请求返回同一事实。
3. MM、kernel及HiveBase的可失败预检全部完成后，按原journal完成commit；只有此后
   MM才能推进CommitCeiling、runtime才能暴露可写allocation。物理物化可晚于commit，
   但已承诺的合法fault必须可兑现；如实测无法保证，保持未提交或终止generation。

取消只允许在尚未commit且下层明确确认terminal abort时恢复原额度。回复丢失、
超时或观察失败保留原Prepared/Committed事实，通过原operation查明结果；不能另取
预算，也不能推断未执行。新quota epoch不会擦除旧commitment或未回收占用。

## 回收边界沿用 D122

decommit由MM决定，只允许owner损失自己的exact private anonymous range。完整range
关闭新fault/install，核对无share、DMA、device或生命周期外借，完成PTE/TLB及resident
attachments关闭，再消费exact scrub/revoke receipt，最后无失败地释放commitment并
发布VirtualReserved。若进入关闭后不能完成，保留事务、额度及未确认回收的backing，
沿原恢复路径继续；不返回decommit成功，也不重新暴露旧页。

物理extent归还与commitment释放分别提交。只有extent内所有4KiB slot、映射、fault、
device attachment和相关journal都闭合，才能释放同一workspace lease。D90按对象/range
bulk closure，不能扫描allocator block；恢复reserve只能由既有可信关闭路径消费。

## 实施顺序与验收

1. 把上述额度/保底事实接入 C4 machine policy、canonical digest和真实boot import；
   重用原root/charge身份。旧C3冻结profile不扩操作集，十一根generation仍须完整准入。
2. HiveBase在同一workspace owner下实现commitment journal，连接真实可靠容量和
   workspace lease；覆盖父额度竞争、重复operation、丢回复、额度不足和旧epoch。
3. 扩展SystemMemory与MemoryControl的明确revision，原MM registry接匿名
   reserve/commit/decommit/release，并接通kernel resident/PTE与D90关闭路径。
4. Native heap消费该慢路径；Package完整验证使用真实heap。验证OOM无递归、
   跨scope清零、commit后合法fault、整range失败原子性和requested/allocated/
   committed/resident/extent五账；最后执行实际C4资源门、QEMU与故障恢复门。

本稿不把wire codec、内存模型测试或已有boot arena的成功当作以上运行期验收。

## 当前实施证据（2026-09-13，review §227）

第一步的构建policy形状、同一canonical digest绑定与旧consumer拒绝已落地：C4缺组件或
错十一根roster不能生成摘要；原HS/kernel在真实导入前拒绝带组件的profile。数字目前只在
测试fixture，未作production拨款。真实machine预算测量/boot import、两个owner的journal、
匿名接口及Native consumer仍须按上述次序继续；没有新的设计确认前置门。

### 导入接线（review §228）

第一步继续接通 C4 编译 profile 的 SOSMMI6：同一 policy 经 semantic proof、blueprint、
materializer 和 sealed handoff 到原 MM registry。创建对象前校验初始实际三账；stage
在写入任何状态前复核逐 root 与 workspace 实际总量，原 journal/Ready 摘要绑定新增
字段。默认 C3 仍为 SOSMMI5，HS 拒绝门保持。这里只导入 ceiling 与已存在的 boot facts，
尚无 HS workspace receipt 或 runtime commitment 成功；第二步的实际容量/journal 接线
继续是下一项，H3/H4 不因此完成。


### HS 父账接线（review §229）

原 workspace owner 的独占 storage 已持有 bounded journal 和真实 FrameLedger lease。
Preserve 在 prepare 时先取得可靠 backing，同一 object 的512页对齐块复用2MiB extent；
恢复四类各自按物理 extent 取整并保护。失败只回滚本次新 claim；终局 replay 不再扣账，
Committed 不开放提前退款。Frozen 前核对 source root plan 与实际 semantic resident，
另计临时 import transport 的父 virtual/resident 费用，沿其原 PTE/fence/scrub 事务退回。
source 关闭前完成全部可能失败的准入，因此预算测量须覆盖保留 source 的启动峰值。

当前内部入口受 exact InventoryFrozen 与原 owner/trap provenance 约束，默认 C3 的
HS 拒绝门保持。59项限定host测试、真实C3 HS的123024-byte栈/汇编门和8项证明器回归
通过；不替代 C4 匿名 wire、MM 子账联合提交、PTE/fault 与 Native consumer 验收。
2026-09-13 用户已授权 agent 自主承担后续架构决策，并要求对抗性复核；遇到实现取舍
直接记录依据与验证，不再把架构选择本身作为等待用户的前置条件。

### MM 子账与固定 wire（review §230）

C4 SystemMemory revision2和exact anonymous页范围descriptor已定义；命名C3/C4 Ready
事实不再依赖编译feature，原package/provenance链校验相应C4工件。原MM layout owner
保存匿名对象、子账与128项请求终局；Prepared不退款，精确abort保留tombstone和高水位，
Committed不接受abort。C4首个Receive校验workspace generation，旧device/bulk virtual
费用也计入同一owner子账。MM不另铸父quota或HS receipt。

此阶段没有开放匿名client操作。kernel/HS联合提交、旧C4 runtime layout父virtual费用、
PTE/fault、H4与Native heap继续实施。实际C4 MM registry310576 bytes，journal27648 bytes，
均须纳入后续真实machine预算；当前单帧/host验证不替代匿名运行期调用链证明。

### 原 private mailbox 的运行期承诺事务（review §231）

C4-only SBH1 function2 与 SOSWMG01 独立编码已接到原 HS journal；复用原控制页、
workspace owner 和 FrameLedger，Frozen 不重新开放 boot resident Acquire。共享 request
类型只携带身份/页范围，不携带物理地址或quota权威。所有error无terminal状态；精确
retry可观察原Prepared/Committed/Aborted，不能由通信错误退款。

原内核 adapter 复用 work_page，比较完整请求及回复关联；ProductionBootGenerationState
窄入口验证Active generation。当前尚未从Native MemoryControl路由调用，下一步须由
同一kernel authority保存MM/target/lifecycle/import绑定及operation journal，关闭首次
明确拒绝后的重发权限和本地终局，接通父子提交。NotSent只说明本次没有发出，不证明
以前Unknown未提交。HS拒绝门和冻结C3 manifest保持，H3/H4不因wire通路完成而勾选。

### 生命周期占位与身份来源（review §232–233）

匿名prepare/commit占位复用原32槽，不另建地址表；完整StartFact固定target，private
scope/class/ChargeOwner从sealed root读取。两侧guard与数据区一起排斥初始mapping、
其他runtime槽、Published view和真实PTE；实际页表遍历使检查受页表池而非虚拟长度限制。
AnonymousReserved不进入initial seal/import，也不代表已有Preserve、resident或PTE。
退出后原槽继续阻止通用回收，迟到的确认Commit只能完成占位，确认Abort才推进代际。

原adapter只从受验证semantic Acquire建立物理workspace身份，并拒绝后续漂移、旧代、
未绑定和隔离状态。15-word descriptor不包含物理身份、scope/class或lifecycle selector；
原Active MemoryControl仍须保存完整import/highwater绑定、target与operation journal，
再接明确revision的Native路由。当前只完成前置projection，v3 grant没有扩展。NotSent
不能覆盖先前Unknown；首次明确拒绝与恢复后的终局、退款及关闭重发必须由原journal
完整证明，不能让裸wire状态代替内核事务。

实际C4 artifact另暴露原MM terminal的control plan复制，已独立改为原scratch借用；
C3/C4均通过原汇编与调用图门，预算不变。H3/H4及匿名Native consumer仍需继续闭合。


### 原 Active MemoryControl 事务（review §234–235）

C4 v4/op7 已接入原 formal MM capability 路由。Minted 时绑定完整 sealed import、policy/
workspace 与 ordinary id 高水位；128项 kernel journal 保留原 request、完整 target、物理
workspace 和意图。Prepare 未知期间不让新 operation 越过；终态关闭重发。首次确定未发送
或明确拒绝可以释放尚未生效的占位；之后的 NotSent/generic Stale 保持 Unknown。HS
Prepare 的 ResourceExhausted 只有在 exact lookup 先于容量检查的契约下才能证明 absence。
这不是 HS Abort receipt；内核先落终态 tombstone，才释放本地原占位。

Commit 可能发送后不因 target 退出改成 Abort；恢复同一 transaction，原槽继续阻止 D90
过早回收。Prepared 在决定 Commit 前发现 target 已退出则走原 Abort。kernel 不增父/子
额度副本，不建立 PTE。C4 MM grant revision5 与 Ready v7 显式绑定 v4/max15 words；固定
C3 facts 不随 feature 变化。元数据满表明确拒绝，未引入 journal GC 或重用旧 operation id。

真实 C3/C4 ELF 新增 MM 专用栈根后共46个 runtime roots，通过原240KiB预算；MM 路径
分别26272/28304 bytes。最大路径仍231376，bootstrap60832/61104 bytes。负例将实际图中
MM frame 改成245761：旧遗漏根的检查放行，补齐根后拒绝。此证据只覆盖实际内核路径。
MM service bridge、anonymous client grants、fault/resident、H4、Native heap 与 C4整代仍开放。
C4 raw/block/rng 等 producer 复用固定 C3 SystemMemory client table 的债务，单独在联合
profile 切换中处理，不靠 shared feature 改写命名 C3 工件。

### MM Native 事务与恢复（review §236–237）

原 MM journal 已接 Native MemoryControl op7。snapshot descriptor 从原已受理记录生成，
每步最多 Prepare/Commit 两次；Prepared 后先完成 MM slot/epoch预检，再决定 Commit。
只有关联正确的 kernel terminal 才提交/退款，原 journal 保存稳定拒绝原因。MM 侧也按
最早 pending operation 排序，覆盖旧请求尚未进入 kernel 的情况；原 Endpoint 有限等待
循环有界恢复，不要求调用者再次请求，不增 worker/queue/父账。

RPC deadline 只界定本次调用，不是已受理资源承诺的寿命。MM用自身grant下新的有限
尝试期限恢复同一 operation；超时不代替Abort，目标退出由kernel原意图收敛。坏形状、
错误关联或内部不变量错误进入原root fail-stop，保留尚未证明可退的费用。

独立修复原root-indexed client表的静态slice指针后，两代Native MM为零relocation。
无指针集合值保留原成员和升序digest，未开放匿名操作；Ready goldens不变。实际MM
registry281784/311600 bytes；本轮Native入口栈上界19888/20288，producer栈64KiB。
旧§230 ELF的8/16个relocation已留作拒绝反例，不能把旧链接结果当装载门通过。
anonymous grants、fault/resident、H4、Native heap与完整C4 profile/resource门继续开放。

### Preserve 的实际内核元数据准入（review §238）

Preserve 的可靠 backing 承诺也依赖 resident identity、首次 private attachment、页表路径
和 sparse leaf 槽。不能只检查某一时刻 free count，也不能等合法 fault 时再普通分配。
原 MemoryControl 在首次进入 HS Prepare 前，逐页占用原 ResidentPageAuthority 和 VM
arena；页数先受原固定 resident 容量约束。中途失败只释放本次已准备的前缀，其他操作
的页和原 VirtualReserved 占位保持。kernel 不增加父/子额度账，不增加旁路页数组。

Resident 的 AnonymousReserved phase 绑定 BootGeneration、原 operation、object 与页
序号，完整 target/StartFact/range 仍在原 MemoryControl journal。该 phase 没有 backing、
install handle、PTE、DMA 或 share custody；实际占住的 resident 槽自带首次 attachment
容量。释放跨调用保存的身份必须推进 generation，耗尽则退休，不能套用短 boot token
未逸出的同代复用规则。

VM 把 retained/resumed phase 编入原 leaf location 的空余位，不扩大逐页线性 token。
retained 仍是无效 PTE，阻止新映射抢占、空路径裁剪和 root 回收。恢复物化只取得原
path/slot 的短 token；bind 或外层 install abort 把它还原为 retained，不退款；成功
install 才以 V 位最后发布。这个恢复入口仍须由原 composite 校验目标和权限，不能
成为直接使用 GPA 的新授权入口。

原 HS Abort 或已证明 Prepare absent 才释放这批元数据；Unknown、后续 NotSent 与
绑定漂移继续占用。Prepared 后 target 退出走原 Abort；Commit 可能发送后仍收敛同一
Commit，原投影保留 exact root。production 聚合复用原 resident owner，并核对其初始化
generation 与 Active MemoryControl，未引入新的初始化入口。

本步闭合 resident/VM 元数据容量，尚未闭合完整 Preserve 可兑现性：HS/MM 还须在原账
中约束未来 resident headroom，且不能把预留数记成已有 GPA/PTE 的 Resident；HS runtime
G-stage aperture、物化/zero receipt、fault view/Pager 安装容量、实际 trap/IPC/install
与 H4 仍须接通。匿名 client grants 和 HS 整代 C4 guard 保持，不能凭这一步开放首次触碰。

### 未物化承诺的 resident headroom（review §239）

没有 swap/可证明驱逐路径时，Prepare 还必须检查所有已受理承诺同时触碰的 resident
上界。当前 runtime anonymous 尚未物化，上界由原 owner 直接派生：实际 boot Resident
加原 journal 中非 Aborted 的 runtime Preserve 页数，再加本次新 Preserve。HS 对整个
workspace 计算，MM 只计算 exact requester 的子账。初始 Preserve 已包含在实际启动
Resident 中，不能再次相加；普通 2MiB extent 对齐成本仍由原 FrameLedger 物理占用计费。

这是 preflight 的局部值，不是新的持久计数器，也不改变实际 resident_pages。exact
request replay 先返回原结果，不能再次占用余量；Prepared/Committed 都保留需求，只有
原 terminal Abort 才排除。HS 容量拒绝仍发生在 journal/lease/mask publication 之前，
不破坏 exact lookup 先于容量检查的 absence 契约。原 boot transport 关闭归还实际
Resident 后可增加可用余量，不能借此扣减 Preserve。

接入物化时，必须从原操作事实排除已成为实际 Resident 的 runtime 页；否则会双算。
当前实现没有实际 runtime Resident 发布入口，不能据此把全部承诺标成已物化。HS/MM
都不因另一个 owner 已经检查过额度而省略自己的检查，匿名授权仍等待完整 fault/H4闭环。

### 原 HS backing 的首次物化（review §240）

HS 的原 workspace journal 现在可从完整 Committed Preserve 请求和其中一个 page_index
物化页。Prepare/Commit 仍不发布 GPA。原 extent 记录新增512位 resident mask；非空同时
表示该 extent 已在首次 G-stage 发布前整段清零。首次物化清零2MiB、写入原 private_mid
的 RW/NX 叶并完成 HFENCE，随后置目标4KiB位、增加实际 resident_pages并返回 GPA与原
lease epoch。已映射 extent 内的新页只清自己的4KiB；exact replay重验原lease/PTE后返回
原结果，不能重置内容或再计费。HS headroom改为实际Resident加每笔承诺的未物化页数。

连续的128MiB GPA窗口从原启动arena末端0xC4600000开始，使用现有private_mid剩余64槽。
原extent record的索引同时保留GPA槽位，不另设allocator或HPA副本；未物化槽允许为空，
每笔Prepare已经占住其未来槽位。原Frozen trap validator逐项核对journal投影与实际叶，
包括未使用窗口尾部的零值要求，不能删除原完整性检查。M1仍只有原decision hart可运行
该workspace；不能把本地HFENCE解释为未来SMP closure。anonymous的G-stage叶保持NX。

私有WorkspaceMemoryGateway升级v2，canonical272B、整页4096B；240/248/256分别承载
page_index/GPA/lease_epoch，264以后保留区为零。完整原请求和correlation digest仍保留。
Materialize只接Preserve、页必须在原range内；成功必须Committed且有合法backing，其他
响应不得夹带backing。动作enum保持1B，页号不进入既有Native action/journal；公开op7
仍明确拒绝该动作。codec本身不授予地址或lease权威。

这只闭合原HS gateway到物理清零/G-stage/父resident账的路径。kernel仍须从原匿名
journal解析完整请求，消费§238已保留的ResidentPageId/VM leaf，联结实际fault/Pager与
MM子resident事实。H4在exact PTE/TLB/attachment/fault/device/scrub全部关闭前不能退款
或复用extent。匿名client grants、HS整代C4 guard继续关闭，5.3与完整H3/H4不勾选。


### HS 回复消费原 kernel 页身份（review §241）

触碰页先从原 Active MemoryControl 的 Committed Preserve journal 解析：核对原 MMReady
事实、MM 与目标的当前完整 StartFact、generation、原生命周期 layout、range 和预留页。
原 journal 生成完整私有请求，Native 不能选择 operation、resident id、GPA 或 lease。
短期 CommittedAnonymousPage 只在唯一 runtime mutation gate 内贯穿交换与本地发布，
不另建持久授权表。回收中、局部修改中或已经终结的页在发送前拒绝。

原 mailbox adapter 使用 gateway v2 的 Materialize 请求，成功回复必须同时匹配 owner、
action、完整请求、page_index 和 correlation digest。只有 adapter 能构造 backing receipt。
ResidentPageAuthority 只把同一个 AnonymousReserved 槽变成 Live，首次绑定不再找 Vacant；
满表仍能兑现原页。HS 已清零，因此 source 为 OwnedInitialized，不制造 boot content seal，
不在 kernel 再清零。Live 重试重新读原 journal，只有 GPA、lease、claims、operation 与
physical workspace 全部相同才返回原结果，授权 epoch、attachment 和 private owner 不变。
失败、拒绝或失联都不是退款证据，原 commitment/VM 留位继续保留。

Live/Detached 的 backing origin 以 Boot、Anonymous、Gateway 分型；anonymous generation
和 extent lease 与已有 operation/object/page 字段共同构成完整身份。bulk revoke 也保留该
origin，D130 页集合摘要绑定 origin 与 physical workspace。Detached/BulkRevoked 可供身份
查重，不能物化或被旧回复复活。新绑定排除尚未 scrub 的 backing；旧 TransportDetached
未保存 GPA，存在此类 custody 时保守拒绝新绑定，待原启动清理完成后重试。泛用/boot 的
page+operation scrub receipt 无权回收 Anonymous；H4 必须以原 commitment/lease 完成释放。

这一阶段只准备 kernel resident backing。原 VM retained leaf 仍未安装，dynamic view、
BootWired→ServicePager、实际 fault/IPC/install、MM 子 Resident 结算、H4/Native heap 及
十一根整代依旧开放。唯一 production aggregate 已有窄方法，但当前 formal fault 未调用，
最终 ELF 的已有入口回归不能代签它的运行覆盖。匿名 client grants 和 HS 整代 guard 保持。


### ServicePager 前置密钥（review §242）

原 fault owner 必须先 Armed 才能接 ServicePager。当前 Ready Entropy BootRoot 通过
CurrentExecution::BootInstallFaultReplyKey，同步提供当前私有 SystemSecret RW/NX
resident 范围内的32 bytes。原 generation/StartFact/root journal 认证调用者，重复装载
在 user read 前拒绝，零输入或部分读取失败保持 Unarmed。显式内核暂存区全部擦除。

Entropy 的专用输出复用同一 CryptoReady DRBG 与 clock/reseed/sequence/额度；Ready
不是随机质量承诺。服务使用原私有栈并在同步 trap 后擦除显式密钥，提交失败走原终态，
不重发；reseed 也不重新 arm。没有新增 RNG、Buffer、ProcessSelf 权限或第二张 owner 表。
新增操作使 KernelABIRevision 硬切7，当前 Native 规范、corpus 与实际七根 profile 整体更新。

这只闭合密钥输入及最终 ELF 可达性，不能代表正式 kernel trap 已在 QEMU 执行；
匿名动态 view/BootWired→ServicePager、VM retained leaf、fault/IPC/install、MM 子 Resident、
H4、Native heap 和十一根整代继续原事务链。匿名 grants 和 HS 整代 C4 guard 保持关闭。

### BootRoot 首次 pager 激活的机械事务（review §243）

StartCommit 只允许 BootRoot 配 BootWired 初始 seal；MM Ready 后可授权的是非关键动态
mapping，不能改变启动闭包。实现复用原 fault slot 的初始 view 连续前缀及 count/digest，
以原 BootRoot origin 区分其历史，未增加每页策略表。当前 route 可一次切到 ServicePager，
但初始 view/epoch、PTE、attachment 和 seal 都不改。动态 revoke 永久拒绝该前缀，其 fault
也不进入 IPC；只有 D90 整 owner 关闭才释放。新 view 在后续空槽使用同一单调 epoch。

短期 PreparedBootPagerActivation 固定 binding、完整 owner、原首 Thread、当前 view set
与 next epoch；提交前再次执行只读预检。Armed、Published、BootRoot 初始 digest、唯一且
仍不可派发的原 Thread 必须同时成立；错物理 Thread 槽、pending、D130 reservation、冻结
和竞争 view mutation 均拒绝。相同 binding 重放不重复提交，另一 binding 不接受。提交
只修改原 slot 的当前 route 和原 Thread 的 dispatchable 位。当前 route 已在原 current-view
摘要中，激活使旧 dynamic prepare 失效，原 D90 release 同样绑定实际 route。

这一步没有 production caller。外层必须重验原 Ready MM 与 immutable BootServiceSet，
取得 fault 专用 endpoint/独立 PagerEpoch/保留容量，和动态 mapping 联合提交；一般 MM
Endpoint Invoke、MemoryControlEpoch 或形状正确的 PagerBinding 都不能替代这些事实。
后续仍须连通正式 trap/FaultBlocked、可信 typed IPC、原 MM 解析/回复、预留 VM leaf 与
resident 安装、MM 子 Resident、H4 和 Native heap。M1 pager death 沿整代 D90 关闭；在线
pager 替换的 RecoveryBinding 另行实现，不在首次激活中增设恢复 registry。匿名授权与
整代 guard 继续关闭，不能把主机机制回归或现有 ELF 入口证明当作首次真实缺页成功。

### 原 FaultWait 的捕获与延后接收（review §244）

原 dispatch 只临时返回 FaultContext，记录中缺少 PC，不能在队列拥塞后重建同一个
可信请求。现在 capture 只返回 FaultId；原 record 增加 PC 与 delivered，保留原 kind、
access、mapping/epoch 和完整 binding。ChargeOwner 从受 pending 引用保护的原 view 读，
不另存一份 charge authority。所有未接收 fault 留在原 Thread 槽；成功接收才推进一个
轮转起点，低槽位反复缺页不能一直抢过已等待的高槽位。它不消耗普通 Invocation/FIFO。

PreparedFaultDelivery 是内核私有短 token。只读预检和提交前复核固定同一 fault、exact
pager endpoint/process/PagerEpoch、Published owner 与 mapping view；外层尚须认证原
MM Ready/Endpoint 并联合输出复制、readiness 和调度状态。预检失败或放弃不标记已接收，
同一 fault 重试仍得到原事实。提交后不重复交付，也不归还 pending；原 Reply/install
terminal 才结清。捕获返回值没有 reply capability，内核 preview 也不能提前回复。

FaultReplyCapability 的 MAC 域升 v2，绑定捕获 PagerEpoch；reply 同时核对当前 epoch。
D130 原 release 域升 v2，以临时记录摘要固定 Pending/Terminal 的 PC、GVA、mapping、
各代际、access/kind 与 delivered；owner/charge/view 仍由外层原摘要绑定。reservation
阻止捕获、接收、reply 与内核主动取消，冻结或 pager death 保留原 pending，不能再 pull。没有新公开 ABI、wire
或生产调用者，正式 fault/IPC/PTE 与 H4/heap 仍继续，匿名授权和整代 guard 保持关闭。


### MM Ready 与已发布 Endpoint 的首次 pager 授权（review §245）

复用 MM 的 SystemMemory Endpoint，fault 是内核专有接收来源，保留在原 FaultWait；
普通 Invocation 不能生成 FaultContext，也不占 fault 的额度。无需第二个 Endpoint 或
新 registry。实际 typed receive/wire 与原 readiness 的联合提交仍在后续 H3 链中。

原 ledger 提供 exact Active MM Ready 事实；boot_runtime 组合重查 live MM/target 完整
StartFact、原 control capability、canonical Endpoint capability、grant deadline/revocation
与 Published route。临时 prepared 绑定上述事实和原 fault plan，提交前全部重读并比较；
Endpoint publication epoch 保持独立。首次 PagerEpoch=1，不转换 control/Endpoint epoch。
per-Thread=1，per-AS ceiling=原全局 Thread 槽数，所有 AS 共享同一实际保留的 FaultWait。

目标只须已启动且身份完整，不能要求它先 Ready，否则 Package 的验证/heap 会形成循环
依赖。MM 自身只有一个 Thread，拒绝自 pager，关键路径继续 Wired。真实 MM D90 后，
历史 Ready fact 可以保留供回收观察，却不能再授权旧激活计划。匿名 mapping/VM 其余
预检必须先完成，激活只进入其不可失败提交尾段；当前尚无正式 fault caller。

H3/H4、Package 完整验证、Native heap 和十一根整代仍未完成；5.3 不勾选，原匿名 grants
和 HS 整代 guard 保持关闭。测试证据见 `target/review-2026-09-13/h3-pager-ready/`。


### Endpoint 原 WaitSource 的位归属（review §246）

复核 typed fault 接线发现 ordinary enqueue/receive 会整字覆盖 readiness。复用同一
WaitSource 后，这会清除另一个来源的 level。当前已把入队、直接接收和 bounded prefix
的正式路径改为只更新 FIFO 位；完整位图在原 gate 内、WaitCore preflight 前聚合。
原 move-only event proof 固定 source 代际、sequence、before/after 与未来 wake，提交前
source 漂移由原 fence 拒绝。没有增加 WaitEvent 类型、第二条 sequence、队列或常驻字段。

prefix narrowing 保留的只是 FIFO 终态，不能保存当时观察的 fault 位；否则准备 prefix
之后变化的另一个来源会被旧聚合覆盖。D90 仍 DestroySource，整来源 ack 的既有用户不改。
WaitResult 原本返回完整位图，未命中 interests 的 sequence 变化也可能返回 Success。
所以后续必须一起接 MM 双 interest/Native 解码/typed receive，不能先独立发布 fault 位。

fault 就绪应派生自原未接收且当前可交付的 FaultWait，而非 pending 计数；已 delivered、
冻结、pager death 和 D130 reservation 都会影响可交付集合。这些变化必须纳入原 joint
事务预检和就绪提交，ordinary Request/Reply 配额不能承担 FaultContext。该生产接线仍
待实现，当前 ABI7、匿名 grants 和整代 guard 不变。5.3/H3/H4/heap/十一根整代不勾选。


### 匿名 Reserve 的原 view 槽与联合发布（review §247）

HS Prepare 前必须占住原 fault view 数组的实际槽、guard 区间和 AS-local epoch；只数空槽
无法保证 Commit 时仍有容量。增加原 view 的 Prepared 状态，原 lifecycle reservation 与
MemoryControl journal 分别继续持有地址占用和 HS 事务，未增加持久 registry。Prepared
参与当前摘要和竞争映射排斥，不参与 fault/PTE/公开观察/普通 revoke，初始 seal 不变。

HS Committed 后，正式 op7 从原 journal 取得 exact reservation，在返回 live 成功前重验
Ready MM/control/Endpoint、完整 target 和 PTE holes，同一 gate 联合激活首次 pager 与
Prepared→Reserved。后续映射可在其它映射 pending 时复用该 pager。Reserved exact replay
容许已有 PTE；Preserve 新准入必须看到 exact published Reserved，之后才能申请原元数据。

Uncertain 保留原槽，明确 Abort/从未发送才释放，view epoch 不回退。发布失败不撤销 HS
Committed，重试只补完本地发布；Frozen/TerminalRollback 的成功仅表示已确认 commitment，
保留槽待 H4，不重新发布或恢复目标。D130 gate 不被这条恢复路径绕过。MM op7 mapping_epoch
仍为 sealed layout generation；FaultContext 的内核 view epoch 独立，只原样绑定回复。

当前没有公开 fault wire 或 ABI 变化。H3 typed receive、FaultBlocked、PTE/Resident 联合
安装和 H4/heap/十一根整代继续，5.3 不勾选，匿名 grants 与 HS 整代 guard 保持关闭。

## H4 的 HS exact Release（2026-09-13，review §249）

[WorkspaceMemoryGateway v3.0](../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v3.0.md)
在原 journal 增加 Release/Released。调用者复用完整 Committed request，不新建释放表或
传物理地址。HS 一次预检所有涉及 extent 的 lease/mask/G-stage/额度，再执行真实数据面。
本次范围被清零；其它 resident 保留原 leaf。最后一个 resident 关闭后，即使还有未物化
mask，leaf 也撤销而 lease 保留。空 mask 完成整个 extent scrub 后才归还原 lease。
VirtualReserve 要求 Preserve 全终结且无 extent；重复 Release/Observe 只返回原终态，
旧请求不能释放后来分配的范围或复活物化。Native ABI8 op7 明确拒绝 private Release 与
Released 观察，未新增 kernel sender。

49项HS限定测试、72项含真实CPU内存/原aperture的组合owner测试通过；6项受控变异均被
对应行为测试捕获。实际HS、kernel和MM两模式ELF通过原栈门，owner/journal静态区未增长。
该host组合仍替换硬件边界，不是实际VS→HS释放或all-hart TLB执行证据。完整H4仍须接
kernel的PTE/TLB/fault/attachment关闭proof、原MM收尾与终态ACK；当前HS单位为完整原
commit operation，更细的decommit range不得通过改写原key实现。5.3、匿名grants、heap
与十一根整代保持原未完成状态。

## H4 的 kernel D90 关闭与原 sender（2026-09-13，review §250）

全代 D90、Wait、IPC 和 Device 义务关闭后，原 runtime-layout reclaim 先推进原
MemoryControl anonymous journal。此时 MM 已是 Revoking，不能借 Active MM 的公开入口
重建请求；sender 从原操作取完整 workspace/object/mapping/range，再经原 mailbox
adapter 发送。Prepare 的取消意图仍走原 Prepare→Abort；不确定 Commit 必须确认原
Commit，然后走 Release，不能把“目标已退出”当作从未提交的证明。

Preserve 关闭先整段预检。Frozen owner 的 StartFact、AS generation、无 active hart、
无 D130 mutation、fault owner/view/Pending counter 都要对上。每个 resident 必须属于
原 operation/object/page/workspace，且无 DMA、bulk custody、安装中状态或别名；VM
原 leaf ledger 还要反向证明 mapped/dormant/resumed/retiring 引用的唯一性。全部通过后
才取消该 mapping 的 Pending FaultWait、撤 PTE 并完成原 shootdown，或释放 dormant
leaf，再关闭 attachment。FaultWait 保留原 Cancelled terminal，Thread 不被唤醒。

原 resident 槽只标为 closing，原 MemoryControl operation 进入 ReleasePending。
HS 回复未知、拒绝或返回其它成功状态，都保留 resident/backing identity 和原 placement，
不退款、不重新物化。精确 Released 才回收 resident generation。Virtual 最后关闭，必须
同时证明 Preserve 全终态、原 resident owner 无该 object 的任何容量/custody，以及
PTE/attachment 范围为空；HS Released 后删除原 Prepared/Reserved view 和 layout。
view epoch 不回退。MemoryControl 最终 retire 也要检查所有匿名操作已终态。

这一接线沿现有 formal generation-exit 入口可达，未新增公开 Native Release。当前只闭合
全代退出中的原 operation 全范围；live decommit-empty、MM 五账及双层有界 ACK 仍待实现。
原 formal exit 对未决错误保持 fail-stop，未增加自动重试调度或新后台游标；owner 方法
允许以原 journal 重试，不能据此声称已经有运行中的自动恢复。host 行为测试与实际 ELF
资源门不替代真实 VS→HS/all-hart 执行证明，H4/heap/5.3 和十一根整代继续开放。

## H4 的 HS 任意范围 Decommit（2026-09-13，review §251）

[WorkspaceMemoryGateway v4.0](../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v4.0.md)
新增Decommit method，使用新OperationId和exact页范围，可跨原Committed Preserve。
原extent的占用bitmap替换为每页原operation slot+1；完整identity仍在原journal。
Prepare验证整个range并以原Prepared operation锁定范围，不改数据/owner/额度；Commit
必须等SoS的VS/fault/install/attachment/TLB关闭后才执行真实清零与返还。原范围内的旧
Materialize和实际owner重叠的源Release都受锁约束；Abort只解锁。

源部分释放后保留不可变原range，Release只处理其当前owner页，recommit洞里的新源不受
影响。最后源owner消失则源Released；Decommit自己的Committed记录discard完成，重放
不再检查或修改后来recommit的范围。不同source/extent仍执行整范围effect-free预检，
不能逐页发送可部分退款的事务。Virtual最后关闭，还须排除Prepared Decommit。

owner数组是原journal索引，不新增registry；生产128个ops/64个extent，bind上限255。
未来终态ACK之外还须证明没有任何页引用该slot，才允许回收。Preserve新准入只需扫描
一遍原extents验证owner/lease并计算未物化需求，不把已丢弃的原range重新预留。

本轮HS静态账本增加28KiB，实际HS/VS/MM ELF均通过原预算门；57项HS与81项组合owner
测试、6项行为变异通过。Native ABI8与匿名grants不变。live kernel/MM范围事务、MM五账、
有界ACK和真实VS→HS/all-hart运行仍待闭合；本节不代签H4/heap/5.3或十一根整代完成。


## H4 的 kernel 当前匿名页来源（2026-09-13，review §252）

历史Commit的不可变range不能继续充当丢弃/重承诺后的页归属。kernel复用原resident页槽，
按boot generation/object/page反查唯一source operation；Reserved closing、Live、Detached、
BulkRevoked都保留归属直到原退款完成。重复或损坏槽拒绝，不能先选中第一项后继续。
新reservation对同identity重放返回AlreadyCompleted，其它operation不能覆盖未退款owner。

fault生产选择先核验唯一Committed Virtual，再以当前owner定位唯一原Committed Preserve，
重验完整projection、range、lifecycle与materialization门。owner不是新授权来源，不新增
persistent bitmap、registry或quota。洞中重承诺与相邻旧源的host快照测试通过，实际kernel
调用图可达；1032/973项kernel测试与五项行为变异、两模式kernel/HS原资源门通过。

此处尚未开放live Decommit。它的整范围关闭必须先于HS Commit；未知结果只能沿原journal
恢复。MM fault内层重试不能饿死原pending恢复，且重试必须重查来源；MM Install后计费与
HS已物化未安装的差异也要在结算中证明。§250全代关闭不能无discard完成证据跳过旧源
缺页。Native ABI8、匿名grants、H4/heap/5.3与十一根guard状态不变，双层有界ACK继续。

## H4 的 live Decommit 与 MM 结算（2026-09-13，review §253）

Native ABI9 在原 MemoryControl op7 增加 Decommit=3；请求仍是15 words，使用新的
OperationId 和 exact 页范围。原 Committed Preserve 的 key/range 不改写。MM 负责当前
child accounting 和布局，kernel 从原 resident 页槽定位 source，HS 继续拥有 workspace
promise、extent 和 scrub。未增加页归属 bitmap、释放队列、事务槽或容量。

Prepare 以原 Decommit journal 锁范围，验证所有页来源和原 live view。fault capture 仍用
原 FaultWait；不能让范围锁的拒绝被 formal outer 当成目标 D90。关闭前若该范围已出现
Pending/Delivered fault，整次 Decommit 走明确 Abort。原同步 runtime gate 内，最后一次
无 pending 预检后检查全部 resident/VM 引用，再撤 PTE、完成原 shootdown、关闭 attachment；
随后立即持久化 CommitPending，才发送 HS Commit。关闭后出现的 fault 可以被捕获，
Install 在 HS Materialize 前受原范围锁阻挡。未知结果不能 Abort 后重新暴露旧页，只恢复
同一个 Commit；exact HS Committed 才结束原 resident custody 并发布本地完成观察。

原 Preserve journal 增加 discarded_pages 完成计数，始终证明当前 source 槽数加该计数等于
原不可变 page_count。计数只在 exact discard 完成时更新；整段计数耗尽才把源标为 Released。
D90 因此能区分已经证明的洞与缺页，不依赖永久保留所有 Decommit 终态来解释 source。
退出先恢复或终结全部 Decommit，再关闭剩余 source，最后 Virtual；旧 Decommit 重放
只返回原终态，不能影响洞中重新承诺的新源。该计数不授权重用 OperationId；有界 ACK
仍须闭合双方 journal、高水位、引用消失与迟到请求，不能直接清空终态槽。

MM resident 计的是成功 Installed 页，HS 可能已物化但尚未安装。kernel 在关闭时只计数
实际 mapped attachment，原 Decommit journal 保存这个计数，HS Committed 后随 ABI9
三字完成观察返回：state 位0..7，8..15保留为零，refund u32位16..47，rejection u16位48..63。
只有 Committed 能携带非零 refund。MM 重查原 layout、epoch、range 和 boot 基线后，
一次性退还 commitment 与确切 resident；失败或旧回执都不能重复扣减，不退 Virtual/guards。
新 Commit 的未来 resident 需求按 boot resident 加当前 runtime Preserve 计算，历史
Commit range 不能永久挡住重新承诺；真正重叠仍由 kernel/HS 当前页 owner 拒绝。

MM fault 每次重试都推进原 pending journal，再读取原 Committed Virtual。关闭未知时若
旧 resident 计费占满额度，先在固定 deadline 内恢复原 Decommit，再决定 BackingUnavailable；
不能把尚未确认的 refund 当作可用容量，也不能一直续期。终态 reply 开始后不再转回
Install。普通未承诺页由 kernel WrongState 导向 Reject；本地来源成立而 HS WrongState
是内部不一致，映射为 IntegrityViolation。deadline 耗尽仍保留事务，沿既有终止路径处理。

ABI9 的 ELF requirement/trap revision 必须 exact match；相同 descriptor 字节本身不是
独立版本证明。同代旧 OperationId 仍要按原 journal 重放。所有 Native、静态 profile 和
测试 corpus 必须一起重建；transport 已接通不等于授予 client。匿名 grants、HS 十一根
整代 guard 仍关闭。live whole-reservation Release、有界 ACK、allocator empty/drain、
真实 VS→HS/all-hart 执行与 Native heap 继续单独闭合，H4/5.3/十一根整代不勾选。


## H4 的终态 ACK 与空 Virtual Release（2026-09-13，review §254）

[Native ABI10](../../../docs/interfaces/kernel-abi/native-abi-v10.0.md) 固定 action7 ACK
与 Reserve-only action6 Release；[HS v5](../../../docs/interfaces/kernel-abi/workspace-memory-gateway-v5.0.md)
保留 D90 的 Preserve Release。ACK 的 Acknowledged 是瞬时观察，不能当成 Commit 成功
或退款依据。HS 在全 extent 引用预检后删除无主的终态原槽；内核先取得 exact HS ACK
才删除自己的终态。未知 ACK 原样保留，旧 id 的重复 ACK 只证明它不能再执行。
操作、object、mapping 的消费高水位跨删除保留，未来未知 ACK 不推进边界。

MM 仍用原 128 项 journal。更高已认证匿名 request 放弃较低终态 reply，Prepared 不受
影响；live Reserve 只放弃 replay，仍供布局与 fault 使用。Committed Preserve 的 MM
记录可以在 kernel 记录上游 ACK 后退休，kernel source 留到最后一页释放；后续 Decommit
的 ACK 一次排空一个已确认的 Released source，最后 ACK 本次 Decommit，无第二张回收表。

Release 复用原 Reserve 的 kernel/HS operation id，MM 在原记录内保留新的 client request。
整段数据区与 guards 经过有界页表遍历、resident/attachment 和 pending fault 预检后，
原 view 进入 Closing，原 journal 进入 ReleasePending。未知结果不重开、不退款；exact
HS Released 才移除布局/view、推进槽 generation，MM 一次退还 virtual 与 guards。
首次明确拒绝只拒绝此次 Release，原 Reserve 与缺页路由继续可用。清除失败 Release 的
本地 replay 不得复活旧 Reserve 回复，也不能向 HS ACK 掉 live Virtual。

D90 可接续 Closing/ReleasePending；物理资源终结后还必须沿原 journal 完成终态 ACK，
MemoryControl 才可 retire。未知 ACK 保持退出屏障。既有 D90 empty-layout 按预留虚拟
页数扫描的问题另记后续复杂度债务；本轮只将 live Release 约束为实际页表池的有界遍历。

allocator 的 empty/drain 与真实 Native consumer 是下一项；当前静态/host 证据不代替
跨层运行，也不开放匿名 client grants 或 HS 十一根整代 guard。

本轮最终量测：MM C4 registry317744 bytes、_start深度20544/65536；HS ledger376008、
最大123056/131072；kernel runtime仍13541376、51入口最大231456/245760。原三项
NATIVE-STACK-1超限仍在，11项行为变异与回归/真实ELF证据见review §254，预算未放宽。


## Native allocator 的本地 backing 隔离（2026-09-13，review §255）

原 `mem::Heap` 以 committed bitmap、单个 pending selector 和 checked epoch 表达
ReservedUncommitted/Committed/DecommitPrepared；selector 只关联外部结果，不拥有 backing。
empty整段预检与原remote collection完成后才摘队列；未知结果隔离相关页，exact terminal
才完成或恢复。decommit 完成不读 payload，重承诺清空旧 link 并继续原 page generation。
同址新 heap incarnation 必须使用 fresh seed，控制页完整初始化，旧 selector 不得跨实例结算。

`runtime-native::memory` 用固定控制区逐步执行 canonical48-byte snapshot、Start、wait、
cancel/reap、TakeResult和close。每次poll最多一条syscall。未知结果始终重放同一request，
所有owned handle收尾前不推进ID；构造接续bootstrap已经消费的high water。Unavailable既可能
来自NotActive，也可能是原操作拒绝，不能直接代签Abort；Stale/WrongPhase/NotAuthorized与
错身份结果关闭当前Invocation后freeze。只有确定成功/拒绝在close后传给原Heap。

`runtime-native::heap` 接MM Reserve/按需Commit/显式empty Decommit/whole Release；64KiB
allocator页转换为16个4KiB页，不扩public locator为authority。Host组合经过真实MM journal
的260轮Commit/Decommit和丢回复/ACK回收；NativeHeap1128、client168、Heap912、Page9304
bytes。实际RV64编译探针_start5872/65536，实际C4 MM20544/65536；预算不变。

这完成本地backing与串行客户端接线，不代替实际Package heap、匿名grant/machine/kernel
正式路由、wired控制区预算或真实all-hart/scrub运行。Unavailable终态判定、H6安全seed及
GlobalAlloc/真实consumer分别继续；H3/H4/5.3/十一根整代仍不勾选。


## Package 的首个 Native heap 消费者（2026-09-13，review §256）

真实入口按独立CatalogBinding.byte_length选择1..3个64KiB allocator页。三份原Page控制区
与NativeHeap位于wired BSS，实际传入对应prefix；payload经MM Reserve/Commit才访问。
MM请求接续raw window已经完成的ID1。146-byte catalog需要virtual18页（含两guard）和
commit16页，最大catalog为virtual50/commit48；这是代码推导，最终整代四账准入另验。
VerifiedCatalog借用精确清零的allocation直到进程结束；失败/未知只终止交给D90，不提前
复用或退款。当时helper最多64poll，单poll单syscall；当前上限由
[D122的2026-10-09补充](../../../docs/decisions/D122-native-runtime-heap.md#2026-10-09-补充有限-helper-的确定终局-close)
取代，历史验收不追认为新终局Close验收。

C4 Package单独获得op4..8，Ready v5/grant5、MM client revision3及两word范围policy与
kernel路由一致。其他新增root不获得匿名操作。control seed使用sole-runtime-instance的
boot generation作区分，不声称H6不可预测性。真实Package43792/65536、MM20544/65536，
LOAD从62页降为35页；producer保留六mapping和原256KiB Thread栈。实际Package运行、
完整十一根接口/资源closure、VS→HS/all-hart及scrub仍未完成，本节不放行H3/H4/5.3。

### Preserve-Commit 的急切物化（2026-10-02 实证修订）

HS 契约分层不变：Prepare/Commit 不发布地址、映射、resident charge 或可写权限，PTE 与
清零只由显式 Materialize 发布。调用方「Success ⇒ 可写」由 kernel dispatch 补齐：transact
把 Preserve-Commit 观察为 Success 前，先对 exact committed 范围逐页执行与故障路径同一的
三步物化（committed_anonymous_page → boot.materialize_anonymous_page →
bind_anonymous_backing）；任一页失败保留 Committed HS journal pending，调用方按原
Uncertain 语义重试同一 commitment，不退款也不假成功；Reserve 的 payload 在首次 Commit
前仍保持未物化。物化 target 取 journal Preserve op 的原 caller StartFact（projection.start()），
不是驱动线程的 current_start——MM 的 progress_pending_anonymous 可代调用方推进最后一步
Commit，驱动者身份是 MM 自身，与 Reserve projection 永不匹配。物化长度以 journal 的
committed range 为唯一来源，无固定页数上限；页数已在 MM/HS Prepare 按 resident 容量准入，
逐页循环不再设 16 页一类断言。
依据：decision-review §414–§416、§426–§427、§432；host 测试：committed_preserve_materializes_every_page_before_caller_success、committed_preserve_materialization_targets_journal_caller_start_not_driver、committed_preserve_materializes_ranges_larger_than_sixteen_pages。

### 内存故障 stval 的页基对齐（2026-10-02 实证修订）

字节级 load/store 故障的原始 stval 不页对齐；formal_handle_memory_fault 在入口以
formal_fault_page_base(stval) 对齐到页基，页粒度分类（current_memory_fault_kind 的
query_perms/walk）与 preflight_fault_capture 只消费对齐值，trap 帧保留原始 stval 不动。
否则任何页中间字节的真实缺页在分类阶段即被判 NonCanonical→InvalidDescriptor 终止，
pager 管线（FaultContext 的页粒度 GVA、install 的 offset%PAGE_SIZE 校验）永远接收不到。
依据：decision-review §430–§431；host 测试：formal_fault_page_base_aligns_byte_fault_stval_to_page_base。
