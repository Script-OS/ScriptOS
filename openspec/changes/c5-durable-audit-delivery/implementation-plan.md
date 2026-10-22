# Implementation Plan: 有界异步审计

> 状态：A1 local window / typed wire已复审；A2 SYSTEM native首批/完整Raw回读/两个原盘重启已验收；NORMAL B3与A3–A5仍开放，完整M1未完成。本文件展开逐片合同，实际进展投影到tasks；首批成功不代签持续交付或资源门。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名的实际wire以唯一shared codec与接口规格为准，有限实现与运行验收分别记录。

## Scope and files

- `crates/system-services/src/bin/audit.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/system-services/src/bin/raw-store.rs`
- `crates/shared/src/audit_record.rs`
- `crates/shared/src/raw_store_service.rs`
- `crates/sos-kernel/src/ipc.rs`
- `docs/interfaces/kernel-abi/audit-record-v2.1.md`

A2实施新增文件（当前SYSTEM有限运行验收见本节末尾）：

- `crates/shared/src/audit_checkpoint.rs`
- `crates/system-services/src/audit_persistence.rs`
- `docs/interfaces/service-protocols/audit-checkpoint-v1.0.md`

## Ordered slices

### A1 — 闭合前缀规格与kernel窗口

| 项目 | 合同 |
|---|---|
| 前置 | D136/D139；不依赖B runtime |
| 交付与提交点 | 在既有AuditStream中加入有界Pending/TerminalUndelivered/Delivered/Withdrawn-before-dispatch状态；固定ReadProgress/SealPrefix/AcknowledgePrefix的stream、generation、cut、counts、唯一in-flight及重放检查。先在现有ABI注册处查空位，版本化唯一shared codec，绑定唯一Audit consumer；不新建receipt handle或kernel摘要。 |
| 拒绝/失败/恢复 | 越过Pending/未交付Terminal拒绝；同cut重复ack不退款；错代、未来cut、第二in-flight拒绝；未dispatch撤回计数不能产生假的Terminal。 |
| 必须验收 | T1交错完成/withdraw/drain/seal/ack模型验证窗口守恒、最大已读ID不能代替闭合前缀；现有Drain/Wait丢唤醒及D90记录回归。 |
| 交接给 | A2、A3；B3的双方独立audit准入 |

当前Git `2c4ec4dc` 的本地窗口与typed wire已通过[独立复审](../poc-to-target-cutover/reviews/20261005-a1-closed-prefix-review.md)：两轮host合计1227次执行/1192个唯一身份。Root未复跑RV64/profile/stack或signed guest，实际formal工件与栈只转引实施方收据，原架构债务门仍拒绝。A2持久批次、A3持续压力/实测资源及A4实际交互/关机consumer仍未交付。

### A2 — Audit持久批次与恢复

| 项目 | 合同 |
|---|---|
| 前置 | A1；现有raw durable Object/Head/receipt |
| 交付与提交点 | Audit自己的domain存不可变批次和Head，含stream/cut/counts/前批引用。一次一批：Drain→seal→写对象→CAS Head durable→exact ack；复用raw原operation查询，不建跨服务事务。恢复最后合法Head后创建新stream。 |
| 拒绝/失败/恢复 | Head未发布的对象不算checkpoint；durable后ack丢失不使批次丢失；raw未知效果停止当前写路径，下代恢复；不回放业务或推算精确丢失条数。 |
| 必须验收 | T1每个持久边界恢复/重复ack；T3 SYSTEM真实raw写入并回读，T6 Head前后强停重启；记录业务成功可早于durable。 |
| 交接给 | A3/A4；BP4交互前置与I2业务cut |

生产接线前置：正式 M1 九 caller 的唯一 RawStore profile 已预留 `SystemAudit` domain 5，原 mask 仅 DescribeSession；C3 empty/C4 四 binding 是历史合同，不能代替当前 M1 授权源。A2 在这同一机器画像中扩展该行的最小 ObjectPut/ReadRef/ReadObjectRange/RefCAS 子集及无 Buffer 的 DescribeCapacity sink 探测，SYSTEM Audit 追加 Raw/MM client、一个 Ordinary owner 页和固定批次头页，保持2048记录 spool。Ready 仍表示 collecting，在 RawStore 后续启动前发布；原端点图仅为 exact Audit v2 Raw client 承认 post-Ready sink edge，MM bulk 仅为此 owner 承认 post-Ready 初始化。先 collecting Ready/Drain，原只读探测成功后再取得 MM window；只重试能够证明没有创建 Invocation 的探测 Start 拒绝，不重试未知调用。保留 provider Published/Live/Ready、sealed profile/slot/ObjectRef、resident/layout、grant/custody 联合门，旧 Audit/其他 client 不获得豁免。NORMAL collector 不继承 SYSTEM MM/Raw 权限，其持久通道由 B3 另验。批次必须整理为创建序，使用 A1 原子 cut 的子前缀 seal，不越过较早 Pending、不丢已 Drain suffix。接线前置阶段的写入codec/原始持久边界host验证仅为有限实现证据，当时尚未签署SYSTEM native运行/完整回读或新mount恢复；该阶段2.2保持OPEN。2026-10-09当前SYSTEM有限T3/T6验收见本节末尾，A3连续压力仍开放。

2026-10-22 A3 修正当前就绪探测：上段的无 Buffer `DescribeCapacity` 是 A2 历史接线，会扫描持续增长的 Audit claim；先取得 MM window 再调用 `DescribeSession` 的尝试在 RawStore 发布前被 Guest 证实以 `WrongState` 失败。现在 Audit 在 collecting Ready 后通过新增的无 Buffer `ProbeReady` 等待 RawStore 真正发布，成功后才取得原 MM owner window。Probe 只确认已挂载 provider 接受请求，不扫描域，不返回不准确的容量数；诊断、代码边界与仍开放的总重试预算见[就绪探测证据](evidence/20261022-a3-audit-readiness-probe.md)。


实际 native v5 已通过 collecting Ready 至 role7；首次 ReadProgress 在同一 Audit frame 返回 `StalePermit(17)`，尚无 seal/Head/ack。原因是 runtime 误用 initial whole-table snapshot：MM window 与正常 IPC 分配、关闭槽位均会改变当前 table。A2 仅修正 AuditStream runtime 入口，保留 immutable activation binding 和 live capability 联合门；初始发布的整表校验及 Ready 原门不变。materializer 已按 exact v2 选择329页 spool，旧 collector 保持328页。上述 Ready 和失败观察均不是 T3/T6 成功证据，2.2 仍 OPEN。

native v6 的实际诊断已观察到 ReadProgress/Seal99，但尚无 Head/ack。放行可恢复的缺页异常后，RawStore 的第19次 nested Block Start 返回 `AuditUnavailable(20)`，随后原 RawStore 声明退出；未观察到容量失败 handler，不能据此认定2048创建序窗口已满，也不声称 D90 已提交。只读完整 Raw mount 校验仍为 HeadAbsent。源码中有一个独立、确定的 consumer 缺口：Audit 同步等待 Raw/MM 时不 Drain，Invocation 关闭不释放待交付 Terminal capsule，只有原 Drain 释放该槽位。A2 正在修正为原 typed WaitMany 同时等待 Invocation Terminal 和 AuditStream readable，在固定 spool 未使用尾部继续 Drain；封存批次及已保留后缀不得修改。WaitMany 只给状态观察，真正完成仍重走原 WaitOne/TakeResult；沿用原 deadline、cancel、同 operation grace/reap、snapshot close 和未知效果停止。spool 满时显式停止，A3 的普通压力暂停、维护预留和净额度仍单独 OPEN。该修正须经新 host/native、实际持久回读和原磁盘重启验收；旧 v14 证据不能代签新实现。

native v7 的实际首次 ack 尝试在约98秒主动声明 Audit 退出（stage7），仅观察到 Ready1–7，尚无 ReadProgress/Seal；只读完整 Raw mount 校验仍为 HeadAbsent。新 consumer 的 host mock 没有覆盖正式入口：生产 WaitMany 两源准入仅支持 Entropy 的 Invocation/Random Endpoint，Audit 的 Invocation/AuditStream 组合被拒绝。A2 须补齐 exact SYSTEM Audit v2 的联合 prepare/revalidate/commit，复用原 Invocation provenance/deadline/custody 门及 AuditStream immutable activation/live capability 门，使用同一个 WaitCore；不得放宽成任意两源等待。此接线缺口已由源码确认，但该次 stage7 不单独证明唯一原因。v15 host/v7 工件保留为前置诊断，修正后重新绑定 host/native/guest。

2026-10-09 A2有限运行验收：完整host-v17为2589通过/0失败/30 ignored；实际producer-v8完成20次构建调用、保留17个工件，633项源输入一致。SYSTEM Audit v2的exact Invocation/AuditStream WaitMany复用原Invocation provenance/deadline/custody、Stream immutable activation/live capability和同一WaitCore。首次真实Head/ack99、Head前停点及其原盘重启、Head后未ack停点及其原盘重启均通过；所有已发布批次完整回读65136字节/16页/99条，新Raw session为3。Head前恢复的previous为空，Head后恢复的previous为原session2的Head对象及Ref sequence24；该旧批次从恢复盘另行完整回读，99条投影与原盘一致。见[证据与边界](evidence/20261009-a2-system-durable-restart.md)。上文v5–v7失败为保留的历史诊断；本轮只关闭2.2的SYSTEM有限合同，NORMAL B3、同stream连续批次、A3–A5、strict SYSTEM9/full M1仍开放。

### A3 — 有限资源及压力暂停闭环

| 项目 | 合同 |
|---|---|
| 前置 | A1/A2；B3接入时追加normal→SYSTEM实际路径 |
| 交付与提交点 | profile列有限窗口/Drain spool/batch/raw bytes和普通高低水位、维护/终止预留。普通新业务暂停返回结构化不可准入，已有业务继续终结；维护路径只消费有界保留，不绕审计。按实际持久链计算每轮净额度与存储增长。 |
| 拒绝/失败/恢复 | 满盘保持暂停或显式停止；Audit本地根死亡按根失败合同；不得靠覆盖记录、超时退款、无界队列或全机共享计数继续。 |
| 必须验收 | T1压力边界及恢复；T2真实栈/页；T3超过一个完整窗口的持续业务、high-water暂停仍可落盘/终结、低水位恢复；normal/SYSTEM分别对账；不以一批成功证明持续运行。 |
| 交接给 | B4/BP4/D4；J资源矩阵 |

已核源码的 startup/recovery 成本项：A2 的无 Buffer `DescribeCapacity` 仍扫描该 domain claim range，
每个 claim 再经原 Object 索引查找；无重试调用数为 Raw=1、Block=`R_domain_range + Σ H_object_lookup(i)`。
QueueExhausted 重试另计。同一 probe 尚 Pending 时，这些 nested Block 记录不能由 Ack 越过早期洞；
必须纳入 A3 持续压力、满存储与重启预算。此处是源码成本账，尚无实际窗口溢出证据。

A3原容量失败残留已由2.3b修复：Arena以 `next_sequence - acknowledged_cut - 1` 核outstanding，旧ledger却要求 `attempted_sequence == capacity + 1`，导致Ack后再次满窗的有效事实被拒。现同一个事实捕获exact acknowledged cut，Arena重核当前cut，ledger prepare/revalidate/published-first-cause三个原门用checked arithmetic验证 `cut + capacity + 1 == attempted_sequence`。已发布首因保留其历史基线，不依赖后来Arena的Ack；原formal失败路由仍前后二次重核Arena并预检wakes。真实host保留零基线，另走Drain/Seal/Ack2→refill4/5→attempt6，核对容量3/cut2并覆盖wrong-cut拒绝、Ack3使旧事实失效及原first-cause/wakes/后续RootLoss。完整kernel-host-v20为1250通过/0失败/4 ignored，新producer-v10原20调用/17工件与原51-root/HS栈门通过。见[有限证据](evidence/20261009-a3-ack-capacity.md)。此片不证明guest复合容量失败路由、普通暂停/维护预留或持续压力；也不是A2首批未Ack timeout原因。

2026-10-09实际producer-v8 SYSTEM kernel资源门另发现独立债务：沿原formal-abi callgraph/depth块及实际ELF预算，bootstrap为64272/65536字节，51个runtime roots中50通过；`formal_progress_generation_exit_rust`为529280字节，超过507904字节上限。主要frame为D130 `scan_d130_reclaim`的488848字节观察缓存（2560个resident slots）；Audit Invocation wait为27088、AuditStream为19104，均通过。A3须压缩原D130只读扫描缓存并保留exact observation、owner/reservation、PTE反向闭包及全部计数/摘要，补真实共享alias回归与新工件栈证明；不得提高预算或把该修复混入A2。失败收据保留在A2证据归档，当时完整M1资源门保持拒绝。

2026-10-09 A3资源子片2.3a已完成：原Resident authority按page slot遍历、同页attachment连续，lifecycle仅保留当前页完整observation；每个alias仍经过原site核验，candidate集合、PTE反向闭包、owner/reservation及全部摘要/计数不变。host-v19为2590通过/0失败/30 ignored，包含实际D130-J同目标双GVA、跨AS live保留页与私有scrub页回归；producer-v9原20调用成功并冻结17个工件。原kernel call-depth块与预算不变，51个runtime roots全部通过：D130 scan frame由488848降为38464，代退出路径由529280降为236720字节；bootstrap64272/65536、HS123552/131072，Audit ELF原准入门通过。见[实际证据](evidence/20261009-a3-d130-stack.md)。这只关闭2.3a；Ack基线容量事实由2.3b另验，持续压力/维护预留、两侧净额度以及A3整体/M1仍开放。

### A3 2.3c — 同一次 Package query 的范围提取

本片只处理 `package_raw::read_package_range_with` 的重复 selected-mapping 遍历。原首遍在当前独立 trust 下完整验证 record、每个 storage mapping、每次 Raw Range 的 whole ObjectID、全部 provenance 与 Native profile，并已保留完整 Native object payload。ContentRange 在这些原临时对象通过 profile 后提取范围；ProvenanceRange 在原 AttestationWalk 接受 chunk 后暂存交集，仍须等完整 mapping、所有后续对象/profile 成功。RecordRange 取原已验证 record。最终尾 Ref 与 outer deadline 保持，runtime 的 late Buffer Describe 与成功后 copyout 保持。临时数据只活在同一 query，不跨请求缓存，不增加 Raw 格式、持久信任或新权威。

query 的本地 Raw-call 预检按实际单遍 mapping 加最终 Ref 计算；原 closure/provenance 字节上限与绝对截止保持。失败暂存字节不得作为成功返回，短读、错误 total、未请求后缀损坏、provenance 签名/顺序/当前 trust、Native profile、尾 Ref 或 deadline 失败均拒绝。真实测试应核首遍调用次数、Content/Provenance/Record 范围与这些拒绝，再对新服务工件执行原资源准入门；没有 guest 或持续压力时不能签署 2.3d。

2026-10-09 2.3c 实际有限验收：原服务lib完整host-v21 308通过/0失败/0 ignored，633源before/after/frozen与producer-v11全一致；v20→v21只改两个Package helper/测试文件。三类range精确首遍Start数、未请求Native后缀、诚实mapping坏签名/倒序、三类尾Ref漂移及单遍预算边界实际通过，runtime原失败私有staging不发布门也在本suite内。原producer20调用/17输出冻结，新Package VU/call-depth Gate3经独立2.3e修复的完整sort源码guard后通过：126976/131072；原函数/AWK/预算保持。清理native-v11 1597704934字节，输出/FW哈希不变。见[证据](evidence/20261009-a3-package-single-pass.md)。无新guest；2.3d及A3整体/M1仍开放。

### A3 2.3d — 跨层工作与压力预留

现有 Raw Range 每次读取 claim/object 路径、header 和整个 backing object，原成本为 `H_claim + H_object + 1 + max(1, ceil(object_bytes / 4096))` 次 Block 页读（不含重试）。Package 一页 owner window 将 256 KiB fragment 分成64次 Raw Range，payload 部分即4096次 Block 页读；这是声明尺寸下算术模型，尚未作为合法 Native fixture 或实际 guest 溢出证明。Package 的2048 Raw-call预算不会限制这些 nested Block 调用；同一个较早 Pending 未终结前，原闭合前缀 Ack 不能越过它。DescribeCapacity 的 claim 扫描也属同一问题。

本片必须把调用链实际最坏工作、在途数量和审计窗口余量对齐，再确定普通暂停水位、净维护额度与终止预留；维护仍受原审计和授权门，不绕过早期 Pending，不盲增2048窗口，不删完整 ObjectID 或以认证 header 替代 full closure。未知效果沿原 operation 停止/恢复。验收包括有限边界前的效果自由拒绝、已准入调用终结、维护交付、Ack后的恢复、超过一完整窗口的连续运行、满盘停止与normal/SYSTEM分别对账；原工件栈/页门一并核算。具体实现数值应由原调用链/真实工件成本给出，本计划不声称已交付。

2026-10-09源码成本审读补充：当前99条、无Withdrawn的完整新批只退还99个创建序位置。一次成功的新Object/新claim Commit与Head CAS各重写完整Allocation树；在合法的1 GiB、1023个segment挂载下，每次为25个leaf加一个root。仅计原22个Raw请求、两次plan的最低48/30次Block Write及四次Flush，就新增至少104个Invocation，尚未计树读取或重试。因此该条件下维护不能净释放额度，高低水位或增大窗口本身不足以闭合持续交付；本片须交付支持profile的正净额度，或明确有限停止边界。此为源码条件算术，不表示当前96 MiB guest使用了这些树页，也不解释其Assembler未Ready。含Withdrawn时，退款必须按`cut - acknowledged_cut = delivered + withdrawn`核算，不能直接以批次记录数代替。整段Raw/Package预算、DescribeCapacity扫描和压力预留仍开放。

### A3 2.3d.1 — Package 已认证读取窗口

现存Raw单次请求上限与Package verifier私有scratch均为64 KiB；本前置以原 `page_count` 投影16页 owner window，未引入profile字段、wire或持久缓存。唯一shared页数与其派生字节界必须同ELF linker/RootELF exact zeroed RW窗口、machine profile、MM imported owner、runtime exact Acquire回复、sealed root与Ready digest一致；Raw物理页/Index仍4 KiB。catalog/record/mapping fill按窗口分块，每次Raw仍验证整个backing ObjectID，Package仍完整验证mapping、Native/current trust、provenance、尾Ref/deadline后才发布。256 KiB fragment的payload算术由64次Raw×64页降至4次Raw×64页，需真实fragment脚本与新工件证明；不把此算术代签合法Native闭包或guest结果。每个Package root增加15页 Ordinary resident成本，必须以真实生成root/profile/ELF及原栈/页门核算。该项不证明整个query的跨层成本上限、DescribeCapacity扫描、维护/终止预留或连续压力；2.3d整体保持OPEN。

2026-10-09 2.3d.1实际有限验收：四组原host-v25合计2591通过/0失败/30 ignored，66 suites/64实际ARM64 binary；633源before/after/frozen/current与producer-v12一致。跨64 KiB catalog/record、256 KiB四Range及完整验证拒绝通过。原producer20调用/17输出、实际Package ROOT_7 mapping3/page_count16及不变1024/2560页startup必要界通过；新Package原栈126976/131072、kernel51 roots/HS原门通过。native-v12清理1597748422字节，输出/FW不变。三次host前置失败与原源码/binary保留，见[证据](evidence/20261009-a3-package-window.md)。未执行新guest；2.3d整体继续OPEN。

### A3 2.3d.2 — Raw Block 尝试次数

原Raw运行期Read/Write/Flush只以同一个absolute deadline约束QueueExhausted重试，Read还重试原kernel WouldBlock；deadline不能给出有限新增Invocation次数。本片复用已由Raw Ready preimage绑定的shared四次root-request界，将现存bootstrap retry helper泛化为保留调用者错误类型的同一有限循环，原pre-Ready caller行为保持。每个逻辑Block请求至多四次尝试，最后耗尽不yield，不改deadline，不重试unknown/custody错误。Read耗尽为原Provider(ResourceExhausted)；首Write前的effect-free QueueExhausted耗尽同样返回Provider，任何已successful Write后的耗尽以及Flush耗尽沿原Fatal停止/新mount恢复。原QueueExhausted必须是未提交设备请求且Invisible transfer已撤回的terminal事实；不从任意失败猜测无效果。

须验证四次/三yield边界、第四次成功、typed错误原样立即停止及新实际Raw工件/原资源门。该子片仅把每页工作账的重试因子封为有限4，未决定整个Raw/Package query预算、高低水位、维护/终止余量、DescribeCapacity扫描或连续压力。2.3d整体保持OPEN。

2026-10-09 2.3d.2实际有限验收：完整services-host-v27 313通过/0失败/0 ignored；633源冻结/before/after/current与producer-v13一致。真实生产handler测试覆盖混合Read背压共享四次、第四次成功、耗尽无末yield、原deadline、首Write/后续Write/两处共用Flush规则及cancel/custody/unknown立即停止。原七个custody函数逐字不变，commit_generation_plan仅错误类型名称改变；其余caller清理顺序经完整源码差分验证，没有伪称额外caller集成执行。producer20调用/17输出；新Raw原栈门65472/131072、Block12208/131072、kernel51 roots及HS123552/131072均通过。冻结后清理native-v13 1597965945字节，输出/FW不变。保留v26 fixture编译失败及外部reader历史，见[证据](evidence/20261009-a3-raw-block-retries.md)。没有新guest或跨层总工作/压力验收；2.3d及A3/M1仍开放。

### A3 2.3d.3 — Package query 的 Raw/Block 累计工作

本有限子片把既有 `ContentQueryBudget` 的2048额度改为一次query新增的Raw加nested Block Start上界；共用原counter与绝对deadline，不增加wire、缓存或parent。每次Raw Start前预扣：DescribeSession为1；ReadRef为 `1 + 4 × 8 = 33`；ReadObjectRange为 `1 + 4 × (8 + 8 + 1 + 64) = 325`。四次尝试、两条完整tree path、header及最大256 KiB backing object取自现有shared上限；所请求或所复制的短range不能减成本。余额不足在新Clock/Snapshot/Start前拒绝。原映射数量预检仍只是Raw-call必要下界，不能签作完整Block预算。

只有原typed成功Terminal及两处custody close完成后，Range可按受信Raw provider完整ObjectID验证所得total结算 `1 + 4 × (8 + 8 + 1 + max(1, ceil(total/4096)))`，退还保守预扣的差额。失败、非canonical回复、未知transport或custody不退款；所有请求仍在原end内，末尾Ref也消费同账。Package Ready域更新以标识成本维度，原完整Native/current trust/provenance/mapping/尾Ref和late copyout门保持。

须验证大backing object/小range、连续结算/末尾Ref、余额拒绝无新Start、失败/未知效果无退款和私有staging不发布，再对实际新ELF/profile、原栈/页门核验。本片只封Package已Ready只读query的Raw/Block工作，不限制Native MM工作或pre-Ready recovery，也不签DescribeCapacity扫描、Raw写plan整段预算、普通暂停/维护预留、全链早期Pending窗口安全或持续压力；1 MiB合法closure可能超过这个新的独立成本界，须明确支持范围；不得增加数值来迎合fixture。2.3d整体保持OPEN。

2026-10-09 2.3d.3实际有限验收：四组host-v29合计2601通过/0失败/30 ignored，66 suites/64实际binary；633源before/after/frozen/current及producer14一致。新生产helper预算/custody测试与原完整query拒绝门均通过；原boot_invocation/runtime/bin逐字不变。producer20调用/17输出；新Package原栈126976/131072、kernel原51roots与HS123552/131072通过。实际窗口16页/startup713/639/711保持，native14冻结清理1597973337B，输出/FW不变。v28旧聚合Ready pin失败及原源码/binary保留，见[证据](evidence/20261009-a3-package-storage-budget.md)。strict SYSTEM9另验，2.3d及A3/M1继续OPEN。

### A3 2.3d.4 — 单次 Raw 请求的完整存储工作

本有限子片在原Raw owner通过授权及typed decode后初始化一个plain `u32`，shared上限 `RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS = 2048`，初始余额2047，计入已创建的父Raw Start。原ReadRef、ReadObjectRange、DescribeCapacity的claim-range及逐条Object lookup、mutation admission、树重写和durable plan共用这一个借用计数器和原绝对deadline；不增加wire、owner字段、持久缓存、global static或maintenance豁免。每次实际Block Read/Write/Flush尝试在原call_once前扣一次，单逻辑请求仍沿原四次重试界；余额零不发新调用，effect-free耗尽返回Provider(ResourceExhausted)，已successful Write后或Flush耗尽为原Fatal。typed错误、cancel/custody及unknown效果保持原停止矩阵。

已构造plan的write-set页数为W，原提交序列还包括一个transaction页、一个inactive anchor页和两次Flush，故首次render/Write前以checked arithmetic核 `4 × (W + 4) <= remaining`。这是整段plan的准入预检，不再次预扣、退款或重置counter；之后实际尝试逐次消费同账。原plan完成阶段没有新增Block读，mounted promotion仍从原plan和write buffer验证。预检不足必须沿原effect-free recover_before_device_effect、drop和scrub闭包返回Provider，禁止留下已取走的mounted或部分发布。pre-Ready bootstrap不伪造runtime counter。

验收须包含多页累计/混合重试、零余额无新call或末yield、同deadline、首Write与已Write后/Flush错误边界；完整runtime调用闭包及原recover/drop/scrub由源码与新实际Raw ELF绑定核验，helper mock不得冒称整个Raw plan已执行。Raw Ready preimage须绑定新成本维度和数值。此2048仅是单Raw请求的有限上界，不能证明同时其他Pending存在时2048创建序窗口安全，也不限制MM或pre-Ready恢复；高低水位、维护/终止预留、正净额度及连续压力仍归2.3d整体，A3/M1保持OPEN。

2026-10-09 2.3d.4实际有限验收：四组原host-v31共2604通过/0失败/30 ignored，66 suites/64实际binary；633源before/after/frozen/current与producer15相等。一个counter沿31函数共用原deadline，原七custody/六cleanup逐字不变；完整plan只作源码与新工件绑定，不冒称mock设备执行。原producer20调用/17输出，新Raw原栈65472/131072、kernel全部51roots、HS123552/131072及Assembler29744/131072有限门通过；原函数/AWK/guard/预算不变。冻结后清理native15 1598005614B，输出/FW不变。focused30旧Ready aggregate pin RC101及adoption v1工具symlink检查失败保留，最终host31/adoption v2 RC0，见[证据](evidence/20261009-a3-raw-whole-budget.md)。没有新guest、压力或全局窗口预约验收；2.3d/A3/M1继续OPEN。

### A3 2.3d.5 — SYSTEM Audit 的完整批次窗口

当前原Audit owner映射只有一页，`raw_put_object`和`read_batch`均按4 KiB分块。合法最大批次为192字节header加99条656字节record，共65136字节；写入与恢复各需16次Raw请求。每次Raw Range都重新验证完整Object header及16页payload，故恢复重复读取272页次，尚未计树路径或重试。既有64 KiB Raw transfer可让同一批次一次完成，仍验证全部17页，源码算术减少255页次重复读取；这不解释任何特定guest停点，也不是净维护额度证明。

本有限片沿现有SYSTEM Audit owner映射改为16页，shared页数/派生字节、machine bulk profile、linker精确zeroed RW+NX LOAD、RootELF/完整profile准入、原MM key-only Acquire的exact地址/长度与Ready preimage必须同源。spool的2048 record、99条batch、4 KiB Raw物理页、Block buffer及Raw请求2048工作上限保持。原writer接受已批准owner窗口界，不复制writer；Audit读整批仍走原Verifier与Raw ObjectID核验，保留相同operation、同步custody返回、canonical拒绝后的Abort、unknown停止、完整Head recovery/CAS/final Ref/exact Ack。

须用真实对齐的16页host窗口覆盖99条完整批次一次Chunk/Range、完整尾部损坏/错ID/header/total/copy size拒绝及无后续写入，保留原unknown/Abort/Head漂移/新session恢复和collector的固定spool合同。对新实际Audit ELF/profile与完整SYSTEM startup页界、原kernel/HS/Audit栈门绑定核验，不能提高资源预算。实际source/工具/producer收据另封存；strict SYSTEM9首次/同盘重启按原F1门另验。本片不关闭2.3d/A3/M1，也不新增权限、delegation或审计豁免。

2026-10-09 2.3d.5实际有限验收：四组host-v33共2605通过/0失败/30 ignored、66 suites/64实际binary；全部633源before/after/frozen/current与producer16相等。最大99条65136字节batch一次Chunk/Range，完整尾部/错ID/total/short-overread拒绝及原custody/Head/CAS/exact Ack门保留。原producer20调用/17输出；新Audit原栈21840/131072、kernel51 roots、HS123552/131072、Assembler29744/131072和实际16页profile门通过。完整九root初始映射加源定义startup allowance页2541/2212/2523，对原caps4096/2560/2560；resident余37页，不宣称动态峰值。冻结后清理native16 1598063718B，输出/FW不变；host32 alias E0061、shared cfg修正与Root readback包装器失败保留。见[证据](evidence/20261009-a3-audit-window.md)，F1/全局压力/MM/A3/M1继续OPEN。

### A3 2.3d.6 — 未交付 capsule 的临时背压

严格 producer16 同盘重启未通过；后续独立、只读 Native v6 诊断在同一首次通过盘的副本上命中实际 kernel `create_with_audit_failure` 的 capsule 扫描耗尽分支：累计窗口检查已通过，64 个槽位均非 Vacant，原 Raw Block Read Start 返回 AuditUnavailable。该有限诊断不代签此前1800秒超时的完整根因，也不将离线合法 Raw 扫描视为 Native custody 或审计恢复验收。

本片仅将该零效果拒绝改为 WouldBlock；Invocation、charge、wait source、EventId、队列和附件尚未提交。复用既有 Raw Read 的四次尝试、至多三次 yield、共享累计工作 counter 和原绝对 deadline；Audit 原 WaitMany/Drain 可释放已交付 capsule，Drain 不归还创建序窗口。真正累计满窗仍返回 AuditUnavailable 并保留 exact capacity failure 和 generation 失败，失效准入状态、权限、64槽/2048窗、wire、Write/Flush 与 custody 规则不变。当前 ABI13 §5 明确此临时背压合同。

验收覆盖无效果拒绝、真实 Drain 后重新准入、满窗优先及 Drain 不退款、原 IPC/失败/Raw Read/Write/Flush 矩阵，并核实际工件的原 Native/kernel/bootstrap/restore-prefix/HS 资源门。2026-10-09有限验收完成：host36 kernel1251通过/4忽略、services322通过；当前producer19原资源门通过，其kernel与producer18一致，仅将producer16 capsule耗尽返回指令由20改为10。Native Raw在原first19停止盘副本中，原BlockRead首次零效果拒绝后close旧snapshot、一次Yield、64次真实Audit Drain commit，再以同请求/绝对deadline/完整80字节descriptor第二次Start；新snapshot只改变handle generation，原Invocation Wait/Take48/close及官方BlockServiceReply Success完成。独立851固定输入三读准入与Root完整readback通过，见[证据](evidence/20261009-a3-capsule-native-recovery.md)。共用producer19的严格首次/同盘重启由F1 2.1.2r独立通过；该编译源同时含Package d7候选，不能据此归因d6独立完成所有启动恢复。

补充诊断v2在成功Raw前缀之后发生观察器1024事件溢出，由Root SIGINT停止；其receipt遗漏此控制停止，原件及更正同时保留，不把整个诊断签为PASS。已准入Raw的四次重试耗尽仍为原Provider(ResourceExhausted)，Audit自身未创建父Invocation的StartRefused仍沿原失败路径；不能声称任意拥塞可恢复。仅关闭本子片；普通水位、未来工作预约、维护/终止预留、持续压力、NORMAL与A3整体仍各自OPEN。

### A3 2.3d.12 — Raw Block Start 的阶段事实

2026-10-11 current Native62 C3公开失败样本保留原RC1：RawStore source retention Ref CAS的最后Block Write Start返回canonical WouldBlock（10），随后descriptor Buffer Close Success；该拒绝没有Invocation。双方完整读取原12成员、4个补充公开sidecar与646源绑定；只定位实际拒绝/清理/terminal fail，不推断内核拒绝原因或已提交provider intent的client delivery。旧runtime helper合并Start和TakeResult/Transport/Delivery的KernelCallError，仅Read可重试，因而此Write零效果拒绝进入Fatal。

本有限前置保留实际Start阶段，只有规范零payload拒绝且descriptor Close成功才标为StartRefused；snapshot/构造失败、非canonical Start成功、Wait/Take/transport/delivery、Invocation或descriptor Close失败仍沿原不确定错误分类。Read/Write/Flush的StartRefused(WouldBlock)与provider QueueExhausted共用原四次attempt、至多三次Yield、同绝对deadline/epoch和原2048累计work，不重发整个Raw CAS。最终耗尽保留原Read/首Write可知ResourceExhausted及已Write/Flush Fatal，pre-Ready策略不扩展。验收核失败清理、混合背压、没有第五次/尾Yield、累计预算及当前原工件资源门，实际Native恢复独立核；不混入C5 writer或关闭全局压力/F1/M1。

当前Host完整services391/0/0与最小feature的C5七项7/0/0通过，原646源相对Native62恰好三个Rust文件变化。Native63编译20调用/17真实工件完成，但原Audit排序闭包的整lib指纹拒绝新源，producer RC1保留，无completed/Native13/Guest通过结论。重新核Audit模块/cfg、原retry_root_request/kernel_call_failure_status、2048输入、656-byte元素/u64 key与原Rust quicksort23/pivot3界，双方确认仅Raw Block阶段策略/测试及等义模块导出排序变化后更新原指纹。原guard测试对shared lib漂移的拒绝已由更早Package闭包给出Native诊断，其只接受Audit诊断的旧断言9/1失败保留；仅允许两种原拒绝诊断后10/0通过。Native64另用fresh producer验证，资源上限不扩。

2026-10-11有限验收：fresh Native64原20calls/17ELF、Native13与kernel/bootstrap/restore-prefix/HS资源门通过；同Source646的新C3增补cold RC0/822.857秒，原9canonical Ready/21events。公开有限窗口实际Write op2 Start canonical WouldBlock后旧descriptor Close成功，同a0..a5/deadline/epoch的新descriptor Start获官方Invocation，随后新descriptor Close与同deadline/epoch Flush Start成功，最终Role11 Ready；SDK与Root/独立review完整绑定通过。Native Flush refusal未观测，host四次共用预算/清理边界覆盖；不读取私有descriptor/result或代签完整terminal custody。原失败工具、派生和metadata保全，见[有限证据](evidence/20261011-a3-raw-block-start-recovery.md)。只关闭d12；C5 writer、持续压力/预留、普通启动和M1另验。

### A3 2.3d.7 — Package MM owner-window Start 的有限背压

producer18 首次严格九root启动通过，同一停止盘重启在七个Ready后进入ReadyFailed，未超时。独立公开失败摘要对应Package Memory阶段的WouldBlock；后续只读Native v2在原首次停止盘的副本中捕获其MM AcquireBulkBufferWindow Start（request1/profile1/原deadline）：实际capsule耗尽指令和restore指令均匹配当前ELF，原同一公开frame收到WouldBlock、零payload且PC只前进4字节。该诊断只定位拒绝点，未证明重试、Drain恢复或严格重启通过。

Package既有四次循环只处理provider Pending，Start拒绝直接退出。本子片仅把无Invocation的规范Start WouldBlock接入同一个attempt循环：前三次拒绝后yield，复用原request/profile和一次计算的绝对deadline；第四次拒绝仍返回WouldBlock，不另设重试计数或更新deadline。Pending同样消耗该四次界，成功Start后沿原Wait/Take/close处理，已启动调用的terminal Transport/Delivery WouldBlock不得重新发起业务操作；Clock、yield及其它Start错误保持立即退出。验收覆盖混合拒绝、第四次成功/耗尽、无额外Invocation/尾yield和原错误清理，并核实际新工件资源门及Native恢复。shared acquire_bulk_window的Audit/Assembler拒绝路径、Audit自己的父Start拒绝后Drain及全局MM预留仍属后续独立债务，不混入本片。

2026-10-09有限验收完成：当前634源的host38完整services325/0/0与producer19原资源门通过；原strict首次/同盘重启均由F1 2.1.2r另验PASS。补充Native v4在实际first19停止盘副本捕获Package同frame原request1/profile1/deadline的WouldBlock零payload拒绝、一次Yield、一个真实Audit Drain commit样本，然后第二次Start成功；同Invocation实际Take56的user gp/PC/指令/字节匹配当前ELF，官方MM decoder得到原owner地址与65536字节，Close成功。Root完整readback与独立855固定输入三读通过，见[证据](evidence/20261009-a3-package-mm-native-recovery.md)。该v4未捕获Wait配对：观察器误用a0筛Invocation target，而WaitControl target位于a3（saved regs[13]）；保留该机械缺口，不声称已观测Wait。后续原ReadyFailed摘要精确对应Heap/ResourceExhausted/exhaustion5/step3/phase6（64poll落在Take末尾），不是MM owner失败，也不证明Take持续阻塞或provider Pending。补充v3/v4均保留失败终态，既有package-query-memory-lifecycle债与完整Package Ready继续各自处理。

### A3 2.3d.8 / 2.3d.9 — 其余 Start 消费者债务

已核shared acquire_bulk_window的Audit/Assembler仍直接传播Start拒绝；Audit自己的invoke_collecting仅在已创建Invocation的WaitOne内Drain，Start/Yield直接交给原executor。Audit主循环虽然先Drain，MM/Raw Start拒绝后的失败分支不会回到该Drain点。因此仅把Package的yield分支推广到shared helper不足以证明Audit释放槽位。2.3d.8单独处理shared MM的有限caller策略，2.3d.9处理Audit无父Invocation时的有限Drain/重新准入，按原spool尾部、同deadline、snapshot close及工作界验收。两项仅重试零payload、无Invocation的canonical Start WouldBlock；其它Start状态、非canonical回复、Clock/yield及descriptor close错误停止，已启动调用沿原清理路径。源码缺口不等于当前guest故障已命中，二项保持OPEN；MM全局预留、未来工作预约、维护净额度与满尾进度仍在2.3d整体另验。

### A3 工作关系与生命周期约束

当前Raw→Block使用普通Own Start，descriptor带已接收Reply的OwnGuard但没有delegation parent；其trace/origin/charge仍由原first-hop authority产生。OwnGuard在Start前证明exact Pending父调用、provider身份和deadline，不把子调用改为Delegated，也不在`CallContext.delegation.parent_call`留下父指针。sealed policy的4D reservation、Raw/Package本地累计工作界和Audit创建序窗口是三个不同账，不能用时序嵌套替代delegation或拿4D退款证明Audit空位。现有provider-held Reply经capability与live Reply/Invocation binding可认证exact call，裸caller CallId仅为隐含arena的slot/generation，不能独自作为工作关系权限。

现有回归源码允许parent先Reply、child继续完成。child没有持有parent引用；parent Terminal或Reply consumption可使parent回收换代，原delegated reservation退款也仅对exact-generation Pending parent执行。Audit Drain释放record槽，只有exact sealed Ack释放创建序位置。因此后续全局未来工作预约必须在已准入child仍存活时保留可信根及余额，未使用promise不能因parent Terminal或4D退款自动归还。该约束归既有2.3d；此处尚未选择新字段、wire或owner，也不把现有Own调用改成Delegated。

### A3 2.3f — 原 Native 栈证明与实际映射

2026-10-09 reviewer审计发现原`verify_native_call_depth`统一以`FORMAL_ROOT_STACK_BYTES=131072`构造LIMIT，而M1 producer16 RootImagePlan的Stack mapping由各root policy.stack_bytes生成：PM/Audit/Block/Rng/Entropy65536，MM/Package131072，Raw524288，Assembler262144。现有Native门未消费对应plan，因而原128 KiB门通过不能单独证明64 KiB映射安全。已测Audit21840与Assembler29744仍低于其实际mapping；没有运行期溢出或guest原因证据。

启动布局实际按`(sample_below(max_padding / 16) + 1) * 16`扣除随机padding，materializer保存最终`layout.initial_sp_offset`；RootImagePlan的`initial_sp_top_offset`是启动SP上界，不能当作最终SP。producer16两份workspace批准最大padding均为256，因此64/128 KiB root的最坏可用下界是65264/130800。kernel bootstrap plan的SP属于另一条启动路径。

在原Native资源证明路径消费同一批准实际RootImagePlan、ELF/image身份、Stack mapping与initial SP，用`min(131072, initial_sp_top_offset - max_stack_random_padding)`核逐根结果；不新增runtime owner/栈，不提高证明门或实际policy预算，不改变sort/BLAKE3边界与未知transfer/cycle拒绝。完整SYSTEM9/NORMAL4及实际缩短/错SP/错artifact负例必须绑定原函数/AWK和新工件；只有SOURCE/投影记录不足以关闭此项。F1的source/tool冻结期间只读登记，待原guest结束后独立实施及commit/push。

2026-10-09 2.3f有限验收完成：正式producer17在completed前强制接入canonical批准plan/image/完整ELF/Entry/Ready绑定和逐根SP下界；原20调用/17产物及13原Native门通过，Package126976/130800。实际六项Rust回归、六个交付helper坏输入及原AWK短界负例均按预期；新HS实际123552/131072。当前634源只变producer Python并增Rust helper，其余632继承d5；新Python verifier独立绑定，不追认新四crate host cohort或guest压力。保留实际68库102154173字节后仅清理自有native17 1598063718字节；见[证据](evidence/20261009-a3-native-stack-plan.md)。2.3g/F1/全局动态资源/M1继续OPEN。

### A3 2.3g — 原栈域 boundary 名称豁免

2026-10-09 reviewer指出`formal-call-depth.awk::is_boundary`无条件将所有`_end`后缀当作独立栈域。Root随后实际运行未修改的原AWK：ordinary `work_end`的128字节frame、missing SIZE、UNKNOWN indirect和self-cycle四例均被跳过，仅计entry8；去掉后缀的同frame对照按136拒绝（LIMIT16）。外部实际收据保存在`a3-call-depth-suffix-boundary-repro-v1/receipt.json`。这是通用证明缺口；目前实际SYSTEM9/kernel/HS没有此类defined FUNC命中，也没有运行时溢出证据。

此项独立处理边界识别与原termination/restore定义：只允许有明确stack-domain合同的边界，不用名称后缀代替合同，不提高任何预算。补实际原AWK反例、真实原图及Native/kernel/HS验收后独立封存提交；2.3f仍只处理批准映射/SP与原Native峰值的接线。

同一合同的namespace碰撞也已实际确认：声明`BOUNDARY formal_restore_leaf`后，不相关namespace的长度编码同leaf符号（128字节frame）仍被`name_matches`跳过，仅算entry8；普通不同leaf对照按136拒绝，声明exact符号对照保留原独立栈域行为。三例原AWK实跑RC0/1/0，外部收据`a3-call-depth-boundary-name-collision-repro-v1/receipt.json`与独立readback一致。该反例归现有2.3g；边界应绑定已核实际完整符号，root名称的唯一解析另保留原用途，不新增authority或泛化matcher。

2026-10-09 2.3g有限验收完成：boundary只按完整实际符号；graph按同ELF唯一FUNC地址恢复NOTYPE header身份，真实零栈failstop按原精确self-jump合同SIZE0计算，不恢复后缀豁免。既有七组fixture机制含九拒绝/三exact及原graph回归通过；实际13Native报告与2.3f逐字相同、kernel原51最大236720/507904与bootstrap64272/65536、HS123552/131072。restore在装入用户SP前调用Rust，故正式S强制该闭包LIMIT0；实际0，samegraph仅SIZE16拒绝。当前634 compiler源仍等producer17；Root v1 compressed failstop readback错误、v2续跑及v3仅kernel接线追加均保留，原13执行不重复替代历史。独立246固定输入三阶段有限读回通过，见[证据](evidence/20261009-a3-stack-boundaries.md)。动态压力/F1/普通Start/login/shell/app/deps/M1保持各自OPEN。

### A3 2.3e — 原 Native sort 证明的源码闭包债务

2.3c 新 producer-v11 的原 Package ELF/call-depth 门实际在 `formal-native-sort-bounds.py` 的 lib fingerprint 停止（RC1，尚未进入 depth 判定）；实际 ELF/source/输入前后稳定。七个原 repo fingerprint 只有 lib.rs 失配。此前提交 `f2b10e5a` 已将完整静态 composition checker 拆到共享 crate，并增加模块，原 guard 仍绑定旧 module list。失败收据必须保留，本片与2.3c业务实现分别提交。

先核 Package 入口与实际 ELF 自递归 sort 的完整调用闭包、全部新增模块 sort callsite/元素类型/数量界，再固定经审计的完整 module closure。原 Import/Export/Relocation 4096、version tuple 16384及 Rust ipnsort/pivot 指纹和递归公式保持；未知类型、未知递归、模块变化仍失败。先以已提交旧 producer-v10 Package 工件运行原门验证本片，再对2.3c新工件执行原门；不提高128 KiB预算，不修改Package current trust或数据验证，不宣称新composition排序已获得通用准入。Assembler与完整M1资源门另验。

2026-10-09 2.3e 实际有限验收：原 lib 与19模块完整闭包已核验，guard补13新增module指纹并保持原sort_bound函数字节不变。已提交producer-v10旧Package ELF的原VU/call-depth Gate2通过，`_start`127472/131072；新增module字节变化与未知sort类型负例实际拒绝。失败Gate1、旧/新guard与独立源码清单保留，见[证据](evidence/20261009-a3-native-sort-closure.md)。新producer-v11 Package门归2.3c另验，Assembler/完整M1仍开放。

### A3 2.3e.1 — Audit 既存排序的资源证明

2.3d.5的旧producer-v15和新producer-v16实际Audit原Native门均在`select_prefix`的`median3_rec`未知递归处RC1。该排序及Audit入口、record、checkpoint源码在v31/v33逐字一致，故单独处理预存证明债务。不得将诊断图手填递归界后的结果记成原门通过。

原函数在排序前拒绝超过`MAX_CLOSED_EVENTS`的slice；该界沿原checkpoint指向2048条spool。生产调用只传已初始化record，pending collector仅追加剩余tail。仅为这个656字节record、u64 sequence key及exact closure补充已审计递归界：原Rust ipnsort的limit为`2*ilog2(len|1)`，连同最终heapsort frame共23层；pivot从`len/8`逐次除8，最多3层，三个分支顺序执行。固定Audit persistence/system_boot完整模块、shared/system-services lib、两crate及workspace Cargo、record/checkpoint/生产入口和原Rust排序指纹，包含imports及模块/cfg名字绑定，变化需重新审计，未知类型/算法仍拒绝。原Package `sort_bound`函数字节、指纹及BLAKE3/栈界保持。

先在未改动的旧Audit ELF上实际运行原门，再核新工件，保存两次原失败与新证明收据；本片只修资源证明，不修改运行期排序或混入2.3d.5的窗口实现。

实际旧/新工件原Native门均RC0，`_start`为24544/21840（限131072），两次原RC1完整保留。旧/新两套完整namespace各10项Python guard测试通过，含真实alias/module/cfg/Cargo与源码漂移拒绝；见[证据](evidence/20261009-a3-audit-sort-proof.md)。

### A4 — 启动与关机checkpoint consumer

| 项目 | 合同 |
|---|---|
| 前置 | A2/A3；SYSTEM阶段可先行，normal阶段依赖B4 |
| 交付与提交点 | 定义异步checkpoint触发与状态观察：先接受/终结触发Invocation再推进启动cut，后续观察在cut后。Terminal核两侧startup cut与sink，关机固定已终结的业务cut；维护后缀不无限追写。 |
| 拒绝/失败/恢复 | 旧代/旧cut不能开交互门；Pending业务未终结不能伪seal；sink失效关闭依赖准入，原业务结果不撤销；不能同步等自己的Terminal。 |
| 必须验收 | T3无用户启动门及真实登录前查询；T4缺一侧checkpoint拒绝、长期调用不误判；与I2联验raw Close前业务cut完成。 |
| 交接给 | D4、I2、J1 |

### A5 — D90 TerminationFact 无权限投影与持久交接

| 项目 | 合同 |
|---|---|
| 前置 | D90 既有 BootGenerationLedger/`TerminationFact` 合同；A2 提供的 Raw operation transport、授权路径及其原始未知效果恢复合同。A5 是独立开放工作项；不得把 A5 的事实投影混入 A2 的 `InvocationTerminal` record。 |
| 交付与提交点 | 定义一个有版本、字段 allowlist 的无权限 `TerminationFact` 投影，并接入生产 `crates/system-services/src/bin/audit.rs` consumer。Audit 在事实经 D90 提交后异步读取并持久提交该投影；A5 单独定义投影的持久表示、提交边界和恢复语义，可复用 A2 交付的原始 Raw operation 路径，但持久证据必须能在恢复时识别为精确 TerminationFact 投影，不能把 A2 的 Head/ack 本身视作其证明。投影不得复制内部 attachment、`RawHandle`、capability/grant 或权限凭据；也不得把单个 fact 解释为 cleanup completion。RAM ledger 的存在/Drain 不代表 durable。 |
| 拒绝/失败/恢复 | D90 不调用或等待 Audit、用户态 copyout、分配、IPC、磁盘或持久确认。Audit 不可用/Raw 结果未知时，D90 仍按既有路径完成；Audit 不得凭 RAM 观察声称已持久、清除事实或跳过原 Raw 未知效果恢复规则。未确认的投影保持未提交状态；只在已定义的原始持久边界后报告 durable。 |
| 必须验收 | 真实 D90→ledger→Audit service 路径（不得只验 harness）；在 Audit 不可用时验证 D90 完成不等待上述用户态/持久操作；Audit 恢复后读取 exact ledger fact，验证投影不含权限附件且不冒充 cleanup completion；真实 Raw 持久写入和完整回读；新 Raw mount/新 Audit 实例只从有效 durable Head 恢复已提交投影，孤立对象不得算恢复成功。至少覆盖 durable 前后重启边界，并证明 RAM ledger 本身未被当作落盘证据。A2/A4 与 A5 分别验收，A2/A4 证据不能代签 A5。 |
| 交接给 | A4 首次用户激活/启动 checkpoint gate；后续关机与持久审计闭合。 |


## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。

### A3 2.3d.8 — shared MM Start有限策略验收

原四次attempt只为未建Invocation的canonical Start WouldBlock增加前三次Yield，provider Pending共用四次界，request/profile/一次计算的绝对deadline与owner验证保持。host39完整services327/0/0、634源和actual producer20的Native13/kernel51/bootstrap/restore-prefix/HS原门通过；独立host1290与Native537固定输入三读准入。实际Audit/Assembler caller来源和失败清理逐项核过，成功Start后不重放业务操作。封存633个未变source以确切F1 members复用、唯一boot_invocation.rs变化和本次工件；owned Native20 target清理1598109521字节。该有限策略不证明Audit能自行释放capsule，2.3d.9和全局预约/压力保持开放；[证据](evidence/20261009-a3-shared-mm-start.md)。

### A3 2.3d.9 — 无父 Invocation 的实现检查点，Native恢复仍OPEN

Audit request-local拒绝标记仅允许原MM/Raw canonical Start WouldBlock在descriptor Close成功后、原unused spool尾部Drain并Yield；复用原四次attempt及同absolute end，满尾/其它错误/未知效果停止，部分成功Drain在后续错误时仍累计。host41 services331/0/0、重新核完整source closure后的producer22原Native13/kernel51/bootstrap/restore-prefix/HS门通过；严格首次SYSTEM9的21事件及完整12成员父盘通过。当前fresh诊断v1超时OPEN，真实first22父盘诊断v2在Package Ready前失败，均没有目标Audit恢复样本；2.3d.9保持OPEN。先独立保存实现/原失败历史与证据，再沿原Package内存owner处理实际阻断点，不混入本片或签作strict current22 restart/持续压力/M1；见[证据](evidence/20261009-a3-audit-start-drain.md)。

### A3 2.3d.10 — Heap业务预算与已确定终局收束

producer22实际v2的Package Ready前摘要只绑定Heap/exhaustion5/step3/phase6：原第64poll的Take接受matching canonical reply，推进Close；Failed(Pending)同落点，不能推出definitive结果或Close成功。现有helper立即因业务poll界停止，已取确定reply也缺少随后Close的机会。这一终局边界作为原A3 MM/heap有限成本前置独立处理，Ready后query的可失败内存仍归package-query-memory-lifecycle。

按权威[memory-service正文](../../../docs/architecture/system-services/memory-service.md#native-heap-helper-的终局收束上限2026-10-09d122-补充)及[D122补充](../../../docs/decisions/D122-native-runtime-heap.md#2026-10-09-补充有限-helper-的确定终局-close)，保持64次普通单syscall poll，只允许一次额外原终局Close，总上限65syscall。只由原AnonymousMemory自身的owned pending状态核准：当前Close、原有效Invocation、descriptor已闭、cached definitive reply且无poison。不得使用diagnostic 3/6作为生产授权；Pending/unknown/未Take完/poison无此收束资格。唯一Close成功后通过原NativeHeap::poll_with的Completed完成exact backing finish/abort，失败保留原request/句柄/quarantine，不刷新end或重放。finish_pending仍核entry expected request。allocation在末端仅从原committed storage纯分配；不得调用可prepare/begin新Commit的slow path，即使Reserve已完成而payload尚未committed也保持预算失败。原MM身份、映射、quota及bootstrap machine授权不变。

验收按真实TrapCall/descriptor/result解码覆盖第64Take/第65唯一Close、Pending无额外call、Close失败无rollback、Capacity definitive终局的原abort、Reserve完成后不新Commit和committed storage纯分配；实际producer与原Native/栈门单独绑定。此有限修复不宣布旧v2因果已消除、实际Heap恢复、query容量拒绝后继续服务、d9恢复或持续压力通过。

d10有限验收已完成：host42 runtime41/services336、producer23原Native13/kernel51/bootstrap/restore-prefix/HS门及独立源码/产物读回通过，628确切源成员复用、六Rust源码变化；原Package峰126976/130800，独占target清理1598517659字节。仅关闭d10实现/资源门，当前23严格first/restart、真实Heap65Close恢复和d9仍OPEN；见[证据](evidence/20261009-a3-heap-terminal-close.md)。

### A3 2.3h — 当前allocator profile的文档版本

review agent在1.1/d10只读核对中发现：当前mem::PAGE为32KiB，memory-service的当前profile段也给出8个VS页、2MiB含64个AllocationPage；同文另有16×4KiB与32个AllocationPage旧叙述，D122和架构索引仍保留64KiB历史profile而缺明确取代关系。本项只追溯既有实现/验收来源并统一文档算术与版本链，不新增profile或ABI，不改allocator/mapping/退款实现。它不阻塞d10，也不以文档差异推断运行期缺陷。现已按既有58421b94/B1来源补充D122取代链，统一memory-service/架构索引/decision index及MEM-HEAP-1 H2/H4当前算术；独立13项与Root当前634同源读回通过，仅关闭文档项，见[证据](evidence/20261009-a3-allocator-profile.md)。
