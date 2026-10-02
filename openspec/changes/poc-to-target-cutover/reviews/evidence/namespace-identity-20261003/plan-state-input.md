## 2. 任务状态和证据等级

任务状态只使用五种值：

| 状态 | 含义 |
|---|---|
| `TODO` | 尚未开始，或只有旧 POC 证据 |
| `ACTIVE` | 属于当前唯一 ActiveBatch、正在共同形成同一个不可拆 runtime 边界；不允许出现未列入该 batch 的第二条活跃主线 |
| `IMPLEMENTED` | 代码路径已经实现，但还没有完成该任务要求的全部运行/故障证据 |
| `VERIFIED` | 所有验收门通过，旧路径已删除，文档和状态表已回填 |
| `BLOCKED` | 架构输入或外部条件确实缺失；必须写明证据，不能用来代替困难实现 |

当前唯一 `ActiveBatch = C5-FIRST-USER-ACTIVATION`，当前窗口只进行 C5 设计门；C3、C4 phase exit 已达。C4 审计修复与补验收已闭合，最终 clean-checkout 官方 gate RC=0，最终 signed input 的新盘、同盘重启与两个真实 consumer 均 RC=0。原 mount 的五份精确快照确认 anchor 19→20→22→22→23、preparation Head/396B 内容与重启 Object/Ref roots 幂等，Identity verified empty recovery。Package/Identity/Credential/assembler 逐根死亡、PM loss、Block Read/Flush 回复前退出、持久页损坏均完成十一根原 D90/D130 与 Audit issued/drained/retained 对账；实际 raw committed-capacity exhaustion 由原 ObjectPut/COW 模型直接验证。范围与最终输入见 [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)，完整成功及失败日志已在 Git 归档。

C4 exit 不代表长期 task `VERIFIED`、C5、C7 或 M1 完成。旧 POC 整体删除仍在 C7/M1。当前 C5 apply 未开：D131 尚未落定持久 Audit/self-accounting 递归交付及额度确认协议；[具体候选](../c5-durable-audit-delivery/design.md)待用户裁决，不能用草案授予启动业务权限。只暂停依赖该决策的切片。下一步依次固定权威 ADR/接口/真实预算，再接 trusted enrollment/login、exact admission、普通 Native 装配、env/namespace、terminal/shell 与 `/app`/`/deps`。D130 首个普通长作用域 ReadBorrowed consumer 的 live owner 核验仍是前置门。

当前实现事实：Package Entry 的 MMNativeHeap scratch 在 Ready 前核全历史成功闭包与当前 catalog/current trust；assembler preparation 的 heap 在 Ready 前 dealloc/decommit/release。正常消费者与 all-Ready 后 assembler 退出均有直接 Native 证据；该事实不授予用户激活。

**当前独立审计（2026-10-03，Native host 路径）**：按 task 4.2、symbol/load recipe、source-bound LoadPlan 与 `/app`/`/deps` 静态描述逐项核对，确认版本 header/aux 边界表述冲突、Native 接口仍写 ABI 7/旧 host 状态、当前 C4 kernel 栈预算仍误写 C3 数字三个文档修正项目，已分别 [版本链立项](../native-version-chain-contract/proposal.md)、[接口状态立项](../native-interface-state-reconciliation/proposal.md)与 [预算事实立项](../kernel-stack-fact-reconciliation/proposal.md)。现有动态符号 8 项测试 RC=0，16 份真实 ELF 的 note 字节提取均为 ABI 10/Startup 2；正常正式 ELF anchors 为 stack 512KiB/live-token 496KiB/non-IPC 16KiB，独占 Cargo 缓存已清理。完整 [逐项报告与 Git 保全证据](reviews/20261003-native-load-path.md)不代签普通启动。本轮不改实现或 normative 正文，提案修正任务未实施，C5 唯一设计门与 apply 状态不变。

**当前独立审计（2026-10-03，Buffer custody 与 D130）**：按原 IPC/Buffer/lifecycle 与 tasks 5.2/5.8 的 bulk/D90 条款逐项核对，未确认新的实现修正。隔离复现确认 CustodyLatent 在首次 pager 激活前后两种安装顺序都可 capture/deliver fault；这只证明 fault admission，MM anonymous selector/正式安装桥/resident custody gate 仍独立校验，不能推导非法 PTE。复现及六个既有定向 host tests 最终通过；三个 D130 首次因未设置正式 host 栈配置而 RC=101，保留失败并按既有 `RUST_MIN_STACK=67108864` 复跑通过，不混同 guest 栈预算。完整[逐项报告及 Git 证据](reviews/20261003-buffer-custody-d130.md)保留命令、原日志、源码身份与隔离补丁；专属 Cargo 缓存已清理。主实现/权威正文未改，不新增修复提案或 apply 窗口，ordinary 共享 consumer 与 C5 用户激活门保持。

**当前独立审计（2026-10-03，WaitCore / Invocation / D90）**：逐项核对登记/二次 poll、deadline/cancel 单赢家、future-readiness、exact freeze 与 Invocation observation。确认 ordinary direct/batch 发布可从 MAX-1 进入 Terminal 保留序号 MAX，以及 ordinary exact ACK 可把合法 Terminal 的 level 清零，已立[机制修复项](../wait-terminal-snapshot-integrity/proposal.md)；WAIT-1 的过期现在时及恢复 repoll 与 exact winning-result 契约冲突另立[文档同步项](../wait-contract-evidence-reconciliation/proposal.md)。隔离 wait 模块 57 项 RC=0：55 个既有基线与两个断言错误现状的观察测试，不代表缺陷已修复；普通 MAX fixture 内部 seed 与 kernel-internal ACK 不证明公开用户可达。完整[逐项报告及原始证据](reviews/20261003-wait-core.md)保全命令、源码身份和测试补丁；独占 Cargo 缓存已清理。本轮未改主线 Rust/权威正文，两项 PROPOSED，不重开 C4 出口、不推进 C5 apply。

**当前独立审计（2026-10-03，Capability / IPC 授权链）**：按 AUTH-1 与原 IPC/lifecycle tasks 核对 ceiling 收窄、ClockEpoch、撤销重验、sealed caller、Move/Delegate/Borrow、slot generation 和 typed release，未确认新的实现缺陷。grant 截止 tick 可用与 operation 到期不同，不改比较符。49 个既有 host tests 与一个隔离 Borrow Duplicate 补验通过，首次因 no_std 夹具诊断行编译失败的 RC=101 原日志保留；补验只证明真实 HandleTable/helper 加 FakeObjects 范围，不代签 guest/完整 D70。IPC 无日期的旧切片陈述仍把 production 输入、Native VU 与 D90 写成缺失，另立[当前证据同步项](../capability-current-evidence-reconciliation/proposal.md)。完整[逐项报告及 Git 证据](reviews/20261003-capability-authority.md)保全两版补丁、命令和源码身份；专属 Cargo 缓存已清理。主线实现/权威正文不变，新项 PROPOSED；用户/DataGrant、AUTH-1 完整门和 C5 apply 状态不变。

**当前独立审计（2026-10-03，Native uaccess / copyout）**：按current identity/SATP、checked range、两页MappingRecord/resident/U权限、security class、fault marker/CSR及Receive/TakeResult/FaultReceive/AuditDrain分别核对，未确认新的实现缺陷。八条命令14项既有host tests通过，其中一项仅源码字符串断言，不能代签真实RISC-V访存fault/CSR恢复；caught invariant panic原日志保留。IPC的未限定480B permit总上限与AuditDrain专用656B、完整copy helper过期production不可达注释另立[限定同步项](../native-uaccess-contract-reconciliation/proposal.md)，不改generic gate或事务顺序。[逐项报告与Git证据](reviews/20261003-native-uaccess.md)保全命令/原日志/输入SHA；独占Cargo缓存已清理。本轮无主线实现/规范正文改动，新项PROPOSED，不重开C4、不推进C5 apply或普通用户启动。

**当前独立审计（2026-10-03，VM mapping / root / ASID）**：按 MM-1、tasks 2.3/2.4 和 D130 的 VM 机械部分核对 14 项条款，确认同根重复本地 table 使 detach 在清 PTE 后、shootdown 前 panic，以及跨 root 本地 table 共享使 detach/free 改动或释放 active peer 的 table。已立[限定拓扑预检项](../vm-local-table-topology-integrity/proposal.md)，状态 PROPOSED，修复未实施。60 项既有 host tests 与三项隔离当前行为观察通过；夹具直接改写 kernel-private non-leaf PTE，未证明普通用户或完整生产 D130 可达，RFENCE counter 不代表真实 ACK。[逐项报告及 Git 证据](reviews/20261003-vm-mapping.md)保全原日志、输入 SHA、两版纯 test patch；独占 Cargo target 已清理、review worktree 已归档，原 C4 fixture 保持。本轮不改主线 Rust/权威正文/预算，不代签 MM-1 全量或推进 C5 apply。

**当前独立审计（2026-10-03，FaultDispatch / PAGER-1）**：逐项核对18项key、capture/delivery、MAC/route/view epoch、匿名安装、终态freeze、pager death与D130条款，未确认新的实现缺陷。47项既有host tests最终通过；首轮两个BootKey filter模块名不匹配、一个边界属性行漏选均精确补跑，原清单/命令/日志及caught invariant panic保全。Memory Service仍称fault wire未开通/ABI7、模块顶部仍称不接production trap的过期状态，另立[限定证据同步项](../fault-current-evidence-reconciliation/proposal.md)，状态PROPOSED，未实施。完整[逐项报告及Git证据](reviews/20261003-fault-dispatch.md)区分状态机/真实host VM/publication、静态正式消费者与本轮未运行的RISC-V trap/copy/fence；独占Cargo target已清理。主线Rust/权威正文与预算保持，不代签PAGER-1全量，不重开C4或推进C5 apply/普通登录与`/app`/`/deps`启动。

**当前独立审计（2026-10-03，MM-2 / 匿名内存 operation journal）**：逐项核对18项三层准入、exact key/highwater、Unknown/absence、metadata/backing、Decommit关闭及mapped退款、空Virtual Release、ACK与D90条款，未确认新的实现缺陷。kernel41、MM45、HS43、共享codec13项既有host tests通过，共142项；HS harness直接引用当前journal/FrameLedger、使用测试data-plane，未执行实际aperture/G-stage/all-hart。Memory Service当前结语仍称匿名grants与十一根guard关闭，另立[限定状态同步项](../anonymous-current-evidence-reconciliation/proposal.md)，PROPOSED、未实施；Package/assembler受限C4接线不代签普通用户或完整H4。[逐项报告及Git证据](reviews/20261003-anonymous-operation.md)保全四命令、原日志/两版汇总、输入与任务片段SHA；两次专属Cargo target清理已确认。主线实现/权威正文/预算不变，不重开C4，不推进C5 apply/登录、shell及`/app`/`/deps`。

**当前独立审计（2026-10-03，MEM-HEAP-1 / Native heap frontend）**：逐项核对18项allocator/backing边界、exact selector、全范围empty预检、未知quarantine、same-ID replay、owned handle收尾、Release、有限driver与非递归OOM条款，未确认新的实现缺陷。mem39、runtime-native19、SYSTEM bootstrap11项既有host tests通过，共69；实际Package全局allocator与assembler Ready前exact Decommit/Release静态复核，原C4出口独立保留。README旧消费者及host大小另立[限定同步项](../native-heap-consumer-evidence-reconciliation/proposal.md)，M1/umbrella旧六根/十根当前phase投影另立[独立状态项](../phase-current-evidence-reconciliation/proposal.md)，均PROPOSED未实施。[逐项报告与Git证据](reviews/20261003-native-heap.md)保全三命令、原日志、物理测试集合、输入与MEM-HEAP-1任务片段SHA；专属target清理前495504KiB，已确认删除。本轮无主线实现/权威正文/预算或QEMU/RV64改动，不代签完整H3–H6、普通用户、C5或登录/shell/`/app`/`/deps`闭包。

**当前独立审计（2026-10-03，LIFE-1 / 普通启动事务）**：逐项核对20项Prepare/Stage/Commit/Close、exact coordinator、escrow/rollback、seal/PTE及production publication条款，确认初始Stack selector未核kind与pager/population，[栈绑定修正项](../start-stack-binding-integrity/proposal.md)PROPOSED；两项隔离host观察分别接受原Anonymous/FullyMapped/无guard的TLS record和ServicePager FullyMapped Stack，不能直接作正确性回归合入。原2026-08-31请求deadline等号债务仍未修，既有formal route在deadline=now成功三步，[独立机械项](../request-deadline-boundary-integrity/proposal.md)不改变grant ceiling。[MappingSet v7/v6副本冲突](../layout-digest-contract-reconciliation/proposal.md)与[Startup ABI/current production证据](../startup-current-evidence-reconciliation/proposal.md)另立文档项，均未实施。48项唯一既有host tests、两项错误现状观察通过，共30命令；[逐项报告及Git证据](reviews/20261003-start-transaction.md)保全原日志、输入/LIFE-1片段SHA和102行纯test补丁。专属targets清理前754112/755160KiB，已删除，review worktree已归档；主线Rust/权威正文/预算不变，无新QEMU/RV64/普通User验收，不重开C4或推进C5 apply/登录、shell及`/app`/`/deps`。

**范围闸门（2026-09-09，临时§137）**：允许分别构建并验证四新root工件；只有四domain/staging、
catalog/profile、初始授权、内核准入/回收和实际资源预算共同闭合后，才运行exact十一根test generation。
所有新格式共用host/VU的单一wire source，不在kernel引入包解析、依赖求解或业务authority。
ordinary共享只读D130借用在首个真实consumer前闭合；若只需原有界IPC Buffer，不提前造sealed cache。
空库无用户；C5真实admission后才完成用户Assembly/Action与启动，不能使用占位UserId。
C4 Audit沿D131保持有界收集及终止预留，C5持久checkpoint/self-accounting仍是首次用户激活硬门。
C3历史证据冻结，新generation按原签名/formal/raw门完整对账，不保留运行期兼容模式。
Thread/idle 256KiB、runtime 240KiB+entry 16KiB、bootstrap 64KiB、HS 128KiB保持；容量按实际需求增加。

> 以下带日期的 §279 以后条目与 §2.1 历史条目均为历史 checkpoint，保留其当时输入和结论；不作为本次当前状态、下一步或 C4 出口的权威。

**历史 checkpoint（临时§279，2026-09-15）**：§273 的 Package StartCommit 死门已按用户裁决处理。本切片把
`SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` 从 30s 放宽到 120s（`120 * BOOT_MONOTONIC_TICKS_PER_SECOND`
= 1_200_000_000 ticks@10MHz），并把 `MACHINE_POLICY_EPOCH` 6→7；十一根 checked profile source 经
官方 `build-c3-profile-source` 重新生成后按字节安装，签名 raw 与 stage-only QEMU 同步到新策略。
C4 首次 runtime 仍必须走 `last_transaction_offset != 0` 的完整 verify/commit（RecoverOpen 是
本切必需项），不能退回 C3 空盘 formatter。窗口仍只在共同 seal 取样一次，StartCommit 不刷新；
没有新增超时机制，也没有 per-root 刷新。120s 是 §273 建议的 4× 步进；若十一根 Ready 仍死在
该 ceiling，180s 是已授权的后续 fallback，本切不预先放宽。Package 7 页 heap 未改尺寸（峰值
2015/2048，+2 mapping 页仍低于 2048），只把该事实记入文档。5.7 仍不勾选：stage-only QEMU 通过
不等于十一根 Ready；boot-auth 与 ELF/native_profile current-trust 继续推迟。5.6–5.8 保持开放。

**历史实现增量（临时§216–218，2026-09-12）**：Startup ABI v2 的 Native requirement、
真实 ordinary/closure corpus 与 Entry 拒绝门已同步；assembler 消费本代 Package receipt，
逐节点核 exact revision 后持久化，返回栈帧在 Ready 前释放。§218 继续绑定恢复时的 exact
Head 到复用/ObjectPut/CAS，并修复未知写效果后仍 Abort 的问题。149 项服务测试、3 项
原 raw 持久测试（36 个中断观察）与更新后的真实 RV64 ELF/producer 通过。
§215 的 11 根/12 StartAfter 独立 profile 保留，live exact-seven 与 `manifest()` 仍为 7 根 v4。
Package 完整内容/current trust（5.3）、独立 trust preimage 和实际资源/完整调用深度（5.6）、
四 domain/staging 的真实运行及 D90 故障恢复（5.8）继续；这些门闭合前不签十一根 generation。

§219 按 5.3 的真实 `no_std + alloc` 消费依赖推进原 D122/MEM-HEAP-1 H1：修复 caller-arena
原型的 range-first 释放、页游标回绕与跨 64KiB unified span 记账，补齐 metadata/list 对抗
和 requested/allocated/延迟/碎片基线。27 项 mem 测试、47 项现有消费者测试及 RV64 no_std
检查通过。§220 已在同一 crate 替换为 H2 class-exclusive page/三list/out-of-band core，
并适配两个原消费者；26项mem、50项消费者测试及RV64 core构建通过。此依赖属于本窗口
NATIVE-1，下一步接 H3/H4 的 MM 慢路径与回收；caller arena不接替Package正式heap，
多Thread并发/owner退出与完整hardening继续H5/H6。

§221 核对H3前置链：Native MM当前只处理device layout与已声明bulk/DMA window，
匿名commitment尚未进入MemoryControl/production runtime。已有MM-2/PAGER-2核心已从
冻结的sos-services原子迁入scriptos-system-services，kernel host闭环同步迁移，无兼容
重导出。物化commit/abort验证失败现在交还原线性token，保留重试/回滚能力；14项MM
核心与三crate共1124项host回归通过。该迁移不提供runtime backing receipt或MM请求
入口；H3/H4、Package正式heap与完整验证仍未闭合。

§222 继续核对匿名预留将复用的kernel view路径，修复MappingRecord到KernelMappingView
丢失永久guard的问题：两侧guard进入机械投影、exact record比较与view/set v2内部摘要，
Active/Reserved view按完整占用范围排斥，guard仍不派发fault。旧实现两项定向回归失败，
修复后kernel944项通过；真实ScriptOS target的formal kernel ELF与其汇编边界检查通过。
同一ELF的45个runtime roots及bootstrap调用图门通过，runtime最深231376、bootstrap
60816 bytes，原栈预算不变。整代资源/QEMU证明尚未完成，不沿用冻结C3运行证据代签
当前ELF；H3实际接线继续。

§223 闭合上述kernel动态预留的跨层准入：ordinary view、device与bulk投影共同检查
sealed LayoutWindow、initial mapping/guard、未ack的runtime reservation和全范围PTE空洞，
并读取同一Published fault view集合。实际MemoryControl device入口已传入生产fault owner，
bulk保留原latent-view preflight及原子发布。948项kernel测试、真实formal ELF与汇编/调用图门
通过，runtime231376、bootstrap60816 bytes不变。真实匿名MM Endpoint、commitment/backing
和H4释放事务仍未完成；本轮没有新增authority或heap handle。

§224 给同一HiveBase FrameLedger补齐workspace物理租约机制：复用资源workspace身份，
exact完整extent与单调epoch，release/quarantine失败交还原lease，和boot/legacy占用互斥。
18项原模块host测试通过；FrameRecord仍56 bytes，账本仅增加8 bytes。实际HS ELF发现并
修复初始化临时栈重叠，原`frames::init`固定函数边界后最深123024 bytes，128KiB及汇编
门、8项证明器回归通过。该内部lease未接运行期gateway，不等同于Preserve receipt；
MM请求、资源journal、quota、G-stage/ResidentPage与H4闭合仍待继续。

§225 将现有4MiB boot resident arena接到该workspace lease：身份来自核验后的machine
profile，原reservation保存物理owner，aperture发布前及SourceLive/SourceClosed均重验
workspace一致。boot journal epoch与物理lease epoch分离；释放/隔离失败保留原lease，
完整branch撤销和fence后才能最终scrub/release。27项限定host源模块测试通过，其中
真实4MiB CPU内存及原FrameLedger覆盖非fixture reservation生命周期。独立实际HS ELF
最深122880 bytes，原128KiB/汇编门及8项证明器回归通过。运行期匿名授权、quota/
Preserve commitment与H3/H4仍未完成，不把既有arena的接线当运行期获取入口。

§226（2026-09-13）复核H3额度来源：ordinary `ResourceLimits`及父子ceiling语义已批准，
但SYSTEM root的运行期拨款事实、MM子额度与HiveBase workspace/可靠容量账的联合提交
此前尚未落定。[运行期准入方案](runtime-memory-admission-design.md)现已于2026-09-13
获用户确认，按machine policy/import → HiveBase真实journal → MM/kernel请求 → Native consumer推进。
独立修复resident word读取的上界加法溢出：原实现回归panic，修复后27项限定host测试
及实际HS ELF门通过，最深122880 bytes，8项证明器回归通过。H3/H4和tasks 5.3仍开放。

§227（2026-09-13）用户已批准运行期记账分工。C4的原BootServiceSet现可显式携带
workspace/root页额度及四类reserve，v7摘要完整绑定，C4入口拒绝缺组件或非十一根roster。
旧HS/kernel consumer在真实import/owner尚未接通前明确拒绝新组件。shared320、packaging111
（7项需独立服务ELF的既有测试ignored）、kernel948及HS policy1项通过；实际HS/VS ELF和
汇编/调用图门通过（HS122896、runtime231376、bootstrap60832 bytes），栈预算不变。
真实machine定量输入/import、workspace容量/额度journal、MM匿名请求和Native consumer仍
继续H3，未新增待确认设计问题，不以构建policy或拒绝门勾选5.3/H3/H4。

### 2.1 当前执行快照（2026-10-02，C4 审计修复与补验收）

> 下列带日期的条目是历史 checkpoint，保留当时输入与判断；其“当前/下一步/仍未勾”等文字不覆盖本节开头的 2026-10-02 当前事实。最终缩放交叉引用按任务账本校正：§410 是 ×10；最终 ×100000 的授权事实见 §422/§438，不据此更改已授权常量。

**历史 checkpoint（2026-09-30，临时§397）**：第 5 次之后下一条是 Ready 6，不是写成 14 的指令。自由运行的原因仍未读到。**5.1–5.9 保持未勾。**

**2026-10-02 5.7 证据运行 A/B（临时§437）**：CryptoReady 事件位定案（boot_install_fault_reply_key；production() 返回 Unseeded 故 Ready≠CryptoReady）；Run A 新盘单启动 ELEVEN＋CRYPTOREADY 双达；Run B 同盘重启双双复现；盘 sha golden→83fd7ca1→97b598fb＝持久化闭环。清单 ✓×7＋△×2（可选加强）。5.7 未勾，两项 △ 不阻塞。**5.1–5.9 保持未勾。**

**2026-10-02 里程碑：ELEVEN_READY（临时§435/§436）**：§434 误读纠正（op8=ABORT；无 Begin 重试）；根因＝§433 半修复（provider 侧 required_buffer_rights 漏改 RW）；一行修复（raw `ed9de68d` kernel `aeafa8da`）。census 96s 十一根全 Ready 首达（§394 立项以来首次）。七项真 bug 修复链：§407/§415+§426/§430/§432/§433+§435。下一阶段＝5.7 验收清单（CryptoReady、RecoverOpen×3、catalog 消费、空库断言、身份记录）＋修复链 openspec 化。**5.1–5.9 保持未勾。**

**2026-10-02 缩放不变墙定案＝launch 超时（临时§423）**：×100000 仍 84s 死（四档不变）⇒ 绑定者＝未缩放 `SYSTEM_ROOT_LAUNCH_TIMEOUT=1200s`；boot 钟≈14×mtime（mtime 直读 82.3s 实证；§420 时钟表述修正）。launch ×10（12000s≈14min 墙钟），其余维持 ×100000。**5.1–5.9 保持未勾。**

**2026-10-02 机制定案：journal 重试寿命＝窗口（临时§422）**：MM 阻塞等待无忙轮询；mtime 实测 icount 600s 墙钟＝777 guest-s。失败链＝journal 项携带原始 envelope deadline（逐字段相等重试）×10000 窗 1000s 被驻留吃穿。修正 §420 H2 否证（snapshot 不查 now）。缩放按总 boot 时长定尺寸 → ×100000（10000 guest-s，有依据）。**5.1–5.9 保持未勾。**

**2026-10-02 icount 实测：MM 同点死（临时§421）**：旧链不可复现；当前链 icount 25min 仍 MM unimp（illegal 14=13 良性+1 MM）。两时钟口径同构 ⇒ 瓶颈=每请求指令量（~1e8/请求）非逻辑缺陷；主嫌疑 MM serve 忙轮询。下一片：读 wait 模式判别，重估 5.7 验收策略。**5.1–5.9 保持未勾。**

**2026-10-02 §419 判别完成，环境定案转 icount（临时§420）**：H1/H2 双否（snapshot 同 deadline 过、transact 拒）；唯一时间臂 ⇒ guest 时钟 ~10.8× 墙钟；MM 每条 ~8.3s guest（D415 逐页物化）队列积压吃穿窗口。结论：wall-clock TCG 不可作 5.7 环境，转 icount census（`d70a15fe` 原窗口）。**5.1–5.9 保持未勾。**

**2026-10-01 ×10000 实测：机制未闭合（临时§419）**：仍 MM DeadlineExceeded；死亡时间 86–751s 方差大（边缘阈值）；失败请求窗口疑似 ~2.5G（未缩放源）。两假设：H1 运行时铸造 grant 上限 / H2 serve/journal 重放陈旧 deadline。下一片：断 MM ecall 读真 deadline 序列一次定案。盲目放大已停止。**5.1–5.9 保持未勾。**

**2026-10-01 ×1000 实测＋机制改判（临时§418）**：死亡 84s→490s 随缩放推移；定案＝MM 串行排队时延>调用方窗口（现场 deadline=Entropy t≈57.8s+250s 窗，处理时已过 182s），非物化/预算/grant 缺陷。修订 ×10000；备选转 icount。**5.1–5.9 保持未勾。**

**2026-10-01 ×100 仍不足，修订 ×1000（临时§417）**：x100 同一 MM DeadlineExceeded（Credential digest 为拆代下游）。统一缩放因子再乘 10。**5.1–5.9 保持未勾。**

**2026-10-01 §415 验证＋缩放修订 ×100（临时§416）**：修复生效——Ready 稳定 8（Package 墙消失）；新墙 MM Frozen：匿名 Preserve 链 16 次/Commit 逐页 Materialize 在 ×10（1s）TCG 下 DeadlineExceeded→按设计 unimp。授权内修订仿真缩放 ×100。**5.1–5.9 保持未勾。**

**2026-10-01 §415 修复交接：Preserve-Commit 终态后逐页物化**：网关已有每页 `materialize_anonymous_page`（故障路径同款三步）；落点＝production_runtime dispatch 层，Success 前逐页物化（≤16 页/次），中间态不得假成功。验证＝×10 census Package 越过首次分配。**5.1–5.9 保持未勾。**

**2026-10-01 根因定案：HS 要求 Materialize，内核 Commit 未发起（临时§414）**：固件契约原文「Prepare/Commit 不发布映射；Materialize 才建」——内核 commit 终态直接回 Success 未物化 PTE；NativeHeap 写 payload 即炸，非 pager 根无声死。修复所有者＝内核 Commit 终态路径（回 Success 前物化）。**5.1–5.9 保持未勾。**

**2026-10-01 判别完成＋修正：payload 仅前 0x2000 被映射（临时§413 修正）**：故障写＝`write_link` 合法空闲链（写 payload 是设计）；真缺陷＝commit 后仅 2×4KiB 落地（+0x2000 前链写全成功，首个 ≥0x2000 即炸，旧镜像同址）。内核 Commit 臂只置 CommitPending，PTE 走 HS exchange。下一片：沿 workspace exchange 找 PTE 发布点。**5.1–5.9 保持未勾。**

**2026-10-01 首因命名：Package 堆匿名页存储故障被 pager 拒收（临时§412）**：×10 镜像七入口排除后命中 `formal_handle_ordinary_terminal_fatal(0xefb12)`＝unimp 无声路径；code=15 存储页故障，stval=堆+0x2e80 未提交匿名页，sepc=拷贝循环 `sd`。链：pager 预检 Err→terminal_fatal→无声 D90→世代 Unhealthy→PM PermitDead 退出。§C4 堆准入未证的实锤。下一片：判别 Err 臂并修。**5.1–5.9 保持未勾。**

**2026-10-01 ×10 落地：ready 8–9 稳定（临时§411）**：raw `1e439692`、语义门过；12 轮全到 ready=8（一次 9）后 PM ProviderDead 终止。五条失败生产者断点全零命中；wait-source 池假设已源码否证（每根一代一枚固定源）；TERM_UNSTARTED 17 命中=良性规划。新锚点：`FreshUnhealthy` disposition（TERMINAL 文档含「世代 Unhealthy」）→ 下探 `commit_ordinary_boot_root_d90`。**5.1–5.9 保持未勾。**

**2026-10-01 用户授权仿真缩放 ×10（临时§410）**：全部有限窗口常量 ×10（1M→10M 族）、launch 超时 120s→1200s；4 次重试/容量/借用窗不动；摘要变化属预期、无运行时分支。验证：全链重编→census。**5.1–5.9 保持未勾。**

**2026-10-01 失败分布全命名+icount 误判修正（临时§409）**：八轮摘要=raw[6,14]×2/[8,14]×2/Idp[4,8]×1/[4,6]×2/raw[8,20]×1，全部死在 Package 前的读链尾延迟。icount「无拆代」系 monitor 饿死误判（12min `-d int` 6921 行=5min，尾部拆代）。**TCG 本机十一根不可达＝环境 vs 密封预算的产品取舍，待用户决策**；5.1–5.6 宿主子项不受阻。**5.1–5.9 保持未勾。**

**2026-10-01 §407 修复 wall-clock 复验（临时§408）**：8 轮普查 max Ready 7，静默停机 0/8（前 15–25%）；§390 摘要 1/8 边缘复发（记不重开）；剩 0xe/8/6 时序族。**5.1–5.9 保持未勾。**

**2026-10-01 §407 修复已验证（临时§407 补）**：新 raw `d70a15fe`（仪表已撤）。icount 25 分钟零冻结零拆代（修复前 60s 必死）；七根全活跃。未越过 Entropy 进 Package——下一片。**5.1–5.9 保持未勾。**

**2026-10-01 根因定案：等待循环复用过期 deadline（临时§407）**：`SourcePending.deadline` 一次计算、每轮三 ecall 复用；wait_many 容忍超时而 snapshot/close 不容忍 → 过期即致命退出。修复＝同函数内把 snapshot/close 的 DeadlineExceeded|ClockEpochMismatch 归约为 SourceDeadline。真 bug，真机同样会踩。**5.1–5.9 保持未勾。**

**2026-10-01 icount 静默终止命名：Entropy Wait/超时静默退出（临时§406）**：冻结帧单往返读取（icount 下禁 `stop`）：`ProcessExitDeclare(8,8)`=DeadlineExceeded/Stage::Wait，唯一产出位点 `wait_source_or_random` 的 snapshot_control 过期拒绝。链：Entropy 静默退出→PM→拆代。icount=真机时间预算 vs 墙钟有时通过——矛盾指向 icount 设备/定时器语义，对真机推断力存疑。**5.1–5.9 保持未勾。**

**2026-10-01 icount 复验推翻静默停机的墙钟归因（临时§405）**：`-icount shift=0`（mtime 随指令、真机时间预算）下失败确定性复现（两次陷阱日志同冻 6582 行）；末序=PM ecall→scrub_backing 拆代→静默。**静默终止形态非墙钟**，§404 统一仅对 14/8/6 保留。icount⇒单线程 TCG 饿死 monitor/gdbstub（pc=0 是空回复）；GDB 在 icount 下不可用。下一步命名失败根与 status。**5.1–5.9 保持未勾。**

**2026-10-01 观察弧闭合：三形态同为 100ms 窗（临时§404）**：槽 7 观察点 `0→2→3→4…→5(Frozen)`，写 5 者 `commit_freeze_process_threads_exact_in_place`←permit 弃置←root start 失败；PM 的 `start_commit` 窗 = `PM_BOOT_REQUEST_WINDOW_TICKS`=100ms。14/8/6/静默停机全部统一为 TCG 墙钟 vs 100ms 窗口族，无内核逻辑缺陷。5.7 需满足窗口的执行环境；不放宽 100ms。**5.1–5.9 保持未勾。**

**2026-10-01 停机链闭合：Package 静默终结→PM ProviderDead 退出（临时§403 终报）**：PM_EXIT status=16 两轮捕获；普查显示 Package(槽7) Frozen 早于拆世代，是第一因——无 ready_failed/无 exit 声明/无 pager。强嫌疑：launch/StartCommit 失败（`fail_pm_start`，kernel 0x58e），关联 Package 512 页 ReserveAnonymous 准入未证。下一片：`fail_pm_start` 断点读参。**5.1–5.9 保持未勾。**

**2026-10-01 停机生产者=PM process_exit_declare（临时§403）**：0x53c 停机位三生产者由排除法只剩 `formal_handle_pm_process_exit`（0xefbe6）；源头 process-manager.rs:211——PM 的 post-Ready 失败走静默 exit 声明，无摘要无事件。发射超时被时间否证（57s<120s）。底层 status 抓取中。**5.1–5.9 保持未勾。**

**2026-10-01 静默挂起=世代退出停机（临时§402）**：monitor 采样 PC=0x55e，`wfi;j` 环、中断全关——设计上的最终停机位。静默轮=世代在 boot 中途终止，普通失败入口未触发；PM 失败入口（0xefc02）从未监听，判别 census 进行中。**5.1–5.9 保持未勾。**

**2026-09-30 Identity Memory/6 不是确定性墙（临时§401 修正）**：离线判别排除 gva/length 守卫——MM 忠实回 `base+0x1f000`/4096，§365 轮 Memory 已通过。0x6 剩 decode/close 两臂，`close 失败会把超时掩成 6`。阻塞回到 §400 的墙钟边际。**5.1–5.9 保持未勾。**

**2026-09-30 14 = 连续四个 100ms 到期（临时§400）**：硬件观察点十六轮零次 14（停顿冻结 mtime）；全部可重试写入都是 8；端点 FIFO 满的直接 14 被 4 容量+同步调用者排除。根因是 TCG 链路时延叠宿主抖动，不是内核 bug。**5.1–5.9 保持未勾。**

**2026-09-30 14 号失败对上 RelationRead（临时§399）**：线程普查落地（threads 表 `t0+0x7b86a0+slot*0x140`）。14 轮普查：raw-store Running、Entropy Ready、Package 起仍 Reserved。摘要 `[19,14]`= RelationRead/ResourceExhausted——扫描已越过前缀到关系页。仪表静态在失败停点不可读（satp 推测已切走）。**5.1–5.9 保持未勾。**

**2026-09-30 仪表镜像首败对上 Identity Recovery/DeadlineExceeded（临时§398）**：`d4c022ca` 自由运行两次捕获同摘要 `[5,8]`——Identity Recovery 等 raw-store 回包超 100ms。raw-store 前缀读在这张镜像上没再失败，§393 的 14 对布局敏感。仪表静态未读到，验收前撤。普查锚点 `a3` 是内核栈活帧，不是 threads 存档帧；formal 单调钟 `rdtime`/mtime 走宿主墙钟，100ms 窗口受宿主抖动影响。**5.1–5.9 保持未勾。**

**2026-09-30 停住每次 Ready 后前缀不再以 14 失败（临时§396）**：同一镜像上 Ready 到 7，失败变成 Identity `Memory` / `AbiRevisionMismatch`。直接写 14 的指令没执行。第 6 次契约是 C4 Entropy。不是自由运行。**5.1–5.9 保持未勾。**

**2026-09-30 停住客户机时写死 14 的指令不执行（临时§395）**：会冻住 tick 的那一轮在 170 秒内没有执行 `0x9d2f6f6a`，还多看到两次 Ready。自由运行的 a0 仍未读到。不放宽 100ms。**5.1–5.9 保持未勾。**

**2026-09-30 Audit 不再在两次 Drain 之间 yield（临时§393）**：新 raw `a5cbfff0…` 上 Ready 仍是 5。第一段失败从 `AuditUnavailable` 变成 raw-store `ReservedPrefixRead` / `ResourceExhausted`。不加大 4。**5.1–5.9 保持未勾。**

**2026-09-30 累计序号超限还没读到（临时§392）**：admission 比较第一次看到 capacity=`0x800`，当时 source_sequence=0，分支不走。失败路径 `0x11ea9e` 没有读数。不加大 2048。**5.1–5.9 保持未勾。**

**2026-09-30 两次 ReadyFailed 对上公式（临时§391）**：第一段是 raw-store `ReservedPrefixRead` / `AuditUnavailable`。第二段是 Entropy `Clock` / `ProcessExiting`，在第一段之后。不加大 2048。**5.1–5.9 保持未勾。**

**2026-09-30 就绪抢占内核编入签名镜像，只读计数 Ready 5 / ReadyFailed 2（临时§390）**：§389 实现结果不改源码只重编：内核按 `verify-formal-abi.sh` 486–499 行同参块重编，`7a3c6d9d…`→`73006972…`，profile `6bd573c9…` 前后不变；栈预算 65536 未提高，最大单帧 392592 属 runtime 侧，经现成 `formal-call-depth.awk` 两图裁决通过（bootstrap `LIMIT 65536` 最深 63184、S1 `LIMIT 507904` 51 root 全 OK 最深 425216）；`build-c3-raw-image` 按 3022–3082 行原文签出 `target/review-2026-09-30/preempt-boot/formal-c3.raw`（100663296 bytes，sha `52b6129f…`；epoch6 key 只传路径，identity-protocol 旧 raw `404f7a82…` 未动）；语义夹具负例 exit 101 后真路径 1 passed；只读硬件断点计数 180s：HS 停一次读 base 后断点表空，再武装 `formal_handle_boot_root_ready`/`formal_handle_ordinary_ready_failed` 两点，**Ready 5、ReadyFailed 2**（failure digest `db67825d…59d4`、`e027a640…d61f`，全文见 tasks §390）。不是十一根 Ready，不是 CryptoReady。**5.1–5.9 保持未勾。**

**2026-09-30 选定就绪抢占，不放宽 100ms（临时§389）**：用户选了 §340 的第一边。非空 future wake 切到该批最小槽，空批仍回当前 root。`1_000_000` 与 machine epoch 不动。实现结果：就绪抢占尾部已接 InvokeStart / 外部中断 / provider reply / provider receive（拷贝后 Delivered restore），宿主测试 `cargo test -p sos-kernel --lib formal_readiness_preemption -- --test-threads=8` 1 passed / 0 failed（细节见 decision-review §389 实现结果）。签名与计数见临时§390。**5.1–5.9 保持未勾。**

**2026-09-30 这条过截止的 Read 已经跑在 block 的线程上，迟到是 §340 未选的抢占（临时§388）**：不再跑 QEMU。线程 3 Running、线程 5 Waiting。不实现就绪抢占，也不改 `1_000_000`。574640 tick 不记到某一根上。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂上 current_thread=3 且线程 3 为 Running，线程 5（raw-store）为 Waiting（临时§387）**：同一 raw 只停 `0x11d4cc` 一次。t0=`0x24d04624`，deadline=`0x24c78174`，超出 574640 tick。四个调度字是 3、`0x5ca3da68`、`0x800040000005c288`、`0x5cc3fe90`。改正后的状态基址 `0x7b87c8`：线程 3 Running，线程 5 Waiting，线程 2 和 7 Ready，线程 9 和 10 Reserved。过截止发生在 block 自己的线程里，不是它还没被选中。前一个运行者这次没读到。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂又一轮自由运行实例带全线程表读数：a6=0x5c97a7e0（与 §384 同槽址但 deadline 不同，不配成同一次调用）、t0=`0x27298aca` 过 deadline=`0x272008ec` 623070 tick；算出的状态地址全 0，不接受为线程表；current_thread=3（临时§386）**：不改代码、不重编、不重签，同一 raw（sha `404f7a82…`）同一协议只读硬件断点观察（纯 GDB 命令文件无 Python；不在入队点下断点；HS 0x80200534 停点读 kernel_base=0x5c0e1000 后 delete 且断点表空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，停点半字 `46a1` 相符，sp/ra 与 §366 HIT_1 等同值；约 68s 首命中，只停第一次，无 continue 循环）。读数：a5=0x1、t0=`0x27298aca`、deadline u64@(a6+0x328)=`0x272008ec`（两个原文并记），t0 大于 deadline，差 `0x981de`=623070 tick（只写 tick 不换算秒）；request 两 u32=2/1（按口径 revision 2、operation Read）、caller u32@(a6+0x90)=5；current_thread u64@($base+0x17bae90)=3，$base=kernel_base+0x1a4000=0x5c285000；slot 0–10 按给定公式读 state u8/process u64/generation u32 全部为 0 原文（0 不在 2/3/4 三档内，不标注 Ready/Running/Waiting）。a6 与 §384 的 0x5c97a7e0 同值，但 deadline 与 §384 的 `0x27733cba` 不同，generation 与 deadline 未同时相同，不配成同一次调用。全部地址可读，无 UNREADABLE，未换公式。原 raw 前后 sha 不变，私有副本跑后 `373a49f5…`。证据 `target/review-2026-09-30/expire-thr/`。**5.4/5.7 保持 `[ ]`。**

**2026-09-30 截止臂又一轮自由运行实例：invocation slot 3、generation 1（该槽第一次占用），t0=`0x277c850e` 大于 deadline=`0x27733cba` 608340 tick（临时§384）**：不在入队点停，只武装 kernel_base+0x11d4cc（半字 `46a1` 现核相符）一点，首命中即读即退：a5=1（generation）、a6=0x5c97a7e0；a6−§382 测得的 slot 0 槽址 `0x5c979b80`=0xc60=3×0x420，商 3 余 0，所以这次是 invocation slot 3、generation 1，是这个槽的第一次占用，不是 §382/§383 的 slot 0、generation 6 那条第一条 Read——两条都是 raw-store 打给 block 的 Read，但不能配成同一次调用；request 两 u32=2/1（按口径 revision 2、operation Read），caller slot=5、caller generation=1。只写 tick 不换算秒。**5.1–5.9 保持未勾。**

**2026-09-30 InvokeStart 唤醒后仍回到调用方，正式线程不被时间片抢走（临时§385）**：没有再跑 QEMU。`commit_formal_future_wake_batch_in_place` 只把线程改成 Ready，`formal_restore_leaf` 回到调用方。定时器中断在正式 trap 分类里是 `InvariantBreach`。§384 的 608340 tick 可以由这个调度造成，但还没有读到 block 当时的线程状态。不加大 1_000_000。**5.1–5.9 保持未勾。**

**2026-09-30 同一轮里第一条 Read 入队后，连停 240 次入队仍没有走到截止臂（临时§383）**：slot 0 generation 6，deadline=`0x148e8c1c`，`$time`=`0x1481d8fa`，还剩 832290 tick。到第 240 次入队时 generation 已是 `0xeb`，截止臂 SKIP=0。离开槽不是成功。每次都停，和自由跑到第一次过截止不是同一种调度。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 入队点读数：本轮第一条 raw-store 打给 block 的 Read（invocation slot 0、generation 6）入队时未过截止：`$time`=`0x143f741a` 早于 deadline=`0x144c4bfe` 841700 tick（临时§382）**：不改代码、不重编、不重签，同一 raw（sha `404f7a82…`）同一协议只读硬件断点（纯 GDB 命令文件无 Python，命中前 continue 循环、最多 48 次检查）：只武装 0x16e90a（恰 4 字节 `a74080e7`=`jalr -0x58c(ra)`，经 0x16e906 `auipc` 进 `commit_enqueue_bound_invocation_with_readiness`（0x11c37a），llvm-objdump/llvm-nm 现核，与 trap/restore 禁区不相交），s5/s6/s7 契约与 0x16e920 起 ld/slli/addi 序列一致，live=*(u64*)(s5+8)+0x2620+s6*0x420 不换公式。HS 读 kernel_base=0x5c0e1000 后 delete 确认断点表空；第 1–10 次检查无一同时 rev=2/op=1/caller slot=5（原文照记），第 11 次命中记录后 quit：s6=0、s7=6、live=0x5c979b80，deadline u64=0x144c4bfe、epoch=1、caller generation=1、u32@+0x98=0xee5c0004 低 16 位 4（Process，slot 5=raw-store），endpoint 1/1/1（Endpoint）；`p/x $time`=`0x143f741a`（CSR rdtime 直接读成）。两个原文并记，只写 tick 不换算秒：time 小于 deadline，差 841700 tick；若 deadline 是 now+1_000_000，从那个 now 到入队指令已过 158300 tick。§381 的第二类情况（入队时 rdtime 已不早于 deadline）在这条 Read 上不成立，第一类未被本轮读数触及；该 Read 之后是否、何时被 Receive/判过期无本轮读数。live 数值与 §380 的 a6 相同但属另一轮，不配成同一次调用。全部地址可读，无 UNREADABLE，未换偏移，窗口未动。原 raw 前后 `404f7a82…` 不变，私有副本 `expire-enq/run.raw` 跑后 `85a83868…`。证据 `target/review-2026-09-30/expire-enq/`。**5.4/5.7 保持 `[ ]`。**

**2026-09-30 这条 Read 在 Receive 取走前被判过期，一次相等的 wait 解释不了超出的 598990 tick（临时§381）**：没有再跑 QEMU。`0x167776` 把 `s5` 当作 now 传给 `prepare_expire_if_due`。block 的 receive 窗口同样是 1_000_000。入队前已开始的 wait，超时不会晚于调用方截止。实际从 `clock_now` 到 Receive 约 1_598_990 tick。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 截止臂另一轮实例读出同一形 Read，且首次同时读到 now 与 deadline：t0=`0x1d8cfc18`、deadline=`0x1d83d84a`，超差 598990 tick（临时§380）**：不改代码、不重编、不重签，对 §378 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu t0, a3` 落入——t0 在 `0x11d448` `mv t0, a3` 定值、其后无写入，停在该点时就是 now.ticks；a3 是 `0x11d4b6` 从 a6+0x328 载入的 deadline u64；进该点前 epoch 门 0x11d4aa/0x11d4b2 已比过（a6+0x330 u32 == (u32)a7，a7 仅在 0x11d43e `mv a7, a4` 写一次），0x13 路径经 0x11d4ca `j 0x11d4ce` 跳过该点，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§378 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 52s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374/§375/§377/§378 同值），停点复核半字 `0x46a1` 后读：**p/x $t0=`0x1d8cfc18`、x/gx a6+0x328=`0x000000001d83d84a`（两个原文并记，不用差值代替任何一个）；t0 大于 deadline，差 0x923ce=598990 tick，小于 `RAW_STORE_REQUEST_WINDOW_TICKS`（1_000_000），只写 tick 不换算秒；epoch u32@(a6+0x330)=0x00000001、a7 低 32 位=0x00000001（入口 now epoch，epoch 相等是落入该点的前提）**；request 两 u32 u32@(a6+0x3c8)=0x00000002、u32@(a6+0x3cc)=0x00000001——一个是 2、另一个是 1（1/3/4 之一），按口径 2 是 revision=`BLOCK_SERVICE_INTERFACE_REVISION`、1 是 operation=`BLOCK_SERVICE_OPERATION_READ`（Read）；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xee5c0004 低 16 位是 4（Process，slot 5=raw-store，与 §375 同形同值，高半字照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375/§377/§378 同形）。**a6=0x5c979b80 与 §375 同值、与 §372/§373/§374/§377/§378 的 0x5c97a7e0 不同：这是另一轮的另一条 invocation，不配成 §378 那一次调用、也不配成 §375 那一次，但同形，仍是 raw-store 打给 block 的 Read**（§379 的 Pending 判定在本轮实例上得到直接读数：t0 已过 deadline）。全部地址可读，无 UNREADABLE，未换偏移，只停第一次命中不外推。`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-now/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `85a83868…`（该轮自身首命中约 52s 即停机，与 §365–§378 副本终态 `373a49f5…` 不同是停机时刻不同所致，照实记录不解释）。证据 `target/review-2026-09-30/expire-now/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 这条 Read 在 block Ready 之后，过截止时仍是 Pending（临时§379）**：没有再跑 QEMU。profile 里 raw-store 的直接依赖掩码是 8，即 block。StartPermit 等它 Ready。block 发布 Ready 之后才 Receive。停点 `0x11d4cc` 的 t0 是 now.ticks（`0x11d448` `mv t0, a3`，`0x11d4ba` `bgeu t0, deadline`）。还没有读 t0，不加大 1_000_000。**5.1–5.9 保持未勾。**

**2026-09-30 `prepare_expire_if_due` 截止臂首命中真实 request：revision=2（`BLOCK_SERVICE_INTERFACE_REVISION`）、operation=1（Read）、attachment_count=1，raw-store 打给 block 的这条过截止调用是 Read，不是 DescribeNamespace（临时§378）**：不改代码、不重编、不重签，对 §377 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§377 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 66s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374/§375/§377 同值），读 **a6=0x5c97a7e0（与 §372/§373/§374/§377 同值；§375 的 0x5c979b80 是另一轮实例，同点不同轮如实并记，不配成同一次 invocation）：第一次读到真实 request 字段（按 host 核对布局 request 在 a6+0x338，deadline 808=0x328、endpoint 1020=0x3fc 同一布局）——u32@(a6+0x3c8)=0x00000002、u32@(a6+0x3cc)=0x00000001、u8@(a6+0x3d2)=0x01；一个 u32 是 2、另一个是 1（1/3/4 之一），按口径 2 是 revision=`BLOCK_SERVICE_INTERFACE_REVISION`、1 是 operation=`BLOCK_SERVICE_OPERATION_READ`（Read），attachment_count=1 与 Read 携带一个 Buffer 一致，即 raw-store 打给 block 的这条过截止调用是 Read，不是 DescribeNamespace**；§377 读的 a6+0x4a0 起五字节在 request（a6+0x338 起 0xa0）之后，本轮不再读，其全 0 读数照原文保留、不是 operation 数据；§376 的源码读法（第一次 block 调用是 describe_namespace）不因本轮推进或推翻，本轮也不把这条 Read 说成第一次 block 调用（截止臂只对已过截止的调用停机，首命中不必是第一次 block 调用）。caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xccf70004 低 16 位是 4（Process，slot 5=raw-store 与 §375/§377 同形；u32 与 §377 同值、高半字照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375/§377 同形，block 的服务端点）。停点处复核断点地址半字 `0x46a1`。全部地址可读，无 UNREADABLE，未换偏移。本轮之前有一次未采用的尝试：命令文件把武装前字节核对放在 HS 停点做，该时刻 kernel 尚未装入 kernel_base、读到 0xffff，按"不是就停"即退（未武装、无任何读数，原 raw 全程未受影响），正式命令文件改为停点复核半字后才读字段，私有副本在正式轮开始时重新从原始 raw 复制。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-op2/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373/§374/§377 副本终态同值）。证据 `target/review-2026-09-30/expire-op2/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂首命中 request 五字节全 0：两个 u32 都是 0，revision/operation 不命名，不说成 DescribeNamespace（临时§377）**：不改代码、不重编、不重签，对 §376 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§376 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 65s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374 同值），读 **a6=0x5c97a7e0（与 §372/§373/§374 同值；§375 的 0x5c979b80 是另一轮实例，同点不同轮如实并记，不配成同一次 invocation）：request 副本（LiveInvocation+0x410 起 0xa0 字节，`prepare_bounded_receive_into` 复制）里 +0x90/+0x94 两个 u32（=a6+0x4a0/+0x4a4）全 0，+0x98/+0x99/+0x9a 三个 u8（=a6+0x4a8/0x4a9/0x4aa）也全 0——两个 u32 既不等于 revision 2，也不等于 Read=1/Write=2/Flush=3/DescribeNamespace=4 中的任何一个，按口径 revision/operation 都不命名、只写原文，这次命中不能说成 DescribeNamespace，也不说成任何 block 操作**；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xccf70004 低 16 位是 4（Process；slot 5=raw-store 与 §375 同形，u32 高半字 0xccf7 与 §375 的 0xee5c0004 不同值，照实记录不解释），endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`（与 §374/§375 同形，block 的服务端点）。停点处复核断点地址两字节 `a1 46`（`46a1` 的内存字节序）。全部地址可读，无 UNREADABLE，未换偏移。本轮之前有一次命令文件笔误的未采用尝试（HS 停点交付后 gdb 即报错退出，约 4.5s、无任何读数；原 raw 全程未受影响，私有副本在正式轮开始时重新从原始 raw 复制）。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-op/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373/§374 副本终态同值）。证据 `target/review-2026-09-30/expire-op/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 raw-store 打给 block 的截止是 `now + 1_000_000`，不是半程授权（临时§376）**：没有再跑 QEMU。`RAW_STORE_REQUEST_WINDOW_TICKS` 是 1_000_000；block 调用的绝对截止是当时的 `now()` 加上这个窗口。内核只接受跨度不超过 `BLOCK_DRIVER_MAX_CALL_TICKS`（10_000_000）的截止。§375 的 `0x1be1252e` 减去 1_000_000 得 466739950，没有读到创建时的 now，也不换算成秒。源码里第一次 block 调用是 DescribeNamespace，本次没有 operation 字，不能当成已经观测到的那一次。Identity 打给 raw-store 的截止仍是另一条调用。不加大窗口。**5.1–5.9 保持未勾。**

**2026-09-30 `prepare_expire_if_due` 截止臂 reply_binding 调用方字段：caller ObjectRef slot=5、generation=1、kind 低 16 位是 4（Process slot 5 = raw-store）；u32 0xee5c0004 的高半字是下一字段，endpoint ObjectRef slot=1、generation=1、kind=1（Endpoint）；deadline=0x1be1252e、epoch=1（临时§375）**：不改代码、不重编、不重签，对 §374 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；读取点现核 `reply_binding`（入口 0x11caee）：0x11cb32 `ld a2,0x90(a1)` 再 0x11cb34 `lw a3,0x98(a1)` 为调用方 process 的 ObjectRef（内存序 slot、generation、kind），0x11cb40/0x11cb44 `lw 0x400/0x404(a1)`、0x11cb54 `ld 0x328(a1)`、0x11cb58 `lw 0x330(a1)`，停点 a6 与 reply_binding 的进参 a1 是同一 LiveInvocation 槽地址（0x11d474 `add a6,a4,a3` 之后 a6 未被重写），八个读数照这些偏移从 a6 取、不换偏移。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§374 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 49s 首命中（STOP_REASON=gdb_exited、GDB_RC=0/QEMU_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784，与 §366 HIT_1/§370/§372/§373/§374 同值），读 **a6=0x5c979b80（新值；§371 的 0x5c979fa0、§372/§373/§374 的 0x5c97a7e0 是别的轮实例，同点不同轮如实并记，不配成同一次调用）；caller（a6+0x90 起）slot=0x5、generation=0x1、u32@+0x98=0xee5c0004，低 16 位是 Process；deadline 只记 0x1be1252e，不换算成秒；clock epoch u32@(a6+0x330)=0x1；endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`**。调用方是 raw-store 的 process slot 5，不是 §373/§374 的 invocation slot 3。全部地址可读，无 UNREADABLE，未换偏移。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-caller2/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `85a83868…`（照实记录，与 §365/§366/§371/§372/§373/§374 副本终态 `373a49f5…` 不同值，不配对）。证据 `target/review-2026-09-30/expire-caller2/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 reply_binding 字段区：provider ObjectRef slot=3、generation=1、kind=4（Process），endpoint ObjectRef slot=1、generation=1、kind=1（Endpoint）——这次过截止的调用在 block 的服务端点；slot 分解商 3 余 0 与 §373 同值（临时§374）**：不改代码、不重编、不重签，对 §373 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；六个 u32 按内存序 slot、generation、kind 读取（kind 数值对照 `kernel_abi.rs` 139–142 行）。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§373 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 66s 首命中（STOP_REASON=gdb_exited、GDB_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a5=0x1、a6=0x5c97a7e0、a1=0x5cc3f380、*(u64*)a1=0x5c977560（与 §373 同一组值）；provider（a6+0x3f0 起）slot=0x3、generation=0x1、kind=0x4=`HandleType::Process`；endpoint（a6+0x3fc 起）slot=0x1、generation=0x1、kind=0x1=`HandleType::Endpoint`**；delta=a6−*a1−0x2620=0xc60，÷0x420 商 3 余 0，回代等于 a6，这次调用的 invocation slot=3、a5=1，与 §373 同值；服务名只写一句：启动时 `create_unpublished` 只在 `boot_materializer.rs`（3753–3791 行）按 root 下标顺序给每个 EndpointProvider 分配槽，PM（root 0）和 Audit（root 2）没有 EndpointProvider，第一个是 C4 MM（root 1）= endpoint slot 0，下一个是 block（root 3，`C4_BLOCK_DRIVER_INITIAL_HANDLE_INTENTS` 里的 EndpointProvider）= endpoint slot 1，generation 1 表示这个槽没有被释放过——所以这次过截止的调用在 block 的服务端点上，不是 Identity 的 raw-store 调用（raw-store 根的 EndpointProvider 排在其后）。停点处复核断点地址两字节 `a1 46`（`46a1` 的内存字节序）。全部地址可读，无 UNREADABLE。本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-endpoint/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372/§373 副本终态同值）。证据 `target/review-2026-09-30/expire-endpoint/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 a6/a1 槽址分解：同一组读数按基址 0x2620 整除得 slot=3、余数 0；generation 寄存器 a5=1。按 0x620 相减的商 10 余 800 少减了 0x2000，不采用（临时§373）**：不改代码、不重编、不重签，对 §372 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环、纯 GDB 命令文件无 Python）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；入口字段序按反汇编现核 0x11d440 `lw a5,0x4(a2)`（对象第二个 u32，后续与槽内 generation 比较）、0x11d44a `lhu a3,0x8(a2)` 须等于 3（`HandleType::Invocation`）、0x11d454 `lw a3,0(a2)` 须小于 64（slot）、0x11d460–0x11d474 按 `a6 = *(u64*)a1 + 0x2620 + slot*0x420` 算槽地址——对象在内存里的顺序是 slot、generation、kind，第一个 u32 不叫 kind；停点处 a3 是该点指令的立即数 8，不当作 slot。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§372 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，约 63s 首命中（STOP_REASON=gdb_exited、GDB_RC=0 干净 detach，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a5=0x1、a6=0x5c97a7e0、a1=0x5cc3f380、*(u64*)a1=0x5c977560：先按 0x620 相减得商 10 余 800，那一减漏了 lui。基址是 0x2620 时，a6−*a1−0x2620=0xc60，÷0x420 商 3 余 0；回代等于 a6。这次调用的 slot 是 3，generation 寄存器 a5 是 1**；除法/取余由 gdb 命令文件内整数运算完成并经 host 侧独立复算逐字一致。全部地址可读，无 UNREADABLE。a6 与 §372 的 0x5c97a7e0 同值，同点不同轮如实并记，不配成同一次调用；不对任何服务名。本轮只停第一次命中，不外推成该点每次命中的固定读数；余数 0x320 只按原文记录，不解释成槽内偏移或任何字段；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-slot/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371/§372 副本终态同值）。证据 `target/review-2026-09-30/expire-slot/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂 48 字节前导区：a6+0x2f8 起 12 个 u32 除 +0x320=1 外全 0，无 kind=1 且 generation 非 0 的三元组，a6 头三字仍 1/0/1（临时§372）**：不改代码、不重编、不重签，对 §371 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入、0x13 路径经 0x11d4ca `j` 跳过；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=0x5c0e1000（与 §365–§371 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，约 65s 首命中（STOP_REASON=gdb_exited，180s 看门狗未触及；sp=0x5cc3d710、ra=0x5c248784=base+0x167784），读 **a6=0x5c97a7e0（与 §371 的 0x5c979fa0 不同值，同点不同轮如实并记，不配成同一次调用）**：`x/12xw a6+0x2f8`——deadline（+0x328）之前 48 字节 12 个 u32 原文：**+0x2f8=0、+0x2fc=0、+0x300=0、+0x304=0、+0x308=0、+0x30c=0、+0x310=0、+0x314=0、+0x318=0、+0x31c=0、+0x320=1、+0x324=0**——这 48 字节里没有任何三个连续 u32 构成 kind=1 且 generation 非 0 的三元组，不写成 endpoint 读数，+0x320 的 1 只按 u32 原文记录、不写成 endpoint epoch；复读 u32@(a6+0)=1、+4=0、+8=1，与 §371 相同。全部地址可读，无 UNREADABLE；本轮只停第一次命中，不外推成该点每次命中的固定读数；`IDENTITY_RAW_REQUEST_WINDOW_TICKS`（100ms 窗口）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。原 raw 前后 `404f7a82…` 不变，私有副本（`expire-span/run.raw`，开始时重新从原始 raw 复制、`cmp` 逐字节相同）跑后 `373a49f5…`（与 §365/§366/§371 副本终态同值）。证据 `target/review-2026-09-30/expire-span/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 截止臂首命中：a6 读数 generation=1、call slot=0、call generation=1、deadline=0x23c2e2b4、epoch=1，+0x308/+0x314 两组三元组全 0（临时§371）**：不改代码、不重编、不重签，对 §370 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入；其前 0x11d474 `add a6,a4,a3`、0x11d478 `ld a3,0(a6)`、0x11d484 `lw a3,0x414(a6)`、0x11d4b6 `ld a3,0x328(a6)` 确认停点 a6 是已过 generation 核对的 LiveInvocation 槽地址；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。HS `_enter_formal_boot_kernel`（0x80200534）命中（a0=0x802705c0）读 kernel_base=`*(u64*)(a0+0x100)`=0x5c0e1000（与 §365–§370 同值）后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，全程约 62s 首命中（ra=0x5c248784=base+0x167784，§366 HIT_1 同返回点；sp=0x5cd3d710 新值），读 a6=0x5c979fa0：**generation u32@(a6+0)=0x1、call slot u32@(a6+4)=0x0、call generation u32@(a6+8)=0x1；deadline ticks u64@(a6+0x328)=0x0000000023c2e2b4=599,974,580（10 MHz 下 ≈59.997s）；clock epoch u32@(a6+0x330)=0x1；review 线程按布局反推排位在 +0x308 与 +0x314 的两个 12 字节三元组读数全 0、+0x320 u64=0x1——generation 0 不是合法 ObjectRef，两组全 0 不写成 provider/endpoint 读数，slot=0 也不对应任何具体服务名**。全部地址可读，无 UNREADABLE。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `373a49f5…`（与 §365/§366 副本终态同值）。本轮之前有一次未采用纯命令文件协议的尝试：gdb 已在 0x80200534 交付停点但驱动脚本误判未停、超时 detach 后 guest 自由跑完 boot，原始 raw 全程未挂载未受影响，私有副本重新复制后本轮才执行。证据 `target/review-2026-09-30/expire-live/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 返回点 30 次命中全部 Ok：判别逐次 2、状态逐次 WouldBlock(10)，未出现状态 8（临时§370）**：不改代码、不重编、不重签，对 §369 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：0x167784 恰 2 字节 `653a`=`ld a0, 0x188(sp)`（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点），其后 0x167786 `li a1, 2`、0x167788 `bne a0, a1, 0x167826`；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x167784=0x5c248784 一点，每次命中读 u64@($sp+0x188) 与 u32@($sp+0x190)，仅判别 2 且状态 8 才读 sp+0x178 起三个 u32 后 quit，否则 continue、上限 30 次、第 30 次仍不是即 quit：**30 次命中逐次原文 disc=0x2、status=0x0000000a——判别值全部 2=Ok、状态全部 10=`KernelStatus::WouldBlock`（不是 8），没有任何一次满足判别 2 且状态 8，sp+0x178 起三个 u32 按协议未读**（第 1–2 次 sp=0x5ccbd710 与 §369 首命中同值、第 3–30 次 sp=0x5cc3d710 与 §366 HIT_1 同值，30 次 ra 均 0x5c248784；同 sp 不单独构成同一调用证明）。本轮无 §366 型 "target is running" stub 错误，gdb 第 30 次命中后干净 detach（exit 0），180s 看门狗未触及；30 次是上限截断的观察，不外推成该点永不返回状态 8。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §365–§369 副本终态同值）。证据 `target/review-2026-09-30/expire-due/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_expire_if_due` 返回点 0x167784 首命中即 Ok：判别 2、状态 WouldBlock(10)，endpoint ObjectRef 仍 kind=1、slot=4、generation=3（临时§369）**：不改代码、不重编、不重签，对 §368 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：`prepare_bounded_receive_into`（起点 0x1669ac）内 0x167784 恰 2 字节 `653a`=`ld a0, 0x188(sp)`（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点，§366 HIT_1 同址），其后 0x167786 `li a1, 2`、0x167788 `bne a0, a1, 0x167826`——sp+0x188 的 u64 等于 2 才是 Ok 落入；Ok 分支 0x16778c `lwu a0, 0x190(sp)` 与 `li a1, 10` 比较；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x167784=0x5c248784 一点，命中读 u64@($sp+0x188)，≠2 继续、上限 8 次：**第 1 次命中即 disc=2=Ok**（pc=0x5c248784、sp=0x5ccbd710、ra=0x5c248784；sp 与 §367/§368 的 0x167776 停点同值、三字读数也相同，形态上相容为同一调用帧，但同 sp 不单独构成同一调用证明；§366 HIT_1 同返回点 sp=0x5cc3d710 是另一实例），再读 **u32@($sp+0x190)=0xa=10（`KernelStatus::WouldBlock`）**、**u32@($sp+0x178)=1、+0x17c=4、+0x180=3——字段序 kind、slot、generation**（对照 `capability.rs` 的 `ObjectRef`；kind=1=`HandleType::Endpoint`，与 §367/§368 同帧读数相同；不对应到任何具体服务名）。即这次 `prepare_expire_if_due` 向 `prepare_bounded_receive_into` 返回 Ok 且状态 WouldBlock，与 §366 同点记录的截止臂 Err(状态 8) 并存，是同一调用点的另一条结果路径，不据此写调度已修好或 Pending 已消失。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §367/§368 副本终态同值）。证据 `target/review-2026-09-30/expire-ret/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 0x167776 停点按修订读法读 a4 前槽：a4=0xf00、三字 UNREADABLE，invocation 读数未取得（临时§368）**：不改代码、不重编、不重签，对 §367 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：0x167776 仍是 `addi a2, sp, 0x178`、0x167778 `mv a3, s5`、0x16777a `mv a4, s2`、0x167780 `jalr -0x33e` 调 `prepare_expire_if_due`；另核 0x16774a/0x16774e `lw a7/a6, -0x28/-0x24(a4)` 所在基本块在 0x167754 以 `j 0x1674e6` 结束，不在 0x167776 的直线前驱路径上，停点 a4 是否仍指向那两条 `lw` 的源对象只能实证。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x167776=0x5c248776 一点，首命中（pc=0x5c248776、sp=0x5ccbd710、ra=0x5c2483d8=base+0x1673d8，与 §367 首命中逐字相同）按修订读法读：**`$a4`=0xf00（非内核 VA），`*(u32*)($a4-0x28)`/`-0x24`/`-0x20` 三个 u32 全部 UNREADABLE，按口径不换地址、不复跑——本轮没有取得 invocation 的 kind/slot/generation 读数**。停点寄存器只读：`$a7` 低 32 位 0x4、`$a6` 低 32 位 0x3（候选来源是那两条 `lw`，但停点 a4 已被改写，这两个值不判定为 invocation 的 slot/generation，只按原始数字记录）；`$s5`=0x137bba84 只记寄存器原始值、不解引用（§367 同点读数 0x13d2b654、其 run1 0x139ee964，同点不同值如实并记）。`$sp+0x178/+0x17c/+0x180` 三个 u32 仍为 **kind=1、slot=4、generation=3**（endpoint ObjectRef，与 §367 相同；不对应到任何具体服务名）。原 raw 前后 `404f7a82…` 不变，私有副本跑后 `85a83868…`（与 §367 副本终态同值）。证据 `target/review-2026-09-30/expire-inv/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 `prepare_bounded_receive_into` 调用点 0x167776 首读 endpoint ObjectRef：kind=1、slot=4、generation=3（临时§367）**：不改代码、不重编、不重签，对 §366 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 看门狗、单次连接、只记第一次命中即 quit、无 continue 循环）。武装点先 llvm-objdump 现核：`prepare_bounded_receive_into`（起点 0x1669ac）内 0x167776 仍是 `addi a2, sp, 0x178`（llvm/GNU objdump 同显 `1ab0`），其后 0x167780 `jalr -0x33e` 调 `prepare_expire_if_due`、0x167784 返回点，与 §366 HIT_1 一致。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空；只武装 kernel_base+0x167776=0x5c248776 一点，首命中（pc=0x5c248776、sp=0x5ccbd710；ra=0x5c2483d8=base+0x1673d8，落在 `prepare_bounded_receive_into` [0x1669ac,0x167906) 内，是 jalr 之前该函数自己的返回地址）读 sp+0x178/+0x17c/+0x180 三个 u32：**kind=1、slot=4、generation=3**（字段序 kind/slot/generation 对照 `capability.rs` 的 `ObjectRef` 现核；kind=1 即 `HandleType::Endpoint`——这次传给 `prepare_expire_if_due` 的是 endpoint 的 ObjectRef，不是 invocation 自己；不对应到任何具体服务名）。`$s5`（`mv a3, s5` 第 4 实参）原始值 0x13d2b654，stub 下解引用三字 UNREADABLE——不写成 deadline/epoch，不解释成秒。私有副本跑后 `85a83868…`，原 raw 前后 `404f7a82…` 不变。证据 `target/review-2026-09-30/expire-id/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 prepare_expire_if_due 截止臂命中 2 次：ra 落在 prepare_bounded_receive_into 与 revalidate_bounded_receive（临时§366）**：不改代码、不重编、不重签，对 §365 同一 raw（sha `404f7a82…`）按同一协议只读硬件断点观察（gdb 17.2、QEMU 11.1.1、QEMU 参数同 `verify-formal-c3-qemu.sh` 95–103 行另加 `-gdb tcp::1234 -S`；全 Z1、只读、1234 空闲、180s 墙钟、单次连接；HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5c0e1000 后 delete 且 `info breakpoints` 确认为空）。武装点先 llvm-objdump 现核：`prepare_expire_if_due`（起点 0x11d43e）内 0x11d4cc 恰 2 字节 `46a1`=`li a3,0x8`（`KernelStatus::DeadlineExceeded`），唯一前驱 0x11d4ba `bgeu`（now ≥ 调用者给的截止）落入，0x13 路径从 0x11d4ca 跳过；执行时 `$ra` 仍是调用者返回地址；与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交。只武装 kernel_base+0x11d4cc=0x5c1fe4cc 一点，命中打印 pc/ra/sp，上限 8 次：**命中 2 次**——HIT_1 ra=0x5c248784=base+0x167784（`0x167780 jalr -0x33e` 调 `prepare_expire_if_due` 的返回点，函数 `<IpcAuthority<16,64,64,64,32,101,512>>::prepare_bounded_receive_into::<ObjectAuthority<28,480>,32,4,6>` 起点 0x1669ac +0xdd8，sp=0x5cc3d710）；HIT_2 ra=0x5c24667e=base+0x16567e（`0x16567a jalr -0x238` 调 `prepare_expire_if_due` 的返回点，`revalidate_bounded_receive::<ObjectAuthority<28,480>,32,4,6>` 起点 0x164e12 +0x86c，sp=0x5cc3e930）；符号与两条 jalr 调用目标由当前 kernel `7a3c6d9d…` llvm-nm -a/llvm-objdump 现核，不按命名猜。读数形态：bounded receive 先在 `prepare_bounded_receive_into` 准备该次截止的终态（调用仍 Pending、截止到点 → 状态 8），提交前再由 `revalidate_bounded_receive` 复核同一次截止——与 §365 的 Identity `Transport(DeadlineExceeded)` 读数、§361 的 provider 持续 Pending/请求窗 deadline 到期读数相容；这只是两次命中的调用方读数，不判定是哪个 endpoint、不把调度写成已修好，`IDENTITY_RAW_REQUEST_WINDOW_TICKS`=1_000_000（100ms@`BOOT_MONOTONIC_TICKS_PER_SECOND`=10_000_000）与 `PACKAGE_CALL_DEADLINE_TICKS` 未动。第 3 次 in-loop continue 起 stub 报 "Cannot execute this command while the target is running"（§356/§358 已记录的 stop/continue 状态机缺陷形态），循环提前终止，目标持续运行到 180s 看门狗收尾；8 次上限未达，第 3 次及以后无命中记录、不外推。六份 raw 跑后 sha 复验：五份旧 raw 与 §365 记录逐一相同（`1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…`/`7803feeb…`），本轮 raw `404f7a82…` 前后不变，私有副本跑后 `373a49f5…`（与 §365 副本终态同值）。证据 `target/review-2026-09-30/expire-caller/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity Protocol 变体编号编入签名镜像；首个 ReadyFailed 命中读出 Transport(DeadlineExceeded)（临时§365）**：把 §364 已通过 host 测试的 Protocol 显式变体编号按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-identity`（nightly-2026-07-20、identity codegen contract、脚本 338–347 行 identity 支路：build-std=core,compiler_builtins、features c4-memory-import、target `targets/scriptos-rv64.json`）：ELF `f2c88188…`→`c5806fd5…`（165064→165312 bytes），其余十根与 probe sha 逐一不变（pre/post-build-identities.txt）；编入前复跑 host `identity_raw` 8 测试通过（8 passed/0 failed/183 filtered）。`build-c3-profile-source` 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同（profile-run1.rs == profile-run2.rs；48B 公开 provenance fixture 按脚本 420 行 printf 原样执行、只写 `target/review-2026-09-30/identity-protocol/`）；与旧 checked profile 的 diff 只有 identity 根四个 digest（root_image_plan/execution_context/root_image_bytes/package_revision）；页预算 measure-pages.py identity 根 67/46/65 ≤ 1024×3、十一根合计 1681/1340/1659 ≤ 4096/2048/2048、ADMISSION-OK（page-budget-measurement.txt）后才安装 checked profile `8f96968d…`→`6bd573c9…`。HS/kernel 按脚本 profile 比较之后的块重编：HS `c768c8be…`→`cfa34956…`（813160 bytes）、kernel `4741db61…`→`7a3c6d9d…`（2436400 bytes），大小不变。`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/identity-protocol/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `404f7a82…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径实证真读镜像（`boot_generation.rs:3012` panic NotFound，exit 101；正路径第一次误用相对路径同形 NotFound，改绝对路径后）**1 passed; 0 failed; 1079 filtered out**。随后按 §352/§361/§363 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟、单次连接；kernel_base=0x5c0e1000 现取、读后 delete 且 `info breakpoints` 确认为空；断点偏移 llvm-nm -a 从当前 kernel `7a3c6d9d…` 现取 0xeee22——唯一以 `formal_handle_ordinary_ready_failed` 结尾的符号，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；只武装该一点，**首次命中读 trap frame 即 quit，无 continue 循环**）：op=4、status=22（`KernelStatus::WrongState`）、digest 32 字节 `68fa1e183bdfe0ffbd04f4429c15dddb2192b81eeba8e4b26b6dc1160d6a6c56`。**整段 32 字节相等判定：与固定三条（InvalidShape `81fc0482…`/UnsupportedOperation `0634b9dd…`/NonCanonicalReply `fae594d0…`，host 侧独立重算与任务下达值逐字一致）逐一整段比较全部不等；Transport/Delivery 扫描 `[5,22,1,4,status]`/`[5,22,1,5,status]`（status 0–64）命中 `status=8` = `Transport(DeadlineExceeded)`**（`KernelStatus::DeadlineExceeded=8` 对照 `kernel_abi.rs` 显式赋值；匹配器正/负例自测通过，candidates.txt/digest-crosscheck.txt）。即本轮 Identity `Stage::Recovery`(5) 恢复失败是 `RawStoreServiceProtocolError::Transport(KernelStatus::DeadlineExceeded)`：class 1、detail 4、第五字 8——§364 的变体编号在 guest 上有了读数，与 §361 的 provider 持续 Pending、请求窗 deadline 到期的读数相容；Identity 恢复失败本身仍未修复、未查因，Package 堆耗尽依旧无读数（首次 ReadyFailed 仍是 Identity）。五份旧 raw 前后 sha 不变（`1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…`/`7803feeb…`），新 raw 前后 sha 不变，私有副本跑后 `373a49f5…`。证据 `target/review-2026-09-30/identity-protocol/`。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity 恢复失败 Protocol detail 显式编号，host 可分辨协议错误变体（临时§364）**：§363 读出的 Identity 恢复失败摘要只有 class 1/detail 0——旧 `Protocol(_)` 臂写死常量 0，`RawStoreServiceProtocolError` 五个变体全部折叠成同一个 0。`identity_raw.rs` `recovery_failure` 的 `Protocol(error)` 臂仍报 `KernelStatus::WrongState`、class 仍 1，detail 改显式 match（枚举无 repr，禁 `as u32`）：InvalidShape=1、UnsupportedOperation=2、NonCanonicalReply=3、`Transport(status)`=4 且 detail 后追加 `status as u32`、`Delivery(status)`=5 同样追加 status；前三个变体仍四段 `[stage, 22, 1, detail]` 不变长，后两个是五个 u32，前缀 `ScriptOS Identity Failure v1\0`、stage 与 Kernel/Provider/Body/History/ObjectBinding 字节全部不变。`identity_raw_tests.rs` Protocol 断言 `InvalidShape` 由 `&[5,22,1,0]` 改 `&[5,22,1,1]`，新增 `UnsupportedOperation`=`&[5,22,1,2]`、`NonCanonicalReply`=`&[5,22,1,3]`、`Transport(KernelStatus::WouldBlock)`=`&[5,22,1,4,10]`（WouldBlock=10 先核 `kernel_abi.rs` 再写入）、`Delivery(KernelStatus::WouldBlock)`=`&[5,22,1,5,10]`；`cargo test -p scriptos-system-services --lib identity_raw -- --test-threads=8` 8 passed/0 failed，`scriptos-identity` RV64 nightly-2026-07-20 check-only（同 §362 命令形，只产 rmeta 不产 ELF）通过。**只是 host 源码能分辨 Protocol 变体：guest 未重编、未重签、未跑 QEMU（Identity 根 ELF 仍 `f2c88188…`），上一轮镜像读出的 detail 0 不能反推 §363 那次失败是哪个变体**。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Package 堆 phase u32 编入签名镜像；首个 ReadyFailed 命中为 Identity 恢复失败，Package 堆阶段无读数（临时§363）**：把 §362 已通过 host 测试的第 5 个摘要字（exhaustion=5 且 step=3 时的 `DrivenHeapError::phase`）按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract 含 lto=fat，不重建其它根）：ELF `740787dd…`→`36e18aaa…`，其余十根与 probe sha 逐一不变；profile 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同后安装 checked profile：`15b74f09…`→`8f96968d…`，页预算 measure-pages.py 十一根合计 1681/1340/1659 ≤ 4096/2048/2048（package 根 175/111/173）；HS/kernel 按脚本 profile 比较之后的块重编（`7034d384…`→`c768c8be…`、`cf3d4821…`→`4741db61…`，813160/2436400 bytes 不变）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/heap-phase/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `7803feeb…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径 panic（`boot_generation.rs:3012` NotFound，exit 101）再以真路径 1 passed。随后按 §352/§361 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟、单次连接；kernel_base=0x401c7000 现取；断点偏移 llvm-nm -a 从当前 kernel `4741db61…` 现取 0xeee22——唯一以 `formal_handle_ordinary_ready_failed` 结尾的符号，与 trap/restore 禁区 [0x25c,0x3d0)/[0x460,0x53c) 不相交；HS 停点读 base 后 delete 且 `info breakpoints` 确认为空；只武装 `formal_handle_ordinary_ready_failed` 一点，**首次命中读 trap frame 即 quit，无 continue 循环**）：op=4、status=22（`KernelStatus::WrongState`）、digest 32 字节 `39071998c0de74b4b70b18c79909cc621ff7c41ed147e8560965c82395fe6032` **与七个 PHASE 候选整段比较全部不等 = 无匹配**（七候选 host 侧独立重算与任务下达七值逐字一致、匹配器正/负例自测通过）；该 digest 整段等于 `BLAKE3("ScriptOS Identity Failure v1\0" ‖ u32le 5 ‖ u32le 22 ‖ u32le 1 ‖ u32le 0)`，即 Identity `Stage::Recovery`(5) 的恢复失败摘要：`KernelStatus::WrongState`(22)、class 1 = `ReadError::Protocol`、detail 0（`identity_raw.rs` `recovery_failure`；Identity 根 ELF 与 §361 相同 `f2c88188…` 未重编）。**本轮只停了第一次 ReadyFailed：它是 Identity 恢复失败，不是 Package 的 Heap 耗尽——§362 的 phase 编号在本轮 guest 上没有任何读数，digest 的任何中间字节不得叫 PHASE**；为什么首个 ReadyFailed 从 §361 的 Package 变为 Identity 恢复失败未查因。Package 耗尽与 Identity 恢复失败均未修复；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动；四份旧 raw 全程 `1f901b29…`/`1890ae93…`/`5b99c81f…`/`5f5ca64f…` 不变，新 raw 前后 sha 不变，私有副本跑后 `b6a01c9b…`。证据 `target/review-2026-09-30/heap-phase/`。**5.3/5.4/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂 5/step 3 再追加 phase u32，host 可分辨 64 次轮询停在哪一阶段（临时§362）**：step 3 是 `poll_step` 末尾共用落点，host 侧 `AnonymousMemory` 以显式 match 记录该落点**进入**的 Phase（Clock=1、Snapshot=2、Start=3、Wait=4、Cancel=5、Take=6、Close=7；Poisoned 不到该落点、不编号），其它返回保持 0；`DrivenHeapError.phase` 仅 exhaustion=5 且 step=3 时取 `heap.last_phase()`，ReadyFailed 摘要在 arm/step 之后追加第 5 个 u32（前缀不变，臂 1–4 与 step≠3 字节不变）。本轮只改 host 源码与 host 测试：guest ELF 未重编、raw 未重签、未跑 QEMU，§361 的 guest 读数仍只有 step=3、无任何 phase 的 guest 读数，任何阶段都不得写成已在 guest 上看到；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 堆末步 step u32 编入签名镜像；guest 读出 step=3（临时§361）**：§360 的第 4 个摘要字按 `verify-formal-abi.sh` 同参编进 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract，不重建其它根）：ELF `e83344da…`→`740787dd…`，其余十根 ELF sha 逐一不变；profile 按脚本 426–470 行同参两次生成 `cmp -s` 逐字节相同后安装 checked profile：`8b56881f…`→`15b74f09…`，页预算按 profile-regen 同一算法实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048；HS/kernel 按脚本 profile 比较之后的块重编（`e725a966…`→`7034d384…`、`5d4c3609…`→`cf3d4821…`，813160/2436400 bytes 不变）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/heap-step/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `5f5ca64f…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具先以不存在路径 panic（`boot_generation.rs:3012` NotFound）再以真路径 1 passed。随后按 §352 同一协议只读硬件断点观察（全 Z1、只读、1234 空闲、180s 墙钟；kernel_base=0x419b6000、偏移 0xeee22 现取，与 trap/restore 禁区不相交；HS 读 base 后 delete 确认空；只武装 `formal_handle_ordinary_ready_failed`，首次命中读 trap frame 即 quit，无 continue 循环）：op=4、status=14、digest `4360fcabe13f139a58f011d40d2d4bb69e10fec80c0d13310645587ba62ae65b` 与七候选中 STEP 3 整段相等——arm=5 下 64 次 poll 停在 step 3（阶段末尾 Pending），与 §353/§357 MM op7 持续 Pending 的读数相容。step=3 只是本次失败读数，Package 耗尽未修复；`HEAP_PROGRESS_LIMIT`/`PACKAGE_CALL_DEADLINE_TICKS` 未动；原三份 raw 全程 `1f901b29…`/`1890ae93…`/`5b99c81f…` 不变。证据 `target/review-2026-09-30/heap-step/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂 5 追加末步 step u32，host 可分辨 64 次轮询停在哪一步（临时§360）**：§352 只能读出 arm=5，仍说不出 64 次 poll 停在哪一步（三种 Pending 与被吞的三态无法区分）。`runtime-native` `AnonymousMemory` 增 `last_step: u32`，`poll_with` 在返回前记录：1=descriptor close 后 Pending、2=TakeResult `WouldBlock`、3=阶段末尾 Pending、4=`Kernel(DeadlineExceeded)`、5=`Kernel(ClockEpochMismatch)`、6=`Kernel(AuditUnavailable)` 或 Transport 携带此三态、7=其它终态返回（含 Idle/Completed/Poisoned），`NativeHeap::last_step()` 转发；`DrivenHeapError` 增 `pub step: u32`，仅 exhaustion=5 时取 `heap.last_step()`、其余臂为 0，`*_with` 包装仍只传 `error`；`bin/package.rs` `fail_with_exhaustion` 仅 `exhaustion=Some(5)` 时在 stage/status/5 之后追加第 4 个 u32（前缀不变），臂 1–4 与其它 stage 字节不变。host `bootstrap_heap` 10 项测试通过（新增 TakeResult 恒 `WouldBlock` 走满 64 次→exhaustion 5/step 2 回归；既有 AuditUnavailable 走满轮补 step 6 断言）；`runtime-native --lib memory` 11 项通过（该模块受 `c4-memory-import` 门控，原样无 feature 命令 0 条 memory 匹配，故带 feature 复跑）；`scriptos-package` RV64 nightly-2026-07-20 check-only 通过。**只有 host 源码能区分末步，step=2 目前只是 host 测试值，无 guest 读数**；guest ELF 未重编、raw 未重签、未跑 QEMU，`HEAP_PROGRESS_LIMIT`=64 与 `PACKAGE_CALL_DEADLINE_TICKS` 未动，**5.3/5.7 不勾选**。

**2026-09-30 armed_key 缺席臂（0xba144）与 transact_anonymous 0xa 立即数（0xfa758）只武装三轮：各 180s 均 0 次命中（临时§359）**：对 §352 同一 raw（sha `5b99c81f…`）两段会话纯 GDB 命令文件协议、one-shot（命中即 printf pc/ra/a0 并读停点 guest 两字节后 quit，不 continue 进循环，0 命中也停）。武装偏移先 llvm-objdump 现核：`preflight_anonymous_view_reservation`（起点 0xb9f42，`armed_key().is_none()` 失败臂 fault.rs:9026–9028）内 0xba144=`4529 li a0,0xa`、ret 在 0xba162；`transact_anonymous`（起点 0xfa38e，至 0xfb362）体内恰两条 0xa 立即数 0xfa648/0xfa758。三轮 HS `_enter_formal_boot_kernel`（0x80200534）均命中读 kernel_base=0x5b877000 后 delete、`info breakpoints` 确认为空；随后只武装 0x5b931144（=base+0xba144，两轮）与 0x5b971758（=base+0xfa758，一轮）各挂满 180s 看门狗收尾，**0 次命中，无 pc/ra，停点 guest 字节核对不适用（ELF 侧 4529 已静态核对）**。父代理对轮 1 武装地址（0x5b971344）的质疑经生成命令文件与 gdb 回显排除，未复跑同地址、按其第二口径改核 0xfa758；该形态 §358 已证能交付停点、本轮无 stop/continue 循环，0 命中不能完全排除 §356 stub 因素但更支持 guest 未经过该 PC。原 raw 前后 sha 均 `5b99c81f…` 不变，三份私有副本终态均 `d23f7f71…` 与既有各轮同值。**命中前不把 armed_key 缺席臂或 0xa 立即数当 Package 64 次耗尽的原因，密钥问题不写成已修复**。证据 `target/review-2026-09-30/armed-key/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 只武装 0xfa328 复跑：5 次命中槽值全 0，无 10；第 5 次后停点不再交付（临时§358）**：按父代理纯 GDB 命令文件两段会话协议（无 Python stop 回调，continue 只在 commands 内）对 §352 同一 raw（sha `5b99c81f…`）复跑。开始时 1234 被上一轮活跃会话占用，该会话退出、端口空闲后执行。HS `_enter_formal_boot_kernel`（0x80200534）命中读 kernel_base=0x5b877000（与 §353/§357 同值）后 delete，第二段武装 kernel_base+0xfa328=0x5b971328，读 u32@($sp+0x264)：**slot 序列 0,0,0,0,0（5 次命中，sp 均 0x5c2d5080），没有 10**；无候选返回地址。第 5 次 in-loop continue 后无更多命中、无错误输出，目标持续运行直到 180s 看门狗杀 QEMU（Remote connection closed）；40 次上限未达，无法区分 guest 真实不再经过该 PC 与 §356 已证的 stub 状态机停止交付，与 §356 纯 CLI 轮 5 命中形态一致，与 §357 的 39×(-1) 口径不冲突（此 5 点非 op7 完成点）。原 raw 前后 sha 均 `5b99c81f…`，私有副本跑后 `d23f7f71…` 与既有各轮同值。证据 `target/review-2026-09-30/return-slot/`。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 槽读点最终读数：MM op7 重试循环 39 次完成全部 -1，无 10；§353 WouldBlock=10 被修正（临时§357）**：对 §352 同一 raw 按 §356 读点口径（u32@($sp+0x264)、`0xfa328` `lw` 执行前、不读 a0）再观察。偏离"只武装 0xfa328"：跨完成边界预装使 guest 冻结（§356），改用 §353 轮已验证的 basic-entry op7 过滤后再武装。basic 283 停点 + slot 39 停点全部交付，**39 次 op7 完成槽值全部 0xffffffff(-1)，无 10**；323 周期后会话死亡（gdb+QEMU stub 快速 stop/continue 缺陷，§356），180s 收尾。**修正 §353：首次 op7 交换槽值 -1 非 WouldBlock，ret-a0=0xa 是过渡值**；"WouldBlock 前最后调用的函数"在可达窗口无答案。原 raw 前后 sha 均 `5b99c81f…`。证据 `target/review-2026-09-30/would-block/`。**5.3/5.7 不勾选**。

**2026-09-30 停点机制排查：纯 CLI 可交付停点；Python stop/原生条件/HS-True 三路均不可靠（临时§356）**：原生条件立即死亡（无交付）；HS True 后 continue 被吞（早 detach，guest 自由跑完 boot，run.raw=`59212f71…`）；纯 CLI（delete+info 验证+hbreak 循环）交付 5 次 u32=0x0 后第 6 次 continue 死亡。跨完成边界预装 0xfa328/0xfa9fe 时 guest 本体冻结 ~+61s（run.raw=`d23f7f71…`）。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 `0xfa32c` 读点：a0 已是 0；`dispatch_anonymous` 无 fp，帧链不可行（临时§355）**：条件与 Python stop 并存时条件被无视，5 次命中 a0=0x0、s0=fp=0x1 后会话死亡；s0 是数据临时寄存器（`0xfa08a slli`），ra 槽 `0x428(sp)`、帧 0x430，fp=0x1 走 `fp-8/fp-16` 首层即未映射。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 ret 处读 a0：a0 不是 `transact_anonymous` 的 Result 判别值（临时§354）**：ret BP（0xfa9fe）5 次命中 ra=kernel_base+0xfa328、a0=0x5c2d52d0=sp+0x250（`0xfa30c addi a0,sp,0x250` 调用参数残留）、s0=0x1；§353 的 a0=0xa 读数不能当状态。5 次后 gdb 停止交付停点、目标冻结。原 raw sha 不变。**5.3/5.7 不勾选**。

**2026-09-30 MM 首次 op7 交换返回 WouldBlock=10，guest 返回位 ecall+4（临时§353）**：对 §352 同一 raw 再做一轮只读硬件断点观察（全 Z1、只读、tcp/1234 空闲、180s、stop cap 30；kernel_base=0x5b877000 现取；原 raw 前后 sha 均 `5b99c81f…`，写盘由私有副本 `mm-pending/run.raw` 承载，跑后 `d23f7f71…`）。断点链全部 llvm-nm/llvm-objdump 现取，不与 `formal_trap_entry`/`formal_restore_leaf` 相交：HS `_enter_formal_boot_kernel`（0x80200534，命中读出 kernel_base 后 disable）→ kernel `formal_handle_mm_capability_basic`（kernel_base+0xe6028，仅 MM 路由；op 过滤用二进制实际字段 u32@(a5+0x28)==7，`formal_handle_mm_capability` 路由器与 `dispatch_layout_memory_control` 同偏移交叉验证；90 次非 op7 调用 op=1/3/5/6/0xffffff00 直接 continue）→ 首次 op=7=`MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS` → `MemoryControlAuthority::transact_anonymous` 唯一 ret（link 0xfa9fe，全函数仅一条 `8082 ret`；该函数无 trap frame 参数，按父代理定案在 ret 读 a0/ra）。读数：**a0=0xa=10=`KernelStatus::WouldBlock`**（ra=kernel_base+0xfa328，调用方 `dispatch_anonymous` 内）。guest 返回位置由该 op7 停点实参给出：ecall sepc=a2=0xbc74a15e=MM link **0x1415e**（MM 全 ELF 唯一 `ecall`，即 `runtime_native::trap::invoke` 的 asm，crates/runtime-native/src/trap.rs:2092），resume=a3=0xbc74a162=link **0x14162**，MM 运行基址 **0xbc736000**（页对齐，两地址均落指令边界，交叉一致）；resume 起 16 字节 `e82e sd a1,0x10(sp)`、`01753713 sltiu a4,a0,0x17`、`177d addi a4,a4,-1`、`00a76433 or s0,a4,a0`。对应 MM registry：`progress_anonymous_operation` 在 `mm_registry_anonymous.rs:1475` `exchange(operation.kernel_request(action)?)`，1477–1489 行把 WouldBlock 收成 `MmSystemMemoryReply::Failed(Pending)`；首次交换 action 按 1470–1474 行循环首项为 Prepare（自唯一一次 op7 观察推断）。WouldBlock 只是观察记录，未修复；**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package 耗尽臂编入签名镜像；guest 读出 arm=5（临时§352）**：§351 的耗尽臂按 `verify-formal-abi.sh` 同参编入 guest，不改任何逻辑。只重建 `scriptos-package`（nightly-2026-07-20、package codegen contract 含 lto=fat，不重建其它根）：ELF `456e2b82…`→`e83344da…`，其余十根 ELF sha 逐一不变；`build-c3-profile-source` 按脚本 426–470 行同参两次生成逐字节相同（48B 公开 provenance fixture 按脚本 420 行 printf 原样执行、只写 `target/review-2026-09-30/package-arm/`）后安装 checked profile：`3adfb56e…`→`8b56881f…`，页预算按 profile-regen 同一算法实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048；HS/kernel 按脚本 profile 比较之后的块重编（`a6fc4560…`→`e725a966…`、`8d98156a…`→`5d4c3609…`，栈大小未动）；`build-c3-raw-image` 按 3022–3082 行同参签出新 raw `target/review-2026-09-30/package-arm/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `5b99c81f…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具按任务要求先以不存在路径实证其真读镜像（`boot_generation.rs:3012` panic NotFound）再以真路径通过（1 passed/0 failed/1079 filtered）。随后按 §348/§350 同一协议做只读硬件断点观察（全 Z1、只读、1234 空闲、11 stop < 40、180s 墙钟收尾；kernel_base=0x5b877000 现取；断点偏移与 trap/restore 禁区不相交）：Ready = **7**；ReadyFailed 去重 **1** 次（frame a0..a5 全读）：op=4、status=**14**=`KernelStatus::ResourceExhausted`、digest 32 字节 `651126391c204ac4462a45380eb69bc590daddbe6ac07c3b8978a49b1cc6447a`；整 32 字节复算 = BLAKE3("ScriptOS Package Failure v1\0"‖u32le 9‖u32le 14‖u32le 5)，即 §351 新三段公式（同一检查器对旧 `42b2349a…` 复算回旧两段公式，自证）；arm（digest 字节偏移 8 的那个 u32，即 a3 低 32 位）= **0x38452a46 = 944056902**，对应耗尽臂 5（`HEAP_PROGRESS_LIMIT` 进度上限走满，同 §304 形态）。ProcessExit **1**（形态同 §350）。arm 只是分类证据：新代码进镜像由整段匹配新公式证明，Package 耗尽本身未修复。§345 旧 raw 全程 `1f901b29…`、§350 raw 全程 `1890ae93…` 不变（写盘由私有副本 `package-arm/run.raw` 承载，跑后 `d23f7f71…`）。七 ≠ 十一，root 身份无证据不判定。**5.3/5.7 保持 `[ ]`**。

**2026-09-30 Package Heap/ResourceExhausted 失败摘要追加耗尽臂 u32（临时§351）**：针对 §350 确认的 Package `fail(Heap=9, ResourceExhausted)` 旧两段摘要分不出失败臂，`bootstrap_heap` 三个驱动循环改出 `*_reporting` 返回 `DrivenHeapError{error, exhaustion}`（1=Allocator、2=provider Pending、3=CapacityExceeded、4=Unavailable、5=进度上限走满，其余错误仍 0 且 status 不变），原 `*_with` 变 `map_err` 包装；`bin/package.rs` `zeroed`/`GlobalAlloc::alloc` 改调 reporting，exhaustion≠0 时 ReadyFailed 摘要在 stage/status 两字后追加该 u32，exhaustion=0 与其它 stage 字节不变，KernelStatus 数值、64 次进度上限、对外 `KernelCallError` 与 dealloc WrongState 均不动。host 侧 9 项 `bootstrap_heap` 测试（含 2 条新分类回归）与 `scriptos-rv64` 两 bin check-only 通过；本轮只改 host 源码，guest ELF 未重编、raw 未重签、未跑 QEMU，已签镜像里的两段摘要不变，新第三字留待下一次真实失败观察。**5.3/5.7 不勾选**。

**2026-09-30 Identity 失败摘要编入签名镜像；本轮 ReadyFailed 是 Package（临时§350）**：§349 的 `recovery_failure` 摘要按 `verify-formal-abi.sh` 同参编入 guest。只重建 `scriptos-identity`（nightly-2026-07-20、identity codegen contract，不重建其它根）：ELF `883887a4…`→`f2c88188…`；`build-c3-profile-source` 按脚本 426–470 行同参两次生成逐字节相同（48B 公开 provenance fixture 只写 `target/review-2026-09-30/identity-class/`）后安装 checked profile：`651426a7…`→`3adfb56e…`，页预算按 producer image plan 实测十一根合计 1681/1340/1659 ≤ 4096/2048/2048 不变；HS/kernel 按脚本在 profile 安装后重编（`34bb297e…`→`a6fc4560…`、`35a4679f…`→`8d98156a…`，栈大小未动）；`build-c3-raw-image` 按 3022–3088 行同参签出新 raw `target/review-2026-09-30/identity-class/formal-c3.raw`（100663296 bytes = `FORMAL_RAW_IMAGE_BYTES`，sha `1890ae93…`；epoch6 boot key 仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读）。formal 夹具按任务要求先以不存在路径实证其真读镜像（在 `boot_generation.rs:3012` panic NotFound）再以真路径通过（1 passed/0 failed/1079 filtered）。随后按 §348 同一协议做只读硬件断点观察（全 Z1、只读、1234 空闲、11 stop < 40、180s 墙钟收尾；kernel_base=0x56027000 现取；断点偏移与 trap/restore 禁区不相交）：Ready = **7**；ReadyFailed 去重 **1** 次——本轮把 frame a0..a5 全读（补上 §348 未读的 guest a5/frame+0x78）：op=4、status=**14**=`KernelStatus::ResourceExhausted`、digest 32 字节 `42b2349ab41af0a1927f407b8e73c67dc57c97c49e53f17ae09c20f791e9ce90`；整 32 字节复算 = BLAKE3("ScriptOS Package Failure v1\0"‖u32le 9‖u32le 14)，即 **Package** `fail(Stage::Heap=9, ResourceExhausted)` 旧两段公式，与 §303/§314 记录的 `42b2349a…` 逐字节同值。按任务口径记录 class（digest 第 3 个 u32）=0x7b407f92、detail（第 4 个 u32）=0x7dc6738e——但 status≠WrongState 且整段匹配 Package 两字公式，这两个字只是该公式摘要的散列字节，**不是** Identity 的类别/细目编号；本轮没有出现 Identity 源的 ReadyFailed，§349 新摘要在 guest 上的实际读数仍未获得。ProcessExit **1**（形态同 §348）。§345 旧 raw 全程 `1f901b29…` 不变；新 raw 前后 sha 不变（写盘由私有副本 `identity-class/run.raw` 承载，跑后 `b93ed17b…`）。七 ≠ 十一，root 身份无证据不判定。**5.4/5.7 保持 `[ ]`**。

**2026-09-30 Identity 恢复失败摘要区分类别（临时§349）**：针对 §348 只能读出 stage=5 + `WrongState=22` 分不出类别的失败摘要，host 可编译的 `identity_raw::recovery_failure(stage, error)` 在保持 `Source(Kernel)` 旧两段公式（`kernel_call_failure_status` 映射 + 前缀/stage 不变）的同时，给其余收成 `WrongState` 的失败在原 stage/status 两字后追加 class/detail 两字：Protocol=1、`Provider(status)`=2/detail=status、Body=3、History=4/detail 按 `creation::Error` 十二项显式编号（Format=1…Membership=12，无 repr 不用 `as u32`）、ObjectBinding=5；`bin/identity.rs` 恢复失败分支改调该函数再走原 `boot_root_ready_failed` 收尾，`fail()` 与其它 stage 不动，无新内核 ABI/错误枚举。host `identity_raw` 8 测试通过、`scriptos-identity` check-only 编译通过；guest 未重编/重签/未跑 QEMU，新摘要尚无 guest 观察。**5.4/5.7 不勾选**。

**2026-09-30 只读硬件断点观察：Ready 7、ReadyFailed 1、ProcessExit 1（临时§348）**：已读 digest 前 24 字节按小端还原，是 Identity `Stage::Recovery=5` + `WrongState=22` 失败摘要的前缀（最后 8 字节未读）。对同一 §345 signed raw（原 raw 跑前跑后 sha256 均 `1f901b29…` 逐字节不变；启动写盘由私有副本 `target/review-2026-09-30/ready-count/run.raw` 承载，跑后 `ff4270d4…`，与 §347 副本同值）与 HS `34bb297e…`、kernel `sos-kernel-formal-c3` `35a4679f…`、固件 `e176b0bb…`，按 `verify-formal-c3-qemu.sh` 95–103 行同一 QEMU 参数另加 `-gdb tcp::1234 -S` 自跑轻量只读硬件断点观察（gdb 17.2、QEMU 11.1.1，1234 预先确认空闲）。符号本次用 `llvm-nm -a` 现取（未沿用旧文档 `0xe4776`）：HS `_enter_formal_boot_kernel`=0x80200534，命中一次后 disable（未 delete）；kernel 是链接基址 0 的 PIE，运行地址=kernel_base+链接偏移，kernel_base=0x51d13000 由 HS 入口停点读 BootKernelTrapFrame+0x100（kernel entry sepc）取得并通过页对齐/高位 VA 校验；kernel ELF 内断言 6 个断点偏移（最小 0xe2718）与 `formal_trap_entry`[0x25c,0x3d0)、`formal_restore_leaf`[0x460,0x53c) 不相交，通过。全程 11 次 stop、全硬件断点、只读（`debugger_wrote_guest_memory_or_registers=false`）：Ready（`formal_handle_boot_root_ready`）**7** 次、ReadyFailed 去重 **1** 次（分派入口与 ordinary 路由各停 1 次，1ms 内同 sepc/status；frame 读 op=4、status 0x16=22=`KernelStatus::WrongState`、sepc=0xa84c66a6）、ProcessExit（`formal_handle_process_exit`）**1** 次；`pm_ready_failed`/`ordinary_process_exit` 0 次。第 7 次 Ready 后约 3s 失败、随即 ProcessExit，之后静默到 180s 收尾（GDB 停顿计入 guest 时钟，时序只记不判）；qemu.log 46 行形态与 §347 逐字一致，锚点后仍无任何 UART 输出。七次 Ready 不是十一根完成：本观察不带 root 身份证据，是哪七根不判定，失败 root 也不判定。摘要 `target/review-2026-09-30/ready-count/summary.txt`。**5.7 保持 `[ ]`**。

**2026-09-30 无断点 180 秒 UART 观察（临时§347）**：对同一 §345 signed raw（运行前后 sha256 均 `1f901b29…` 逐字节不变；启动写盘由私有副本 `target/review-2026-09-30/uart-180/run.raw` 承载，运行后 `ff4270d4…`，保留）与 HS `34bb297e…`、固件 `e176b0bb…`，不用官方 harness（其在 `entering formal kernel` 锚点即退出），按 `verify-formal-c3-qemu.sh` 95–103 行同一 QEMU 参数自跑：墙钟 180s 后仅对该 pid 发 SIGTERM，进程正常退出。`uart.log` 共 46 行/4051 bytes：`entering formal kernel` 出现 1 次（行 45），此后直到 180s 无任何 guest 输出；Ready/ReadyFailed/CryptoReady/PANIC/FAILED/Heap/ProcessExit 计数全部为 0（行 21 RustSBI 横幅含小写 “ready”，与 SoS Ready 事件无关）。只记录看到的行：这不是十一根 Ready，也不是 CryptoReady；静默原因本观察不判定。摘要 `target/review-2026-09-30/uart-180/summary.txt`。**5.7 保持 `[ ]`**。

**2026-09-30 stage-only QEMU 通过（临时§346）**：官方 `crates/boot/verify-formal-c3-qemu.sh` 对 §345 signed raw（`1f901b29…`，100663296 bytes）与 HS `boot-formal-c3`（`34bb297e…`）跑 stage-only QEMU（QEMU 11.1.1、timeout 60s，固件 `rustsbi-prototyper.bin` `e176b0bb…` 为既有产物未重建）：exit 0，锚点 `formal C3 QEMU stage-only/pass: authenticated source + private owner installed`，日志 `target/review-2026-09-30/formal-raw/stage-only.log`；harness 在临时目录私有副本上运行、退出即删，原 raw 运行前后 sha256 逐字节不变，无残留 qemu 进程。该脚本只检查这一行锚点即退出，不是十一根 Ready：只证明 authenticated source + private owner installed 进入 formal kernel，没有十一根 Ready、没有 CryptoReady。**5.6/5.7 不勾选**。

**2026-09-30 C4 signed raw 回读（临时§345）**：官方 `build-c3-raw-image` 按 `verify-formal-abi.sh` raw-image 段（3022–3088 行）同一参数重建 signed raw：前置核对十一根 ELF、HS `boot-formal-c3`（`34bb297e…`）、kernel `sos-kernel-formal-c3`（`35a4679f…`）、Package ELF（`456e2b82…`）与 checked profile（`651426a7…`）逐字节同 §344；既有外部测试 boot key（`…epoch6-boot.der`）仅经 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 传路径，字节未读取、未复制、未新造。新 raw `target/review-2026-09-30/formal-raw/formal-c3.raw` 100663296 bytes（= `FORMAL_RAW_IMAGE_BYTES`）sha256 `1f901b29362dac093aeb57441c196163e62bf2399eb31b4315df09704222b06b`；`target/review-2026-09-16*`/`target/review-2026-09-22*` 旧镜像未触碰。随后按脚本 3086–3088 行同一命令（stable RUSTC/CARGO、`RUST_MIN_STACK=67108864`、features `formal-c3,c4-memory-import`）跑 `formal_signed_raw_image_passes_kernel_root_semantics`：roster 认证 slot header→payload/bundle 校验→`verify_boot_root_plans` root 语义准入，`1 passed; 0 failed`。日志 `target/review-2026-09-30/formal-raw/{build-raw,kernel-test}.log`。不是 QEMU、无十一根 Ready。**5.3/5.6/5.7 不勾选**。

**2026-09-30 正式脚本前缀通过（临时§344）**：官方 `crates/boot/verify-formal-abi.sh` 在 §343 新 checked profile（仍 `651426a7…`）上完整运行至缺 key 预期终点：host（default 与 c4 feature 两组 `--lib --release`）、cross（none-elf check、`scriptos-rv64` 十一根重建）、profile 整代 `cmp -s`、HS 栈与 kernel ELF/反汇编/调用图门、十一根 Native call-depth、debt（`architecture debt did not increase`）、rustfmt 与 `git diff --check` 全部通过后打印 `formal ABI host/cross/ELF/debt enforced gates passed`；HS `boot-formal-c3`（813160 B，`34bb297e…`）与 `sos-kernel-formal-c3`（2436400 B，`35a4679f…`）在 profile 比对成功后按脚本重编，`scriptos-package` 复现 `456e2b82…`。该行之后仅因 `SCRIPTOS_C3_BOOT_SIGNING_KEY` 未设置 exit 2；未签 raw、未跑 QEMU、无十一根 Ready。日志 `target/review-2026-09-30/formal-prefix/verify.log`。**5.3/5.6/5.7 不勾选**。

**2026-09-30 checked profile 整代重生（临时§343）**：官方 `build-c3-profile-source` 按 `verify-formal-abi.sh` 同一 CLI（本次重建的十一根 ELF、`--stack-bytes 131072`）整代重生并替换 `machines/qemu-virt-m1-profile.rs`，第二次生成 `cmp -s` 逐字节通过。11 个 role 各仅 plan/context/image-bytes/revision 四个 digest 变化（128KiB 栈与当前源码所致），handle/ready digest 不变；旧 Package 局部补丁作废。按 kernel blueprint 准入口径实测每根 virtual/preserve/resident 均在 1024/1024/1024 内，workspace 合计 1681/1340/1659 ≤ 4096/2048/2048；Package 2MiB heap 是 NativeHeap→MM 运行期匿名记账，不在 image plan。未签 raw（`SCRIPTOS_C3_BOOT_SIGNING_KEY` 未设置）、未跑 QEMU、无十一根 Ready。**5.3/5.6/5.7 不勾选**。

**2026-09-22 复核优先（临时§341–342）**：已修复缺 Ed25519 严格验签、历史 policy 被误当当前 trust、完整 Native 验证未进入 Entry 三处问题。Package 现在通过原 MM-backed heap 保留完整对象，并调用共用 Native content/profile/ELF 核心；实际 RV64 ELF 零运行时重定位，完整调用图 116096 bytes，Native 根统一预算改为128KiB。当前两包的同工具链 host heap 探针峰值15页，2MiB arena 可容纳；这不代签真实 MM/Ready。下一步须按新 ELF/栈/heap 成本核对并重生成整代 profile，现 checked profile 仍是旧工件。无断点120秒只有进入 formal kernel 的 UART 证据；不由旧断点时间差直接选抢占或增加100ms。**5.3/5.6/5.7 不勾选**。

**2026-09-22 当前切片（要定的是就绪抢占，不是到点抢占，临时§340）**：设备中断把 RNG 标成 Ready 后仍回到正在跑的 root。等到 deadline 再抢占，`wait_device` 会变 `DeadlineExceeded`，RNG 走 `Cancelled` 并 reset，还是没有第二次 Success。两条：中断就绪时切到 RNG，`1_000_000` 不动，kernel 变了所以重签，policy epoch 不动；或连同“调度余量不在这 100ms 里”一起改 ceiling。§336 晚 21130，§332 另一次晚 44930，没有一个已知够用的新数字。**5.7 不勾选**。

**2026-09-22 当前切片（100ms ceiling 和 idle-only timer 选不出改法，临时§339）**：第二次填后 describe 仍晚 21130 tick。RandomInterface v1.1 / D125 把单次 source 封在 100ms，调度余量在 400ms，改数字要新 machine generation。调度文档把首次 timer 限制在 idle，不抢占正在运行的 root。direct handoff 不在 production composite，M1 明确不验收。yield 也到不了 RNG。两条都要你定：按现有 WaitCore 抢占，或连同那句调度余量一起改 ceiling 并重新签名。在此之前不改代码。**5.7 不勾选**。

**2026-09-22 当前切片（Entropy 等待后从下一个 slot 找 Ready，临时§338）**：§337 写反了。`formal_handle_ordinary_invocation_wait` 用 `preflight_formal_next_ready_target`，从当前 slot 的下一个开始，不从 0 开始。root 按 index 顺序占第一个空槽，Package 是 Entropy 的下一个。RNG 要绕一圈才到。一次 yield 也走同一个扫描，中间还有 Ready 就不会到 RNG。100ms 在 `invoke_start` 时已经固定。不加大常数，也不加抢占。**5.7 不勾选**。

**2026-09-22 当前切片（2.1ms 超时不是 Ready 的 Package 压过 RNG，临时§337）**：同一笔 §336。attempt 还剩 1625070 tick，没有截断。Ready 扫描取最低 thread slot；root 按 index 顺序占第一个空槽，所以 Ready 的 RNG 先于 Ready 的 Package。PM 进 `sleep_until` 后不是 Ready。Package 里让出只在它正占着 CPU 时有用，这次没证明这一点。剩下两条还没定：抢占当前 root，或改已封存的 100ms。**5.7 不勾选**。

**2026-09-22 当前切片（snapshot 之后取样，第二次 describe 仍晚 21130 tick，临时§336）**：新 raw `a91d3006…`。两次都给满 `0xf4240`，attempt 没有截断。第二次从取样到填后 describe 1020900 tick，`a0=1`，状态 8，晚 21130 tick。停点只比 implied now 晚 230 tick。这次没有把 1020900 拆成投递和设备等待。不从这笔数加大 `1_000_000`。抢占、Pending 轮询让出、改已封存 ceiling，都还没定。**5.7 不勾选**。

**2026-09-22 当前切片（100ms 改到 snapshot 返回之后取样，临时§335）**：source endpoint 的 `maximum_call_ticks` 是 1_000_000，attempt deadline 放进 invoke 会被内核拒绝。snapshot 字节里的 attachment 用 attempt deadline；snapshot 系统调用仍用取样前的 `earlier(now+1_000_000, attempt)`。snapshot 返回后再取一次 `now`，invoke 和 `SourcePending` 用这个新的 100ms。RNG 不改。常数和 policy epoch 不改。ELF 仍会变。**5.7 不勾选**。

**2026-09-22 当前切片（现有契约选不出第二次 batch，临时§334）**：抢占运行中的 root 是调度文档明确后置的扩展。把晚到的 `wait` Success 改成 `DeadlineExceeded` 只会让 RNG 走 `Cancelled` 并 reset，仍然没有第二次 batch。`DescribeLocalWindow` 必须带未过期的有限 deadline，不能改成 0。heap 的 64 次 Pending 轮询不让出，但 D131 的 yield 不覆盖它，这次也没点名是谁占着 CPU。三条路都还没定：抢占、在 Pending 轮询里让出、或改已封存的 100ms。**5.7 不勾选**。

**2026-09-22 当前切片（再停 receive 后第二次 describe 成功，临时§333）**：这不是 §332 那次。第二次选择到 receive 553790 tick，设备等待 68490 tick，填后还剩 369800 tick。`formal_checked_sbi_time` 只在 resumable idle 里编程；invoke start 唤醒后仍回到调用方。运行中的 root 不会在别人的 deadline 上被抢占，所以 100ms ceiling 在那段时间里不被执行。要就这点做抢占，还是改 100ms 的起算或数值，都还没定。**5.7 不勾选**。

**2026-09-22 当前切片（同一次启动里第二次 100ms 全额给了，仍然晚 44930 tick，临时§332）**：attempt `0x10e0b860` 比第二次选择晚 1661620 tick，没有截断。第二次从选择到 `wait` 返回 1044720 tick，返回 `a0=0` 时已晚 44930 tick，填后 describe 状态 8。第一次填后还剩 140340 tick。还没把这 1044720 拆成投递和设备等待。先不改起算点，也不加大常数。**5.7 不勾选**。

**2026-09-22 当前切片（§330 的 773604 是减法错误，临时§331）**：同一 JSON 重算。第二次加法到紧挨着第二次 `wait_device` 的那次 receive 是 510980 tick，不是 773604。第一次是 747860。另一次启动的设备等待是 89840 和 63380 tick；那一次第二次返回时还剩 420820 tick。§329 那次返回晚 60740 tick 是另一次启动，不能和这 510980 相减。先不改 100ms 的起算点。下一步是同一次启动里同时看到 deadline 选择和填后 describe。**5.7 不勾选**。

**2026-09-22 当前切片（第二次等待成功时 deadline 已过，临时§329）**：同一 raw `fc4fba0f…`。第二次 `wait` 返回 `a0=0` 时，time `0x1181c5fc`，deadline `0x1180d8b8`，已晚 60740 tick。填后 describe 再晚 6710 tick，状态 8。第一次填后检查还剩 119800 tick。不能从这笔预算里再切一块给 describe。下一步需要取舍：加长 `ENTROPY_SOURCE_BATCH_DEADLINE_TICKS`（改 policy 并重新签名），或接受这次错过。不在内核里把晚到的设备唤醒改成超时，那也得不到第二次 Success。**5.7 不勾选**。

**2026-09-22 当前切片（第二次 Unavailable 是填完后的 describe 超时，临时§328）**：同一 raw `fc4fba0f…`。不停第一个 describe 时，第二次 commit `a2=5`，`ra` `0x1e68`。`0x1e56` 为 0。填后 describe 的 `0x2168` 第二次 `a0=1`，结果 `+0xc` 为 `KernelStatus::DeadlineExceeded`（8）。§327 的两次 Success 只在停在 `0x1d78` 时出现，不算这条路径。下一步：同一 deadline 覆盖 fill 和第二次 describe；修复必须在这块签名镜像上、不再打断 describe 时让第二次 describe 仍是规范成功。不改 deadline 数值、不抬 120s、不抬 heap。**5.7 不勾选**。

**2026-09-16 当前切片（第二次 Unavailable 跳过 reset，临时§325）**：`c4-epoch7-120s-describe-budget-hs-unav/` tag first。`0x1dc2` / `0x1e44` **0**。第二次仍 `0x1e64` Unavailable。`ensure_operational` 过了。下一步：execute 内层 describe invoke `0x1d78` 的 `a0`（0=Ok/window vs KernelStatus）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（RNG 两次 commit：Success 然后 Unavailable，临时§324）**：`c4-epoch7-120s-describe-budget-hs-rng/` tag first。`0x2d7a` **2 命中**：29.097 s Success epoch/seq 1/1（`0x21ca`）；29.261 s Unavailable（`0x1e64`）。`0x1e64` 是 describe/window 失败与 `reset_transport` 后 Unavailable 的共享 jal。仍 Heap/14。下一步：第二次 Unavailable 有没有走过 `reset_device` `0x1dc2`。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（一次 ingest，不是 CryptoReady，临时§323）**：`c4-epoch7-120s-describe-budget-hs-ing/` tag first。`0xf3e` reap 一次（28.873 s）然后 `0xbfa4` ingest 一次（28.884 s）。第一批只是 pair_start → DegradedNoEntropy。§322 两次 start vs 这一次 reap：第二次 fill 没被 reap。仍 Heap/14。下一步：RNG `entropy_source_reply_commit`（`0x2d7a`）几次。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（两次 start_source invoke 都是 Ok/Pending，临时§322）**：`c4-epoch7-120s-describe-budget-hs-src/` tag first。`0x2edc` 两次 `[sp+0x188]` tag **0**（Ok），Invocation gen 1/2。`0x196a` 仍 0。仍 Heap/14。下一步：`ingest_batch` `0xbfa4` 有没有吃到字节。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（Entropy 启了 source fill、从未 install，临时§321）**：`c4-epoch7-120s-describe-budget-hs-ent/` tag second。`0x3ca4` **2 命中**（28.487 / 28.636 s）；`0x196a` **0**。仍 Heap/14。下一步：两次 `start_source` 的 invoke 回什么（`0x2edc` Result tag）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（Entropy 从未 `fault.arm`，临时§320）**：`c4-epoch7-120s-describe-budget-hs-arm/` tag first。`0x9176a` 与 `0xba9e8` **0 命中**（含非 ASID-7）。Entropy Ready 28.3 s 已 late-arm。仍 Heap/14。Ready ≠ CryptoReady。下一步：Entropy Native 在 Heap/14 前有没有进 `install_boot_fault_key`（`0x196a`）或 `entropy_source_invoke_start`（`0x3ca4`）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（WouldBlock 生产者是 `armed_key().is_none()`，临时§319）**：`c4-epoch7-120s-describe-budget-hs-key/` tag first。第一次 ASID-2 命中 **`0xba144`**（`a0=0`），3 ms 后才是 `0xfa758`。Entropy Ready 早已发生；Ready ≠ key armed。仍 Heap/14。下一步：Entropy 在 Heap/14 前有没有走进 `fault.arm` / `dispatch_formal_boot_fault_key_install`（ASID 7）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（kernel WouldBlock 是 Reserve preflight `0xfa758`，临时§318）**：`c4-epoch7-120s-describe-budget-hs-kwb/` tag second。第一次 ASID-2 命中 **`0xfa758`**（`prepared()` 回 WouldBlock、Reserve 不落墓碑），`s8=10`。`0x10297e` 与 `0xfa648` **0 命中**。仍 Heap/14 `42b2349a…`。MM probe 0。下一步：`prepared()` 里谁回了 10——源码指向 `preflight_anonymous_view_reservation` 的 `armed_key().is_none()`（ELF `0xba144`）。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（MM Prepare 回 WouldBlock，临时§317）**：`c4-epoch7-120s-describe-budget-hs-mm/` tag first。内联 `0x19de`：Prepare 交换 **WouldBlock=10** → `0x1934` Failed(Pending)。排序扫描 0 命中。`ra=0x1900` 钉 Prepare 不是 Commit。kernel-only 仍 Heap/14。下一步：kernel `transact_anonymous` 第一次 WouldBlock 是哪条臂（`observation()` PreparePending vs 已有 PreparePending vs preflight），**不要**武装 422 次 MM probe。不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（第一次 Take 是 Failed(Pending)，s5==0，临时§316）**：`c4-epoch7-120s-describe-budget-hs-heap/` tag first。第一次 ReserveAnonymous Take **Failed(Pending)**（OperationId 5）。`0x8b6` 上 `s5==0`，64 步耗尽。**但**观察器在 `s5!=0` 时也停了 63 次，Take 不是无税。kernel-only 轻量仍 Heap/14，所以 64 步不够是生产事实。下一步：MM 侧第一次 Prepare/Commit 为何 Pending（不要再停 64 次循环），不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（kernel-only 仍是 Package Heap/14，临时§315）**：`c4-epoch7-120s-describe-budget-hs-light/` tag first。无 user BP。七根 Ready 后 Package Heap/14 `42b2349a…`，无 raw-store `[2,22,32]`。Occupied kernel-only 是 Heap/15，因为 describe 7 先杀死 raw-store。ceiling=1 让 describe Ok，Package 走到 `HEAP_PROGRESS_LIMIT=64`。下一步：命名生产路径上 64 步为何耗尽（先看第一次 ReserveAnonymous Take），不抬常数。**5.7 不勾选**。

**2026-09-16 当前切片（ceiling=1 describe 是 Ok，临时§314）**：HS 进 kernel。raw-store text `0x800ec000`（非 Occupied `0x87759000`）。tag second-corrected：ASID 6 三次 describe `0x800f2950` 均为 **Ok**（a0=0，窗 `e7804069…` 与 ELF 一致，长度 `0x1000`），`fail_after_ready` 0 命中。七根 Ready 后 Package Heap/14 `42b2349a…`。下一步：kernel-only 轻量 GDB（不武装 describe），看生产死亡是否仍是 Heap/14。**5.7 不勾选**。

**2026-09-16 当前切片（HS+kernel 已对 ceiling=1 profile 重建，临时§313）**：新 raw `86316410…`；HS `85de9e05…`；kernel `ff5a2dbb…`；plan digest `cd3677f7…` ≠ Occupied `4692e5f1…`。SOSBCTL1+32 仍 `8f40bb91…`（与 `b8ec02cf…` 同）。frozen/layout16/Occupied/`b8ec02cf…` 未覆盖。Ready 仍 `0xe4a54`，helper 仍 `0x15f264`，HS entry 仍 `0x80200534`。下一步：轻量 GDB，UART 须进 kernel，describe `0x6950` 不得是不容忍的 7。**5.7 不勾选**。

**2026-09-16 当前切片（HS 拒新 raw：machine-policy digest，临时§312）**：轻量 GDB tag first，UART `FAILED at protected-store`，未进 kernel，describe `0x6950` 0 命中。SOSBCTL1+32：新 raw `8f40bb91…`，frozen/layout16/Occupied 均为 `902458b9…`。HS `29a1094e…` 与 Occupied kernel 仍编进旧 profile。下一步：按官方 recipe 重建 HS + Occupied-helper kernel（现 profile），再新路径签名 raw；不覆盖 frozen/layout16/Occupied/`b8ec02cf…`。**5.7 不勾选**。

**2026-09-16 当前切片（ceiling=1 新路径签名 raw，临时§311）**：官方十一根 Native ELF + `build-c3-profile-source` + `build-c3-raw-image`。新 raw `target/review-2026-09-16/c4-epoch7-120s-describe-budget-raw/formal-c3.raw` `b8ec02cf…`。kernel 仍 Occupied `1b2d4691…`，plan digest 仍 `4692e5f1…`。profile `a023a92a…` 与 Occupied `4bc62fff…` 不同；raw-store/Package/Identity Buffer Borrow `maximum_operation_budget` 八处 0→1。frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…` 未覆盖。guest 未跑。下一步：轻量 GDB，describe `0x6950` 不得是不容忍的 7。**5.7 不勾选**。

**2026-09-16 当前切片（host Borrow ceiling 0→1 已落地，临时§310）**：raw-store / Package / Identity encode+policy 按 block 先例改为 1。kernel `descriptor_budget` 4/4：1 能 describe，0→BudgetExceeded，2 过不了 policy。ready-fact pin 随 Package/Identity 规则改为 `7fb22e61…`（live 打印一致）。Occupied kernel / helper / 窗 / 签名镜像未动。guest 仍是旧 Native ELF（ceiling 0）。下一步：官方重建十一根 Native ELF + profile source + **新路径**签名 raw（kernel 仍 Occupied `1b2d4691…`），不覆盖 frozen `3dc4260c…` / layout16 `de464f53…` / Occupied `33dcaaf7…`。**5.7 不勾选**。

**2026-09-15 当前切片（describe 7 是 grant BudgetExceeded，临时§309）**：源码唯一，不跑 GDB。`route_buffer_describe_local_window` 在 `describe_local_bulk_buffer` **之前** `permits(BUFFER_READ, now, 1, …)`。`raw_store_service` Borrow 附件 `operation_budget_ceiling: 0`，`restrict` 把 minted grant 收成 0，`1 > 0` → **BudgetExceeded** → 7。窗口 `provider != binding.provider()` **走不到**。resolve 要 BUFFER_READ，附件 rights 含 READ，不是 RightsDenied。税路径 deadline 先返回 8（§303）。先例：2026-09-08 block encode+policy ceiling=1。下一步须授权：raw-store（及同一缺口的 Package/Identity）wire+policy 0→1，重建 profile/ELF/签名 raw。不改 Occupied helper，不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（生产死亡是 describe OperationDenied=7，临时§308）**：`c4-epoch7-120s-occupied-borrow-describe-fail/` tag **second**。describe Result `0x6950`：**Kernel(OperationDenied=7)**，不容忍。`fail_after_ready` ra = text+`0x69c2`（describe）。然后 `[2,22,32]` + Package Heap/15 `cd84b16c…`。guest bytes 与 ELF 一致。tag first 是税（0 命中、Heap/14）。Occupied helper / reply 17 **不在生产死路上**。下一步：为何 `DescribeLocalWindow` 回 7（grant RightsDenied/BudgetExceeded/Revoked 或 `describe_local_bulk_buffer`）。不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（生产路径到不了 reply_commit，临时§307）**：`c4-epoch7-120s-occupied-borrow-prod-commit/` tag **first**。raw-store Ready 后只武装 `0x12320`（ASID 6）。**0 命中**。仍是 `[2,22,32]` + Package Heap/15 `cd84b16c…`。Occupied helper 不在这条死路上。ELF 候选：`describe_runtime_buffer` `0x6950` 不容忍 OperationDenied=7 → `0x69ba` `fail_after_ready`。下一步：Ready 后武装 describe Result `0x6950` + `fail_after_ready` `0x3e4a`，读 status 和 ra。**5.7 不勾选**。

**2026-09-15 当前切片（轻量 Occupied 生产死亡仍是 Heap/15，临时§306）**：`c4-epoch7-120s-occupied-borrow-light-death/` tag **first**。只武装 kernel Ready / ReadyFailed / ProcessExit-continue / gate / idle。七根 Ready 后 1.4s：raw-store ASID 6 **`[2,22,32]`**（`fail_after_ready`），然后 Package Heap/**15** ProcessExiting `cd84b16c…`，再 PM `[2,16,6]`。这是 §293/§294 形状，不是 §303 的 Heap/14。§303 第一次 reply **DE=8** 是 serve 观察器税；Occupied helper **未在无用户态 BP 的路径上改变死亡**。下一步：raw-store Ready 之后只武装第一次 `reply_commit`（ASID 6），读生产路径的 commit 状态（17 vs 7 vs 其它）。不加长窗。**5.7 不勾选**。

**2026-09-15 当前切片（Reserve 信封是 Reserved，不是 Pending，临时§305）**：`c4-epoch7-120s-occupied-borrow-mm-pending/` tag **second**。Package 第一次 ReserveAnonymous id 2 Take：**transport=0 / provider Success / `Reserved { reservation=0x100000007, gva=0x88ce0000 }`**。MM Pending 五站在该 constructor 之后才武装，**0 命中**。随后 CommitAnonymous id 3 开工；Identity Recovery/WrongState `0ff59993…` 收代。tag first 同样是 Reserved（解码器用错 OperationId）。未授权 tag **third**：同一 Take 是 **Failed(Pending)**，constructor 重放 id 2 一次，MM 五站仍 0 命中（武装晚于第一次 progress），仍是 Identity `0ff59993…` 收代。§304 的 13× Reserve Pending 是 package-heap 64 个 invoke 停点烧掉 0.1s 窗。下一步：轻量 ReadyFailed-only。**5.7 不勾选**。

**2026-09-15 当前切片（Package Heap/14 是 `HEAP_PROGRESS_LIMIT` 耗尽，临时§304）**：`c4-epoch7-120s-occupied-borrow-package-heap/` tag **second**。`allocate_zeroed_with` **arm 3**：PC `0x1030`、`s5==0`。`fail(9,14,0)`，digest `42b2349a…`。13× ReserveAnonymous id 2。信封当时没读。§305 用信封推翻「生产路径一直 Pending」。冻结/layout16/Occupied 未动。**5.7 不勾选**。

**2026-09-15 当前切片（第一次 reply 不再是 17，是 DE=8，临时§303）**：Occupied raw `33dcaaf7…` GDB serve `c4-epoch7-120s-occupied-borrow-serve/` tag **second**。第一次 `raw_store_reply_commit` **DE=8**（容忍），无 `[2,22,32]`。Package Heap/14 `42b2349a…` 由 §304 钉成 arm 3。冻结 `3dc4260c…` / layout16 `de464f53…` 未动。**5.7 不勾选**。

**2026-09-15 当前切片（Occupied kernel 已打进新 raw，UART-only 不能判别 17，临时§302）**：新 ELF `1b2d4691…`（2436392 B）打进新路径 raw `target/review-2026-09-15/c4-epoch7-120s-occupied-borrow-raw/formal-c3.raw` `33dcaaf7…`，plan digest `4692e5f1…` ≠ layout16 `08f8e58b…` ≠ frozen `ca02c475…`。冻结 `3dc4260c…` / layout16 `de464f53…` 未覆盖。UART-only 私拷 `e3623e8f…`：C4 名字空间与死亡盘 `ad01b019…` 相同。§303 用 GDB 钉死第一次 reply 是 8 不是 17。**5.7 不勾选**。

**2026-09-15 当前切片（Occupied Borrow helper 已落地，临时§301）**：`preflight_borrowed_request_attachment` 现在也认 `Occupied { object, Borrowed(scope) }`；Reserved 臂 fail-closed 不变；仍不看 deadline/revocation。host `borrowed_request_attachment_survives_delivery` 与 `delegate_consumes_depth_and_borrow` 独立复跑通过。未改 `prepare_reply`、raw-store 容忍集、`PACKAGE_CALL_DEADLINE`。§302 已把 helper 打进新 raw。**5.7 不勾选**。

**2026-09-15 当前切片（Reply 17 是 Receive 之后仍按 Reserved 查 Borrow，临时§300）**：C4 reply `is_pending` 块复用了 Receive **前**的 `preflight_borrowed_request_attachment`（只认 `Slot::Reserved { published: true, Borrow }`）。`commit_bounded_receive` 对 bulk 已 `commit_request_attachment_delivery`：Reserved→**Occupied**。guest Receive Ok 208B 之后槽已是 Occupied，helper 空选 → **17**。不是 grant 过期（该函数不看 deadline）。host `prepare_reply` 过期是 **DeadlineExceeded**（trap Ok，raw-store 吃 8）。即使 describe 不 DE，reply 仍会 17。加长 `PACKAGE_CALL_DEADLINE`、raw-store 容忍 17 都不对。拟修：helper 在 post-delivery 也认 `Occupied { Borrowed(scope), object }`。§301 已落地 helper。**5.7 不勾选**。

**2026-09-15 当前切片（17 来自 `preflight_borrowed_request_attachment` `0x9b046`，临时§299）**：`c4-epoch7-120s-layout16-preflight-stale-line/` tag **second** 确认（first 同形，epilogue `ra=0x47bda04a`=`kernel_base+0x9b04a`）。describe DE → `bulk_buffer_for_invocation` `0x9aff2`（Ok(Some)，源码 Err 只有 2/7）→ **`capability::preflight_borrowed_request_attachment` `0x9b046`** → epilogue `0x9a4ce` **s5=17** → handler `0xea86a` s4=17 → user-mode commit 17 → `[2,22,32]` → Package Heap/15 `cd84b16c…`。`0x9b19a` / `0x9b066` / `0x9af64` **0** 次。盘 `ad01b019…`。冻结 `3dc4260c…` 未动。host 过期 reply 是 DE。§299 当时把 17 说成 grant 过期，§300 更正。不改 production、不加长窗、不容忍 17。**5.7 不勾选**。

**2026-09-15 当前切片（StalePermit 来自 preflight 臂 `0xea86a` / s4=17，临时§298）**：`c4-epoch7-120s-layout16-reply-arm-live/` tag **second**（first 是 Identity Recovery 分叉）。describe DE @68.803 → 插入四臂（user SATP **未**读 kernel VA）→ **唯一**命中 `preflight_formal_active_provider_reply_into: Err` @`0xea86a` / `0x47c2986a` @68.810，**s4=17**，guest `9720ffff`=ELF，satp raw-store `0x8000600000047ce8`，window=true；bulk / `!current_is_exact` / revalidate / wake-batch **0** 次。user-mode commit StalePermit @68.811（`error_tag_word=0x1100000000`）→ `[2,22,32]` → Package Heap/15 `cd84b16c…`。盘 `ad01b019…`。冻结 `3dc4260c…` 未动。host `ipc_core` 过期 reply 是 **DeadlineExceeded**；guest formal preflight 回了 **17**。不改 production、不容忍 17、不加长调用窗。下一步：preflight **里面**哪条 `return StalePermit`。**5.7 不勾选**。

**2026-09-15 当前切片（describe DE 之后才装四臂：second Aborted，其余 Identity Recovery，临时§297）**：`c4-epoch7-120s-layout16-reply-after-describe/` 五次。`second` 打到 §294 形状的 describe **DE=8**（raw-store satp `0x8000600000047ce8` @67.341s），`kernel_base=0x47b3f000`（Ready `0x47c23a54`−`0xe4a54`）正确，但在 **user SATP** 上 `memory()` kernel VA → `MemoryError`，观察器误当成字节不匹配并 abort，**未插入** kernel 臂、未见 commit。first/third/fourth/fifth 是 Identity ReadyFailed **Recovery / WrongState=22** digest `0ff599933d50049b0f46d85994ecf56c79a87900c9cf1eb2b5a632cf72b42751` = `BLAKE3("ScriptOS Identity Failure v1\\0"‖u32le 5‖u32le 22)`；`identity.rs` 的 `_` 臂：`recover()` 不是 `Source(Kernel(_))`（Body / Provider / Protocol / History / ObjectBinding）。UART-only / §293 仍是 Package Heap/15，Identity 未启动——这条是调试器下更常见的分叉，不是无 GDB 的 5.7 死因。冻结 `3dc4260c…` / 签名 `de464f53…` 未覆盖。不改 production。下一步：同一延迟装臂，**禁止**在 describe 停点读 kernel VA。**5.7 不勾选**。

**2026-09-15 当前切片（reply StalePermit 四臂：本切未复现 commit，临时§296）**：`formal_handle_provider_capability_reply` 四条互斥 Err 臂已在 ELF 上钉死（preflight `0xea86a`/s4、bulk `0xea894`/s8、`!current_is_exact` 硬编码 `li a0,0x11` @`0xea9b6`、revalidate `0xea9f6`/s0）。guest 11 次 **0** 次 `describe`、**0** 次 user-mode `reply_commit`、**0** 次 raw-store ASID 6、**0** 次 status 17。先装 kernel 臂会停到别的 root 的 preflight **DE=8**（ASID 2/4/5），调试税把 §294 形状打没。不改 production。下一步：只在 user-mode describe DE **之后**才装这四臂。**5.7 不勾选**。

**2026-09-15 当前切片（DescribeSession 信封 deadline 在 Receive 时仍剩 3.6ms，临时§295）**：tag **third** 读 `RECEIVE_BYTES`（revision 2）：operation **DescribeSession=1**，envelope deadline epoch 1 / `698,459,720`，receive-path `clock_now` epoch 1 / `698,423,590`，**already_expired=false**（+36,130 ticks = +3.613 ms）。随后仍是 describe **DeadlineExceeded** → reply_commit **StalePermit** → `[2,22,32]`。窗口是在 Receive 之后的 provider 路径里耗尽的，不是进门前已过期。wait 自身 0.1s 窗在返回 Ok 时已过 1.78s guest ticks（内核按 readiness 唤醒、未按 wait deadline 截断）。不改 production、不加长 `PACKAGE_CALL_DEADLINE`。**5.7 不勾选**。

**2026-09-15 当前切片（raw-store 第一次请求：describe DE → reply_commit StalePermit，临时§294）**：layout16 新 raw `de464f53…` 上钉死 `fail_after_ready`。不是 wait/receive 循环。**第一次** Receive 之后：`describe_runtime_buffer` 返回 `DeadlineExceeded=8`（该点容忍，映射 `Cancelled`），紧接着 `raw_store_reply_commit` 返回 **`StalePermit=17`**（不容忍：只吃 8/9/3/18）→ `fail_after_ready` → `[2,22,32]`。deciding tag **third**；first 同 StalePermit 但观察器在 ProcessExit 崩了；second 在 describe 冷路径以 `OperationDenied` 死（未装 describe 臂）。Package Heap/15 仍是连带。未改 production。下一步：Receive 当时 envelope.deadline 对 now。**5.7 不勾选**。

**2026-09-15 当前切片（layout16 新签名 raw 的 guest：Memory/14 消失，Package Heap/15，临时§293）**：新 raw `de464f53…`（SOSKERN1 digest `08f8e58b…`=layout16 ELF）上轻量观察，guest Ready/gate 字节与 ELF 一致。七根 Ready `pm, mm, audit, block, rng, entropy, raw-store`（text 身份与冻结 light 相同）。**Package Memory/14 `c1f88bf2…` 不再出现**。新失败：Package ReadyFailed **Heap / ProcessExiting=15** digest `cd84b16c…`；其前 raw-store `ProcessExitDeclare [2,22,32]`=`fail_after_ready`（WrongState / RuntimeState），其后 PM `[2,16,6]` 然后 `generation-terminal-idle`。Identity/Credential/assembler 未 Ready 也未 ReadyFailed。CryptoReady 仍 0 次 fault-key reply。盘终态 `ad01b019…`（RecoveredOpen）与无 GDB UART-only **逐字节相同**，不同于旧 kernel 的 `8dfde2df…`；冻结 `3dc4260c…` 未动。120s 不是约束（ceiling ~150s，剩 ~62s）。**5.7 不勾选**。

**2026-09-15 当前切片（layout16 kernel 必须进新签名 raw，临时§292）**：§290/§291 把 `MAX_LAYOUT_MAPPINGS` 8→16 并只重建了 host ELF `6bf2d158…`，仍用签名 raw `3dc4260c…` 做 guest。该前提不成立：QEMU `-kernel` 是 HS `boot-formal-c3`，SoS kernel 是 bundle object 45（`SOSKERN1` / `C4_KERNEL_IMAGE_OBJECT_INDEX`）。现盘 `kernel_revision_digest=ca02c475…`，新 ELF 的 `KernelElfPageTemplate` digest 是 `08f8e58b…`；Ready/gate 窗口在 raw 与 guest RX 里出现 0 次。layout16 的 first/second/UART-only 因此**不是**新 kernel 证据（second/UART-only 的 `8dfde2df…` 只证明旧 kernel 仍 RecoverOpen）。本切**撤回**“不重建签名 raw”的隔离约束，改成：用同一套十一根 Native ELF / HS / firmware / Native profile / epoch 7 / 120s / 同一 boot signing key，把 `6bf2d158…` 打进**新路径**的签名 raw，**不覆盖** `target/c4-epoch7-120s/formal-c3.raw`。不重生成 `qemu-virt-m1-profile.rs`（Native 根 profile 不含 kernel 映像尺寸）。guest 观察必须先核 raw 内 kernel 窗口与 digest，再下轻量断点。**5.7 不勾选**。

**2026-09-15 当前切片（提高 `MAX_LAYOUT_MAPPINGS` 8→16，临时§290）**：§288/§289 已证明 Package/Identity 的 14 出自 raw-store 8/8 boot-wired 表。C4 协议已要求对该 AS 再装 custody latent view；该常数是实现参数。本切按方案 1 把 `MAX_LAYOUT_MAPPINGS` 8→16（`lifecycle.rs`），保持 `MAX_ROOT_IMAGE_MAPPINGS=8`、不改协议/镜像/签名输入。host：`custody_latent_install_admits_boot_wired_prefix_and_exhausts_at_layout_ceiling` 独立复跑通过；`boot_generation` 测试夹具跟随生产 ceiling。guest 仍须重建 `sos-kernel-formal-c3`。**5.7 不勾选**。

**2026-09-15 当前切片（Identity Memory/6 钉到 acquire_raw_window 的 NonCanonical 臂，临时§289）**：§288 已点名失败槽是 raw-store。本切**不再跑 QEMU、不改 production**，用 §287 run-2 的两次 MM `Failed(CapacityExceeded)` 与 Identity 源码对照。Package 的 14 是 canonical Failed→`ResourceExhausted`；Identity 的 6 不是这条。第二次 Failed（95.758s）在 Package ReadyFailed（95.825s）之前，观察器误标 package，但 Package 不对 CapacityExceeded 重试，故是 Identity 的 acquire。Identity ReadyFailed 6 在 95.875s，即 Package 14 **之后**。6 = `NonCanonicalSuccess`：要么 `close.is_err()` 吞掉已提交的 Failed 信封，要么 `take_terminal`/`decode` 形不合。超时是 8。不实施修复。**5.7 不勾选**。

**2026-09-15 当前切片（失败槽点名 raw-store，静态对照 load plan，临时§288）**：§287 已读出失败槽 `0x4b961ba0` 的八条 view（size `0x62000/0x1000/0x65000/0x1000/0x1000/0x12a000/0x1000/0x10000`，`+0x408=5`）以及另外两槽 `+0x408=3/4`，但未点名 root。本切**不再跑 QEMU、不改 production**。对照当前签名输入 `scriptos-raw-store` 的六条 `PT_LOAD` 页对齐 MemSiz 与 rec0–5 **逐项相同**，guest 基址首尾相接；block/rng 的 LOAD0 同样对上另外两槽 rec0。`C3_*_ROOT_INDEX` 3/4/5 与 `+0x408` 一致。失败是 raw-store 的 boot-wired 8/8 表已满，Package/Identity 还要对它装第 9 条 custody latent view（`validate_new_view` 先于空槽搜索通过，故不是既有区间别名）。`MAX_LAYOUT_MAPPINGS=MAX_ROOT_IMAGE_MAPPINGS=8`。本切不实施修复，取舍见 decision-review §288。**5.7 不勾选**。

**2026-09-15 当前切片（读失败槽自己那八个 view 记录，并按 `$s9` 分组：§286 的“一个数组被填满”被实测收回，临时§287）**：§286 已把两次失败 bulk publish 钉到 `preflight_view_install::<true>` 的 **views-full** 那条（无空槽，`MAX_LAYOUT_MAPPINGS = 8`），但它只把 `$s9` 读成**一个数**，据此写下“同一次 run 内该数组随 publish 1→5 被填满”。本切**不改任何 production 代码**，在§286 观察器上**不新增任何断点**（两arm、四个§285 Result检查点、publish入口/返回、Ready/ReadyFailed、fault-key install、deadline gate、fatal、MM `reply_commit` 全留；§284 两个占用断点仍丢弃），只在**既有**两个 arm 停点多读：`$s9` 处八个 view 记录**逐个 16 个 u64**（每条一次 `read_memory` 读满 0x80 字节再切片）、槽头 u32（`+0x408/0x40c/0x410/0x4f8/0x4fc/0x500/0x504/0x508/0x50c`，一次 0x108 字节 span 读）、`$s9` 相对 publish-1 的差与以 0x510 计的槽数、`satp_ppn_low16`；全部是停在扫描内的 `memory()` 读（`trap/restore=false`、`debugger_wrote_guest_memory_or_registers=false`），armed 偏移集与§286**逐位相同**（21 个），`selfcheck-view-slots.py` 按**当前** kernel 重定位两处 arm，自检 **101** 项 0 失败。**brief 的字段假设实测失败并照实记录**：假设的 mapping=word1/epoch=word2低u32/base=word3/size=word4 中，word1 与 word3 恒为 `1`、word4 是跟随 word2 的小整数（按此假设失败槽每个 view 的 base 会是 `1`）——观察器把假设与**16 个原始字并排**落盘，故无需重跑即可修正；原始字支持的读法是 word0=判别值、word5=`MappingId`、word6=`base`、word7=`size`，word2 不命名，`+0x508`=`next_epoch`（由 `lw s7, 0x508(s9)` 钉住）、`+0x500` 等于该槽初始区间 id 的记录数（6/6/8，且槽 `0x4b961180` 加装 runtime view 后仍为 6 而 occupied 由 6→7）。证据目录 `target/review-2026-09-15/c4-epoch7-120s-view-slots/`（新目录，未动§286 及更早证据），pristine `3dc4260c…` 私有 COPY 两次运行后逐字节不变、未改窗口/epoch/profile/签名 raw、未重跑 180s、未 commit，跑前 16 项输入哈希全匹配。**结果**（`observations-view-slots-second.json`，gdb exit 0、71 次暂停；第 1 次运行未复现 raw-store 先 ReadyFailed/8/`b8bf5a1e…`@88.797s、六根 Ready、只有 3 次 publish，按 run tag 保留）：七根 `pm, mm, audit, block, rng, entropy, raw-store`（raw-store Ready 93.679s）；package `Memory`/14/`c1f88bf2…`(95.812s)、identity `Memory`/6/`1a00f7aa…`(95.863s)；5 次 publish 中第 4、5 次 `a1=14`，对照同§285（`from_mm_authority` tag=1、`preflight_view` tag=2/status=14、`reserve_bulk`/`project_bulk` `not_reached`）。**三个 `$s9`**（`view-slot-reading-second.json`，按 `$s9` 分组、绝不按 tag 顺序）：`0x4b961180`（publish-1/3）、`0x4b961690`（publish-2）、`0x4b961ba0`（publish-4/5），相邻差 `0x510` 与 `2×0x510`，即**三个连续 `AddressSpaceFaultSlot`**；每次停点 `satp_ppn_low16=47145`（MM 在执行 publish op，`satp` 分不出目标 AS）。**失败槽 `0x4b961ba0` 8/8 全 occupied**：`0x1b`/`0xa2ea6000`/`0x62000`、`0x1c`/`0xa2f08000`/`0x1000`、`0x1d`/`0xa2f09000`/`0x65000`、`0x1e`/`0xa2f6e000`/`0x1000`、`0x1f`/`0xa2f6f000`/`0x1000`、`0x20`/`0xa2f70000`/`0x12a000`、`0x21`/`0xb219c000`/`0x1000`、`0x22`/`0x870d1000`/`0x10000`（**4 条恰为 4096 字节**），槽头 `+0x500=8`、`+0x508(next_epoch)=9`、`+0x408=5`；三槽记录 id 连续小值 `0xf..0x14`/`0x15..0x1a`/`0x1b..0x22`，而**本 run 自己**成功的第 3 次 publish 装进槽 `0x4b961180` rec6 的那条 view 是 `0x100000002`（base `0xb5fa9000`/size `0x1000`）——故失败槽那八条都装于本 run publish-4 到达**之前**（publish-1..3 没扫过该 base），其 `+0x500=8` 即整张表，live 的 `is_boot_wired_view`＋“occupied initial prefix is never removed by runtime mutations” 解释了为何 runtime 安装在此必失败；epoch arm 仍**不是**原因（`s7=9`，分支未取），同一 publish 的 `views_full` 与 `epoch_exhausted` 八条记录**逐字相同**（对照），`views_full` 停点 `ra=base+0xa68f4`、epoch 停点 `ra=base+0xba066`，即 dump 是扫描内 `memory()` 读而非 `jalr` 入口。**三个 `$s9` 只答到“三个不同 AS”**：各 base 的 view 集不同，唯一可见每槽判别值是 `+0x408=3/4/5`；profile 两处 bulk window 声明 `owner_mapping_index: 3` 与 `4` 是该字的**候选**读法而非结论。120s 仍**不是**约束（epoch 7、ceiling 144.963755s、8 次 gate 样本最后剩 **50.367s**、无 deadline rejected）；`RecoverOpen` 盘态哈希 `8dfde2df…` 与§281–§286 及控制逐字节相同（anchor B=`RecoveredOpen`/gen 20/session 2/unclean 1、4 个 4KiB 脏页），raw-store Ready(93.754s) 快照哈希即终态哈希；CryptoReady 仍未观察且**不声称**（fault-key install 停点 1 次、`user_pc` 未解析到任何 root、reply 0 次）。残余：identity 的 6 仍未解释；三槽所属 root 未定；word2 未命名、`+0x500` 读法由初始区间 id 计数支撑而非符号；180s 未使用；5.3/5.8/5.9 未动；**不提**任何 production 修复——两个上限**照引不改**：`MAX_LAYOUT_MAPPINGS: usize = 8`（`crates/sos-kernel/src/lifecycle.rs:1775`）与 `MAX_ROOT_IMAGE_MAPPINGS: usize = 8`（`crates/shared/src/boot_root.rs:29`），尤其**不**提提高二者；**不**声称 pool-full。**5.7 不勾选**。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测 `preflight_view_install` 的两条 `ResourceExhausted` 分支，临时§286）**：§285 已把两次失败 bulk publish 钉到
`FaultDispatchAuthority::preflight_custody_latent_view_install` 返回 14（`+0x1006a0` 处 tag=2/status=14，`reserve_bulk`/`project_bulk` 记 `not_reached`），但该函数只做记录形状检查
就委托 `preflight_view_install::<true>`，后者体内**恰有两条** `ResourceExhausted`（`if slot.next_epoch == u32::MAX`、`let Some(index) = slot.views.iter().position(|item| item.is_none()) else`），
是哪一条在§285 时未测。本切**不改任何 production 代码**，在§285 观察器（四个 Result 检查点保留为对照）上加**两个**硬件断点，直接停在两条分支**自己的指令**上：
`+0xa684e`（`lw s7, 0x508(s9)`＋`li a1, -1` 之后的 `beq s7, a1, 0xa68e0`；断点停在指令**执行前**，`taken` 由所读 `s7==a1` 推得）与 `+0xa6a08`
（八个 `0x80` 步长 `ld …, N(s9)` 槽位扫描(0x0…0x380)全非空后才到的 `li a1, 0xe`，其前 `bne a1, a0, 0xa6a08` 即跳向它的分支）。两处都在唯一的 `<true>` 单态符号
`…preflight_view_installKb1_EB8_`(0xa6762, size 0x2b2) 内，偏移跑前由 `selfcheck-view-arm.py` 按**当前** kernel `llvm-objdump` 重新定位，自检 **96** 项全通过 0 失败
（含八条槽位 `ld` 逐条给出、唯一跳向 armed 地址的 `bne`、armed 前 8 字节内无 `jalr`、扫描起点 0xa68f4 即 `jalr memcpy`(0xa68f0) 的返回地址、live 源码两条分支与 `validate_new_view` 体内 0 条
`ResourceExhausted`、`MAX_LAYOUT_MAPPINGS: usize = 8` 与 `views: [Option<KernelMappingView>; VIEWS]`）。§284 的两个占用断点本切**丢弃**
（`occupancy_control_breakpoints_kept=false`、`publish_availability_armed=[]`，其读数§284/§285 已在本 kernel 上记过）；其余同§285：硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、未在 `formal_trap_entry`/`formal_restore_leaf` 与 StartCommit 代价阶段下断点、pristine `3dc4260c…` 的私有 COPY 且运行后逐字节不变、
未改窗口/epoch/profile/签名 raw、未重跑 180s 控制、未 commit，跑前 16 项输入哈希全部匹配。证据目录 `target/review-2026-09-15/c4-epoch7-120s-view-arm/`（新目录，未动§285 及更早证据）。
**结果**：第 1 次运行未复现（raw-store 自己先 ReadyFailed `ReservedPrefixRead`/14、盘停 `e1d3f5e5…`，按 run tag 保留）；第 2 次复现七根 Ready、package/identity 两个 digest 与 PM 声明，
5 次 publish 中第 4、5 次 op 返回 `a1=14`，对照读数仍为 `from_mm_authority` Ok、**`preflight_view` tag=2/status=14**、`reserve_bulk`/`project_bulk` 未到达；**两次失败都命中 `views_full`**
（八个槽位字无一是空判别值 2，`vacant_slots_at_stop=[]`），epoch 分支虽也停到但 `s7=9`（`next_epoch=9`≠`u32::MAX`，分支**未**取），其停点 `ra=0x4b73f066`=`base+0xba066`（custody 包装的返回地址，
证明停的是 publish op 那次调用），`views_full` 停点 `ra=0x4b72b8f4`=`base+0xa68f4`（扫描内 `memcpy` 返回地址，**不是** `jalr` 入口）——即 14 出自 **`slot.views` 无空槽**那条
（`MAX_LAYOUT_MAPPINGS = 8`，`crates/sos-kernel/src/lifecycle.rs`），`next_epoch` 耗尽**不是**原因；本切**不提**提高 `MAX_LAYOUT_MAPPINGS` 等任何 production 修复。
120s 仍不是约束（epoch 7、ceiling 143.355814s、8 次 gate 样本最后剩 **52.642s**、无 `LaunchAuthority deadline rejected`）；CryptoReady 仍未观察（fault-key install 停点 **0** 次，不声称）；
持久盘终态 `8dfde2df…` 与§281–§285 及控制逐字节相同（anchor B `RecoveredOpen`/gen 20/session 2/unclean 1）。**残余**：identity 的 6 仍未解释、180s 未使用、5.3/5.8/5.9 未动；
**5.7 不勾选**（Ready 仍七根、package/identity/credential/assembler 四根从未 Ready、无 CryptoReady、无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。
证据见 decision-review §286 与 tasks 5.7 临时§286。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测四次调用中哪一次返回 14，临时§285）**：§284 只把失败的两次 bulk publish 收窄到"两个占用闸门**之后**"
（`reserve_bulk_buffer`/`project_bulk_layout_reservation` 或更后），说不出是哪次调用返回的 14。本切不改任何 production 代码，只在§284 观察器上加**四个**硬件断点，停在
两个闸门之后那四次调用的 **Result 检查指令**上（不是 `jalr` 入口）：`+0x10064a`（`jalr BulkBufferBinding::from_mm_authority`(0x10063c) 后的 `beq s1,s4`，tag 2=Err）、
`+0x1006a0`（`jalr FaultDispatchAuthority::preflight_custody_latent_view_install`(0x100694) 后同形）、`+0x1006ea`（`jalr BufferArena::reserve_bulk`(0x1006de) 后的 `beqz s1`，
tag 0=Err）、`+0x1007ac`（`jalr StartCommitAuthority::project_bulk_layout_reservation`(0x1007a2) 后的 `bne a0,a1=2`，tag 2=Err）。四处偏移跑前由
`selfcheck-later-gate.py` 按**当前** kernel `llvm-objdump` 重新定位（kernel 仍 `c52e75f4…`），四处都在 `publish_bulk_buffer_window`(0xff9da, size 0x1308) 符号内，
自检 **79** 项全通过 0 失败；§284 的两个占用断点**保留为对照**。证据目录 `target/review-2026-09-15/c4-epoch7-120s-later-gate/`，硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、pristine 运行后仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制，第 3 次运行 gdb exit 0、**75** 次暂停。
**结果**：5 次 publish，前 3 次四个 site 全命中且全为 Ok；**第 4、5 次（op 返回均 `a1=14`）**：`from_mm_authority` tag=1(Ok)，**`preflight_view` tag=2(Err)、status=14=`ResourceExhausted`**，
而 `reserve_bulk`/`project_bulk` **从未到达**（记为 `sites_not_reached`，不记作 Ok），代码在 `+0x1006a0` 即跳 `common_err`(0xffb12)——即两次失败是
`FaultDispatchAuthority::preflight_custody_latent_view_install` 返回 14，"Buffer 池无空槽"与本流程的 14 **无关**。该函数委托的 `preflight_view_install` 在 live 源码里恰有两条
`ResourceExhausted`（`slot.next_epoch == u32::MAX`、无空 `views` 槽），**本切不再声称是哪一条**。读数独立性：每次停点 `pc` 即 armed 地址、`ra` 是那次 `jalr` 的返回地址，
寄存器值与该 Result 隐藏返回槽 4 个字逐位相符（`tag_matches_slot`/`status_matches_slot_u32` 均 true），即 status 读在 Result 检查指令而非 `jalr` 入口。复现§282/§283/§284：
七根 Ready、MM 先 8 次 `Success`（2 次无 attachment＋6 次 window 形）后**恰好两次** `Failed(CapacityExceeded)`、两个 digest 仍 `c1f88bf2…`(package,98.054s)/`1a00f7aa…`(identity,98.102s)、
PM 仍声明 `[2,16,6,…]`(98.144s)；占用对照读数 23/25、22/24、20/23、19/22、19/22（后两对比§284 差一格，因本 run MM 多提交一次带 attachment 的 window 回复；仍非 0、`bltu` 不溢出）。
120s 仍不是约束（最后剩 47.276s，无拒绝）；CryptoReady 仍未观察到；持久盘终态 `8dfde2df…` 与§281–§284 及控制逐字节相同。**残余**：本切第 1、2 次运行未复现（raw-store 自己先
ReadyFailed stage 8 `ReservedPrefixRead`/14，盘停在 `e1d3f5e5…`），与§283 第 1 次同一分叉，按 run tag 保留证据、按事实记录、不归为 guest 内禀；identity 的 6 仍未解释。
证据见 `target/review-2026-09-15/c4-epoch7-120s-later-gate/`、decision-review §285 与 tasks 5.7 临时§285；**5.7 不勾选**（Ready 仍七根、无 CryptoReady、四根仍未 Ready，
无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入上实测 kernel publish op 的两个占用闸门，临时§284）**：§283 由 kernel op 的**返回**
（`a1=14`）论证"本流程唯一返回 14 的闸门是 `objects.buffer_available()==0`"——这是**过头论断**：该闸门之后，
`now.ticks.checked_add(profile.buffer_deadline_window_ticks).ok_or(ResourceExhausted)` 的溢出、`reserve_bulk_buffer` 与
`project_bulk_layout_reservation` 同样可返回 14。本切不改任何 production 代码，只在§283 观察器上加**两个**硬件断点**实测**
这两个闸门：kernel `publish_bulk_buffer_window`(0xff9da, size 0x1308) 内的 `+0x10054e`（`jalr HandleTable::available`(0x10054a)
之后的 `beqz a0`）与 `+0x10055c`（`jalr BufferArena<28,480>::available`(0x100558) 之后的 `li s0, 0xe`，其下一条 `beqz a0`
(0x10055e) 即 `ResourceExhausted`=14；`HandleTableFull`=13 是上面那条）。两处偏移由 `selfcheck-buffer-avail.py` 按**当前**
kernel `llvm-objdump` 重新定位（均在 `publish_bulk_buffer_window` 符号内；运行时 `ra==pc` 逐条为真，证明停的是 `jalr` **之后**
那条），并钉住其后的 `lui/add/ld s6,-0x3f0(a0)/ld s7,0xb8(sp)/add/bltu`——观察器在第二个停点**读取** `[sp+0x1c10]` 与
`[sp+0xb8]` 这两个源操作数，不额外下第三个断点；`BufferArena::available` 数 `BufferSlot::Vacant`、两个守卫**紧邻**、
`PRODUCTION_BUFFERS=14*2=28` 均由 live 源码解析比对（自检 69 项全通过）。仍硬件断点 only、`debugger_wrote_guest_memory_or_registers=false`、
pristine 仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制，全程 **57** 次暂停。§282/§283 复现：七根 Ready
（raw-store 89.971s）、两个 digest 仍 `c1f88bf2…`(package)/`1a00f7aa…`(identity)、MM 仍先 7 次 `Success` 后**恰好两次**
`Failed(CapacityExceeded)`、PM 仍声明 `[2,16,6,…]`(92.002s)。**实测占用数**（5 次 publish 两处都停到）：publish-1 23/25
（占用 3/28）→成功；publish-2 22/24；publish-3 21/22（占用 6）；**publish-4 20/21** 与 **publish-5 20/21**（占用 7/28）→
这两条 op 仍返回 `a1=14`。即失败那两次 **`buffer_available` 不是 0**（`beqz` 未选 14 那条）、`handle_available` 也不是 0、
`add/bltu` 操作数不溢出（`buffer_deadline_window_ticks`=9223372036854775807=i64::MAX，与 profile 同值），故 14 只能出自
**这两个闸门之后**（`reserve_bulk_buffer`/`project_bulk_layout_reservation` 或更后）：§283 的"唯一闸门"论断被**实测否证**，
本切**不**声称 pool-full、只报数（28 槽中 21 空、7 占用，与 MM 已发布的 7 个 Buffer 自洽），不提 production 修复。120s 仍不是约束
（`ceiling`=142.691s，最后剩 51.850s，无拒绝）；CryptoReady 仍未观察到；持久盘终态 `8dfde2df…` 与§281/§282/§283/控制逐字节相同。
证据见 `target/review-2026-09-15/c4-epoch7-120s-buffer-avail/`、decision-review §284 与 tasks 5.7 临时§284；**5.7 不勾选**
（Ready 仍七根、无 CryptoReady、四根仍未 Ready，无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的 MM bulk-window 回复只读 guest 观测，临时§283）**：§282 证明 package/identity 在
`Stage::Memory`（各根 `acquire_raw_window` → MM `AcquireBulkBufferWindow`）ReadyFailed，但说不出是 MM 哪条分支；本切不改任何
production 代码，只在§282 轻量观察器上加**两个**观测点：kernel `publish_bulk_buffer_window`(0xff9da，按当前 kernel `llvm-nm` 重新定位)
与 MM Native `TrapCall::reply_commit`(`mm_text_base+0x130fe`，`mm_text_base` 由本 run 在 MM 自己 Ready 回复处解出后才 arm)。**刻意不 arm**
`formal_handle_ordinary_invoke_start`/`_close`（对每个 ordinary IPC 都停，即§280 的 4909 次 trap 停税）。仍硬件断点 only、
`debugger_wrote_guest_memory_or_registers=false`、pristine 仍 `3dc4260c…`、不碰窗口/epoch/profile/签名 raw、不重跑 180s 控制。参数映射按
反汇编读：`reply_commit` 返回 `Result<TrapCall,KernelStatus>` 为间接返回，a0 是隐藏返回槽，故 a1=reply 句柄、a2=provider status、
a3=指向 `[u64;2]` inline words 的指针（window 回复即 `[gva,length]`）、a4=descriptor、a5=attachment 数；自检 60 项把该形状与
`commit_system_memory_reply` 区间（末端 0x104de、区间内确有 1 处 `jalr→reply_commit`）逐条钉住。结果：`ready_order` 仍**七根**、两个
ReadyFailed digest 仍为 `c1f88bf2…`(package)/`1a00f7aa…`(identity)、PM 仍声明 `[2,16,6,…]`；raw-store Ready 后**恰好两次**
`Failed(CapacityExceeded)`（provider status 5，gva=length=0），每次前 5–10ms 都有一次 kernel op 6 入口，且该 op 的返回在第 3 次运行里读到
**`a1=14`=`KernelStatus::ResourceExhausted`**（成功那 3 次为指针形 `0x4c0a5c78`）。源码侧该 inner 路径对本流程唯一返回 14 的闸门是
`objects.buffer_available()==0`（相邻闸门是 `HandleTableFull`），而 MM 把 `ResourceExhausted|HandleTableFull` 映射为 `CapacityExceeded`，与观测
一致：故障钉在**kernel Buffer 对象池无空槽**（`PRODUCTION_BUFFERS=14×2=28`，`available()` 数 `BufferSlot::Vacant`），此时可观测 window
Buffer 只有 5 个，其余槽归属本切**不判定**、不提修复。identity 报的 6 **不是**该 provider status（`Failed(5)` 只会映射成 14），出自其自身
invocation 路径。120s 仍不是约束（`ceiling`=141.869s，最后剩 56.433s，无拒绝）；持久盘终态 `8dfde2df…` 与§281/§282/控制逐字节相同。
证据见 `target/review-2026-09-15/c4-epoch7-120s-mm-window/`、decision-review §283 与 tasks 5.7 临时§283；**5.7 不勾选**（Ready 仍七根、无
CryptoReady、四根仍未 Ready，无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的 ReadyFailed 只读 guest 观测，临时§282）**：本切是§281 的
直接续作，不改 production kernel/services、不改窗口/epoch/profile/签名 raw 字节、不重跑 180s no-GDB 控制。§281
止于 PM 的 `ProcessExitDeclare(ProviderDead, PermitTerminal)`，从未说明**失败的那一根**做了什么；而 Package 的
`fail(..., ready=false)` 走的是 `BootRootReadyFailed` 而非 `ProcessExitDeclare`，其 stage **只在**32 字节 failure
digest 里、不在任何寄存器，所以本切在§281 同一轻量观察器上加三个 handler：`formal_handle_ready_failed`(0xe24e2，
按 route 分派的总入口)、`formal_handle_ordinary_ready_failed`(0xeea8e)、`formal_handle_pm_ready_failed`(0xeede4)。
仍**不**在 `formal_trap_entry`/`formal_restore_leaf` 或 StartCommit 代价阶段下断点（自检 48 项全通过，运行中
`trap_breakpoint_installed=false`/`restore_breakpoint_installed=false`），硬件断点 only、`debugger_wrote_guest_memory_or_registers=false`、
私有 raw COPY、pristine 仍 `3dc4260c…`、全程 **28** 次暂停。线格式按源码读：a0=4、a7=2、a1.low32=status、
a1.high32=mm_stage（本切恒为 0）、a2..a5=digest、a6=0。GDB 自带 CPython 无 `blake3`、host 无 `b3sum`（均已实测），
故观察器内置纯 Python BLAKE3，并用 workspace 同一 `Cargo.lock` 版本的 blake3 1.8.6 离线编译独立 oracle 逐条校验
（215 条向量含块/块组/树边界、11 domain、16192 项解码表校验和、690 项 declared-stage 往返、589 项未声明 stage
拒绝，失败 0）。结果 `ready_order` 仍为**七根** `pm, mm, audit, block, rng, entropy, raw-store`，随后捕获两次
`BootRootReadyFailed`：**package** stage 4 `Memory` / status 14 `ResourceExhausted`（81.575s）、**identity** stage 4
`Memory` / status 6 `AbiRevisionMismatch`（81.621s），两个 digest 均独立重算一致且在全表各自唯一命中；`Stage::Memory`
是各根的 `acquire_raw_window` → MM `AcquireBulkBufferWindow`，**不是** Catalog，故本切未触及 5.3 current-trust 余项、
未加 boot-auth。81.659s PM 声明 `[2,16,6,…]` = ProviderDead(16)/PermitTerminal(6)，与§281 同一终态但提前。120s
窗口再次不是约束（`ceiling`=141.732s，最后样本剩 61.180s，无 `LaunchAuthority deadline rejected`，未放宽到
180s）；CryptoReady 仍未观察到。持久盘 COPY `8dfde2df…` 与§281 及 no-GDB 控制**逐字节相同**，anchor B 仍为
RecoveredOpen/gen 20/session 2/unclean 1。证据见 `target/review-2026-09-15/c4-epoch7-120s-ready-failed/`、
decision-review §282 与 tasks 5.7 临时§282；**5.7 不勾选**（Ready 仍七根、无 CryptoReady、四根从未 Ready，
故无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的轻量只读 guest 观测，临时§281）**：本切不改 production
kernel/services、不改窗口/epoch/profile/签名 raw 字节、不重跑已完成的 180s no-GDB 控制，只对同一 epoch-7/120s
签名输入再跑一次**轻量**只读硬件断点观察（仅硬件断点、`debugger_wrote_guest_memory_or_registers=false`、跑在 raw
的私有 COPY 上，pristine 仍 `3dc4260c…`）。轻量的定义是**不**在 `formal_trap_entry`/`formal_restore_leaf` 下断点
（§280 的 4909+4909 次停顿正是 entropy 那次短 deadline 被放大的来源），也不在 StartCommit 代价阶段下断点：只在 HS
入口（一次）、Ready handler、deadline gate（运行中实测 `6376e500`）、两个 process-exit handler、boot fault-key
install 与既有 fatal 符号处下断点，全程仅 **24 次**暂停。断点集在运行前由 `selfcheck-light.py` 用当前 kernel 的
`llvm-nm` 逐条核对符号、用 live `machines/qemu-virt-m1-profile.rs` 核对十一处 digest/entry contract，并断言无
armed offset 落在 trap/restore 代码区间或 StartCommit 代价阶段（41 项检查全部通过）。Ready 身份分两段取证：Ready
handler 处从保存的 trap frame 读请求摘要（a0=3、a7=2、a5/a6=0，a1–a4 拼出 32 字节 digest，直接指名声称根），
用户态返回 PC（`sepc+4`）的一次性断点处（satp 已切回用户表）用 128 字节前缀加整段 text SHA256 核身份并读
`$a0..$a3` 回复——因为 kernel 跑在自己的虚拟基址（0x4b685000），handler 上下文读不到用户 text、用户上下文读不到
kernel frame。结果 `ready_order` = `pm, mm, audit, block, rng, entropy, raw-store`（**七根**，§280 为六根），每根
均有精确 text 身份、profile digest 与 `[0,0,0,0]` 回复，且各根 satp 的 ASID 为 `0xb827 + root_role_id`（pm …b828、raw-store(role 6) …b82d、entropy(role 7) …b82e）；CryptoReady **未观察到**
（`install_boot_fault_reply_key` 断点未命中）。**120s 窗口不是本次约束**：8 次 gate 样本 `ceiling`=150.935s、
`now` 最高 89.308s（剩余 61.627s），全程无 `LaunchAuthority deadline rejected`，未放宽到 180s。终止来自 PM：
90.507s `ProcessExitDeclare` args `[2,16,6,…]`，即 status `KernelStatus::ProviderDead`(16)、stage
`PmBootstrapFailureStage::PermitTerminal`(6)，出现在 entropy 与 raw-store Ready 之后（等剩余四根 permit 时判 peer
死亡），说明仅 24 次停顿下真实终态是 PM 的 permit 终局而非调试器税。持久盘运行后为 `8dfde2df…`，与原
no-GDB 控制**逐字节相同**：4 个 4KiB 脏页，anchor A 仍 Open/gen 19/session 1，anchor B 为
`RecoveredOpen`/gen 20/session 2/unclean 1/tx 1548288，且 raw-store Ready 时刻的盘中快照即为终态哈希，即 runtime
RecoverOpen 已落盘。证据见 `target/review-2026-09-15/c4-epoch7-120s-light/`、decision-review §281 与 tasks 5.7
临时§281；**5.7 不勾选**（十一根仅七根 Ready、无 CryptoReady、package/identity/credential/assembler 从未 Ready，
故无空库读取、无唯一 normal 准备输入、无 assembler 消费 catalog 证据；未声明普通用户执行）。

**2026-09-15 当前切片（epoch-7/120s 签名输入的只读 guest 观测，临时§280）**：本切不改 production
kernel/services、不改窗口与 epoch、不改签名 raw 字节，只对§279 的 epoch-7/120s 签名输入跑一次只读硬件断点
观察（观察器仅下硬件断点，不写 guest 内存/寄存器；运行在 raw 的私有 COPY 上，pristine 仍为 `3dc4260c…`）。
跑前逐字节核 raw/kernel/HS/firmware/profile 与十一根 ELF 身份；Ready 摘要改从**当前**
`machines/qemu-virt-m1-profile.rs` 的 `static ROOTS` 按 pm→assembler 顺序读十一处 `ready_contract_digest`，
并用同数组十一处 `entry_contract` 字节串绑定顺序，不用§268 旧 `generation-evidence.json`；根身份用 128 字节
前缀加整段 text SHA256 唯一匹配，不用重叠 layout 窗口。deadline gate 在当前 kernel 里以 `llvm-nm` 重新定位
`23recheck_authority_scopeB8_`=0x6e776、断点 +0x5a=0x6e7d0，运行中实测该 4 字节为 `6376e500`（`bgeu a0,a4`，
scope.deadline vs now），与本切预期一致，故 gate 已插桩。观测结果：first VU=pm；六根 Ready
（`pm, mm, audit, block, rng, entropy`），每根均有精确 text 身份、Ready handler 命中与同帧 Success `[0,0,0,0]`；
`raw-store` 已进 VU 并跑约 60 次 ecall，但从未发出 BootRootReady 请求；CryptoReady 未观察到。**120s 窗口本次不是
约束**：epoch 7，`ceiling`=153.568s，六次 gate 样本 `now` 最高 59.445s，最后一次剩余 94.123s，全程无
`LaunchAuthority deadline rejected`；未放宽到 180s。终止来自 entropy：`ProcessExitDeclare` args `[2,8,8,0,0,0,0,2]`
即 status `DeadlineExceeded`(8)、stage `EntropyFailureStage::Wait`(8)，此前两次 entropy Wait 返回 `[8,0,0,0]`。
持久盘上 C4 normal namespace 与 pristine **逐字节相同**（仍 Open/session 1/unclean 0/anchor 19/last_transaction
`RefCompareExchange`），即首次 runtime RecoverOpen 未落盘；整镜像只有 offset 0x2000 一个 4K 页变化（138 字节，
含 magic `SOSCMT1!`），运行后镜像哈希 `e1d3f5e5…` 与§279 stage-only QEMU 运行后同路径哈希一致，说明该写入是
可复现的启动期提交记录而非 RecoverOpen 证据。离线完整 readback 在 `src/main.rs:302: assembler preparation head ref`
panic，Package/Identity/Credential/assembler 四根从未进入 VU，故 Package catalog 消费与“唯一 normal 准备输入”
都无法取得。限制：guest 单调时钟随 host 墙钟推进，观察器约 1.1 万次停顿全部计入 guest 自身 deadline，entropy
那次短 deadline 的 `DeadlineExceeded` 本轮无法区分 guest 侧压力与观察器开销，故不据此改代码、不放宽窗口。
证据见 `target/review-2026-09-15/c4-epoch7-120s-guest/`、decision-review §280 与 tasks 5.7 临时§280；
**5.7 不勾选**（十一根中仅六根 Ready、无 CryptoReady、无落盘 RecoverOpen、无 catalog 消费、无 assembler 准备输入）。

**2026-09-15 当前切片（120s共同启动窗口与 machine epoch 7，临时§279）**：按用户裁决把
`SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS` 从 30s 改为 120s（`120 * BOOT_MONOTONIC_TICKS_PER_SECOND`
= 1_200_000_000 ticks@10MHz，即 C3 10s→30s 的同一 4× 步进），并把 `MACHINE_POLICY_EPOCH` 6→7，
因为 `launch_timeout_ticks` 是签名 BootRoot profile 与 machine-policy 摘要的字段。十一根 checked
profile source 由官方 `build-c3-profile-source`（`verify-formal-abi.sh` 的同一 CLI、同一十一根 ELF 与
contract/linker 输入）重新生成后按生成结果安装（140402 bytes，11 处 `launch_timeout_ticks: 1200000000`，
无残留 300000000），不手改 profile，也不改 `BOOT_MONOTONIC_TICKS_PER_SECOND`。窗口仍只在共同 seal
取样一次，StartCommit 与逐根准入都不刷新；C4 首次 runtime 仍走 `last_transaction_offset != 0` 的完整
RecoverOpen，本切不新增超时机制、不批量化 I/O、不改 Package heap。签名 raw 复用既有 epoch6-boot 测试
私钥（文件名历史遗留，未新建密钥、未改 `TEST_PUBLIC_KEY`/`TEST_KEY_ID`），100663296 bytes SHA256
`3dc4260c…`；kernel ELF 2432056 bytes SHA256 `c52e75f4…`；官方 host tier-2 3370 passed、
`c3_system_boot` 19 passed、kernel 原签名镜像夹具与 stage-only QEMU 原 anchor 通过。完整
`verify-formal-abi.sh` 本次在其 legacy `sos-kernel`(riscv64gc-unknown-none-elf) 构建处以既有 E0061
中断（`memory_control.rs` 八参数 vs `proc.rs:926` 七参数，脏基线既有故障，与本切无关，未改 `proc.rs`），
故 profile/raw 由同一官方 CLI 按脚本原参数产出。安装后的 profile 相较 2026-09-13 旧文件还更新了十一根
ELF 派生摘要（`root_image_plan_digest`/`execution_context_digest`/`root_image_bytes_digest`/
`package_revision_digest`）：新签名镜像内嵌今日 root 字节，不等于§271/§273 那份输入；Ready 摘要、grant、
handle plan 与 memory policy 未变，provenance epoch 仍为 1、roster 未动。Package 7 页 heap 未改尺寸；
boot-auth 与 ELF/`native_profile` current-trust 继续推迟。证据见 decision-review §279 与 tasks 5.7
临时§279；5.7 不勾选，180s 仅在 120s 仍缺十一根 Ready 时作为已授权 fallback。

**2026-09-15 当前切片（Native Package provenance 名册归属检查，临时§278）**：在§277 的 parse/revision/epoch 之上，
`AttestationWalk` 现在把 selector preimage 头 16 字节之后的 roster 当作
`STARTUP_PROVENANCE_TRUST_KEY_BYTES`（64，来自 `shared::startup_abi`）整行、逐行比较每个 slot 的
`view.signing_key_id()` 与 `row[..32]`：不在名册内的 well-formed attestation 在 Ready 前以
`Provenance(BuildProvenanceError::UnknownSigningKey)` fail-stop，绝不当 Success。比较只用原始行字节，
不对 public key 求哈希、不调用 `provenance_signing_key_id`、不启用 boot-auth、不做 Ed25519。preimage 短于
16 字节、空 roster 或长度非 64 整倍在 mapping walk 之前按既有 `Read(Input)` 拒绝；parse → revision → epoch
→ 名册归属 → 512 字节字典序的顺序保持，字典序判定与 slot 的 key 无关。happy path fixture
（`consumer.provenance`，epoch 仍为 1）的 `signing_key_id()` 进入 roster row 0（public key 半段仍是既有非零
dummy），并新增未知 key 反例与"fixture key 在第 2 行"的正例。heap 仍 7 页、launch window、machine epoch、
Ready 摘要、grants 与 signed raw 均未改。证据与边界见 tasks 5.3 临时§278 与 decision-review §278，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package provenance 无签名结构检查，临时§277）**：provenance blob 在§276
的 mapping 流式校验之上继续被实际解析：对每个 fragment 窗口按 512 字节调用
`shared::build_provenance::BuildProvenanceView::parse`（不启用 boot-auth），要求全部 slot 严格按完整
512 字节字典序递增，且每个 payload 的 `package_revision_digest == node.revision`、
`trust_policy_epoch == u64::from_le_bytes(selector preimage[0..8])`（两个期望值分别来自已绑定 node 与
selector，绝不取自 record）；签名只需 parse 所需的非零，不验签、不做 native_profile/ELF。索引页按
`ObjectVerifier` 的请求位置识别，从不当作 attestation。不可解析（含全零 blob）、乱序/重复、revision
或 epoch 不符都在 Ready 前 fail-stop（新增 `Provenance(BuildProvenanceError)` 与 `AttestationOrder`），
happy path 改用真实 `consumer.provenance` fixture。解析复用既有 64KiB mapping scratch，无新增 heap 页
（仍 7 页）；Ed25519、boot-auth、launch window、machine epoch、Ready 摘要与 signed raw 均未改。证据与
边界见 tasks 5.3 临时§277 与 decision-review §277，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package winner record storage mappings，临时§276）**：Package 在
parse、revision 与 selector policy 三项通过后，继续用
`shared::package_object_storage::ObjectVerifier` 流式校验被选中 record 自身的 storage mapping：
每个 manifest 对象按 `manifest.object(index)` + `record.object_mapping(index)`，provenance 按
`provenance_mapping()`（长度必须为 `attestation_count * 512`，期望哈希只来自 mapping 声明），
缺 index/fragment、长度不符与哈希不符都是 source/storage 失败，不当 Unpublished、不当 Success；
mapping 声明与该层期望不一致在 `ObjectVerifier::new` 阶段即以 Identity 拒绝且不读字节。
索引页 4096 字节、fragment 最大 64KiB，故每次请求由原一页 owner 窗口的 4KiB 拷贝循环装配进
caller-owned 64KiB scratch（首回复 total 必须等于 object_bytes），从不整块读入对象。heap 改为
独立取整的 3+3+1 = 7 页 `div_ceil(PAGE)` 求和（旧字节和会少算），成功后先释放 mapping scratch
再释放 record、catalog 保留到 D90。attestation 验签、native_profile/ELF、boot-auth 与 launch
window/machine epoch/Ready 摘要/signed raw 均未改；证据与边界见 tasks 5.3 临时§276 与
decision-review §276，5.3 仍未勾选。

**2026-09-15 当前切片（Native Package winner record current trust，临时§275）**：Package 在
bind catalog 之后、Ready 之前逐个读取 forest winner record：长度只由首个 ReadObjectRange 回复
的 total 给出（0 < total ≤ `package_record::MAX_BYTES`），逐页经原一页 owner 窗口拷入 scratch 并
按 raw ObjectId 验收，再用 `shared::package_record::PackageRecord` 解析并核对
`manifest.revision_digest() == node.revision` 与 `policy_component()` == typed selector 独立重建
的 provenance-trust preimage（epoch/count/reserved/roster）。缺对象、短拷贝、坏哈希与两处不匹配
都在 Ready 前 fail-stop。heap 预留 `(CATALOG_MAX_BYTES + RECORD_MAX_BYTES).div_ceil(PAGE)`=5 页，
record scratch 用后释放、catalog 保留到 D90。attestation/native_profile/ELF/存储映射与
boot-auth 仍延后；launch window、machine epoch、Ready 摘要与 5.1–5.4 其余门均未改。证据与边界见
tasks 5.3 临时§275 与 decision-review §275；5.3 仍未勾选。

**2026-09-15 当前切片（Native 七根 Entry 反例，临时§274）**：PM/MM/Audit/block/rng/raw-store/
Entropy 的 Native Entry 与 Identity/Credential 统一门：本根 EntryContract、argv 0、
NoEnvironment、明确缺席 BootRoot provisioning 四项任一不满足即以 `AbiRevisionMismatch` 在各自
原有 Entry 出口失败，先于 Clock/Ready/import trap，不解析 provisioning 内容。producer
`c3_system_boot` 的 `require_absent_provisioning` 保持；launch window、machine epoch、Ready
摘要、Package/assembler selector 与 5.3 current-trust 均未改。证据与边界见 tasks 5.1 临时
§274 与 decision-review §274；5.1 仍未勾选。

**2026-09-09 当前出口**：C3 **EXIT REACHED**，tasks 2.1–2.8已完成。§76核对全部原出口并
补齐真实block首段/中点/末页与越界Read：合法4KiB逐字copyback，越界InvalidRequest且Buffer
不变，四次原Close成功。v52/formal67生产基线、256KiB栈不变；无注入七根Ready/CryptoReady、
同盘RecoverOpen及published/unpublished故障回收证据分别由§72–75支撑。
3.1完成交接后进入tasks §4的C4设计门。§77采用内容依赖v1.0的分型/范围/身份规则，
与ServiceRequirements的InterfaceId键域分开；4.1共享codec与独立corpus已完成，shared 247项测试及RV64 no_std检查通过。
4.2已补服务依赖表v1、`package-manifest-design.md`草案及interface contract v1的结构/全文codec（临时§78–79）；
完整manifest v1外层、self revision和对象/interface交叉校验现已落地（§80），shared 269项测试及默认/带摘要RV64 no_std通过。
Native/WASM/ABI/state深验证、symbol/ELF对应及真实closure corpus、provenance和发布恢复仍未闭合，尚不启动C4 runtime或用户admission。
§81–87已补Native notes/dynamic/load recipe/full ABI self检查及实际构建provenance；当前consumer
复用真实Rust Startup入口，并在独立QEMU U-mode harness调用两个provider、发出exact退出请求。
完整semantic profile准入、装配identity corpus、独立machine roster及发布恢复仍是tasks §4的开放门；
该harness不运行ScriptOS StartCommit/D90，不更新冻结C3生产基线或内核栈。
§88补齐当前RV64/LP64、EagerPic.NoTls普通profile支持gate及PT_RISCV_ATTRIBUTES检查，
corpus不再使用平台profile占位值；完整装配identity、C4独立policy及持久发布门仍开放。
§89新增显式Content/Service依赖检查与保留环/共享关系的rooted BFS投影；真实双provider使用
同一consumer self/provenance。完整ordinary policy尚缺canonical输入，此依赖分量不作为
PackageInstance/Assembly/Action/LoadPlan/cache身份，4.2继续开放。
§90补`assembly-identity-design.md`：分开持久部署选择、可变head/显示视图和运行代际，
固定/bin新lookup与旧Action pin、safe branch/head、policy字段来源及有环组复用约束；
完整wire/policy codec和联合identity corpus继续实现，未新增runtime authority。
§91实现完整接口operation集的资源求交分量，reservation不压低，允许额度可收窄，失败
不写output；结果复用现有规则编码。它不代替完整capability/source授权或装配identity。
§92补StateSchema v1完整声明与全对象校验，状态正文/scope/migration选择进入self身份；
包负责实际数据格式与迁移实现，完整StateBinding/namespace/realm/capability仍待闭合。
§93补StateBinding静态输入及state投影：完整owner/scope/schema/迁移variant校验，候选内
单写检查。branch认证与实际lease/迁移事务不由host代签，完整装配输入和联合corpus继续推进。
§94在核对namespace输入时补ordinary manifest的不可变Symlink缺口，按D108保留完整
TargetText，不补隐式依赖或放宽执行选型；namespace canonical输入和实际VFS解析仍待完成。
§95从同一checked依赖图派生/app、/deps只读内容描述，完整self/显式export和原对象类型
得到保留；其余namespace根及完整授权输入仍待闭合，没有新增namespace运行权威。
§96推进独立provenance policy分量与实际ordinary验签，拒绝boot/provenance同公钥或同key ID。
完整唯一manifest/v4摘要和root/formal/raw联合迁移已有设计，尚未切换冻结C3生产信任输入。
§97将独立provenance输入完整纳入唯一manifest v4，root发布按machine公钥/epoch逐个验签，
测试machine epoch升为5。新profile与boot/kernel/raw整代重建，历史v52仍保留；正式
host/cross/ELF/signed raw门、两轮七根Ready/CryptoReady及同盘Open → RecoverOpen均通过。
shared305、packaging141项通过，4.3完成；4.2完整装配identity和4.4持久发布仍开放。
栈配置沿用256/240/16KiB，runtime最深231,328字节；bootstrap60,816、HS126,096字节。
§98核对并补定完整namespace授权前置：七根的单一输入、显式owner显示投影、静态view
closure，以及DataGrant对已打开目录/文件/派生流/映射的撤销与完成屏障。取舍已进入
`namespace-authority-design.md`和authority正文；完整typed输入/wire与联合identity仍待实现，
没有新增VFS运行时或把未知grant digest当作完整policy，4.2保持开放。
§99实现DataGrant选择的208-byte无权威编码，固定稳定名字、分型rights、委托深度及有限
lifetime。来源认证、完整namespace/realm/initial CAP和联合identity继续按原门推进；
没有新增runtime grant表、独立manifest或用户启动证据，4.2保持开放。
§100将七根namespace静态输入接入同一checked Content/State来源，补bin/tmp/data/mnt选择
与完整外部view闭包。canonical投影保留实际授权边界并分离显式显示alias，拒绝source/
child revision错配、cycle和mount shadow。完整Assembly外层wire及其余policy/identity继续
推进，host结构检查不作为VFS授权或用户运行证据，4.2保持开放。
§101在realm/initial CAP接线前补实际Native代码成员边界：只沿所选executable的RuntimeCode
位展开，按(node, executable)保留variant与共享，Service uses另行交给完整授权检查。
该代码投影不代替实例/Assembly/LoadPlan身份；其余完整policy与普通用户启动门仍开放。
§102以真实双import及循环RuntimeCode链接样本补齐共享/多variant/环证据，并修正ELF版本
辅助记录不能越过下一个主记录的错误前提。每成员host重定位与重编号检查通过；ordinary
realm必须是认证User subject，不能由user=None的静态namespace或资源槽身份推出。
§103补普通EntryContract的完整结构codec：固定必需槽位、接口全文身份和env key allowlist，
复用既有HandleType/Startup ABI。实际rights、provider/source和资源预算属于Assembly；
包内明确描述引用、初始CAP覆盖及运行消费继续开放，结构通过不代表admission通过。
§104将明确描述引用加入ordinary manifest v2，逐对象self检查核对完整描述及ID，并迁移
真实Native样本/签名。旧schema不回退，同self同ID冲突拒绝；Assembly跨self冲突与
slot/service/source/policy及实际初始表消费仍需联合闭合，4.2继续开放。
§105从同一checked图派生root描述与provider接口，拒绝跨self同ID不同描述，逐项覆盖
所选Service use和全部ServiceClient槽。共享槽保留provider节点/variant边界，完整operation
候选、limits与effective规则同时保留；来源grant、其余初始槽、realm及运行消费仍待联合
接线，没有新增局部identity/cache或准入捷径。packaging全量180项通过，4.2保持开放。
§106将client对应的provider接收槽显式纳入选择，从所选ProvidedInterface.entry的完整
契约核对用途/接口，拒绝借用其它Entry或按同接口隐式合并。来源设计分清ProcessSelf、
Namespace、provider/client与调用者转交；普通self/VFS producer、完整授权及身份仍须按
联合门实现，既有普通staging与BootRoot路径不混用，4.2保持开放。
§107把全部初始槽来源选择、服务和namespace接入同一图，Required/Optional、用途/来源、
完整对象type/interface、转交模式和服务两侧rights联合检查；namespace必须同User部署域
且与同图/app、/deps相等。输出保留选择，不铸造授权或局部identity；完整source认证、
provider总体规则、realm隔离/资源及ENV继续联合接线，4.2保持开放。
§108将全部client槽连接到同图唯一provider部署/entry/variant/接收槽，以provider明确
候选为起点求交完整规则。每个接收槽只保留一个最终集合，所有operation共享逐origin
累计上限；单个槽被RuntimeCode重复引用不重复计费域，服务环和节点重编号保持。
这是静态共享策略组合，当前来源认证、所有origin的资源总量、realm/ENV及完整identity
和运行安装仍须联合完成，4.2保持开放。
本轮shared 333项、packaging 201项全量回归及RV64 package-format无标准库编译通过；
设计取舍和细项证据见临时§108。
§109把持久EnvironmentPolicy接入逐Native实例检查结果，按实际EntryContract验证模式、
canonical可见key子集和EnvBlock容量。actual view/revision/values仍是每次Launch的输入，
不成为Assembly或代码实例身份；ENV-1运行服务/内容codec/MM seal、realm/总资源、来源
认证及完整identity继续开放。现有LaunchAuthority.resource_budget仅约束staged handles，
已记录为资源门后续设计边界，不能当CPU/内存/I/O额度。
shared 337项、packaging 204项全量回归及RV64 package-format无标准库编译通过，细项证据
见临时§109；4.2保持开放。
§110将持久资源规则接到checked Native组合，区分纳秒周期CPU/I/O与进程、线程、handle、
内存、队列和全部provider接收位置的同时占用上限。workspace/user/instance必须恰覆盖，
父子周期相同且逐维收窄；初始Process/Thread/页与启用handle的必要下界不可省略。
静态ceiling允许子额度重叠，不分配资源或保证同时兑现；Preserve commitment仍须单独
担保。实际metering、跨owner扣账与回收、active policy转换、realm/来源认证和完整
identity继续开放，4.2不关闭；设计与验证记录见临时§110。
§111把每workspace唯一的显式隔离选择并入原资源组合，直接改名NativeDeploymentBindings。
RuntimeCode共享宿主执行域，Native target/class沿实际self/profile取得；不新增realm ID、
库级policy或重复format。实际HiveBase容器/trusted admission、跨workspace gateway边界
及完整identity继续开放；generation不进入持久选择，4.2不关闭。packaging全量211项、
OpenSpec strict与目标格式检查通过，细项见临时§111。
§112将Native Action声明直接接入部署组合，按目标workspace/User/name严格排序并
检查引用，只保存名称和原部署关联，不重复entry/subject。别名不创建实例或额度，
Named过滤不要求当前表恰覆盖；完整wire/identity、旧Action pin和实际授权继续开放。
packaging全量213项及OpenSpec/目标格式检查通过；细项见临时§112，4.2不关闭。
§113补齐同图多根依赖拓扑，按Native声明键排序锚定并保留跨根共享、环和包级全部
Content/Service选择。原单根projection/digest不变；完整Assembly策略编码、相关实例
投影与全部identity仍待联合，不能把forest当完整身份。packaging全量216项及OpenSpec/
目标格式检查通过，细项见临时§113，4.2保持开放。
§114将当前checked Native的依赖、部署域/资源、code/namespace、ENV/初始grant、
provider/client原始与最终policy及Action统一为SOSNSEL1静态投影，全部图/实例引用
canonical重编号。重排不变、各字段变更及交集相同而原始规则不同的反例已覆盖，
packaging全量222项通过。完整Assembly wire、相关实例/SCC投影和identity corpus
继续推进；没有新增hash或runtime authority，4.2保持开放。细项见临时§114。
§115落地SOSNREL1当前Native相关投影：从根按client槽顺序沿checked provider关系BFS，
重锚定同一包图，只取可达Native的父域/自身policy，保留provider原始与最终规则，
省略反向clients、Action表和自身声明key。其它client仅通过final变化影响共享provider；
GrantRef不按名字建图。双向环/自环与重排、无关client/User变更和实际final变化已验证，
packaging全量225项通过。全局共享对应、完整wire/identity链仍待实现，4.2保持开放。
§116在两份checked组合间实现静态correspondence：同workspace/key且SOSNREL1相等的
候选，经过Native依赖收敛、同快照包节点双射冲突检查及失效传播，按current声明顺序
输出局部索引pair。单根全相等的Runtime共享拆分/合并会排除A/B而保留独立C，前后
不同包节点/Native顺序及双向环也已验证，packaging全量228项通过。运行对象/授权与
lease关联、完整wire和identity链继续验收；4.2保持开放，细项见临时§116。
§117明确多workspace Native组合只是host联合检查窗口，各workspace仍独立拥有
AssemblyHead；generation/CAS/OperationId属于提交事务，不混入持久选择。WorkspacePolicy
增加稳定assembler来源键，逐实例核对namespace ActionView同源，并纳入全量/相关投影。
同名不证明当前来源权限，也不要求source恰在本Native图内。完整外层持久格式、跨域
external binding/gateway及当前Head授权继续验收，4.2仍开放，见临时§117。
§118补全host跨workspace服务边的gateway来源和边界规则输入：恰覆盖实际跨域client槽，
完整接口求交结果单独留在route，避免一个出口限制反向改变共享provider。全量/相关
选择承诺来源及原规则，仍不创建gateway、不导入当前channel/generation或跨Head事务。
完整external wire、目标导出认证及运行资源门继续验收，4.2保持开放。
§119落实已有依赖forest分量的无堆shared导入检查及host真实包重验，不改变producer字节
或单根hash域。583项shared/packaging测试及RV64 no_std检查通过；完整target witness和
外层身份链继续定稿，不能以分量parser成功代签4.2或运行授权。
§120将既有code projection接回checked graph，按root entry/variant重新派生闭包并逐byte
核对，实际Service uses始终来自当前图。真实多import、共享/独立variant和RuntimeCode环
导入后继续通过重定位与最终权限检查；packaging全量237项通过。完整Native/Assembly
外层及联合身份仍继续闭合，4.2保持开放。
§121区分相关选择与provider聚合的完整核验证据，按指定workspace的全部跨域边派生
target roots，联合核对两份checked组合的exact声明/相关选择与共享关系。无关root不
参与本次共享冲突判定，但其对provider final的实际影响仍由完整聚合保留。packaging
全量241项通过，涵盖双target共享/拆分和包/Native重编号。完整外层
wire/identity、已发布证据来源和当前可用性继续接线，4.2保持开放。
§122补完整namespace/state投影导入，恢复选择后复用原包/域/view/状态检查，再与输入
canonical字节比较。外部view索引按稳定来源重建；当前授权仍由外层取得。244项
packaging测试通过，完整Native CAP/realm/资源与每workspace外层导入继续接线。
§123接通完整SOSNSEL1窗口导入：恢复原始ENV/grant/policy/realm/资源/Action选择，
复用实际包、namespace及原联合能力/部署检查，重算全部派生字段并全文比较后才调用
消费方。每workspace发布wire/identity、来源授权及跨实例状态写者入口继续闭合；
没有新运行对象，4.2保持开放。
§124在Native联合入口比较全部namespace的checked可写BranchRef，拒绝分别检查也合法
的两个同branch写者。namespace保留typed状态并复用原encoder，不增加wire或证明对象；
实际schema兼容、branch授权和lease仍归激活事务。56组矩阵及导入反例、packaging全量
249项通过；每workspace发布wire/identity继续推进。
§125将每workspace选择从host联合窗口分离：SOSWSEL1显式owner policy（含空装配），
全部local Native先作种子再展开远端服务闭包，保留多根共享；local完整namespace/Action
与remote相关见证分开，provider final仍取完整联合计算。正式外层独立导入/hash与已发布
证据绑定继续推进，4.2保持开放。
§126接通SOSWSEL1有界导入，复用窗口字段Reader；owner/local前缀、namespace模式及
引用范围先检查，再按外层expected owner与完整checked证据全文核对。远端related输入
不获得完整窗口重建入口，也不自证聚合。正式hash与发布认证、完整身份链继续实现。
§127固定Native/headless v1内容摘要及source-bound Action：复用BLAKE3与原canonical
全文，三种摘要分域，不转换为内核u64身份。Action从实际checked域/User/name声明
派生；related相等仍需全图共享对应。交互profile、LoadPlan/cache和发布证据链继续
实现，4.2保持开放；精确格式和取舍见Assembly身份设计与临时记录。
§128接入从同一checked装配及原始ELF派生的NativeLoadPlan静态内容：source/related/
namespace、完整ABI profile、段/RELRO、NEEDED成员及相对重定位共同进入SOSNLDP1，
摘要作为该类计划cache key。实际base不进入内容，host物化拒绝任何不同member重叠。
独立cache正文导入、获授权发布/当前证据及MM安装封页、交互profile继续实现，4.2未完成。
§129补SOSNLDP1借用导入视图，复用原组件容量与ABI/profile检查，扫描完整body而不
构造recipe。metadata用于取得候选source，实际消费仍与独立checked计划全文核对。
静态导入不承担持久cache或发布认证，4.2继续开放。
§130核对正式raw-store的ObjectPut/RefCAS、最新terminal receipt和双Flush提交路径，
固定Package Store发布边界：完整记录durable后以exact revision缺席CAS发布，保留闭包claim；
回复丢失从上层journal/索引恢复，不能借旧raw回执或内容相等代签成功。包ObjectHash与
raw ObjectId分域，原始对象存储映射需支持超过256KiB；映射/journal定量格式及corpus
下一步闭合，4.4保持开放。详见[发布设计](package-publication-design.md)，未新增runtime状态。
§131实现原始对象到raw-store的唯一存储映射：96-byte根、256KiB内容片段与4KiB/126项
顺序索引页。shared codec及64KiB有界流式校验重算raw/完整原始摘要，支持空对象和
u64长度，不因单raw对象容量限制manifest。真实full/stripped Native及跨页大对象、
覆盖/顺序/hash/长度反例已验证；完整包发布记录、候选/journal和持久恢复继续完成，4.4未关闭。
§132固定并实现完整包根记录：内联manifest、全部对象映射、原policy分量与证明集合
映射，最大156,000 bytes。Native host入口按独立expected revision和当前machine policy
重查full-self/profile、每份签名及全部原始对象/证明存储映射；多history和跨raw容量证明
集合通过，格式、签名/信任、原始内容和存储漂移均拒绝。operation/journal、revision索引
提交与回复丢失恢复下一步接线，4.4仍开放；本切片不证明根记录已durable或来自获授权索引。
§133固定并实现256-byte publication journal：已知Head、Prepare/Terminal交替与连续
sequence，caller持久token和exact candidate绑定；Prepare记录原winner/缺席，使相同
record的Published/Existing可区分。host按读取预算核对完整链与指定操作复用，预算/读取
失败不变成missing，旧NotPublished不因后续操作发布而失效。M1保留全部历史/claims；
原raw ObjectPut、Head/revision CAS和实际挂载恢复corpus下一步接线，4.4/4.5保持开放。
§134原raw页级发布corpus已接入：实际ObjectPut/Head/revision CAS COW计划生成页镜像，
464个Write/Flush中断组合逐个全量mount、RecoverOpen再mount，核对会话/代际与完整
日志/索引/对象claim。NotPublished后重提、同candidate Existing、持久Conflict replay
和回复丢失通过，坏payload/同ID不同Ref sequence拒绝。它是host完整页持久前缀模型，
未运行target Endpoint/设备；下一步按原要求审计4.4完整覆盖，4.4/4.5目前仍开放。
§135补齐不同合法record的first-published winner和当前trust变化，606个原raw中断组合通过。
候选必须匹配当前policy快照；已发布记录按独立当前policy重验全部原证明，不以历史快照
冻结roster，撤销/epoch变化也不擦除发布历史。4.4原设计要求与证据逐项核对完成，关闭
该门；target Endpoint、unknown fail-stop与容量不足的实际服务验收留在C4实施窗口。
下一步回到4.2完整装配/身份链剩余项，4.5联合门与exact十一根运行投影尚未开放。
§136完成4.2原schema/canonical corpus审计：真实full/stripped的同consumer self/provenance
双provider分支贯穿选择导入、workspace全文核对、Action和LoadPlan/cache重派生；另一
合法分支的window/workspace/plan不能混入当前图。五类静态身份与原字段/图关系矩阵
闭合，4.2关闭。4.1–4.4现均完成，下一步4.5联合PKG-1投影exact十一根实施窗口，
尚不创建新root/policy/runtime或用户admission；M1交互和真实activation仍须后续完成。
§137完成4.5联合审计与authority投影，当前进入tasks §5的十一根实施窗口，下一项5.1。
四新root/catalog尚未实现；默认normal只准备输入，不通过假UserId激活。四独占domain、
46 objects/12 edges、D130首consumer与Audit容量门见实施设计。本轮仅文档，不新增运行证据。
§138开始5.1：catalog v1复用原dependency forest与action seed，shared codec/host真实Native
构建导入已落地。独立commitment之后重验exact包/签名/entry/code closure，不产生User或
Assembly。raw provisioning、machine selector和四服务初始合同尚未接通，下一步继续5.1。
§139接通离线raw provisioning：原完整mount共用，实际ObjectPutNew/RefCAS及全部record/
claim/证明回读、文件RecoverOpen后重验闭合；输入非法/容量不足不发布。离线会话保持实际
Open，首runtime必须RecoverOpen，Close仍由后续真实协议完成。5.1继续selector与四root契约。
以下带日期补充保留历史过程，不覆盖本段当前结论。

**2026-09-08栈预算裁决，2026-09-13更新**：用户明确允许扩大内核栈、减少单帧优化。
C3采用256KiB Thread/idle stack与240KiB runtime call-depth/live-token预算；§264按真实
resident/VM反馈把C4实际分配扩为512KiB、预算496KiB。两档入口余量均16KiB，D126 bootstrap
64KiB与HS128KiB分别保持。下文旧32KiB/24KiB数字属于历史工件证据，不能继续作为新增拆分或
scratch的要求。预算与PM接缝记录见[临时决策§30–31](decision-review-2026-09-08.md#30-用户裁决扩大内核栈停止围绕旧单帧阈值做优化)。
新预算已通过 formal26 的 ELF/backing/signed raw 门与 v17 QEMU 回归；容量放宽不代签2.4资源闭包。

**最新验证补充（临时§67）**：生产基线v51/formal66沿用256KiB栈，完整最深调用链231,328字节。
MM完成窗口校验、私有registry staging及六次启动调用后，在原Ready请求处注入真实取指故障，
MM原D90、PM自然退出、878页回收、35项final事件、registry退役及883轮结束通过独立核验。
本轮只扩展host fixture，覆盖内核staged import因scrub Retry保留后经MM/PM终止与window关闭的
terminal retirement预检；未越过Completion/双方ack屏障。§68进一步核对正式同步HS不产出
Uncertain，当前没有该Retry返回用户态的实际运行依据，staged candidate最终组合证据保留为
未证明；不新增测试专用production接口。全Ready后MM真实故障已通过：原MM D90/control
revoke各一次，四个ordinary successor自然Exit，PM原Clock拒绝后自然Exit15/stage4，七根
published、829页scrub、35final、control退役和863轮结束由独立verify核验。§69进一步完成
RNG已Receive且原Unavailable Reply未提交时的首因fault：原Invocation/envelope/Reply关联、
七根最终释放、829页scrub、35final/control退役及865轮结束通过。不代签DMA执行中或Entropy
用户态Close。§70已实现内部MmTerminalOnly，复用原Ready-MM身份和PM barrier；全部ecall
在解码前拒绝，原非法指令进入既有D90。v52/formal67的929项kernel host及cross/ELF/debt/
signed raw通过，最深链仍231,328字节。真实Entropy原WaitMany入口PC0后，MM恢复原Wait，
原Clock收到15后自然unimp，完成原D90/control revoke；PM自然退出后829页scrub、35final/
control退役及864轮结束由独立verify通过。其它故障时序和C3出口保持未完成。
§71同v52另补Audit真实partial-store：写出32字节后受控清SUM，原cause15/fixup返回12，
source未提交、Wait原sequence1/READABLE保留，重试逐字交付同一EventId(1,1)；原启动继续到
RawStore Ready及299条Drain，独立verify与29项Audit host通过。受控CPU故障和外部公开重试
的边界见临时文档，不作为正常映射竞态或服务自身恢复的证明。
§72进一步闭合2.7：非空source下capacity+1仍保留原record/Wait，30项Audit host通过；
实际容量首因后Block/PM自然退出、5published/2unpublished、829scrub/35final/control退役与
852轮结束通过。当前v52无注入正常运行也完成mount/CryptoReady、全部Ready和301条Drain。
§73已补齐2.8：Audit暂停Drain、63次Yield期间其他根完成62轮调用，原Start返回20。
只读短程复核实际64槽无Vacant分支；完整运行Block/PM自然退出，5published/2unpublished、
829scrub/35final/control退役及852轮结束通过。结合现有正常和Audit退出证据，勾选2.8；
生产仍为v52/formal67，栈保持256KiB。后续核对2.2–2.5，raw-store重挂载/unclean recovery
等剩余出口继续独立闭合，不重复已完成的copy、容量或消费者停顿场景。
§74已按原要求勾选2.2，签名七根镜像回读/正常stage-only与Audit前置均有完整证据。
两次实际同盘启动另完成Open→RecoverOpen：anchor1/Closed→2/Open→3/RecoveredOpen，
session0→1→2、unclean0→0→1；两轮全部Ready/CryptoReady、301/304条Drain及原ClockEpoch1/2
通过，前后完整anchor/transaction与BootControl事实由独立链式verify核对。已挂载后异常中断
的重挂载子项闭合；2.3–2.5其余适用门继续汇合，不将此等同事务中途crash或POWER clean关闭。
§75已逐项核对2.3并勾选：ordinary三类终态入口、同一canonical current validator、source/idle
两栈域、不可失败tail与scratch清理及不同successor均有host/ELF/实际运行证据；其余root备注
已过期。2.4也已完成：七根全Ready后PM真实instruction fault，barrier后零用户restore，
七个D130、829个HS scrub、35个final事件/control退役与867轮结束均通过独立verify。
原Wait/IPC/Device/AS/Completion闭包逐项核对，Audit内部source依D131保留至重启。
下一项为2.5整个C3出口汇总；staged-import Retry不可达组合仍按§68保留条件性债务。
按用户再次确认，维持Thread/idle 256KiB，不为单帧数字增加拆分或scratch。
零digest ReadyFailed待办经完整
decoder/dispatcher调用链核对撤销为误报；证据和边界见[临时§67](decision-review-2026-09-08.md#67-撤销零-digest-误报补初始化后的-pre-ready-mm-时序)。

**2026-09-08 MM D90 当前切片**：Ready MM 已接联合 control revoke/fault freeze/provider Closing，
Started-not-Ready MM 复用同一 D90 尾段并保留实际 Armed handoff / Prepared control；双方退出顺序、
exact replay 和 commit 身份漂移拒绝通过 907 项 kernel host 回归。formal26 完整门及 1 项 signed
raw 语义通过；39 runtime ROOT 最深 185,184 / 245,760 bytes。最新冻结为 `audit-seven-v17/`，
正常 QEMU 两批 RNG / Entropy、CryptoReady、RawStore Ready / 301 条 Drain，以及早期 PM 退出
清除 current 的回归通过。slot 剩 356,992 bytes，resident 仍 878 / 1024 页；身份与证据见临时决策§34。
formal MM trap 跨栈尾段、D130 typed final release 和 PM 整代回收仍未完成，2.4 不勾选。

**2026-09-08 PM 跨栈当前切片**：三个 PM 终止入口现在先在源栈准备完整事务，再切到既有 idle
栈执行 D90，保留 ReadyFailed 的 materializer journal / phase 收尾。formal29 完整门通过，kernel
909 项（908 常规 + 1 signed raw）、42 条 runtime ROOT，PM source 最深76,736、idle32,016 bytes。
最新冻结改为 `audit-seven-v19/`；ProcessExit、ReadyFailed、真实 instruction page fault 三个早期
PM QEMU 场景均观察到首写前切栈、D90后current清零。正常七根启动、两批RNG Reply及CryptoReady
通过，本次含一次早期DeadlineExceeded，最终302条Drain。完整身份和证据见临时§35。
PM Unhealthy classifier、可消费wake的整代continuation、MM formal终止与D130 release仍未完成。


**2026-09-08 PM provider联合切片**：PM D90现在一并关闭真实provider Endpoint，并将未启动
permit Terminal与DestroySource按PM冻结后的状态放进同一个Wait batch。先Closing metadata、
再child cleanup归还PM client引用，最后PM freeze/联合Wait/ledger，避免旧引用快照覆盖正常release。
910项host和formal30完整门（另1项signed raw）通过；42个runtime ROOT，PM source最深120,832、
idle41,856 bytes，仍使用256/240/16KiB配置。冻结镜像为`audit-seven-v20/`；三个PM终止QEMU
及正常启动/两批RNG/CryptoReady/302条Drain回归通过。身份与本次证据见临时§36；2.4保持未完成。

**2026-09-08 kernel D90 首轮切片**：PM barrier 后从账本逐个选择尚无 TerminationFact 的
started ordinary root，MM 最后；每根独立预检/提交 D90 和 future wakes，既有 idle 栈每轮重置，
不增加持久游标。PM 自身也消费联合 Wait 的 future wakes，删除旧 registration-zero 门。
退出准入只要求无 current/active hart，保留 resident_harts 供后续 typed shootdown；原首次启动
Gate-1 不变。912+1 内核测试、formal33 全部门和 43 runtime ROOT 通过，新入口最深209,696 bytes，
沿用256/240/16KiB。最终 `audit-seven-v22/` 的早期 ReadyFailed 与七根 Ready 后 PM ProcessExit
均通过 QEMU；后者实测六次 D90、MM 第六、下一次返回 false，全程无用户恢复。临时§37记录
裁决、v21准入失败及修复、SHA与证据。IPC/bulk/fault/D130/completion回收仍未齐，2.4不勾选。

**2026-09-08 kernel IPC 回收切片**：全根 D90 后核对全部 ledger/lifecycle termination facts 与
零 Wait 注册，复用含 bulk 的 `reclaim_provider_ipc_step`，按 ordinary/MM/PM 顺序记录真实IPC receipt。
Frozen bulk view改为按两侧实际phase解析，不放宽Published/Frozen边界。913+1内核测试、formal34完整门
及43 ROOT通过，退出入口仍209,696 bytes/240KiB，resident878/1024页。最终 `audit-seven-v23/`
QEMU全Ready退出实测六次D90、一次bulk/Invocation terminal和五份IPC receipt；提前到最后Start后的
首次Yield退出也完成六次D90及五份receipt。详见临时§38；Device、剩余bulk ownership、fault、D130与
completion仍待收尾，2.4保持未完成。

**2026-09-08 ordinary ReadyFailed**：v47在Audit首次Ready前提交公开失败请求，真实D90唤醒
PM原StartPermit Wait；用户返回Terminal/u64::MAX，PM自然声明ProviderDead/PermitTerminal。
3根published、4根unpublished的final release/双方ack、829页scrub和MemoryControl退役通过，
835轮结束。证据见临时§62；镜像/期限/256KiB栈保持。MM Ready后真实零PC故障已在§63
定位到MmActive被formal fatal guard拒绝，尚未进入MM D90；该正式接线及其它根/调度时序待补。

**2026-09-08 全Ready后Audit退出/硬件故障**：共同launch起算与正文一致。v47仅保留8个启动观察断点，
terminal断点推迟到注入前安装；原30秒窗口内六次Start完成，MM及ordinary roles2–6实际Ready。
随后Audit公开退出、PM原Clock拒绝15后自然退出，七根published D130/final release/双方ack、
829页scrub与MemoryControl退役全部通过；同镜像全Ready后PC=0真实取指页故障也完成同一闭包，
两次各867轮结束。见临时§61；原v47镜像/期限与256KiB
栈均保持。ReadyFailed/MM fatal及ordinary successor其它时序仍需独立验证，整体项不代签。

**2026-09-08 post-MM StartFailed 原错误回复**：从原PM permit保留canonical root plan，
对照lifecycle/ledger StartFailed、retained rollback、首因及错误状态后，沿exact Unhealthy PM
回复并由PM自行退出。真实WaitSource耗尽的身份漂移反向测试、formal61完整门/929项kernel
host通过；v47公开Wait越过原启动期限后提交原Audit permit，真实失败回复8、PM自然退出，
829页scrub、七根final release/双方ack与MemoryControl退役，834轮结束；零PC回归835轮。
证据见临时§59，栈保持256KiB。去除启动期PM trap观察后仍跨过C3 300M tick启动预算，
起算/耗时下一步按§60核对；全Ready后Audit故障未到达注入点，2.3/2.4/2.7/2.8不勾选。

**2026-09-08 零PC取指故障修正**：通用trap身份检查保留CSR/frame精确匹配，移除额外
sepc非零门；不返回的Fault/D90不借用syscall continuation要求。formal60完整门/929项kernel
host通过；v46真实Audit PC=0产生取指页故障，完成D90、PM自然退出、829页scrub和七根
final release/双方ack，835轮结束；同内核self-exit回归通过。栈仍256KiB，见临时§57。
全Ready后Audit故障探测被post-MM StartFailed的生产fatal挡在注入前，已单独记录§58待处理；
2.3/2.4/2.7/2.8整体仍未完成。

**2026-09-08 Unhealthy PM 终态入口**：复用原ledger完整health与canonical PM证明，将
MMStartFailedPm收敛为PmTerminalOnly；非退出ecall在子分发前回复ProcessExiting，PM原错误
分支自行退出，MM失败仍保留原强绑定和status。formal59完整门/929项kernel host通过；v45
Audit真实self-exit后PM自然声明退出，829页scrub、七根final release/双方ack、MemoryControl
退役，835轮停止；同内核MM StartFailed回归880轮停止。栈保持256KiB。证据和裁决见临时§56；
其余ordinary/MM/全Ready后故障矩阵未代签，2.3/2.4/2.7/2.8整体不勾选。

**2026-09-08 MM StartFailed 最终收尾**：原 MM lease 消费点将完整 fault rollback fact
移交 ledger RolledBack slot；原 window 与 semantic 页在既有 idle gate 清零，全根
Completion/双方 ack 后退役原 registry。失败计划不授予 handoff/control 的最终关闭豁免。
formal58 完整门通过；v44 的真实 launch-expiry StartFailed 场景经49+829页HS scrub、
七根 final release/双方ack 后880轮停止，同内核 pre-Ready 回归884轮停止。Thread/idle 栈
保持256KiB，最深退出链231,328 bytes。证据与边界见临时§55；2.4整体保持未完成。

**2026-09-08 MM StartFailed transport 关闭**：原 window 与 whole-root detach 在同一失败
事务预检，消费同一次 VM closure 后进入 Closing，原逐页凭证继续用于 HS scrub/recycle。
正常 MM Start 只读预检；真实失败 fixture 已验证一次撤映射、错误 receipt 与可重试响应后
两页实际回收至 Closed。fault rollback 的 ledger 归属、idle 调度和该身份的 registry retirement
另行闭合，不以本切片代签整代失败收尾；证据见临时§54，2.4 保持未完成。
formal57-r2 完整门与最终 v43-r2 pre-Ready PM exit QEMU 回归通过，884 轮推进；
这条回归不代签 MM StartFailed 的 QEMU 收尾。

**2026-09-08 Ready MM control 退役**：D127 的 Revoking→Retired 接入原全根 final wave。
首个 effect 前核对原 ledger activation/termination 与 canonical profiles，全根 Completion/
双方 ack 后清原 profile 并置 Retired；普通关表仍保留 Revoking。guest 重初始化、同代 MM
replacement 与 workspace restart 保持独立。formal56 完整签名门及非空 profile 定向测试通过，
退出最深 231,328 bytes/256 KiB；实际 QEMU 证据见临时§53，2.4 保持未完成。
v42 三条 QEMU 均通过：正常全 Ready 在七根 Completion/双方 ack 后 control retire 返回一次，
868 轮 true/第 869 轮 false（含一份实际 Pending Bulk terminal）；Ready 后提前退出同样退役，
834 轮；pre-Ready 原 registry 事务 884 轮。输入、摘要与精确提交顺序见§53。

**2026-09-08 pre-Ready registry final wave**：在所有最终 effect 前，原 materializer 完整校验
registry/root receipts、MM termination、Armed handoff/Prepared control 和 Closed window，计划
仅在同 gate 借给 router；全根 Completion/双方 ack 后消费 optional staged import 并进入 Retired。
formal55 完整门、926 项 host 及 v41 真实 pre-Ready QEMU 通过：49 页 transport+829 页 semantic
HS scrub、2 份 published+5 份 unpublished Completion/双方 ack，原 registry 退役返回一次，
884 轮 true 后下一轮 false。最深退出调用链仍 231,328 bytes/256 KiB。其它 generation owner、
materializer-owned failed roots 和 staged candidate 的独立实测继续拆分，2.4 不勾选；见临时§52。
v41 同镜像 post-Ready 提前退出与正常全 Ready 均通过：分别 834/867 轮 true 后下一轮 false，
后者 7 次 detach、829 页 HS scrub、7 份 Completion/双方 ack。脚本、输入摘要和观察边界见§52。

**2026-09-08 混合 root final wave**：原短生命数组联合两种typed plan，完整root/ledger槽和
跨表引用数预检后先提交PM，再提交其余root。非零StartFailed必须匹配原termination和RolledBack
fact，最终完成观察要求全部root的Completion/双方ack。925项host、实际PM先关闭两个permit观察
再finalize child的fixture、formal54完整签名门通过；256KiB栈不变，最深231,328 bytes。
未Ready MM owner与materializer-owned失败root的混合收尾仍待闭合，2.4不勾选；详见临时§51。
v40真实MM Ready后提前退出通过：5份原typed rollback、2次detach、829页HS scrub，7次预检
先于2份published和5份unpublished Completion/双方ack，834轮true、下一轮false。此为root集合
闭合证据，不代签generation owner退役。
v40同镜像全Ready回归也通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；两条最终QEMU证据和输入摘要见临时§51。

**2026-09-08 per-root final release 输入收敛**：去掉原unpublished plan/closure对全代rollback
receipt的耦合，原draft与ledger terminal root共用同一typed plan校验；Aborted permit的
Process/LaunchOperation/LaunchAuthority、唯一Frozen Thread和原fault/AS/scrub/table必须全等。
全代materializer预检保留，closure编码域改为v2。925项host和formal51完整签名门通过，最深
231,328 bytes，256KiB栈不变。混合代caller、精确非零status准入和未Ready MM owner收尾仍待
接通，2.4不勾选；详见临时§50。
v38同镜像全Ready QEMU通过7次detach、829页真实HS scrub与7份Completion/双方ack，
867轮true、第868轮false。此为原published路径的v2回归，不代签新adapter的runtime接线。

**2026-09-08 未启动 root resident scrub**：在原整代屏障后，核对ledger完整fault rollback及
lifecycle原StartFailed/detached身份，再复用原journal和HS request/receipt清零。925项host与
formal49完整签名门通过，最深231,328 bytes，栈仍256KiB。v36真实PM提前退出完成全部829页
semantic scrub（新增未启动五根的698页）、49页transport及两个published AS detach，883轮true；
最终prepare仍StalePermit且无Completion，2.4保持未完成。见临时§49。
v36同镜像全Ready回归通过7次detach、829页scrub及7份Completion/双方ack，867轮true、
第868轮false；本次Pending bulk为0。

**2026-09-08 未启动 root fault 回滚证明保留**：三条 ledger-owned cleanup 路径在首个副作用前
准备 typed fault plan，消费 lease 后把完整 fact 留在原 view journal。原 materializer-owned
PM/MM失败与整代回滚保持独立。925项host、扩展的真实PM清理fixture和formal47完整签名门通过，
栈仍256KiB，最深231,232 bytes。v35提前退出观察到五个child的真实typed rollback入口/返回，
后续仍完成49页transport、2次detach和131页semantic scrub；最终StalePermit、无Completion，
未启动root的scrub/final release与剩余owner仍待闭合，2.4保持未完成。详见临时§48。
v35同镜像全Ready回归通过7次detach、829页scrub和7份Completion/双方ack；867轮true，
第868轮false。退出断点按阶段安装，本次Pending bulk为0。

**2026-09-08 未 Ready MM 的 import transport 回收**：全代 D90/IPC/Device/layout 屏障后，
从 exact MM termination、StartFact、Armed handoff、Prepared control 绑定原 window journal，
整窗关闭一次，每轮最多 scrub/recycle 一页，Closed 后才进入 D130。保留 registry/control/handoff
owner。925 项 host 和 formal46 完整签名门通过，最深231,232 bytes，256KiB栈不变。v34真实
PM提前退出完成49页transport、2个AS detach和131页semantic scrub，185轮true后在最终prepare
返回StalePermit；transport切片通过，完整提前退出未通过。未启动root与剩余owner仍待处理，
2.4保持未完成；临时§47保留负证据、详细计数和摘要。
v34正常回归在七根Ready后再安装退出断点，通过7次detach、829页scrub及7份Completion/双方ack，
867轮true、第868轮false；此次无Pending bulk。两次提前安装全部退出断点的启动失败保留为负证据，
没有修改guest时钟或production deadline；详见临时§47。

**2026-09-08 已发布 root 最终回收**：整代 detach/scrub 后一次准备全部 lifecycle/ledger
最终计划，并核对跨表 Buffer/Device 总引用；同 gate 按 root index 完成 fault、root/ASID、实际
HandleTable、Thread/Process 回收，保存完整 Completion 后确认两侧 ack。PM 先关闭 child permit
观察，child 后回收 permit 槽。925 项 host 测试通过；formal45 全部门与 signed raw 通过，栈深
230,704 bytes，仍用256KiB。v33 QEMU 全Ready且有1个Pending bulk退出：7次最终prepare在首个
提交动作前完成，7份Completion/ledger记录/ack在一轮true提交；共868轮true、第869轮false，
exact完成观察通过且无用户恢复。完整证据和边界见临时§46；未启动/未Ready MM及整代owner
retirement仍待处理，2.4保持未完成。

**2026-09-08 D130 拆页/清零接线**：全代 D90/IPC/Device/runtime placement 屏障后，正式 idle
沿原 AddressSpace phase / resident journal 每轮 detach 一个 AS 或真实 HS scrub 一页。Ready MM
的最终 control 观察要求 Revoking 与 lifecycle exact TerminationFact，移除观察后保留 binding/profile。
924+1 kernel 测试与 formal44 全部门通过，退出调用深度 230,704 bytes，仍用 256KiB 栈。
root/ASID、fault domain、HandleTable 与 Completion 最终 release 尚待接线，2.4 不勾选；临时 §45
区分本阶段证据和后续 Completion-aware barrier 债务。
v32 QEMU 全 Ready 退出通过：原前置闭包后完成 7 个 AS detach、829 页真实 HS scrub/journal commit，
共 866 轮 true，第 867 轮 false；idle SP=0x5afa7000、current/sscratch=0，无用户恢复。输入与
runner/observer/trace 摘要已核验，证据在 `audit-seven-v32-generation-d130-detach-scrub4/`。

**2026-09-08 最终句柄引用预检修订**：Buffer/Device从use-time current_revocation检查改为
exact终态和引用数预检；按原HandleTable计划统计本次全部release，防止同对象多句柄下引用不足。
使用权限不恢复，Device仍需已消费driver receipt。924+1 kernel测试、formal42完整门和v30启动/
退出回归通过，仍用256KiB栈。正式D130尾部未接通，MemoryControl与Completion继续独立处理；
2.4不勾选，证据边界见临时评审§44。

**2026-09-08 runtime placement收尾**：全D90/IPC/Device barrier后，kernel沿原slot完成
BulkRevoked逐页HS scrub与projection release/ack；BulkReserved验证同代Frozen双方、exact
CallerOwned Buffer及空provider range后撤销observation，不提前清引用或owner页。923+1 kernel测试、
formal41完整门通过，栈仍256KiB，退出入口209,696 bytes。v29全Ready自然退出完成5个placement
release/ack，总计30轮true、第31轮false；借出期间退出专项按ReturnOnAnyTerminal先归还，再释放
4个placement，共31轮true。BulkRevoked尚无实际QEMU scrub覆盖，详见临时评审§43。
D130/HandleTable/completion尚未闭合，2.4保持未完成。

**2026-09-08 Device pin与最终receipt接线**：全D90/IPC后先terminal revoke原DmaWindow，
再quiesce/附件解绑，从原custodian pin journal完成backing unpin/release和resident DMA detach，
最后fn24及ObjectAuthority联合验证的driver receipt。terminal Buffer保留引用供后续HandleTable关闭。
920+1 kernel测试、formal40完整门与v28 QEMU通过；26轮true包含2份window撤销、2份pin回收、
2台Device释放和2份driver receipt，第27轮false，无用户恢复。栈保持256KiB，退出上界209,696 bytes。
D130/HandleTable/completion等整代闭包仍待处理，2.4不勾选；证据与裁决见临时评审§42。

**2026-09-08 Device attachment正式接线**：全设备静止后，从原slot选择附件，每轮DMA或MMIO
解绑一个。DMA静止receipt由已保存fn25 grant私有派生，失败保留同operation；MMIO复用Frozen
视图的逆序撤映射。formal39与v27 QEMU通过，18轮含4个真实附件终结；pin/Buffer与最终Device
reclaim仍保留。另修正G-stage先清slot再验leaf的错误，详见临时评审§41，2.4不勾选。

**2026-09-08 Device quiesce正式接线（接续下述机制切片）**：fn25返回独立可信静止事实，
kernel落入原Revoking slot后释放Stop journal；全D90、全IPC之后每轮静止一个Device。
QEMU backend执行有界VirtIO reset与隔离目标source的PLIC completion，保留全部attachment和pin。
fn24已接入真实backend，但最终Device reclaim、逐项解绑与pin释放尚未闭合，2.4仍未完成。
formal37完整门及v25 QEMU通过：14轮推进包含两次真实quiesce，细节与证据边界见临时评审§40。

**2026-09-08 Device quiesce机制切片**：HS原Revoking lease新增同operation的quiesce事实；允许
attachment存在时先静止硬件并保留physical owner，计数归零后才terminal release，成功重试不重复
backend。3项独立authority/counter测试与formal35完整门（913+1 kernel、43 ROOT）通过；沿用
256/240/16KiB，退出209,696 bytes、HS122,896 bytes。`audit-seven-v24/`七根Ready后PM退出QEMU
回归通过，仍为六次D90、一次bulk/Invocation terminal及五份IPC receipt。仅机制，真实reset/PLIC、
private quiesce wire与kernel DMA/MMIO/pin回收尚待接线，fn24仍关闭；2.4未完成，详见临时§39。

**2026-09-08执行更新**：用户授权未逐项决策按推荐推进并写临时记录。[D131](../../../docs/decisions/D131-startup-audit-collection.md)
已采用独立Audit root、C3七根/C4十一根、有界易失启动spool及C5前durable门。
取舍集中在[临时决策记录](decision-review-2026-09-08.md)。当前代码已切为 Native6 /
InitialHandlePlan4 / canonical七根；typed AuditStream Drain/Wait、真实328页spool、StartCommit
联合启用和未发布回滚已接入。完整host/cross/ELF/debt/signed raw门通过：kernel897项，37个
runtime ROOT全部满足24,576-byte门，完整入口59,712/65,536 bytes；新增实际签名镜像的kernel
root语义检查通过。真实物化为829 semantic + 49 import = 878/1024页，未扩大resident pool。

容量首因冻结工件为`target/c3-test-generation-20260907/audit-seven-v13/`及source-proof；v9–v12历史成功和负向记录全部保留。
v3已验证PM/MM/Audit/block/rng Ready、七根StartCommit、6次656-byte Drain成功与空源Wait。
Entropy的MM请求期限、source grant寿命和误用provider-only Describe已修正，ReadyContract为v3；
共同启动期限采用有限30秒、machine epoch4。v7已真实提交Entropy Ready、创建第一笔FillBatch，
双目标WaitMany成功阻塞并切换执行。v9补齐RNG provider分类和source附件预算后，RNG两批
Reply的epoch/sequence为1/1、1/2，Entropy两次TakeResult/Close成功并进入CryptoReady；同一冻结
镜像低干扰运行还观察RawStore Ready和301条Audit记录。完整逐trap运行仍暴露短Invocation grant
使延迟终局读取失败。v10已补齐最后observer的结果放弃、附件释放及local Close proof，
普通成功TakeResult/Close与RawStore Ready回归通过；provider退出注入后，PM在Unhealthy入口
先停机，尚未验证Entropy的Unhealthy Close返回。v11修正精确deadline当刻Cancel的到期仲裁，
两批Reply/TakeResult/Close、CryptoReady与301条Drain/RawStore Ready回归通过。v12已按临时
决策§25用既有source grant交集签发观察期限，actual SleepUntil跨过operation deadline后，
同一Invocation的TakeResult/Close成功；两批/CryptoReady/mount继续通过。v12-drain-reject还验证
未映射/只读Drain失败后READABLE/sequence不变，重试交付EventId(1,1)，并完成301条Drain及
CryptoReady/mount。v13已实现实际create精确容量事实、Root/AuditCapacity首因与formal联合wake，
897项kernel/完整正式门和正常301条Drain/CryptoReady/mount通过。MM首次Ready结果使用既有
同trap暂存区，栈深24,208 bytes。专项QEMU另实测capacity2048/attempted2049及同次Start的
AuditUnavailable返回。下一步独立闭合partial-store fault/source留存与D90/PM teardown。
2.2/2.7/2.8仍不勾选；历史六根证据不代签七根目标。

v14栈容量切片：128KiB Thread/idle、112KiB runtime门、16KiB入口余量已落代码，
kernel897及完整host/cross/ELF/debt/signed raw门通过。正式根从37补到39，PM ProcessExit
81,952 bytes、PM fatal82,896 bytes；原37根均保持通过，bootstrap59,712/65,536、
HS122,896/131,072。新增3,244,032 bytes kernel BSS，正常QEMU两批Reply/48-byte TakeResult/
Close、CryptoReady、RawStore Ready/301条Drain通过，resident仍878/1024页。
最新冻结为`target/c3-test-generation-20260907/audit-seven-v14/`与`audit-seven-v14-source-proof/`；
kernel SHA-256=`7b223610ef22144b6a6a3ca15d9cce87998bcf39ec859f5a136febe31d65b294`，
signed raw=`abaab2fc9e04b81995e208450e4d3ffd5b5e68d5cb19b7b5f8eb72c2ab5779e0`，
provisioned raw=`746982c7eac622164ed439c5859a16e697a4134d6bd413aaf4772a474f57d79b`。
输入、observer、trace与摘要分别保留；PM整代barrier/资源闭包仍未实现。
追加v14早期PM退出证据：PM Ready真实返回成功后，仅将用户寄存器改为同一ecall处的
ProcessExitDeclare(status7/reason9)。实际进入PM退出handler，完成旧PM D90尾段，抵达
`formal_kernel_idle_entry`入口时current_context和sscratch均为零。证明扩大栈后这条
81,952-byte调用链可执行；此时尚无non-PM StartCommit，observer在idle汇编执行前停止，
不代签D130 final release或整代teardown。证据保留于`audit-seven-v14-pm-early-exit/`。




本节给出开工依据；§2.3 的带日期记录只证明当时的 checkpoint。后来的审计若撤销旧证据，
必须更新本节，不能要求接手者从日志末尾猜当前结论。文档对账后已在合入 main 的基线上
完成正式 host/cross/ELF 调用图复测；33 个 runtime ROOT 与独立 bootstrap ROOT 均有
numeric depth，SoS 栈门通过；测试 key-backed signed raw 与 QEMU stage-only 已通过，
D126 已按用户裁决对齐 RV64 并通过真实入口正反例；HS stvec 对齐已修复并验证真实 VS ecall 路由，
尚无 six-root 运行证据。

| 范围 | 当前事实 | 尚缺的完成证据 |
|---|---|---|
| C1/C2 | 已达到各自 mechanism phase exit；仍保留长期任务 ACTIVE/IMPLEMENTED 状态 | C3 production binding、后续故障门、C7 删除；不重新开 C1/C2 主线 |
| C3 工件 | 七个 Native root真实ELF/artifact、exact-seven checked profile、7/6/30签名bundle与kernel实际root语义门已通过；实际物化878/1024页 | mount/CryptoReady及故障/恢复验收尚未通过 |
| C3 正式入口 | 唯一 formal runtime owner 已包含 PM/MM/ordinary root、MM bootstrap/Ready、wait/idle、IPC 与 Device/interrupt 接线；当前 host/cross/ELF/debt 与栈门通过 | ordinary D90 正式故障运行、PM 整代 teardown 及 signed raw/QEMU 运行与恢复证据仍未闭合 |
| 首个 P0：调用图与栈 | 1.1–1.3 已完成；已补齐入口父帧并完成回滚/BindGeneration 切片，完整 `_start` 为 59,664/65,536 bytes；两个 StartCommit 与实际 idle continuation 已进入 enforced ROOT，33 个 runtime ROOT 全部 ≤24,576 bytes；无 BLOCKED/UNKNOWN | 后续按当前256KiB/240KiB/16KiB预算重建ELF、backing与签名镜像门；栈闭合不等于C3出口 |
| 独立 P0：Device StartCommit | 2.1 已闭合：HS 前 effect-free 准备 exact WaitSource，lease 成功后不可失败地 arm；重入复用原 source | host 容量耗尽/同身份重入与 ELF 栈门通过；不代替外部 lease 的 QEMU 故障证据 |
| B3d | 用户已授权生成测试 boot key；epoch 2 的 signed raw 认证回读和 stage-only QEMU 已通过；HS owner 返回副本导致的栈溢出已修复 | D126 入口与 HS trap 路由已验证；runtime CSR 对齐已补齐；下一步追踪 bootstrap 共享错误出口的真实前驱，再验证 six-root；HS 完整栈门另补 |
| B3e 与 PM teardown | ordinary dispatcher/scratch/跨栈尾段的 host/ELF 门已通过；PM loss coordinator 仍只覆盖早期窗口 | B3e 正式入口 D90/CSR 故障运行；独立推进已启动 MM/ordinary roots 时的 PM whole-generation teardown，再汇合恢复证据 |

**1.1／1.2 历史 checkpoint（2026-09-07；当前状态见下方 1.3）**：正式 kernel 固定 `-C jump-tables=no`，
core/compiler_builtins 同步重建；exact ELF extractor、uaccess frame 和 BLAKE3/root-DAG
递归证明沿用 1.1 的已核实规则。1.2 将 source/transaction、materializer 和 runtime arenas
逐项写入既有 formal owner 的最终槽；transaction 结束或拒绝后擦除 source storage。
import-window abort 在同一 frame 内准备并消费原计划；空页表回收改用原有定长数组迭代，
保留 alias/cycle 与完整预检、断链、shootdown ACK、释放顺序，删除不再适用的两条 VM
递归注解。resident 提交借用 blueprint/roots，保留所有 exact 比较；布局预留的临时数组
在后续物化与 seal 前结束 lifetime。没有新增内存权威、放宽阈值或删除失败路径。
各链已独立提交（`7a39f8b` 至 `b78df44`），新测试覆盖 source 槽拒绝/重试/擦除、满页池
深链以及 alias/cycle 拒绝时的无副作用。

bootstrap 从 326,704 降至 **62,592 bytes**，低于 D126 的 65,536 bytes，已成为独立
stack domain 的 enforced ROOT；当前最热链为 `boot_to_pm_active →
progress_failed_production_materialization → rollback_published_pages_step →
close_import_window_before_layout_seal → abort_building → prepare_unmap_resident_4k`。
全部 33 个 root/probe 仍为 numeric，无 missing-size、unresolved-indirect 或未证明递归。
该 checkpoint 有 27 个 runtime ROOT 低于 24,576 bytes；进入 1.3 时的超限基线如下。

| root / probe | 保守 bytes | 预算 bytes | hottest path 入口 |
|---|---:|---:|---|
| `formal_handle_pm_post_mm_start_commit` | 36528 | 24576 | `dispatch_formal_post_mm_start_commit → start_production_post_mm_root → start_post_mm_root` |
| `formal_handle_pm_start_commit` | 42480 | 24576 | `dispatch_formal_mm_start_commit → start_production_mm → finish_mm_start` |
| `formal_handle_ordinary_capability` | 28944 | 24576 | `formal_handle_ordinary_mm_invoke_start` |
| `formal_handle_ordinary_mm_invoke_start` | 28848 | 24576 | `preflight_formal_ordinary_mm_invoke_start_into → prepare_invoke_start_into` |
| `formal_handle_mm_first_boot_root_ready` | 30400 | 24576 | `dispatch_formal_mm_boot_root_ready → commit_production_mm_ready_outcome` |

复现入口：`PATH=/Users/lordcasser/.cargo/bin:$PATH bash crates/boot/verify-formal-abi.sh`，
固定 nightly-2026-07-20 / `targets/scriptos-rv64.json`。本轮最终日志为
`/tmp/scriptos-c3-stack-formal4.log`：kernel release **834/834**、其余 host suites、RV64 build、
真实 Entropy ELF producer、extractor/walker 正反 fixtures 通过；bootstrap enforced gate 为 OK。
整体 exit 1 仍由上表 runtime 超限及两个 BLOCKED probe 引起，尚未运行签名/QEMU。
fmt、diff 与架构债务不增加门通过。此 checkpoint 的 ELF SHA-256 为
`db0992a7a65e949c932a136f7fa0f074f49219bcd13eb9caf4549430ab5192af`；ELF、完整 graph、
函数范围、disassembly、hottest paths 与重算脚本保存于本机
`/tmp/scriptos-c3-stack-review/iteration9/`，重算与最终门一致。

**1.3 当前实现证据（2026-09-07）**：完成 runtime/StartCommit 的逐项收束，两个
StartCommit 已进入正式脚本的 enforced ROOT，删除临时 BLOCKED probe 分支。32 个 runtime
ROOT 与独立 bootstrap ROOT 全部为 numeric OK；预算、UNKNOWN/间接调用拒绝规则和
BLAKE3 17-frame 保守递归证明均未放宽。

| enforced root | 当前 bytes | 预算 bytes |
|---|---:|---:|
| `formal_handle_pm_post_mm_start_commit` | 23600 | 24576 |
| `formal_handle_pm_start_commit`（包含 MM/post-MM 两条分派） | 24496 | 24576 |
| `formal_handle_ordinary_capability` | 23552 | 24576 |
| `formal_handle_ordinary_mm_invoke_start` | 22384 | 24576 |
| `formal_handle_mm_first_boot_root_ready`（runtime 最大值） | 24576 | 24576 |
| `formal_bootstrap_root_active` | 62592 | 65536 |

实现保留完整 exact token、检查顺序和失败分支：canonical resident receipt 用原 4096-byte
哈希字节流分段输入；IPC 直接写最终 invocation/enqueue 槽，只携带实际需要的 parent context；
MM Ready admission 借用最终槽，关闭 import window 后才移动原计划。MM/post-MM StartCommit
使用同一 `FormalRuntimeStorage` 中独立且可擦除的 operation scratch，publication/abort/success
原计划逐字段写入，dispatch 每次返回前清空整槽，拒绝重入；它不是 authority、journal 或新 phase。
该 owner 的 ELF storage 从 5,849,088 增至 5,861,376 bytes（按其对齐增加 12,288 bytes）。
Resident 反向遍历保留 canonical indices，detach 直接写单页计划并借用提交后 fact；摘要在调用方
最终槽初始化，布局与回收收尾借用原数据。启动预检、snapshot 校验与后续提交分别退栈后再调用。
未对完整 machine-facet/Device 身份凭据做字段删减，也未混入 Device local-tail 修复。

代码 checkpoint 为 `3ec16f0` 至 `7930c73`。完整复验日志
`/tmp/scriptos-c3-runtime-formal2.log`：kernel release **835/835**、其余 host suites、真实六根
producer/profile、RV64 build、ELF/uaccess、extractor/walker 正反 fixtures 与架构债务不增加门
全部通过。生成 profile 仅更新 raw-store 的三个派生身份摘要；加载镜像字节与其余五根不变，
由现有 canonical generator 重建，并再次通过 exact byte comparison，未旁路生成工件门。
正式 kernel image 为 **7,110,656 bytes**。脚本在完成 host/cross/ELF/debt 后因未配置
`SCRIPTOS_C3_BOOT_SIGNING_KEY` 以 **exit 2** 停在 signed raw-image 门；这不是栈失败，
没有 signed raw 或 QEMU 证据，不勾选 2.2。

最终 ELF SHA-256：`4f5b9cde23259a82e5effca2fe99854c19196913d7dff726f18cc87aa51cea34`。
ELF、生成 profile、完整 graph、function ranges、disassembly、固定 walker/extractor 与重算脚本
保存在本机 `/tmp/scriptos-c3-runtime-review/iteration18/`；复算与正式门一致。

**2.1 Device local tail checkpoint（2026-09-07）**：`WaitCore::preflight_create_source`
只读选定 exact vacant slot/generation；同一 gate 中 HS 不接触 WaitCore，成功后
`commit_create_source` 与 Device arm 不可失败地完成。gateway 失败直接丢弃未生效的 token，
沿用原 operation/resolution owner；Live pending 重入只接受原始空、无注册的 exact source，
即使其余 source 容量耗尽也直接复用。不扩容，不新增 persistent phase，不释放 Live Device。
生产 fixture 验证容量不足时 HS 调用为零、既有 StartFailed/typed Device return；lease-success
重入保留 Device binding、StartPermit 和空 termination fact；另覆盖 ambiguous operation/resolution
重试、source 非零快照拒绝及 vacant/live source ABA。最终 kernel host **839/839**。
完整 `verify-formal-abi.sh` 的 host/cross/ELF/debt 门通过；32 个 runtime ROOT 深度与 1.3 相同，
最大仍为 **24,576 bytes**，bootstrap 为 **62,736 bytes**，预算均未改变。
ELF SHA-256：`e58376c0319172b0502c8e91d3940a32f6f97644ffbf4ea81c699a2e851a97f8`；
kernel image 仍为 **7,110,656 bytes**，exact-six checked profile 不变。冻结工件及独立调用图
复现位于 `/tmp/scriptos-device-tail-review/`；完整门日志为
`/tmp/scriptos-device-tail-formal.log`，补强后的最终 host 日志为
`/tmp/scriptos-device-tail-host-final.log`。完整脚本仍只因缺外部 boot signing key 以 exit 2
停在 signed raw-image 门；不勾选 2.2、不声称 QEMU 已运行。

**2.3 ordinary terminal host/ELF checkpoint（2026-09-07；尚未完整验收）**：复核确认
ProcessExitDeclare、BootRootReadyFailed 与 synchronous fatal 已复用同一 ordinary D90
预检/跨栈提交；此次没有重造 dispatcher。`FormalTerminalScratch` 消费完成后 volatile 擦除
全部 MaybeUninit proof/wake backing，再以 Release 发布 Empty，并分别断言嵌套 payload
无 Drop；host 测试覆盖非法重入、提前清理、两次复用与完整擦除。
正式 ELF 门新增 terminal entry 符号范围、scratch/state/idle-stack anchors 与 exact PC-relative
地址检查，验证 19 条指令顺序、三个拒绝分支及尾跳都指向实际自循环 fail-stop；切栈前无
内存写入，完整设置 idle `sp` 后才调用 Rust。真实反汇编的 8 类 mutation（提前 call、缺
sscratch/Armed 门、store、寄存器覆盖、错误状态/分支、PC-relative 漂移）均拒绝。
补入 `formal_terminal_continue_rust` 作为 enforced ROOT，保留全部原 ROOT：实际 idle 栈域
为 **15,840 bytes**（含 continuation 自身 32 bytes），source outer gate 为 **18,240 bytes**；
33 个 runtime ROOT 全部 ≤24,576 bytes，bootstrap 为 **62,736 bytes**，阈值未变。
完整 formal host/cross/ELF/debt 门与 kernel **840/840** 通过；kernel image 仍为
**7,110,656 bytes**，六根 profile 不变。ELF SHA-256：
`4a553420b7a3d3960631b13d650e3d4c198f7656762457e7de3871f15456e4c7`。
日志 `/tmp/scriptos-terminal-formal.log`；冻结 ELF、exact checker、负例及独立 graph 复现
位于 `/tmp/scriptos-terminal-review/`。脚本仍因缺外部 boot signing key 以 exit 2 停在
raw-image 门，**实际 D90/CSR 故障运行仍无 QEMU 证据**，2.3 保持未勾选。

**2.2 测试 generation 与真实启动 checkpoint（2026-09-07）**：用户明确授权“自己生成一个测试用的”。
已生成随机 Ed25519 PKCS#8 DER，私钥仅保留在忽略的 `target/c3-test-keys/`，权限 0600；
canonical machine 仅更新测试 public root/key id，policy epoch 从 1 升至 2。
`SCRIPTOS_C3_RAW_IMAGE_OUTPUT` 可保留正式 builder 已认证回读的 raw，仍由原 builder 执行
no-clobber publication。完整 formal host/cross/ELF/debt/signed raw 脚本 **exit 0**，kernel **840/840**。

首次 QEMU 在 resident arena Drop 的 ownership 断言失败；实际 ELF 显示 HS raw 启动 frame
98,432 bytes 嵌套 owner publish 55,872 bytes，已超过原 128KiB 启动栈并覆盖紧邻的 frame ledger。
现把 publish/install 合为直接发布到已有唯一 owner slot，删除跨函数返回的 composite owner 副本，
并分离 transport/authentication 临时对象；保持原栈容量、typed lease 与 aperture-first 清理。
修复后正式链重建并通过 stage-only，raw 启动 frame 为 22,800 bytes。此证据只证明本次真实路径；
**HS 全调用图/栈域的保守门尚未闭合**，单独记录，不以 SoS 的 33 ROOT 门代替。

最终工件与日志位于 `target/c3-test-generation-20260907/`，精确输入见 `hs-fixed-inputs.json`：
- signed raw：67,108,864 bytes，SHA-256 `16c58f86bbea90d29a47c43a13927c79a3323b8401ef91e99e0cb3d8f6084c56`；
- boot ELF：SHA-256 `535b63fe7cc8996bb7ca111ad0d13a7f358802c9206efe236f626066ea983cd7`；
- SoS ELF：SHA-256 `8b9a133fdc962a1fac191fcf4a1f75f6b5ba57b0b1b5ed1a54bb384849af5b62`；
- RustSBI：锁定 SHA-256 `e176b0bb6e38bf2d8a044737fb106d52bd9a8b3f84bf138e06eeed7426408d6b`。

QEMU 11.0.3 使用现有单 hart/256MiB/modern virtio 拓扑，raw 每次从 pristine image 复制。
继续运行后的 GDB snapshot：image base `0x46616000`，PC `0x46616256` 为 `formal_entry_fail`，
RA=0；入口 snapshot 的 `sstatus` 与 t1 均为 `0x0000000200000000`，尚未调用 Rust entry。
[RISC-V H 规范](https://docs.riscv.org/reference/isa/priv/hypervisor) 允许 `vsstatus.UXL` 为
只读 VSXL 副本；当前 D126/ABI v1.1 却要求完整 `vsstatus=0`，实机无法满足。
**用户已裁决（2026-09-07）**：将 RV64 bootstrap exact `vsstatus` 修正为 `2 << 32`（UXL=64，其余位零），
同步 producer、assembly/Rust 检查、host/ELF 故障门及契约；不掩码忽略未知位，不兼容旧零值。
修正与验证已完成，证据见下方。2.2/2.3 保持未勾选；尚无 PM/MM/six-root/CryptoReady 或 D90 正式故障证据。
2.4 的独立架构审计已完成，代码尚未修改。

**D126 RV64 对齐 checkpoint（2026-09-07）**：shared 唯一常量、HiveBase record 初始化、SoS
assembly 与 Rust validation 均要求 exact `2 << 32`，`hstatus.VSXL` 在首次进入与每次 VS return
显式设为 2，其余入口约束不变。D123/D126/ABI v1.1 同步，不兼容旧零值。
实际 ELF 门验证完整 53 条入口前缀以及 exact fail-stop；旧零比较、错误 UXL、漏读、掩码、
错误分支、提前 call 和破坏 fail-stop 共 7 个 mutation 均被拒绝。host 逐位翻转全部 64 位
并额外拒绝零状态；kernel **841/841**，完整 formal host/cross/ELF/debt/signed raw **exit 0**。
33 个 runtime ROOT 仍 ≤24,576 bytes，bootstrap 仍 **62,736 bytes**。已用 canonical builder
重生成 exact-six profile，仅 raw-store root 的 3 个派生 digest 更新，root 拓扑/容量未变。

实机 QEMU 在 `_enter_formal_boot_kernel` 前读取 record-owned trap frame，确认 producer 的
`vsstatus=0x200000000`；干净输入抵达 `formal_rust_entry`。外部 GDB 分别注入 SIE、SUM、SPP、
FS 位后，四次运行均抵达 `formal_entry_fail`，未进入 Rust；没有新增 production scenario/marker。
精确参数、脚本、UART/GDB snapshot 与工件身份保留在
`target/c3-test-generation-20260907/d126-qemu/`：
- raw SHA-256 `4b70177f2a3f40999ff387ca2c9ab0a18dd4187b8a2b730af96d3931f6815fe5`；
- boot ELF SHA-256 `65483f3358f7f7cef7482fda8249a8477104c1202833f62399ce3a6b6c7860a3`；
- SoS ELF SHA-256 `98fac0e0f4fa651ea42c7b2ed82b80a7f6aa2ebb83e35c3b86663142430fd84a`。
干净输入继续运行后遇到独立路由问题：`scause=10`（VS ecall），却进入 `formal_bootstrap_trap`。
入口修正通过；随后审计发现 runtime quiescent 状态检查仍有字面零消费者，应继续按同一 RV64
基准修正，不能仅以 `_start` 通过就声称全部 runtime CSR 消费者已对齐。

**HS trap vector 对齐 checkpoint（2026-09-07）**：实际 `_boot_kernel_trap_entry` 曾位于
`0x8020035e`（旧 D126 前 ELF 也为 `0x8020035a`），低两位为保留 MODE=2，导致 `stvec` WARL
保留旧 bootstrap vector。仅在专用 trap label 前增加 `.balign 4`，地址变为 `0x80200360`；
formal ELF 门验证唯一 text symbol 的四字节对齐及首条 exact `csrrw t0,sscratch,t0`，旧 ELF
被拒绝，新 ELF 通过。完整 formal host/cross/ELF/debt/signed raw 再次 **exit 0**。
QEMU 捕获首次 VS ecall：`PC=stvec=0x80200360`、`scause=10`，`sscratch=0x802625c0`
指向 record-owned frame。参数与证据见 `target/c3-test-generation-20260907/hs-vector-qemu/`；
boot ELF SHA-256 `49d1b41e411fd536d29a562c8d92d3ac5f68dd0e934649b5820d857dd13f77ba`。
raw/kernel 与 D126 checkpoint 相同。继续运行后停在 `formal_runtime_stop`，RA 对应
`boot_to_formal_first_vu` 的共享错误出口。进一步 GDB 证明 storage 初始化与紧随的
`SourcePresented` 解析均成功；不能只凭返回地址把错误归因于这两个相邻分支。

**D126 runtime 消费者补齐（2026-09-07）**：7 处完整 `read_sstatus()!=0` 检查均改为
同一 shared RV64 exact 值，覆盖 first VU、trap hardware、terminal AS 切换、active yield/wait
及 MM Ready publication。仅检查 SIE/SPP 的其他状态检查保持原语义。
完整 formal host/cross/ELF/debt/signed raw **exit 0**；kernel **841/841**，原 33 runtime ROOT
及 bootstrap 62,736 bytes 门通过。当前工件重复 QEMU 干净入口与四类错误状态注入，结果不变。
证据位于 `target/c3-test-generation-20260907/runtime-status/` 与 `runtime-status-qemu/`；
SoS ELF SHA-256 `36a3cb3f417ae2a25dc16011c4cbcf7371b5e64ceb1a2cb89e2018454cdaac03`，
raw SHA-256 `9f25aef8001361000c704376cb12f818dc85f5fdc979a4f4c26a9f3814ff2d47`。
后续仍在共享 bootstrap 错误出口停机，须追踪实际前驱分支；这些 CSR 正反例不证明完整运行或 D90。


**完整入口栈门复核（2026-09-07）**：此前所有 62,736 bytes 记录仅覆盖
`formal_bootstrap_root_active` 子链。冻结 runtime-status ELF 的 `_start` 仍持有 208 bytes，
`formal_rust_entry` 仍持有 7,136 bytes，均为普通调用，4KiB SourcePresented 快照跨调用存活。
将根改为 `_start` 并补入已由入口 ELF 检查固定的 assembly frame 后，实际 walker 报
**FAIL _start 70080**，超过 D126 64KiB 4,544 bytes。1.2 重新打开，保留原预算继续切片；
此前脚本 exit 0 不能作为完整入口栈的证明。

**resident reservation 定位（2026-09-07）**：同一冻结工件的硬件断点证明
storage 初始化、SourcePresented 解析成功，`reserve_boot_root_layouts` 返回
`KernelStatus::ResourceExhausted`（14），尚未进入 mapping/backing/handle 物化阶段。
上层 resident commit 传播同一错误，inventory rollback 返回成功后走共享停机出口。
证据见 `target/c3-test-generation-20260907/resident-stage-trace/`；继续定位具体 reservation，
不能从通用错误推断 resident arena 或 VM pool 容量不足。


**LaunchAuthority 容量根因（2026-09-07）**：进一步硬件断点确认前四根 reservation 成功，
第 5 根 raw-store 已获得 Building AddressSpace，随后 `reserve_root_lifecycle_capacity`
返回 `AuthorityRejected(ResourceExhausted)`。每根同时占一个 LaunchAuthority，生产类型却固定
为 4 个槽，与当前 exact-six 不符。修复仅将该容量关联到现有 `C3_SYSTEM_ROOT_COUNT`；
测试使用真实 production lifecycle 类型覆盖六根同时预留、第七根拒绝以及 abort 后槽位代际复用。
resident 预算独立复核为 476 个语义页 + 30 个 MM import 页 = 506/1024；import stream 使用
35 个 memory object/mapping records（不能误用 bundle 的 26 个对象），14972 words、119776 bytes，
向上页对齐为 `0x1e000`，与 GDB 返回一致。VM/resident 容量未修改。新增测试与全部 kernel host **842/842** 通过；当前完整入口栈门仍在修复，尚未生成本轮 signed raw。


**bootstrap 回滚栈切片（2026-09-07）**：保持四处 import close 的先后和错误门，
将 draft detach、draft finalization、ledger-owned rollback、sealed-layout rollback 的现有局部
计划数组放入各自不可内联的私有函数；不新增状态或跨调用计划。kernel host **842/842** 通过，
33 个 runtime ROOT 仍通过。完整 `_start` 深度由 70,080 降至 **66,048 bytes**，现在最深路径
转为 BindGeneration 编码，仍超 64KiB 512 bytes；1.2 保持未完成，未运行签名或 QEMU。
本轮 ELF 和 formal 失败报告保存在 `target/c3-test-generation-20260907/rollback-stack-slice/`。


**完整 bootstrap 栈闭合（2026-09-07）**：BindGeneration 的 resident-key 预检移入独立
不可内联函数，blueprint 副本在 SBH1 编码前释放；检查顺序、失败状态、exchange 次数和 owner
均不变。完整 formal host/cross/ELF/debt/signed raw **exit 0**，kernel **842/842**，33 个
runtime ROOT 全部 ≤24,576 bytes，完整 **`_start` 59,664/65,536 bytes**。1.2 再次完成；
这次证明覆盖 assembly snapshot、Rust 入口父帧和所有 bootstrap 分支，预算没有放宽。
证据见 `target/c3-test-generation-20260907/full-entry/`：
- SoS ELF SHA-256 `dec550d6294005af1a3fce3c251740f6c3acc44301e7550f5bd745eb58bc9713`；
- signed raw SHA-256 `483d102baca742d7ebe7f8f579100f4fe17a4823645c0fafa44ce2f463625f5e`；
- boot ELF 与 HS vector checkpoint 相同。
这不替代真实六根运行、D90 和 HS 栈域的独立证明。


**新 signed raw 运行停点（2026-09-07）**：新镜像越过原四槽 reservation 阻塞，
1013 次 HS resident request 解析成功，随后完成 CommitMaterialized/Frozen 并到达 PM StartCommit。
实际 `start_pm` 返回 `BootMaterializerError::AuthorityRejected(DeadlineExceeded)`：kernel
`+0x4390a` 处 Result tag=2，payload=`0x000000080000000a`，其中 KernelStatus 8 为 DeadlineExceeded。
当前机器 launch timeout 为 1,000,000 ticks，配置时钟为 10,000,000 ticks/秒（100ms）；
下一切片须核对从 launch draft seal 到 StartCommit 的实际耗时和既有 timeout 意图，不能简单重置已签授权 deadline。
PM 失败后进入已存在的 unpublished rollback；HS `ResidentExchange` 随即返回
`BootPrivateHandoffOwnerError::InvalidRequest`（tag1/error3），a0..a5 全零，a6=1、a7=SBH1。
冻结后的 `session.bound_receipt()` 返回 None，拒绝发生在 resident parser 前；此外
source authority 的 Materialized 状态不再提供 source bytes，aperture 也已 SourceClosed。
这是独立的 Frozen 后 resident cleanup 闭包缺口；必须按既定 D115/D130 保留源释放边界，
审计 source-independent scrub 的 exact binding/operation，不可只放宽 session phase。
同一接口也被后续 MM Ready import-window scrub 使用，但本次尚未运行到 MM，不能将其算作实测。
证据目录为 `pm-start-return/`、`resident-hs-rejection/`、`resident-hs-invalid-page/`（位于同一
`target/c3-test-generation-20260907/` 下）。2.2/2.3/2.5 均保持未完成，没有 PM-first 或 CryptoReady 成功结论。


**Frozen resident cleanup 实测（2026-09-07）**：HS resident exchange 在 `Bound` 继续使用 live source；
在 `Frozen` 从已有冻结回执取原 binding，仅允许不依赖 source 的 `Scrub/AbortAcquire`。
其余三个操作在旧响应查找之前 fail closed；清零验证 SourceClosed 页表，未恢复 source leaves。
原 generation/target/page identity/DMA pin 和 operation tombstone 检查保持在同一 release 路径。
resident ledger 原模块经临时 host harness 执行 **6/6**：使用源码中提取的 device 数据类型/trait，
覆盖 Frozen 操作拒绝、source epoch/generation/target 漂移、清零与 exact retry、DMA pin 拒绝。
同时修正原 DMA test 的 ZeroPrivate mapping fixture（应指向 plan 的 mapping 2）。
此 harness 不执行 HS 硬件 owner，不等于 HiveBase 全库 host test；脚本/日志在 `frozen-cleanup-host/`。
完整 formal host/cross/ELF/debt/signed raw **exit 0**，SoS 仍为 59,664/65,536 bytes，33 个 runtime ROOT 全部通过。
HiveBase formal cross check 与 boot release build 通过。保持上一 checkpoint 的 SoS ELF 和 signed raw
不变，新 boot SHA-256 为 `51970d90c5743975bd55a35f73c61273ad798c28f477265ddd1b495577da611c`。
真实 QEMU 仍因原 100ms 窗口得到 PM `AuthorityRejected(DeadlineExceeded)`，随后在 kernel `+0x43a8e`
取得 `Ok(BootPublishedRollbackOutcome::Retired(_))`（Result tag=1），ledger phase 仍为 `Unhealthy`（11）。
不再触发此前 HS resident trap rejection，也没有发送 pre-Frozen source rollback。
证据见 `target/c3-test-generation-20260907/frozen-cleanup/` 与 `frozen-cleanup-qemu/`；
此证据只关闭 PM-start-failure 的 post-Frozen resident 清理停点，未覆盖 MM Ready、PM lost 或 CryptoReady。
独立计时在 seal 的 `rdtime a3` 后（kernel `+0x4514`）取得 222,024,780 ticks，
PM `start_pm` 入参（`+0x120d2`）取得 224,689,680 ticks/epoch 1，差值为 **2,664,900 ticks = 266.49ms**。
证据见 `launch-window-timing/`。这是带 GDB 断点的单次观测，不能当无调试器最坏耗时；
下一参数切片仍保持一次 seal snapshot 和签名 deadline 语义，并验证最后一个 root 的实际 admission。


**C3 launch 窗口修正（2026-09-07）**：机器策略 epoch 从 2 增至 3，六根共用的
`launch_timeout_ticks` 从 1,000,000 改为 100,000,000（10MHz 下 10 秒）。这是从同一次 seal snapshot
到所有 root admission 的有限启动窗口，独立于 MM 单次调用预算；没有刷新 deadline 或改 launch authority。
canonical profile 由现有六根 ELF producer 重新生成，diff 只有六个 timeout 字段。
完整 formal host/cross/ELF/debt/signed raw **exit 0**，kernel **842/842**，`_start` 仍为 **59,664 bytes**。
证据 `target/c3-test-generation-20260907/launch-window/`：
- SoS ELF SHA-256 `7b72da1e64f31b53c9f2afc4b7cf33e8bf3a2e2216620d3995a99f9e3d9e918d`；
- boot ELF SHA-256 `1e2aa847d09a81c0de49e1b973b8616391f85bd7ba918211712098a245eef9f5`；
- signed raw SHA-256 `62340b19d700ca21687f825d497d2651eac1005d0a801e8d6f2076bb55464838`。
真实 QEMU 的 PM `start_pm` 已成功返回；first-VU wrapper 入口的 ledger 为 `Active`（10）、
`started_mask=1/ready_mask=0`。随后 `ProductionRuntimeAuthority::enter_formal_first_vu` 返回
`StalePermit`（17），尚未调用 lifecycle 的 first-VU 函数，停在 kernel `+0x43e9a`。
证据目录 `launch-window-pm-result/`、`launch-window-vu-gate/`、`launch-window-vu-admission/`。
后续条件断点将拒绝收敛到 `+0x4319c`：live `initial_handle_table_snapshot` 与 materialization receipt
的 32 字节 table snapshot 比较不等（memcmp 返回 `0x6d`）；此前 root identity/context/lifecycle 检查通过。
`HandleTable::snapshot_id()` 将 BootStaged 与 Occupied 分开哈希，下一切片须对齐 StartCommit publication
前后 snapshot 的既定语义，不能删除身份检查或直接重签任意 live table。证据见 `launch-window-stale-permit/`。
本次证明已越过 PM launch 过期停点；10 秒窗口对最后一根 admission 的充分性仍待后续六根运行验证。
2.2 保持未完成，不能把 PM StartCommit 成功写成 PM VU、MM Ready 或 CryptoReady 成功。



**PM publication snapshot 校验修正（2026-09-07）**：保留 receipt 中 materialization 时的
BootStaged snapshot，也保留 raw table hash 的状态/mobility 区分。首次 PM VU 和 Clock→Ready
窗口改为验证精确 publication 变换：Occupied 中仅接受 Owned，StartPermit 必须 CoordinatorPinned，
其余 capability 必须 Movable；只在哈希流中还原 BootStaged 和 receipt 的原 StartPermit operation。
完整槽位、generation、object、grant 与空槽状态仍参与比较，不写回 table、不新增 receipt。
kernel host **843/843**，新增对抗测试覆盖 11 类 table 漂移，真实 PM materialization receipt
测试确认发布前后 raw hash 不同但精确变换校验成功。完整 formal host/cross/ELF/debt/signed raw
**exit 0**，完整 `_start` **59,520/65,536 bytes**，33 个 runtime ROOT 全部 ≤24,576 bytes。
证据 `target/c3-test-generation-20260907/boot-publication/`：
- SoS ELF SHA-256 `596a33a538a223968520f0acf818685f7e00e730343c9af83b879d425a922c40`；
- boot ELF 和 profile 与 launch-window checkpoint 相同；
- signed raw SHA-256 `857bf5c5104d18611bac19370ab1696ee5a867591fe50fa337f2db683c584008`。
真实 QEMU 已越过原 snapshot 拒绝并进入 lifecycle 的首次地址空间切换；在 kernel `+0x34698`
的 SBI RFENCE（EID `0x52464e43`、FID 2）ecall 被 HS boot trap 拒绝，`scause=10`。
该调用位于 VM ASID switch 的 hardware closure 之前，尚未命中 first VU restore。
证据见 `boot-publication-first-vu/` 的 GDB/UART 日志；下一切片独立核对 RFENCE admission，
2.2/2.3/2.5 保持未完成，不把此处推进写成 PM VU 或六根运行通过。


**Formal RFENCE 接线与 HS 栈阻塞（2026-09-07）**：正式 VS ecall 入口新增标准 RFENCE
FID 0/1/2；先验证 stopped-frame provenance 与 continuation，再经唯一 entered owner 的 receipt
取得 decision vHart/host hart/hgatp。只接受该单一 virtual route，all-available（含零 mask）也不扩权；
复用原 RFENCE gate/slot/range/ASID/ACK，SBI 仅返回 error/零 value。未改 legacy route。
源码提取的纯 host harness **5/5**（route、reply 与原 timer），完整 formal host/cross/ELF/debt/signed raw
**exit 0**，kernel **843/843**，SoS `_start` **59,520 bytes** 与 33 runtime ROOT 保持通过。
新 boot SHA-256 `e33237ce642b9fdcc7d1347de3694c136f2fd2bd4c208f4aa51dfced7f6bdadf`；
SoS/profile/signed raw 身份与 boot-publication checkpoint 相同，证据在 `rfence/` 与 `rfence-host/`。
两次 fresh-raw QEMU 都更早停在 protected-store，尚未到达 RFENCE；不能标记 RFENCE 运行通过。
GDB 在 acquire 返回处取 `RawBootError::Store(SourceReclaimFailed)`（bytes `21 11`），
在 `reserve_selected_source` 的 prepare 返回处取 `BootReservationError::Exhausted`（4）。
此时 SP=`0x802bfcc0`，已落入 `frames::POOL+11248`；HS `_stack_top=0x802e41f0`，
128KiB 栈底=`0x802c41f0`，越界 **17,712 bytes**。仅该调用点的已知父帧累计即
`432 + 90,432 + 22,800 + 34,992 + 128 = 148,784 bytes`，尚未包括 prepare 内部更深调用。
平台初始化的 90,432-byte frame 留存到 raw source 认证，静态 frame pool 被栈写覆盖；
需要单独缩短初始化 scratch 生命周期，并补 HS 完整调用深度证明。此问题再次说明 SoS 栈门
不能代签 HS，旧运行 checkpoint 也不能替代这一缺失安全门。2.2/2.3/2.5 均保持未完成。
证据在 `rfence-first-vu/`、`rfence-invalid-route/`（两者未到测试目标）、`rfence-store-error/`、
`rfence-source-reservation-error/`；后两者保存实际错误观察，不是故障注入。


**HS 初始化帧收束与首个 VU 取指（2026-09-07）**：平台初始化移入不可内联的
`initialize_formal_platform`，其 inventory/frame-ledger scratch 在进入 raw boot 前释放；原顺序和
同一 D121 authority 不变。调用者 frame 从 90,432 降至 **16 bytes**，初始化 helper 为 90,400 bytes。
真实 source reservation 返回点 SP=`0x802d4df0`，栈顶=`0x802e31f0`，当前使用 **58,368/131,072 bytes**；
source reservation 成功，原 frame pool 覆盖点消失。完整正式门 **exit 0**，kernel 843 项、SoS 59,520-byte
bootstrap 与 33 runtime ROOT 均保持通过。新 boot SHA-256 为
`c72178a8d47fc508fcd2d09683296dc7a169b32d8bee0b2d4039fa9fde122f45`，kernel/profile/raw 未变。
证据在 `hs-init-stack/` 与 `hs-init-stack-source-reservation/`。
诊断构建使用 stable rustc 的 `RUSTC_BOOTSTRAP=1 -Z emit-stack-sizes`；已对比全部 allocated sections
的地址、大小和内容与正式 boot ELF 相同，仅增加 metadata。复用现有 walker 时 HS `_start` 仍缺
precompiled `memcpy` stack size，trap root 缺 `panic_bounds_check` size，并存在未分类 indirect/jump-table
边；因此 **完整 HS 调用深度仍未证明**，不能以该单点 58,368 bytes 代替。输入/拒绝报告见 `hs-stack-proof/`。
正常 QEMU 到达 SoS `formal_restore_leaf`（kernel `+0x424`），证明 RFENCE 成功并完成首次 ASID switch。
独立故障运行将首个 RFENCE 的 mask 从 vHart 1（2）改为 vHart 0（1），返回 `a0=-3/a1=0`，未把物理
hart 0 误作 guest route；见 `hs-init-stack-invalid-route/`。正常运行随后在 PM entry VA `0x8b17a000`
取指失败：HS `scause=20`，`htval=0x31080000` 指向 GPA **`0xc4200000`**，即 resident arena 首页。
实际 G-stage leaf=`0x23a800d7`（flags `0xd7`，RW+NX），root=`0x8e800000`、mid=`0x8e80e000`；
与正文规定的固定 RW+NX resident megapage 一致。证据在 `hs-init-stack-first-vu/` 与 `hs-init-stack-resident-pte/`。
这暴露 SYSTEM executable resident 与固定 NX pool 的架构冲突；选项及建议记在 design 的 Open Questions，
等待用户裁决，不自行给 pool 增加 X 或新增 HS 页级权限权威。尚无成功执行的 PM VU 指令、MM Ready、
六根或 CryptoReady 证据，2.2/2.3/2.5 保持未完成。


**HS 决策 hart 完整栈门（2026-09-07）**：正式 boot 改用现有 pinned nightly 重建
`core/compiler_builtins` 并发出 stack metadata；关闭 jump tables 和 machine outliner，保留 panic
诊断。后者不能当普通 leaf 放行：实验中 outlined thunk 以 `t0` 返回并保留 outgoing 栈区。
六段汇编补 ELF FUNC extent，门从实际 PC-relative operand 解析地址并精确比对固定指令契约，
通过后才赋零 frame；保存/恢复 SP、sscratch、SIE 顺序及 handler call 均受检查。
调用图保留 `_enter_formal_boot_kernel → _boot_kernel_trap_entry` 的同一 HS 父栈，并将完整
bootstrap trap 诊断深度保守叠加到最深路径。canonical `_start` 为 **122,896/131,072 bytes**，
包含 `FrameLedger::build → panic_bounds_check → panic_fmt → rust_begin_unwind → putdec_emergency`；
bootstrap trap 实际为 **0 bytes**。UNKNOWN、missing-size 仍拒绝，没有边界截断或阈值放宽。
此门只证明当前 formal C3 的决策 hart，不能代签后续 SMP 的独立 16KiB secondary 栈。
完整正式 host/cross/ELF/debt/signed raw 门通过；六项新增变异/父帧组合测试通过，SoS 的
59,520-byte bootstrap 与 33 runtime ROOT 保持通过。证据 `hs-stack-gate/`、`hs-stack-gate-proof/`；
boot SHA-256=`255ff550e5ff3ea8657a4f78875fed8e025005c742f961127d941a09191b7127`，
kernel/profile/raw 同上一 checkpoint。**1.4 已闭合**，其余 C3 运行与故障出口仍独立验收。


**resident 执行权限裁决与实机验证（2026-09-07）**：用户已批准普通 resident pool 的
G-stage RWX、4KiB VS-stage 强制用户 W^X/NX。仅 resident 两个 megapage 的发布和 live/closed
精确校验改为 RWX；source/control、kernel image/private/stack 权限及原 owner/gateway/fence
保持原契约，正文已同步，没有新增 HS 页级权限状态。
改动后完整正式门通过，kernel 843 项、HS 122,896/131,072 和 SoS 全部栈门保持通过；真实
source-extracted aperture 发布/关闭/损坏校验测试 1/1 通过。boot SHA-256=
`d9e96e37ebb8f1ac134cbe1cf2fc4e8b5d6fbe04f77145916015a2b58fc08213`，kernel/profile/raw 未变；
身份、日志见 `resident-execute/`。
正常 QEMU 从 PM entry `0x8b17a000` 执行到第一条 VU ecall：VS `scause=8`、
`sepc=0x8b17b0a0`，见 `resident-execute-first-vu/`。
独立 fresh-raw 负向运行仅修改首次 restore frame 的 PC/SP：让 PC 指向已映射 RW+NX 栈页
`0xad8b2f70`，得到 VS instruction page fault **12**；令原 RX code 中既有 `sd ra,104(sp)`
写入 entry `0x8b17a000`，得到 VS store page fault **15**。两者均命中原 VS trap entry，未修改
任何 image 指令或 PTE；见 `resident-execute-nx/`、`resident-execute-rx/`。
因此 PM 取指阻塞和本次权限正反验证已闭合；MM Ready、六根/CryptoReady 与 D90/恢复仍待继续，
2.2/2.3/2.5 均未勾选。


**Published StartPermit 的运行期撤销校验（2026-09-07）**：PM Ready 后首个 MM permit WaitOne
返回 `OperationDenied`。真实 ELF 断点排除了身份、PM ready mask、handoff Prepared、WaitSource
等前置，`prepare_wait_control` 实际返回 Err(7)。根因是 runtime adapter 误用了只接受
`BootPermitObservation::Reserved` 的 staging revocation query；PM StartCommit 已将该 observation
发布为 `Published`。新增严格的只读 published query，验证 BootServiceSet issuer、同代 Live owner、
Published/coordinator 身份和 table pin，再读取同一 authority 的当前撤销戳；四个 runtime
wait prepare/commit recheck 调用点同步使用它，原 staging 校验保持 Reserved-only。
回归覆盖 Reserved 拒绝、Published 成功、错误 owner、解绑拒绝、重新 pin、撤销戳更新和旧 grant
拒绝。完整正式门通过，kernel **844/844**、HS **122,896/131,072**、SoS **59,520/65,536** 与
33 runtime ROOT 保持通过。证据 `published-permit/`；boot/profile 同上一 checkpoint，kernel SHA-256=
`f1b82c023c1ab0b514aaa5563258b804adf79eb53d4bdd2bf682fdf990aeb8d2`，raw=
`0216bd9ac5ffee6758d9cf0d605ca4fd34e01d94c574b279abfe0d218c9e8740`。
QEMU 现已完成 PM Ready、MM permit WaitOne、MM StartCommit 与 permit Close，随后切换到 MM VU；
见 `published-permit-runtime/`。MM 在 Ready 前 RuntimeContract 的一 tick endpoint Wait 后收到
`StalePermit`，报告 `BootRootReadyFailed(stage=5,status=17)` 并进入 fail-stop；尚未 MM Ready。
该独立检查继续定位，2.2/2.3/2.5 保持未完成。旧拒绝证据在 `resident-execute-runtime/`、
`resident-mm-permit-reject/`、`resident-mm-wait-result/`；其中公共拒绝块未命中的诊断由 GDB 中断
后观察原 runtime stop，不能把日志标题误作该断点命中。


**MM Ready 前 Endpoint 身份（2026-09-07）**：本地 handle slot 4 被误当成 Endpoint arena
object slot；真实断点中 capability.object.slot=0，原检查因此返回 StalePermit。现在从仍存活的
materializer journal 取得 MM initial handle 4 对应对象，继续精确比对 capability，保留 wait source、
撤销戳和 commit recheck。完整正式门与 844 项 kernel 测试通过，证据 `mm-endpoint/`；kernel
SHA-256=`f47e675df19fbfebfb9b46fdd883e483040c5175230daebdfff23fb0331b0dcf`，raw=
`eb77395e24c5344990820bd8402cdb8ebfdec61782042873487bf3169c19376a`。真实 QEMU 中 MM
RuntimeContract 已通过并发出 Ready 请求；随后 `scrub_backing` 写控制页 `0xc4000000` 触发
VS store fault 15，尚未提交 MM Ready，见 `mm-endpoint-runtime/`。根因是三页控制窗口只在 bootstrap
root 映射，而此时使用 MM root；用户已批准 design 中共享 supervisor alias 方案，实施证据见下。Ready 后的 namespace
假设也已独立修正：从当前 MM table 解析对象，并以既有 Published route 校验 provider、接口/版本、
operation set 和 sealed package/workspace 身份；共用 wait commit 在 mutation 前重查该路由，保留
原 table snapshot/capability/WaitSource/revocation 校验，不使用退休 journal 或新增状态。新增 host
回归覆盖 local slot 4 对象 slot 0 和六类身份漂移；完整正式门 **845/845**、HS **122,896**、SoS
**59,520** 与 33 runtime ROOT 通过。新证据 `active-mm-endpoint/` 的 kernel SHA-256=
`22be8658a11f2b4717c180640bbd62142c6ceafc4e1a2b7563891f286aa6bb7a`，raw=
`75f9a120efb61e57012a2b9ea83bea222a00051313b0c9c0ac134709f4c5c1ce`；
`active-mm-endpoint-runtime/` 复验 pre-Ready 新 commit 检查通过，仍在同一控制页 store fault 停止。
host fixture 只证明 table/route 身份校验，不能代签尚不可达的完整 active-MM dispatcher；2.2 继续未完成。


**控制页共享 supervisor 映射（2026-09-07，用户已批准）**：mailbox/scratch/DMA 三页以
`0x7FE00000/+4096/+8192` GVA 映射原 `0xC4000000/+4096/+8192` GPA，固定 U=0、RW+NX，
纳入既有 D126 slot 1 seal 与每个 root 的继承/重验。首次 bootstrap root 直接建立 alias；Bare
入口仍按原 GPA 读 handoff，分页后不保留 control GPA identity leaf。三条 transport 使用新 GVA；
source、其余 control backing 与 resident arena 不进入普通 root；无新增 owner、共享分支或切换状态。
bootstrap 测试验证 exact PPN/权限、前后空洞和 placement window 冲突；VM 测试验证两个 root
继承、普通 mapping API 拒绝及 D130/final release 不改 backing。完整正式门 **846/846**、HS
**122,896/131,072**、SoS **59,744/65,536** 和 33 runtime ROOT 全部通过，debt 未增加。
checked exact-six profile 已由原 producer 重生，变化仅为本次 raw-store 构建身份相关摘要。
证据 `control-alias/`：boot SHA-256=`6bfbeb5ba556fa3dc12720f9bb04e28bf52235ad9ab3e92f41c1ac0d81fd4fab`，
kernel=`ef2daded912774af74084f090603215d2fad73171b1e6b70e332f0c8c31de797`，
profile=`d96dc7b7e4e9193035cf27f8f460ea19041759153fe081b72102006e8569500a`，
raw=`5c952066502f5af8896e487f5f9c25a6f35777869270569ea9233be1283bb7a3`。
真实 `control-alias-runtime/` 已命中 MM Ready commit 并切回 PM，原 scrub store fault 消失。
`control-alias-fetch/load/store/` 分别对 mailbox 取指、scratch 读、DMA 页写产生 VS fault 12/13/15；
只调整初始 guest frame PC/SP 来执行已有指令，不改指令或页表。随后 PM 启动下一个根返回错误，
尚无六根/CryptoReady、完整 active-MM/DMA runtime 与 C3 故障恢复证据，2.2/2.3/2.5 保持未完成。


**启动期 PLIC closure（2026-09-07）**：block lease activation 的 pending 拒绝保留；D124 quiesce
在 exact owner 预检后、queue backing 释放前，以冻结 PLIC binding 清理启动期锁存的 source。
全局 `sstatus.SIE=0` 和整个 S-context enable bank 为零时，只启用/claim/complete 该 source；
complete 保持 source enabled，随后恢复原 priority/disabled 并检查 pending/ISR，异常 quarantine。
不改 per-cause `sie`、threshold 或其他 source。源码提取 PLIC 行为模型 5/5，完整 formal 门通过，
kernel 846、HS 122,896/131,072、SoS 59,744/65,536 和 33 runtime ROOT、debt 均保持原门。
证据 `boot-plic-v2/`、`boot-plic-v2-runtime/`、`device-close-host/`；boot SHA-256=
`b0d0d34e36fc2b508463384f4bc92f12cd0b4d3a3e61e9069c8af9daac482e19`，kernel/profile 与控制页 checkpoint 相同。
真实 QEMU 已越过 block、RNG StartCommit；随后 MM runtime 首个 Clock::Now 返回 WrongState(22) 并进入
entry-contract failure（VS illegal instruction），尚未证明这两根 Ready。2.2/2.3/2.5 继续未完成。
独立 runtime fn23 切片已纠正 PLIC completion 顺序：全部原 preflight 通过后，在 HS ingress 关闭的
同一 gate 内先 RMW 恢复 exact source enable，fence 后 complete，再记录原 last_completed 并恢复 SEIE。
没有第二条 claim/owner，重复 tuple 仍从原 tombstone 返回。扩展 PLIC 模型 6/6、完整 formal 门通过；
这里只证明 backend 顺序和既有软件门，重复真实 IRQ/ACK 的 QEMU 证据仍待 driver 运行路径推进。


**MM Ready 后 Clock 路由（2026-09-07）**：`dispatch_formal_mm_clock_now` 按既有 handoff phase
选择 Armed 或 active-MM service validator，保留原 table/epoch/facet 路由。原 pre-Ready gate 不放宽，
Committed 路径允许后续根已启动，并仍核对 exact MM 身份、receipt、sealed caller 与 Active MemoryControl。
完整 formal 门通过，kernel 846、HS/SoS 栈预算和 debt 保持；`active-mm-clock/` kernel SHA-256=
`b3b09ac95af51f3fa05f2d03abf4397de6f34d2a526b5863dc8aa74a3b3f7afb`。
`active-mm-clock-runtime/` 已证明 MM runtime Clock 成功，随后接收并完成两次 MemoryControl/回复。
下一阻塞是队列消费后的 Endpoint Wait 回复被 MM 解码拒绝；六根 Ready/CryptoReady 尚未成立。


**Wait sequence-only 成功解码（2026-09-07）**：MM 第三次 Endpoint Wait 实际返回
`Success/key=0/sequence=4/readiness=0`，符合 WaitCore 既定契约。IPC/Device decoder现允许该零level，
仍拒绝未知bit、非零user key或spec index；消费者更新sequence并通过既有typed操作/重试检查状态。
新增decoder正反例与runtime-native 10/10通过；完整formal门保持kernel 846、原栈预算与debt门。
exact-six profile由原producer重生，仅变更受影响镜像的身份摘要。证据 `wait-level/`、`wait-level-runtime/`：
kernel SHA-256=`fa4da1ec830b8b965e24eaa2e6bdbb140277fe03128107f4808ec2ff1f4e2450`，
profile=`c00754405c14ba8ff0690127545e2848b4640140161fb97fb527f2376cc69959`。
真实 QEMU MM 已继续服务，block 已提交 RootReady；随后普通 provider Endpoint Wait 尚未接入formal
selector而触发driver退出。下一切片补既定provider Wait接线；Receive/Reply同样需按实际可达路径独立核对。
尚未证明六根Ready/CryptoReady、真实重复IRQ/ACK或D90/恢复，2.2/2.3/2.5继续未完成。


**普通 provider Endpoint Wait（2026-09-07）**：复用 active MM 的 WaitCore、调度与 AS 切换，
按当前 root receipt 选择 MM/block/RNG/raw-store/entropy 的 canonical provider handle 和 Published route；
提交前重验 caller、table、capability、source/revocation，要求自身已 Ready。active deadline 在 preflight
拒绝旧 epoch；WaitCore prepare 的 grant/容量等错误均在 mutation 前返回调用者，登记后的异常仍 fail-closed。
四类 ordinary provider 的真实 Endpoint/local-table 正反例通过，kernel 847 项通过；完整 formal 门通过，
33 个 runtime ROOT 保持原预算，Endpoint Wait 为 19,136/24,576 bytes，HS/SoS bootstrap 不变。
证据 `provider-wait/`、`provider-wait-runtime/`：kernel SHA-256=
`fb54c43ae4222c303546c22015e96be3fade0f233152b84715847576fd4acd99`，profile 与 wait-level 相同。
QEMU 已提交 block、RNG RootReady，并分别经 provider Endpoint Wait 切出；PM 恢复后的 Clock 调用
在 dispatcher 身份分类中 fail-stop，下一切片定位 post-MM PM validator。尚未到 raw-store/entropy 的
服务 IPC，六根 Ready/CryptoReady、重复 IRQ/ACK、D90/恢复证据仍未齐，2.2/2.3/2.5 保持未完成。


**Committed MM 运行期句柄（2026-09-07）**：`pm-mm-table-trace/` 直接读到 MM 的七个已安装附件，
末两项为运行期 Buffer；旧 committed helper 的恰好五项检查返回 OperationDenied(7)，导致 PM
恢复后的身份分类失败。该 helper 现允许运行期附加句柄，保留五个 canonical selector 的精确
rights、唯一性、无 staging、Committed handoff/Active control 与 ledger digest/receipt 检查；
首次 Ready 的初始表预检不变。新增七句柄正例和缺失/权限/重复对象拒绝例，kernel 848 项通过；
正式门保持原 kernel/HS/SoS 栈预算，QEMU 已越过 PM 恢复及
raw-store/entropy StartCommit。证据 `pm-mm-table/`、`pm-mm-table-runtime/`，kernel SHA-256=
`f2e30eba4012506007e37021c9eddf618e2228cb1fefe390a3e72c33f3d9eab0`，profile 与 wait-level 相同。
当前阻塞为 raw-store 首条 Clock 构造前的用户栈 store fault：原 ELF `raw_store_main` 单帧
158,256 bytes，超过部署的 65,536-byte 用户栈；这不属于已证明的 SoS/HS 栈域，下一切片收束
该入口的实际调用链，不能扩大栈预算或用 host 结果代签运行。六根 Ready/CryptoReady 尚未成立。


**Raw Store verifier 原地复用（2026-09-07）**：两个既有静态 tree verifier 各 43,320 bytes；
原先用 `new()` 覆盖它们会在调用者栈构造完整临时值。新增既有 verifier 的原地 reset，替换
13 处覆盖，保持 pending journal、计数、range/receipt 状态与构造器语义一致。部分遍历 reset 后
重新完成另一根的行为测试通过；正式 host/cross/ELF/debt/signed raw 门通过，kernel 848。
原 producer 重生成 exact-six profile，仅 raw-store 四项镜像身份改变。证据 `raw-reset/`、
`raw-reset-runtime/`：raw-store ELF SHA-256=`b19ee3c5e2fc9ef2f6ca4f6a06955e8e30089d328319ed57adb818262291beb3`，
profile=`3fe7df85be7cc19000b418cc0975858d8dcbd0d8c521b5a6adb3e1ba62371dbd`。
入口单帧降到 47,328 bytes；QEMU 已通过首个 Clock、boot context 和两次 bulk window 获取，
随后 block DescribeNamespace 被现有 MM 专用 Endpoint selector 拒绝，发出 ReadyFailed(7)。
这只关闭已实测的首次入口越界，不是 raw-store 全栈证明：对应相同 PT_LOAD 的诊断 metadata
仍证明 main + plan_boot_session ≥75,360、main + promote_after_durable ≥65,904 bytes。
下一独立栈切片缩短 mount/plan/promotion 的父帧生命周期；之后按既有 typed 契约闭合无附件
DescribeNamespace Start/Wait/Receive/Reply/TakeResult/Close。bulk I/O 不混入该 RPC 切片。


**Raw Store 启动帧生命周期（2026-09-07）**：将既有 mount 验证与 boot-session durable commit
分别提取为顺序调用的 `verify_mount` / `commit_boot_session`，保持 admitted owner 按值传递、
静态 ledger 的唯一借用、durability 和 Ready 顺序。目标 main/verify/commit 帧分别为
7,392/34,448/24,080 bytes；已知 main+commit+plan 为 59,504、main+commit+promotion 为
50,048 bytes，关闭原先确定的父帧叠加超限。诊断 metadata 与 canonical ELF 的全部 PT_LOAD
布局和字节相同；完整调用图仍有局部 jump-table 与输入相关 BLAKE3 递归界限未证明，不能据此
宣称 raw-store 全链栈安全。完整 formal 门保持 kernel 848、原 HS/SoS/runtime 栈预算与 debt 门。
证据 `raw-phase/`、`raw-phase-runtime/`：raw ELF SHA-256=
`88dc215c2d706162efb359634ac8d9d94f9d2923cde5edb33b5eb52a69ed96dc`，profile=
`0d01919170361256fe2f4d3440247c5dd94e0ff8735e91f3eeca14b6cc815d34`。
原 producer 只更新 raw 四项镜像身份；signed-image QEMU 复验已通过两次 bulk 获取，仍在
DescribeNamespace Start 被 MM selector 拒绝（ReadyFailed 7）。下一切片闭合该无附件 RPC；
完整 mount/boot-session 运行与 raw 原生调用图证明仍待推进，2.2/2.3/2.5 保持未完成。


**Raw Store → block 无附件 namespace RPC（2026-09-07）**：普通 Start 按可信 caller receipt 与
canonical client handle 选择 MM/block，再校验各自 operation/shape；两服务的 op4 不再混淆。
Invocation Wait/TakeResult/Close 重验 actual provider receipt、Ready、canonical provider table、
publication、immutable request/context/audit 与 policy。provider Receive/Reply 复用原 IPC prepare/
revalidate/commit 和 future-wake/copyout 顺序，block 只接受 DescribeNamespace、NoBulk/零附件及
typed namespace reply；MM delegated result proof 仍仅在 MM 分支。新增 opcode/形状拒绝与真实
Start→Receive→Reply→Wait→TakeResult→Close 测试，kernel 851 项和完整正式门通过。
TakeResult 的新增观察事实曾将链推到 25,616 bytes；现直接写入调用者原有结果槽并原地消费，
全部事实保留，降至 19,120。33 runtime ROOT 全部满足 24,576；ordinary selector 24,240、
provider Receive 20,320、Reply 23,280，HS/SoS 为原 122,896/59,744，未放宽预算。
证据 `describe/`、`describe-runtime/`，kernel SHA-256=
`16e8acd81ca7d26692c19ef510a32135df48928d4b047f7e0c59c4655a6f77e6`；profile/六根 ELF 与 raw-phase 相同。
真实 QEMU trap 194/195 为 raw Describe Start/Wait，200/201 为 block Receive/Reply，208/209 为
raw TakeResult/Close；随后 raw 开始首个 anchor 读取，211 的 Process Snapshot 被 driver-only
身份 rebind 拒绝，212 发出 ReadyFailed(7)。下一切片关闭普通 raw/entropy 的既定控制快照准入，
再独立接入 bulk I/O；不以此证明 mount/boot-session、六根/CryptoReady 或完整 raw 原生栈安全。
2.2/2.3/2.5 继续未完成。


**普通根控制快照生命周期（2026-09-07）**：Snapshot/BufferClose 改用共同 ordinary-root
execution/start/receipt 校验，canonical ProcessSelf 选择覆盖 block/RNG/raw/entropy；driver 包装
继续只准 block/RNG，Device 和 Device Wait 的准入不变。快照既有 Process 权限、CurrentUserRange、
deadline/revocation、失败回收以及 typed Buffer Close 保留，未新增 authority/scratch。
四根句柄映射正例与 PM/MM 拒绝、原源码顺序门通过；kernel 852 和完整 formal 门通过，33 runtime
ROOT、HS/SoS 原预算保持。证据 `ordinary-snapshot/`、`ordinary-snapshot-runtime/`，kernel SHA-256=
`ccc3cd2c57d32223e8c517c07a803150027e144e872bde1be6b7071cacbeb449`；profile/六根 ELF 与 raw-phase 相同。
QEMU raw trap211 Snapshot 成功，212 已发出带一个附件的 block Read，213 关闭控制快照；该 Read
仍按当前无附件准入返回 UnsupportedOperation(5)，214 发出 ReadyFailed(5)。下一切片按已定 bulk
custody/映射契约闭合真实 Read，不能放宽 NoBulk Receive 或用直接映射旁路替代；六根/CryptoReady、
raw mount/全栈与 D90/恢复证据继续待完成，2.2/2.3/2.5 不勾选。


**Bulk I/O 正式接线前提（2026-09-07）**：ordinary Buffer::DescribeLocalWindow 已接入正式
dispatcher，复用 exact current table、ordinary StartFact/receipt 与既有 Buffer custody 查询；GVA、
长度和权限仅取已发布 provider mapping。既有 lifecycle bulk Reply composite 拆为 prepare/abort/
revalidate/commit，保留单一 IPC/Buffer/mapping token 和原归还顺序，使外层可在 PTE effect 前
预检 future wake。Reply 的 Live/current 检查不影响既有 quiescent/Frozen D90 terminal。
新增真实 NoBulk IPC roundtrip 验证 prepare/abort 不发布结果或消耗 Reply、重试后 commit/TakeResult
完成；该补充测试与 bulk 映射原子性、prepare 失败回滚/retry、revoke scrub/ack 回归通过，日志保存
为 `reply-seam-tests.log`。完整正式门通过 kernel 852（另新增一项上述 host 回归）、
34 runtime ROOT，新增查询入口 16,688 bytes，HS/SoS 原 122,896/59,744 bytes 和预算不变。
证据 `bulk-preconditions/`、`bulk-preconditions-runtime/`，kernel SHA-256=
`c780ab9bb6f1bde625ad8b233ae63a32c90c3c4ddf9f5aee78c4b1adb3848217`；profile/六根 ELF 未变。
QEMU 仍完整回归 namespace RPC 与控制快照前缀，raw trap212 的单附件 Read 在尚未接入的 Start
准入返回 UnsupportedOperation，213 关闭快照、214 ReadyFailed(5)。本切片不声称新 bulk Reply
composite 已被正式 I/O 消费，也不代签查询的运行期成功证据。下一步复用 PreparedInvokeStart
接入附件 publication，并以 sealed policy 对已创建 Invocation 做观察重验，不能用空附件重新
授权或伪造已回收的 source handle；Receive/terminal/cancel 的完整闭环仍须同批核实。
2.2/2.3/2.5 继续未完成。

**Bulk Start 与 policy 观察机制（2026-09-07）**：PreparedInvokeStart 新增单 Borrow Buffer 的
专用 prepare/revalidate/commit 入口，复用原 producer、不可见 rollback 和同一 visibility tail；
普通入口继续限制 NoBulk。bulk gate 重验 exact table/route/request/context、附件 reservation 与
live/prepared disposition 全等；实际 MM-backed 分类、PTE/custody 和 lease 仍只由 lifecycle
outer gate 提交。sealed policy registry 新增已创建 Invocation 的只读重验 facet，和首次完整
authorize 共用 scalar schema；首次调用仍校验实际 attachment，观察方必须核对 immutable audit
digest。未伪造终态已回收的 source handle，也未保存第二份 policy。
机制测试覆盖 future wake 准备失败后的回滚、普通入口拒绝 bulk、专用交付及 disposition 漂移；
policy 测试覆盖完整附件校验保留、记录形状与不同 digest。完整正式门 kernel 855、34 runtime
ROOT 与原 HS/SoS 预算通过。证据 `bulk-start-core/`、`bulk-start-core-runtime/`，kernel SHA-256=
`104cb7353d87b3c54094d733e7bbcac54ad6e32f9dee3bd7cc0a7204b66e8a6f`；profile/六根 ELF 未变。
QEMU 原前缀回归到 raw trap212 Read 准入拒绝、213 快照关闭、214 ReadyFailed(5)。新 bulk core
入口尚未被正式 Start 消费，该机制夹具不证明实际 PTE/custody 交付或完整原生栈。下一步接正式
Start/观察及 Receive 的 current-provider 到期/交付失败 terminal，禁止调用 quiescent-only
清理或在首个 effect 后继续第二次 Receive prepare。2.2/2.3/2.5 不勾选。

**正式 bulk Start 接线（2026-09-07）**：raw-store→block Read/Write 现在消费单 Borrow Buffer
专用 Start，Flush 保持无附件；观察重验消费 sealed policy 的 recorded facet。IPC prepare 后在
同一 trap scratch 原位准备 custody/VM/resident，future wake 与 current execution 全部预检后，
先交接映射再发布附件/FIFO/Invocation handle，最后释放双 AS lease；失败原位回滚。修复实测
约 60 KiB 的按值 proof 叠加，Start 最深链降至 23,920 bytes，未改 24 KiB runtime 栈预算。
Deadline 与 TransportFailure 共用 prepared transport carrier，但保留各自 cause/status 和 deadline
优先级；lifecycle 已拆 current-provider 与 quiescent/Frozen terminal prepare/abort/revalidate/commit，
尚未接入正式 Receive。测试覆盖 Borrow release 先于终态、abort/retry、NoBulk lifecycle composite
和 Frozen projection 重验，完整正式门及补充 host 均为 kernel 857 通过，34 runtime ROOT 通过。
证据 `bulk-start-wiring/`、`bulk-start-wiring-runtime/`，kernel SHA-256=
`ec6eab297418accb97ac75033289b55050b690f52de54abd26b2f979ee217dd5`，profile/六根 ELF 未变。
QEMU raw trap212 的 IPC prepare 成功，但 bulk mapping prepare 返回 InvalidHandle(2)，随后回滚，
213 关闭快照、214 ReadyFailed(2)。三个只读 diagnostic 子目录定位到 provider 的 Published view
缺失：MemoryControl v3 op6 已投影 latent MappingRecord，却未将其安装到 FaultDispatchAuthority。
下一独立切片补该唯一 view 发布/幂等重验，再验证实际 Start；不能在 Invoke 时伪造 view 或绕过
PublishedViewProvider。真实 bulk 交付、Receive/Reply/cancel、六根/CryptoReady 与恢复仍待闭合，
2.2/2.3/2.5 不勾选。

**latent provider view 发布（2026-09-07）**：MemoryControl op6 在已有 layout/Buffer provisioning
事务内预检 Fault view 容量、身份和 epoch；所有可失败检查完成后，提交 latent provider view、Buffer
和 MM-local handle。重试必须重验同一 Published view，不重复分配 epoch。BootWired 的窄安装入口
只接受 NX CustodyLatent record，普通动态安装和缺页分派保持拒绝；没有在 Invoke 阶段伪造 view。
既有原子/幂等测试增加 missing view authority 不留下 Buffer、实际 view 对齐 record、非法 population
拒绝、BootWired 普通安装拒绝与 replay epoch 不变。完整正式门 kernel 857、34 runtime ROOT、
原 HS/SoS 与 Start 23,920-byte 栈门通过。证据 `bulk-provider-view/`、`bulk-provider-view-runtime/`，
kernel SHA-256=`f4afa6ae1a975707f8b7a98902a3d559ed97e45b22dd91242f4cc1a4fe7e07fc`；
profile/六根 ELF 未变。QEMU raw trap212 Read 成功，213 关闭快照，214 以 Invocation handle
`0x3000001000008` 进入 Wait；block trap219 到达 Receive，220 请求退出。下一步闭合 bounded
Receive 的实际 Buffer 附件交付与 current-provider Deadline/TransportFailure，再接 bulk Reply/cancel。
该运行证据只证明 Start 与 caller Wait 已越过原拒绝点，仍不代表 I/O 完成、六根/CryptoReady 或恢复。
2.2/2.3/2.5 不勾选。

**正式 bounded bulk Receive（2026-09-07）**：Receive 以实际 Invocation→Buffer custody journal
识别唯一 Borrow reservation，预览并交付同一 handle，保留 raw-store→block 的 sealed identity、
immutable audit/policy、操作形状和精确 rights 重验。队头 bulk 到期或附件交付失败时，IPC 只给出
NeedsBulkTerminal；已有可清理前缀则先提交前缀。正式 outer gate 在同一 trap scratch 准备
current-provider VM/custody/transport terminal，future wake 与全部重验通过后，先撤映射、关闭
custody 和 Borrow，再发布终态。该头留在队列供下一次 Receive 清理，不在 effect 后再次 prepare。
新增测试覆盖交付/abort、容量失败无副作用、禁止直接提交 bulk terminal、deadline/transport
分类和 FIFO 前缀/已完成头清理；完整 host 860、bounded Receive 9 通过。实测按值 readiness
跨层使 Receive 达到 37,696 bytes，IPC/Invocation readiness 与 lifecycle mapping 改为原位后
降至 22,224；34 runtime ROOT、原 HS/SoS 预算与签名 raw-image 门通过，未提高栈限额。
最终证据 `bulk-receive-guard/`、`bulk-receive-guard-runtime/`，kernel SHA-256=
`360850b142762df36c081982c3b11059e9bdcb16eb45c42a7b6be136b72f4b5b`，profile/六根 ELF 未变。
QEMU trap219 Receive 返回 Success、Reply handle 和 224-byte envelope；trap220 对收到的 Buffer
执行 DescribeLocalWindow，返回 OperationDenied(7)。随后 trap221 Reply 返回 UnsupportedOperation(5)：
本切片同时封住尚未接 lifecycle bulk terminal 的正式普通 Reply，防止归还映射前发布终态。
222 block 请求退出，223 entropy Clock 后仍触发 runtime stop；不能计为 I/O 完成或恢复通过。
此前 `bulk-receive/` 诊断镜像曾暴露该 Reply 绕过问题，仅保留作拒绝前证据，不作为合格实现。
下一独立切片先接已有 bulk Reply 事务并定位 BufferDescribe 的拒绝，再推进 IRQ/ACK、cancel
与 D90/恢复。current-provider bulk 失败清理的硬件路径尚未被此次正常交付运行覆盖，仍需对应
运行证据。六根/CryptoReady 与 2.2/2.3/2.5 继续未完成。

**正式 bulk Reply（2026-09-07）**：正式 Reply 消费同一 PreparedReplyWithBulkTerminal carrier，
保留 IPC/scoped MM result prepare，随后在同一 scratch 原位准备 current-provider Buffer/VM
terminal；future wake 和原始 provenance/table/Reply/mapping 重验通过后，先完成映射归还与
Borrow/custody 关闭，再发布 Invocation terminal 和 one-shot Reply 消费。移除上一切片临时
NoBulk 拒绝，未添加平行 authority 或绕开原 MM DelegateExact 结果证明。block 回包依据
已接收 Invocation 的 operation 解码：DescribeNamespace 保留容量观测，Read/Write/Flush
只接受零载荷完成；新增测试覆盖全部 provider status、操作错配和非法附件/载荷。
完整正式门 kernel 861、34 runtime ROOT、签名 raw-image 通过；Reply 最深链 23,280 bytes，
仍在原 24 KiB 限额内。证据 `bulk-reply/`、`bulk-reply-runtime/`，kernel SHA-256=
`88d6e90ddcb8f8b650fe4aaa5de6352c3f92dc3306f52a460e57e24e1a7a3a4d`；profile/六根 ELF 未变。
QEMU trap219 Receive 成功，220 BufferDescribe 仍为 OperationDenied(7)，221 bulk Reply 返回
Success；block 继续 Wait/Receive，raw 在228/229 TakeResult/Close，230 ReadyFailed，231 后
runtime stop。该证据验证 provider failure 的实际 bulk Reply 归还路径，不能计为成功设备 I/O。
下一步定位并修正 BufferDescribe 的拒绝，继续 IRQ/ACK、cancel 与 D90/恢复；2.2/2.3/2.5 不勾选。

**Block Buffer 查询预算与真实 I/O（2026-09-08）**：Read/Write 的 shared Borrow descriptor 与
machine block Endpoint policy 同步使用 operation ceiling=1，允许 provider 的 DescribeLocalWindow；
这是 exact Buffer domain 内每次操作的上限，父 grant 原为1。组合回归消费真实 descriptor/policy，
验证1通过、旧0不能Describe、2不能通过policy。完整正式门 kernel862、34 runtime ROOT、
原HS/SoS预算及signed raw-image通过；Start/Receive/Reply仍为23,920/22,224/23,280 bytes。
证据 `bulk-describe-policy/`、`bulk-describe-policy-irq-runtime/`，kernel SHA-256=
`a94ce47d7eeb2d800f572772da680479b371e474d0c888134412356c8b8a78ba`；raw-store ELF与exact-six
profile已按编码/策略变化重新生成。QEMU两次Read完成：IRQ223/251、ACK227/255返回sequence1/2，
窗口前后查询成功，Reply229/257 provider Success，raw TakeResult236/264及Close237/265成功。
随后266 raw ReadyFailed(status11)、267 runtime stop，尚未完成mount；下一步核对normal namespace
provisioning。只修wire的中间 `bulk-describe-budget/` 被旧policy拒绝，仅保留诊断证据。
Cancel审计另记：formal入口当前拒绝Unsupported，无bulk terminal旁路；caller Wait超时不结束
Invocation，后续独立接既有owner-current Cancel机制。六根/CryptoReady和2.2/2.3/2.5仍未完成。

**Caller Cancel 准备接缝（2026-09-08）**：现有同步 cancel_with_bulk_terminal 拆为同一
PreparedCancelWithBulkTerminal 的IPC prepare、可选owner-current bulk prepare、abort/revalidate/commit，
保留caller grant与双方table snapshot检查及原mapping→Borrow/custody→terminal顺序。NoBulk不创建mapping。
IPC回归覆盖准备后table变化拒绝、abort后重新准备/提交；135项lifecycle回归、kernel862及完整正式门通过。
证据 `bulk-cancel-seam/`。本切片尚未接formal Cancel dispatcher，也没有新Cancel runtime栈入口或真实
bulk Cancel运行证据；terminal内部仍含按值readiness/WakeBatch，后续由实际入口ELF栈门决定是否需下沉。

**Formal caller Cancel 接线（2026-09-08）**：ordinary Invocation::Cancel现消费上述准备接缝，
以既有Reply scratch承载同一trap内的准备事实；bulk与future wake全部预检、当前执行与授权重验后，
提交mapping/Borrow/custody/terminal，再发布trap结果与唤醒。准备后的四个失败门均abort并清空scratch。
保留原caller grant和sealed policy，不引入新的取消权限。完整正式门kernel864、35 runtime ROOT、
原HS/SoS预算及signed raw-image通过；Cancel为21,888/24,576 bytes，Start/Receive/Reply预算不变。
证据 `bulk-cancel-dispatch/`，kernel SHA-256=
`47297c0854d85d459e7c6c308a9075effe67aabdfb230c858125b62afba8abef`。
`bulk-cancel-dispatch-irq-runtime/`复验两次Read、IRQ/ACK、Reply和TakeResult/Close成功，随后仍为
未格式化anchor的ReadyFailed(11)。这是既有I/O前缀回归，不是真实Cancel trap的运行证据。
独立债务：Invocation handle grant沿用operation deadline，raw-store却在Wait超时后请求Cancel；
过期grant可能拒绝该清理。当前不放宽授权或声称超时取消闭合，需单独核对取消/过期终结契约。
真实Cancel、D90和完整mount/CryptoReady仍待验证，2.2/2.3/2.5不勾选。

**当前架构输入：启动期 audit drain（2026-09-08）**：现有 provision-raw-store 生成63,488×512-byte
normal namespace，合成到正式镜像副本的physical LBA67,584，之前的启动prefix逐字节不变；未改guest状态。
脚本 `target/c3-test-generation-20260907/bulk-describe-policy-provision.py`，normal artifact SHA-256=
`1f908733590af4a93d29d20ac1d71cc23568fdae0d03aa9bb7342bc8caab7ee4`，composed image SHA-256=
`aa70ee6d98268638deaacaa65902be8e2a4b5a34d41a1f6ff4ec6aa03155f46a`。
`bulk-provisioned-mount-diag/`在kernel ReadyFailed入口捕获完整digest，精确匹配
ReservedPrefixRead(8)/AuditUnavailable(20)；anchor选择已通过。InvocationArena的64个audit capsule
只在take_terminal_audit后复用，生产路径尚无消费者；现有drain调用均在测试。
权威ipc.md已要求不丢记录，并将drain consumer/SYSTEM reserve/持久化留给AUDIT-1；不能通过放大
队列或自动丢弃terminal记录代替消费。需先裁决C3启动期最小drain owner、持久化前的暂存与满载失败
契约，再继续mount/CryptoReady。该依赖独立于formal Cancel接线，不改变2.2/2.3/2.5未完成状态。
用户随后授权展开架构设计；[启动期audit设计草稿](boot-audit-design.md)已给出独立Audit root、
原子Drain交付、易失spool、启动依赖和失败门。C3七根/C4十一根及C5前持久化是待裁决推荐，
尚未改变六根/十根权威；持久化递归规则另列设计门，不借本轮设计授权提前实现。
随后用户授权按推荐作默认决策，上述待裁决状态由D131与本节顶部执行更新取代；
保留本段作为设计演进记录，不再把用户逐项确认当作开工前置。

**D131单条Drain准备接缝（2026-09-08）**：现有InvocationArena source上的按值take已复用
同一PreparedTerminalAuditDrain机制；token只保存exact slot与完整record，含EventId，不新增队列或
重复authority字段。prepare/into无effect，record可只读供未来copyout，重验拒绝已消费/复用或漂移，
不可失败commit才释放source。三项新回归覆盖空/Active-only、Active洞、prepare/drop不消费、真实
消费与slot复用后stale、释放容量；17项invocation测试及kernel867全过。
证据 `audit-drain-seam/`，kernel SHA-256=
`46d6aa6c645d11fa8fcb0b4a2515b5705fd03335060847474c54b80125c0d092`，完整正式门35 runtime ROOT、
原HS/SoS预算与signed raw通过。此次仍构建现有六根profile；未新增公开AuditStream/Wait source，
没有Drain生产consumer、copyout故障或七根QEMU证据，2.2/2.7/2.8不勾选。

**D131容量输入审计（2026-09-08）**：raw-store bootstrap Read/Write/Flush与raw-store/block/rng
初始化MM调用会反复刷新单次deadline，没有总attempt上限；因此当前不能证明累计audit事件总量。
64MiB盘normal namespace为7,936页/30个arena segments，254页只覆盖reserved-prefix；现有artifact
资源profile仍支持1GiB/1023 segments。下一切片先固定有界重试及各metadata walker的逻辑请求上限，
再由固定wire record尺寸计算spool；不从实测成功次数或64个并发capsule反推总量。

**D131有界启动重试（2026-09-08）**：六处bootstrap重试已统一为最多4次attempt，含首次；
保留request identity、retryable分类、单次window与原失败stage。第4次仍retryable则ResourceExhausted，
无第5次Invoke/最终yield。三个ReadyContract推进v2并绑定次数，原producer只改变block/rng/raw-store
的镜像身份与Ready digest。shared定向7项、system-services lib25项与完整正式门通过，kernel867、
35 runtime ROOT与HS/SoS原122,896/59,744-byte链保持；signed raw认证通过。
证据 `bootstrap-attempts/`：kernel SHA-256=
`2e6df8aa0586199193ef4d3781cc93ae2ec0641d698a27cb81e7cdf0e60d4118`，profile=
`9c3be65b59a81c0abdab7646a0b14a4f37829f7817da0fc384c152e2140877d0`。
独立源码复核未发现重试语义漂移；这些证据尚不证明实际四次故障运行、mount总量或spool容量。

本generation的QEMU回归 `bootstrap-attempts-irq-runtime/` 在首个Read的driver执行期间遇到IRQ，
trap222后进入SoS assembly拒绝环，未完成两次Read。保留原trace与脚本，运行副本已清理；
未改guest寄存器/PTE。停点kernel+0x548，scause=interrupt9、guest sepc=0x93dd6f14、
sstatus=0x200000120（SPP=1）。源码确认formal HS恢复尾固定sstatus.SPP=1，物理IRQ打断VU时
没有保留原privilege；先前IRQ恰在VS idle时的成功证据不能覆盖这个分支。此独立D126恢复缺陷
拆为2.7b，不能通过放宽SoS的SPP拒绝检查解决。2.7a暂不勾选，待该修复后的真实块读回归。

**D126 formal HS恢复VU/VS（2026-09-08）**：HS trap在host状态恢复前要求硬件SPV=1并
保存sstatus.SPP；原record frame尾部使用一个word，总大小仍512 bytes，现有host/CSR offsets不动。
首次初始化为VS，后续SRET以保存位构造SPP和SPVP，保留SPV=1、VSXL=2与既有中断策略；
不读取guest vsstatus.SPP，也不放宽SoS拒绝。两个新增ELF变异检查拒绝固定SPP和跳过SPV来源检查；
8项HS汇编门、kernel867、完整35 runtime ROOT/signed raw/debt正式回归通过，HS/SoS链仍为
122,896/59,744 bytes。证据 `hs-guest-mode/`，boot ELF SHA-256=
`42a6c2552997936339eb3ee2cda748514f32b7281ffe6aef1a4c54a7bc494681`；kernel/profile/六个service
与bootstrap-attempts完全一致，排除了通过改变服务内容规避原IRQ时序的问题。

`hs-guest-mode-irq-runtime/`同步观察真实HS入口、saved SPP与最终HS SRET：1次VU来源、1184次
VS来源、含首次入口共1186次返回的模式断言全部通过。VU物理SEIP的HS状态为SPP=0、
hstatus=0x200000080，PC=0x93dd6f14；其注入的SoS trap222返回同一PC并保存原a0..a3。
第二次物理SEIP在VS trap entry PC=0x43db6260到达，SPP=1、hstatus=0x200000180，也正确恢复。
注意旧失败trace的SPP=1采样在SoS（V=1），是旧HS错误恢复后的结果，不是硬件VU→HS的原值。
两次block Receive219/244、ACK224/252（seq1/2）、Reply226/254成功；raw TakeResult233/261及
Close234/262成功。未格式化anchor导致预期ReadyFailed263（AnchorSelection7/InvalidDescriptor11），
随后264终止；这不是完整mount/CryptoReady证据。原始trace与只读debugger脚本保留，运行镜像副本
已清理，没有修改guest寄存器、页表或中断状态。2.7a/2.7b完成，2.2/2.7/2.8继续未完成。

**D131单条记录codec（2026-09-08，2.7c）**：shared新增authority-free的656-byte显式LE
InvocationTerminal记录，独立规格见[audit-record v1.1](../../../docs/interfaces/kernel-abi/audit-record-v1.1.md)。
复用现有身份/时间投影，严格检查framing、reserved、presence及身份/publication一致性；root没有parent
仍完整保留chain digest。InterfaceId拒绝零，opaque hash允许全部位型；不新增普通IPC或启用v5保留tag。
encoder先验证再直接写目标，不引入整条临时副本；独立字节fixture与typed期望值覆盖encode/decode，
11项codec测试通过。完整正式门shared236、kernel867、8项HS检查、35 runtime ROOT及signed raw通过，
HS/SoS链为122,896/59,744 bytes。共享代码变化经原producer重生checked profile，只更新23项工件身份字段，
ReadyContract等语义字段不变；没有绕过profile匹配门。

冻结证据 `target/c3-test-generation-20260907/audit-codec/`：kernel SHA-256=
`11b639da02f4c848bff78bb14bd7811fe2cd748c95da9f777eed5c1419474ffc`，profile=
`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-codec-irq-runtime/`真实QEMU完成Receive219/247、ACK227/255（seq1/2）、Reply229/257、
TakeResult236/264（48-byte结果）及Close237/265。随后未格式化anchor导致预期ReadyFailed266
（AnchorSelection7/InvalidDescriptor11），267终止。此运行HS来源为VU0/VS1189，1190次返回模式
断言通过；不声称本次覆盖VU来源IRQ。原trace与只读脚本保留，运行镜像副本已清理。
2.7c完成；codec尚无正式Drain消费者，不代签其运行栈、spool累计容量、七根或CryptoReady证据。

**D131 Terminal事实投影（2026-09-08，2.7d）**：kernel Terminal快照只读投影到既有656-byte
wire，SealedCaller统一持有ReceivedCallerIdentity投影，Receive/MM decode删除各自重复转换。
隐含Process kind在投影前验证，合法身份字段不变。投影/编码不消费source，不增加公开handle或队列。
真实Start/Send、delegated parent/chain、四身份错误kind与零generation覆盖，Invocation20项、
shared236/kernel870、8项HS检查、35 runtime ROOT、signed raw与格式检查通过；HS/SoS链保持
122,896/59,744 bytes，所有runtime ROOT预算未变。独立复核未发现字段遗漏或错误映射。
这只证明基础投影及原有Receive/MM路径，不代表未来正式Drain的按值构造栈已经证明。

冻结证据 `target/c3-test-generation-20260907/audit-projection/`：kernel SHA-256=
`b818d730b2fecec415237c0aa410086b0957536dc3f93d28eb6660b473f8d29f`；boot、六根ELF与checked
profile均与audit-codec一致，profile仍为`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-projection-irq-runtime/`完成Receive219/247、ACK227/255（seq1/2）、Reply229/257、
TakeResult236/264及Close237/265，未格式化anchor按预期ReadyFailed266/终止267。
HS来源VU0/VS1189，1190次返回模式断言通过；本次不提供VU来源IRQ新增证据。保留trace与只读
脚本，运行副本已清理。2.7d完成；2.7/2.8仍需容量、Wait/copyout、Audit及七根运行。

同轮资源核对从已认证audit-codec raw的真实六根RootImagePlan读取语义页：PM24、MM107、
block33、rng31、raw-store243、Entropy39，合计477页/35个mapping。import的object_count是
35个MemoryObject，不是26个bundle文件；`expected_stream_words(6,35,477,3)=14999`，
119,992 bytes向上取整为30页，联合占用507/1024，余量517页。只读诊断及输出保留在
`audit-projection/resident-budget.py`/`resident-budget.txt`，不替代原认证和canonical parser。
这是六根加入Audit前的真实页槽余量，不是spool额度。七根须重算Audit自身code/stack/startup/
spool映射及import；spool计入语义页和对应import记录，不能漏算或在语义总数之外重复加页。
SYSTEM终止额度按D131复用ledger每根一个当前最终TerminationFact，不新增队列，也不代签完整
D90 cleanup completion或全部未发布attempt历史。

**D131累计准入机制（2026-09-08，2.7e）**：InvocationArena仅增加generation/record capacity
绑定，复用单调event sequence累计用量；初始未绑定即拒绝，首次安装要求arena洁净，exact replay
不重置，额度变更和换代均拒绝。每次create先验证descriptor/deadline，再在Wait/charge等effect前
检查绑定、额度与sequence上溢；仅成功create的原不可失败尾段推进sequence。abort、Drain、
release/Close均不退款。byte-capacity上溢拒绝，未Dispatched draft保持原撤回语义，不新造Terminal。
host fixtures显式调用同一绑定机制；生产无test分支/默认无限额度，安装接口本身不证明实际spool。
Invocation24项、shared236/kernel874、8项HS检查及完整35 runtime ROOT/signed raw通过，
HS/SoS链仍为122,896/59,744 bytes。新增对抗证据包含new/init一致未绑定、Wait source满后失败不
烧额度、abort+Drain+release后仍耗尽、重入不退款/变额换代拒绝与sequence坏状态。独立复核通过。

冻结证据 `target/c3-test-generation-20260907/audit-admission/`：kernel SHA-256=
`79fce8dcb3c79bfc6dad242b268699fc53e6f29cfb0dd26f91d8bcee1c7e8dd8`；boot、六根ELF及profile
均未改变，profile仍为`f178cc9061db5b6d597d9999ebea344dcbc440a8f7940df6b0b93c265ff5f21f`。
`audit-admission-irq-runtime/`验证生产未绑定拒绝：MM Ready已提交，block首个ReserveDeviceLayout
Invoke（trap31）返回AuditUnavailable20、其余返回word为零；trap32报告MmioLayout ReadyFailed20，
随后切向RNG入口、trap33 Clock处进入既有formal stop。HS来源VU0/VS1103，1104次返回模式断言通过。
只读脚本/trace保留，运行副本已清理。该证据只证明未绑定无放行与既有错误路径，不证明七根成功、
整代调度freeze或D90完整回收；ReadyFailed后仍切至另一根的现状继续由2.3/2.4联合收尾解决。

累计准入裁决明确资源失败边界：所有已准入事实必须有真实保存空间，未知磁盘的完整工作量不靠
geometry推定，超预算在下一次Invoke前拒绝并由生产联合门使generation Unhealthy；不能以额度
失败替代正常mount/unclean recovery/CryptoReady成功验收。2.7e机制完成；真实Audit容量、七根
绑定、耗尽Unhealthy联合提交及Wait/Drain仍未闭合，当前不恢复六根临时放行。

**D131 Audit Wait联合机制（2026-09-08，2.7f）**：generation准入安装已移入
InvocationAuthority，同门预检/提交唯一WaitSource；失败保持未绑定，重入不重复创建。source
保留本代至重启，Audit进程退出不能销毁后续D90仍需的内部事实源。新调用也检查其Live状态与
level/Terminal一致性。单条terminal的联合batch容量1→2；bounded Receive按整个prefix只加
一次Audit边，正式容量5→6。terminal token记录exact Audit source快照并在外层提交前重验；
首次Terminal使level可读、后续Terminal不重复推进sequence。Drain快照还记录是否有其他Terminal，
copy前重验最后性，最后消费使用exact level清零且保留sequence。source静态预算100→101。

4项新增测试及原有回归共kernel878通过；覆盖安装source满时无半状态、相同安装不耗第二slot、
首/后续Terminal与Drain、最后性变化拒绝、两条deadline Terminal同批只发布一条Audit边并唤醒
Audit/Invocation waiter，以及Prepare后Drain使联合快照过期、Endpoint和Invocation无新effect。
最初默认debug全量测试在大型boot materialization fixture栈溢出；使用仓库既定release正式门后
全部通过，没有据此修改RV64预算。shared236、8项HS检查、35 runtime ROOT、debt及signed raw
完整门通过。HS/SoS为122,896/59,744 bytes；Cancel21,968、Receive22,320、Reply23,280、
InvokeStart23,920，MM first Ready24,576，均保持24KiB runtime门与原8KiB余量。

冻结工件`target/c3-test-generation-20260907/audit-wait/`的kernel SHA-256=
`afa7a2a6e84951d06afac05bda2a1bca32afde481cc10f778bc9c490a21a9632`；boot、六根ELF和profile
与上轮相同，完整manifest/formal.log已保留。`audit-wait-irq-runtime/`只读QEMU再次完成MM Ready，
trap31首次Invoke返回AuditUnavailable20且a1..a3为零，trap32 ReadyFailed20，trap33 RNG Clock
到原formal stop；HS VU0/VS1103、1104次返回模式断言通过。脚本与trace保留，临时raw副本清理。
不从该负向运行推定整代freeze/D90或Audit consumer已工作。

2.7f机制完成。下一生产切片按[audit-stream wire设计](audit-stream-wire-design.md)一起启用
Native6、InitialHandlePlan4、typed AuditStream Drain/Wait及七根真实spool绑定；当前仍是v5六根、
默认未绑定拒绝，未接用户copyout、数值spool、Audit root或耗尽Unhealthy联合门。

后续容量审计发现Entropy的Ready前MM循环仍无4-attempt上限，单独列2.7g；Ready后的首次播种和
reseed共用循环，没有总SeedAttempt上限，需保持CryptoReady/Degraded/长期恢复的职责边界后再
收束有限C3出口。正常首次CryptoReady增加1个MM请求和2个4096-byte RNG请求，前述formatter
1GiB正常已核对路径合计1345条；累计准入仍约束所有成功create，没有以服务循环代替其保留保证。
详情与推荐取舍见临时决策文档§7，不混入本轮已冻结源码。

**Entropy初始MM请求预算（2026-09-08，2.7g）**：唯一Ready前AcquireBulkBufferWindow现复用
已有retry_bootstrap_request，最多4次attempt、最多3次yield；保持同一request identity、每次
原有限window及Pending/Cancelled/DeadlineExceeded/ClockEpochMismatch分类。耗尽按
SourceWindow/ResourceExhausted报告ReadyFailed，其他错误立即结束。未修改Ready后的source loop、
Degraded或reseed状态机，不新增计数器。Entropy ReadyContract v2将次数纳入digest，已有变异
测试增加次数变化证明；其余五个ReadyContract不变。profile原producer重生23个身份字段，其中
6个plan、6个context、6个package、4个image、1个Ready digest；root数、拓扑、权限、资源不变。

Entropy binary现有6项、system-services lib25项（含无第五attempt/无末次yield、第四次成功及fatal
立即传播）、shared236、kernel878均通过；完整host/cross/8项HS检查/35 runtime ROOT/debt/signed raw
门通过。HS/SoS链仍为122,896/59,744 bytes，运行入口预算不变。冻结
`target/c3-test-generation-20260907/entropy-attempts/`：kernel SHA-256=
`11bdf5ddb2d008f3c87c5b60c348dba4003771b704e1963b62f60e663fb471e1`，profile=
`0502661d7d14f8a5629c763c25e38e422806a87c742f9de9ececf796e2ac635e`，完整manifest/formal.log已保留。
只读QEMU `entropy-attempts-irq-runtime/`再次提交MM Ready，trap31 Invoke返回AuditUnavailable20
且其余返回words为零，trap32 ReadyFailed20，trap33 RNG Clock到既有stop；HS VU0/VS1103、1104次
返回模式断言通过，脚本/trace保留、运行raw副本清理。它证明重建工件前缀回归，不证明Entropy
请求已执行或CryptoReady成功。下一步仍是typed AuditStream/真实spool/七根接线，不再扩展重试helper。

B3d happy-path 通过也不等于 C3 出口：D90 final closure、root failure 与恢复仍须满足阶段门。

后续路径仍是 C3 → C4 → C5 → C6 → C7/M1。2026-09-07 用户已裁决：C4 保留 exact 十根，
只完成无用户的控制面恢复、catalog 验证与装配输入准备；首次 enrollment/admission 和普通
Native 用户执行移到 C5。权威见 D125/D128 与 boot-and-initialization 正文。
已有 D92 ordinary requirement/provenance 设计门继续有效。与当前 P0 无依赖的 host 工作
只按既有范围许可推进，不能提前构建尚未过设计门的 Package root/state core。
MEM-HEAP-1 在 NATIVE-1 消费 D122 runtime heap 时开窗，不属于当前 C3 batch。

### 2.2 切片、任务与 cutover 的完成条件

- tasks.md 只列当前窗口的可执行切片。每项写明出口与前置，勾选时同时回填本节当前状态和
  对应任务的证据；切片完成不自动把长期任务设为 VERIFIED。
- C7 前要求 M1 替代切片达到 IMPLEMENTED，并通过其在 test generation 中适用的 C6 门。
  旧路径在 C7 才删除，不能把“旧路径已删除”的 VERIFIED 反过来设为 C7 前置。
- C7 同时启用 formal runtime、删除 M1 对应旁路并从正式启动路径复验 M1。满足完整
  Required gates 的任务回填 VERIFIED；尚缺 M1 外 T5/通用形态的任务保留原状态，另记 M1
  切片完成证据。M1 不等待 P7、WASM、FOCUS 或完整多主体矩阵。
- 本 umbrella 继续保存 §1 的完整长期目标。当前 tasks 全勾选后必须先核对 phase exit 并
  更新下一窗口；CLI all_done 不是 umbrella 归档授权。完整目标及 FINAL-2 达成后才归档，
  并迁移仍有效的任务入口、修复引用。

百分比不写入任务状态；测试数量不能折算成用户可用度。M1 的可观察验收以
[`m1.md`](../../../docs/roadmap/milestones/m1.md) 为准。

### 2.3 阶段证据与审计记录

以下记录按其日期和后续修正理解，不作为当前游标。旧记录中的“只缺 signing key”、
单函数栈数字或旧 extractor 的 call-depth OK，均不能覆盖 2026-09-02 的失败闭合修正。
当前 remaining work 统一回填 §2.1，不再在这里追加第二份“当前状态”。

**Decision（2026-08-31，post-MM scheduler切片边界）**：剩余P0分成两个原子切片，但两者共同构成
“child可运行”出口。切片A只把PM table中exact typed StartPermit经ledger反查后接入既有
`start_production_post_mm_root`与typed observation Close；MM permit继续走专用handoff StartCommit，普通root
不得复制composite或自报root/generation/role。formal runtime的generation-local Device owner必须在Frozen
inventory之后、PM StartCommit以前由既有operation namespace/gateway/control-page一次arm；当前Vacant owner若
不修正会使首个Device root必然失败，禁止以无Device fallback绕过。切片A只使child lifecycle Live且Thread
Ready，不宣称它已取得CPU。切片B在唯一`FormalPublicationState`上接通current-relative bounded Ready扫描、
generic wait/switch、WakeBatch整批交付、ordinary child Ready与Yield；不新增ready queue、PM私有调度ABI、
WaitSet或boot-only poll。首次PM等待block permit且MM尚未Ready时，保留已封闭的一次性
block-permit→MM启动特例；MM Ready唤醒PM并由PM同批StartCommit block与rng后，PM等待raw permit时
Ready集合为`{MM, block, rng}`，current-relative扫描必须先选MM。MM进入post-Ready endpoint wait后，
Ready集合变为`{block, rng}`，此时才选block；block Ready再由ledger发布raw permit并唤醒exact PM
WaitId。rng/Entropy链遵守同一Ready扫描与WaitSource规则，不得再按root增加专用切换分支。

切片B的调度顺序固定为：当前Thread发起时严格从其slot后一项开始回绕扫描其它Ready项，没有其它Ready才
同线程Yield成功；idle恢复从最低合法Ready slot开始。全部source/target frame、stack、AS/satp、vHart与
AddressSpace-switch计划先只读固定，之后才推进caller `sepc`并进入不可失败publication/硬件尾段。WakeBatch
必须先整批验证每个唯一WaitId对应`Waiting(Some(id))`及exact WaitCore terminal result，再消费结果、写saved
frame并各发布Ready一次；WaitSource只授予Ready资格，不直接指定下一CPU owner。完成A+B后才继续开放child
初始化所需的现有Clock/ProcessSelf/Endpoint/Invocation/MemoryControl/Device调用面；仅让Thread可切换、却让
block/rng在首个Device或MM调用处得到Unsupported，不能计为post-MM roots可用。

**Decision（2026-08-31，ordinary SYSTEM root active-call纵切面）**：调度切片B闭合后，以
B3a–B3d推进exact-six，禁止把已可构建的service binary或shared wire当成runtime可达。B3a只开放
active healthy generation中exact current ordinary BootRoot的基础面：按它自身HandleTable rights执行
`Clock::Now`与`ProcessSelf::DescribeBootContext`，以及ordinary `BootRootReady`。Ready的ledger/WaitCore
不得先提交Ready再尝试publication预检。联合事务必须先用短生命、无权威的prepared readiness
token预演将被提交的source sequence/level与exact `WakeBatch`，再由唯一`FormalPublicationState`对
该整批wait完整预检；之后才能在不可失败尾段提交ledger Ready与WaitCore terminal result，并断言
实际batch与预演全等，然后写当前root的Ready syscall成功回复、消费wait result、写saved frame并发布
Waiting→Ready。当前root保持Running，不因WaitSource被强制切走。从第一个Ready修改开始后任何
漂移只能fail-stop，不得返回可恢复错误留下半提交。重放Ready必须精确幂等，错误
digest/root/generation零修改拒绝。

**Progress（2026-08-31，B3a ordinary active-call基础面）**：`WaitCore`已经提供不复制整套authority的
const-generic future-readiness batch preview；短生命token绑定source pre/post sequence/level、canonical
多source顺序、exact WaitId/owner/generation与未来`WaitResult`，命中`Registering`零修改拒绝，terminal
readiness只允许相同level exact replay。ordinary active root的Clock、DescribeBootContext与Ready已经接入
formal dispatcher；Ready先完成ledger/WaitCore preview与whole-batch publication preflight，再提交Ready并
断言实际batch，当前caller保持Running，等待者才在不可失败尾段获得saved result并进入Ready。实现没有复制
`WaitCore`、没有要求current HandleTable等于initial snapshot，也没有调用legacy scheduler/trap。host kernel
641 tests与真实`riscv64gc-unknown-none-elf` cross check已通过；这只关闭B3a，尚未开放Endpoint/Invocation/
Reply，因此不能宣称SYSTEM service IPC或exact-six QEMU闭环完成。

B3b是一条不可拆成“只有provider”的production IPC纵切面：ordinary root作为client经已有
Invocation authority调用MM或前置provider，经正式WaitControl等待terminal；同一切片必须让ordinary
provider经Endpoint readiness、`Endpoint::Receive`与typed `Reply::Commit`完成回复。kernel-minted
envelope中的origin/current_sender、invocation policy、handle rights、deadline、attachment/bulk边界和reply
identity仍是唯一授权事实；服务payload不得自报workspace/domain/sender。这一切片是block/rng调用
MM、raw-store调用MM与block、entropy调用MM所需的Ready前置，不只是Ready后服务循环优化。
B3b必须复用B3a形成的future-readiness proof，而不能沿用“IPC先提交、返回`WakeBatch`后scheduler再
预检”的旧外层习惯。`InvokeStart/Send`入队发布Endpoint readiness、`Endpoint::Receive`清扫terminal
前缀或领取Send、`Reply::Commit`、Cancel/expire/provider-terminal等任何可能返回wakes的线性化点，
都要在首个不可逆IPC effect以前预演exact WaitCore terminal结果，并由唯一formal publication对整批
Waiting Thread做零副作用预检；提交后实际batch必须与prepared batch全等，随后才可在不可失败尾段
写frame并发布Ready。已有`CapInvokeCommit.wakes`仍可作为机制输出和断言值，但不能再被解释成“提交后
才发现需要尝试交付的通知”。B3b允许按client start/wait/take、provider wait/receive/reply分内部提交，
但只有两端通过同一Invocation/Reply/Wait authority真正闭环后才算该切片出口。

B3b内部按两个可独立审阅、但不能分别冒充阶段出口的提交推进。B3b1只把Endpoint enqueue/receive与
Invocation terminal这三类共同线性化点改成`IPC prepare/abort + future-readiness preview + formal
publication preflight + infallible commit`；Reply、Cancel、expire与provider-death必须复用同一
Invocation terminal split，不为每个operation复制一套wake桥。B3b2再把ordinary client的
`InvokeStart -> WaitInvocationTerminal -> TakeResult -> Close`与SYSTEM MM provider的
`WaitEndpointRequest -> EndpointReceive -> ReplyCommit`接入active formal dispatcher。两步都不增加
Native ABI、boot-only operation、第二套IPC authority或长期phase。

B3b1内部再按机制边界拆成B3b1a enqueue/Invocation-terminal与B3b1b Receive。B3b1b把一次
Receive定义为“连续terminal prefix + 至多一个Pending head”的原子事务：本次新终结的Invocation
source按FIFO顺序逐个进入future batch，already-terminal不重发；Endpoint source只以最终队列level发布
一次、sequence只推进一次，禁止沿用旧实现按每次内部pop重复发布同一source。prepare必须在任何queue/
terminal/reply/attachment/copyout effect前覆盖整个事务，故旧`Failed { status, wakes }`半提交返回不得进入
active formal path。当前C3机器策略的MM/block/raw queue均为4、rng为2；首版formal token只接受generation
admission已证明`resource_units <= 4`的Endpoint。全局64-unit arena容量不等于可以不经组合live-set核算就
实例化65-event token；更大queue留给重新核算stack/scratch profile后的machine generation，
不能运行时截断清扫或偷偷降级成多次可观察Receive。

**Progress（2026-08-31，B3b1a enqueue/单Invocation terminal preview）**：Endpoint enqueue现以
`PreparedEndpointEnqueue`绑定exact FIFO head/len/capacity、Endpoint epoch/source与B3a future-readiness；
caller Invocation在任何attachment/FIFO/audit visibility前可把该preview交给外层，失败仍完整abort不可见
reservation。Reply、Cancel、single due-expire与单Invocation provider-death terminal共用
`PreparedInvocationTerminalReadiness`，Reply preterminal与terminal visibility保持分离；Registering、ABA与
重复terminal均在首个effect前拒绝或精确重放。独立验收为kernel host 642 tests与真实RV64 lib cross check。
这只闭合单source机制缝：Receive多terminal prefix与D90/provider drain仍必须各自构造联合batch，不能逐个拼接
本token；active formal dispatcher也尚未接入，故B3b阶段未完成。

**Progress（2026-08-31，B3b1b bounded atomic Receive）**：`PreparedBoundedReceive`已经把一个exact
Endpoint FIFO的连续terminal prefix与至多一个live Pending head收进同一move-only短事务。新赢得的
Invocation terminal sources按FIFO顺序排列，already-terminal entry只作cleanup，exactly one Endpoint source
固定为最终事件；一次联合`PreparedReadinessBatch`之后才机械提交terminal state、Reply/handle、received audit、
FIFO pop与queue-reference release，Endpoint sequence整次只推进一次。token同时绑定current provider table
snapshot、Endpoint provider/epoch/source/head/len/capacity、完整Pending Invocation/audit/revocation/bulk形态，
Registering或任一prepare失败均零修改，commit drift fail-stop；当前机器queue容量大于固定prefix时直接拒绝，
不得运行时截断。独立验收为kernel host 647 tests、真实RV64 lib cross check及单token尺寸门；后续组合核算已经
证明单token门不足，不能把这项历史进度解释成formal Receive可安全接线。
该seam不调用旧`ReceiveResult::Failed`路径，仍未接active formal/uaccess，故只完成B3b1b机制出口。

**Decision（2026-08-31，B3b2 Receive stack profile纠正）**：64-bit布局下
`PreparedBoundedReceive<4,5,32>`在把不可由drainable audit capsule替代的live Invocation provenance固化后为
17368B；它已经内含唯一400B encoded envelope，不能再把另一份临时数组算作“方便实现”。与3728B future
publication proof和128B current-range permit同时存活时，源码组合live-set为21224B，因此formal production的
per-Thread kernel stack统一为32KiB、最宽IPC token ceiling为24KiB并保留8KiB调用余量；legacy runtime可在C7
前暂留16KiB，但不形成可选ABI或后向兼容承诺。32个formal Thread stack与独立idle stack合计使当时kernel
resident image增加540672B（132页），D126独立64KiB bootstrap stack与machine manifest不因此改变。

后续exact release artifact已否定“扩大stack即可且不需要in-place scratch”的推论：production
`preflight_formal_active_mm_receive`为54,144-byte frame，完整路径58,256 bytes，根因是prepare临时、outer
return、revalidate duplicate与commit result重复驻栈。正式修正是同一`FormalRuntimeStorage`内独立、可清理的
`FormalMmReceiveScratch`：IPC token/future proof/commit staging从producer起direct-out/in-place，revalidate
逐项重查原token而不重建；precommit错误先abort并清槽再回复，commit后清槽再回复。它不是authority、journal或
长期phase，且不能复用fail-stop terminal scratch；current-range permit保持真实栈lifetime，不做伪`'static`
存储。代码常量、host token门或单函数`.stack_sizes`只能作为输入，最终仍必须重建ELF/root image，证明所有
source-stack路径不超过24KiB、保留8KiB，并重新核对`16MiB slot - 4KiB header` bundle上限。在该in-place
producer/revalidate/commit与artifact gate完成以前，Receive仍是P0关闭项。

**Progress（2026-08-31，B3b2a core prepared seams）**：direct Start现由
`PreparedInvokeStart`联合持有既有caller-Invocation与Endpoint enqueue token，在任何FIFO/audit/handle/
readiness effect前固定caller table snapshot、SameProcess/Distinct无别名拓扑、distinct peer table snapshot、
Endpoint route/epoch/revocation和canonical request/context；future-wake preflight失败可完整abort invisible create，
commit的实际WakeBatch必须与preview全等。同slot异generation明确返回`StalePermit`。zero-attachment
`PreparedTakeResult`在copyout前只固定exact capability/grant/revocation/table/result与canonical envelope，
abort不消费one-shot result，commit重验全部事实后才推进`result_taken`；attachment-bearing result保持关闭。
`PreparedInvocationClose`只释放观察权，不把grant过期/撤销当成不可关闭，也不形成第二个result消费入口：当前表
最后observer仍有任意未领取terminal result时零effect拒绝。这里的observer计数只在B3b2a封闭策略下成立；
active formal必须继续禁止Invocation attachment/跨表迁移，并由一次`live_tables_mut`把distinct peer table与
`route.provider`的Process ownership绑定，core本身不得从裸HandleTable声称该证明。独立验收为kernel host
653 tests、真实RV64 lib cross check、三个token均小于16KiB且临时target已清理。该出口仍只是core seam；
在Start/Receive/Reply/Wait/TakeResult/Close进入真实`formal_runtime_dispatch_rust`前不得宣称B3b2a完成。

SYSTEM MM binary已经有真实provider loop，B3b的第一处断点在kernel active route；但真实首次
`SystemMemory::Reserve`进入MM后还会先执行`MemoryControl::Observe`，缺少投影时继续执行`Project`，而block/rng
拿到reservation后又立即进入`Device::MapMmio`。这些MemoryControl/Device路径属于B3c，因而B3b2不能把IPC
transport闭环写成真实MM业务成功。B3b2按三个小出口推进：B3b2a以block或rng启动代码使用的canonical
`SystemMemory::Reserve`（operation 1）请求形态，经exact active-generation/formal provider测试投影返回canonical
`Reserved`，闭合zero-request-attachment、zero-result-attachment的Start/Receive/Reply/Wait/TakeResult/Close。
该投影只证明正式dispatcher与同一policy/handle graph上的IPC传输，不得伪造MM registry、root Ready或production
business receipt；它只能存在于exact generation的host/formal fixture，不能在production `memory-manager` binary
增加按构建模式或隐藏operation分流的假业务分支。也不得为了测试让raw-store额外制造一笔无业务用途的reservation。
B3b2b再开放raw-store/entropy已经使用的`AcquireBulkBufferWindow`（SystemMemory operation 4）result-
attachment交付，证明provider的Buffer exact-delegate、caller TakeResult与Invocation/descriptor Close完整收尾。
B3b2c只把MM内部现有的SnapshotControlBuffer、MemoryControl operation 6和Buffer Close接入同一active formal
dispatcher并做连续性回归；op6是op4服务实现的受信中段，不表示endpoint链已经闭合，也不在IPC层复制bulk
语义。由于raw-store实际启动仍依赖block Ready，这一attachment路径可先由exact active-generation host/formal
fixture证明，最终production可达性由B3c之后的B3d QEMU全链证明。

**Decision（2026-08-31，B3b2b exact op4 result custody）**：不放宽 generic `ObjectAccess`，不新增
bulk-result authority、journal、phase或HandleType。Reply outer gate使用短生命 exact projection，仅对白名单
Buffer source放行既有`prepare_reply_attempt -> commit_reply_preterminal -> commit_reply_terminal`事务；
source descriptor只允许全零收窄字段的`DelegateExact`，source留在SYSTEM MM table，child depth固定
`1 -> 0`。校验必须分开绑定三组身份：SYSTEM MM控制面Reply route、raw-store/Entropy owner request/profile、
以及`BulkBufferBinding`中的block/rng数据面route；`BulkBufferBinding.provider`绝不是SYSTEM MM。
TakeResult扩展既有`PreparedTakeResult`，先预览将发布的exact raw handles并完成revision 0/body copy，再提交
attachment delivery与`result_taken`，最后发布final revision；不允许复用先消费后copyout的generic convenience。
B3b2b的Reply revalidate必须检查第一次prepare留下的post-prepare table snapshots与同一组不可见result
reservations；不得像零附件B3b2a那样再次执行完整`prepare_reply_attempt`，否则会重复reserve/retain并形成
第二份无法与原token原子对账的staging。
B3b2b只开放raw-store/Entropy的op4 zero-request-attachment、exact-one-result-attachment transport；MM内部
SnapshotControlBuffer、op6和typed Buffer Close继续由B3b2c闭合，不能用host fixture冒充production业务可达。

**Progress（2026-08-31，B3b2b/B3b2c active-formal机制闭合）**：ordinary raw-store/Entropy caller的
operation 4请求现在沿B3b2a同一Invocation/Endpoint/Reply/Wait/Take/Close authority进入active formal路径；
SYSTEM MM的成功Reply只允许一个exact `DelegateExact` Buffer结果，控制descriptor不得别名source或另一
live MM bulk Buffer，source仍留在MM table，caller只取得收窄child。prepare/revalidate继续绑定同一
active generation、caller/provider blueprint与StartFact、MM控制面route、真实block/rng数据面route、sealed
bulk profile和`BulkBufferBinding`，不会把SYSTEM MM误当成数据面provider。MM内部的
`SnapshotControlBuffer -> MemoryControl operation 6 -> typed Buffer Close`也已进入同一个current-MM
dispatcher；operation 6只接受canonical MemoryControl handle/type并在MM尚未Ready时调用唯一
`ProductionRuntimeAuthority`，禁止转入legacy `proc`或第二个全局runtime。当前完整kernel为699 tests全绿，
stable RV64 `formal-c3` cross check通过。该进度只证明active-formal transport、result custody与MM内部
publication连续性；真实Reserve、driver Device初始化、Ready和QEMU可达仍由B3c/B3d负责。

**Decision（2026-08-31，Entropy SystemSecret bulk唯一例外）**：generic bulk owner继续只接受
`MemorySecurityClass::Ordinary`。唯一例外是机器策略批准的exact C3 Entropy source scratch：owner必须为
Entropy root、只直接依赖canonical rng root，mapping必须是anonymous/private/fully-mapped、exact一页、
RW+NX、`SystemSecret`，profile必须全等匹配canonical SOSENTSR client/queue/deadline/budget并采用
`WriteTransferred`。MemoryControl必须以sealed profile、live owner/provider blueprint及endpoint
interface/revision/opset重建provider mapping；fault publication与terminal还必须重查同一
`BulkBufferBinding`、resident claims和唯一attachment。ReadBorrowed、多页、错误role/root/route/opset或
任意投影漂移均在首个effect前拒绝。该例外不增加HandleType、ABI字段、长期phase或通用secret sharing。

B3b2a还必须先关闭zero-attachment `TakeResult`的copyout事务缝。当前host convenience会在返回
`TakeResultCommit`前提交object-level `result_taken`，不能由formal dispatcher在此之后才尝试uaccess。
正式路径固定为`PreparedTakeResult(exact capability/revocation/result/table snapshot/encoded envelope)` →
current-range permit写invalid revision与body → 不可失败提交result consumption → 发布revision与当前trap reply；
prepare/copy失败必须让结果仍可领取。随后只开放成功TakeResult之后的exact Invocation Close，并以短生命
snapshot证明不存在任何未领取result；即使零attachment，最后观察者也不得借Close代替TakeResult消费，更不得借
泛化meta Close绕过result custody。B3b2a因此只有在ordinary IPC WaitOne、
Start/Receive/Reply、zero-attachment TakeResult copyout和Close全部经过active formal入口后才闭合。
MM Endpoint Wait必须接受服务循环携带的exact observed sequence并交由WaitCore核对，不得把`expected`写死为0；
ordinary Invocation Wait遵守同一规则。真正需要阻塞且当前没有其它Ready Thread时，必须复用既有resumable
kernel-idle/timer边完成`Running -> Waiting -> idle`，不能把`WouldBlock`作为用户可见成功路径返回，也不能在
当前Thread的trap stack上自旋或WFI。

**Progress（2026-08-31，B3b2a通用active wait/idle前置）**：formal publication不再保存全局
`pending-resume`或idle origin；exact `WaitId`只存在于`Thread::Waiting(Some(id))`与`WaitCore`。Active MM/PM
的`WaitOne`保留调用方实际observed sequence；当无其它Ready Thread且`commit_wait`确实进入Waiting时，先前已
固定的current-AS→kernel-idle边提交Running→Waiting、清空current并进入独立resumable idle。timer/source终结
产生的完整`WakeBatch`必须整批预检、整批消费并全部发布Ready，随后才从“既有Ready ∪ 本批wake”按最低合法
slot选择一个Thread恢复Running；idle origin不享有恢复优先权，同deadline其余wake保持Ready。空batch只重新
arm，`next_deadline=None`只把timer置为MAX并继续WFI。pre-ready MM的`expected == 0`专用契约保持隔离。
独立验收为kernel host 656 tests与exact stable RV64 lib cross check；这只关闭B3b2a所需的通用阻塞/恢复前置。

**Progress（2026-08-31，B3b2a ordinary op1 Start与provenance/stack前置）**：block/rng当前Active root
现在可以从自身exact HandleTable取canonical MM client Endpoint，经MM Published route和双方kernel-owned
`SealedCaller`进入既有`prepare_invoke_start`；future wake publication拒绝时完整abort不可见transaction，成功时
caller InvocationHandle、continuation、Endpoint FIFO/audit与完整WakeBatch一次提交。该入口只接受
`ReserveDeviceLayout` operation 1、Start、inline2、NoBulk、零descriptor/attachment，并拒绝payload自报身份、
非MM provider及generation/epoch/package/workspace/interface/opset漂移。`LiveInvocation`另行保留创建时的
`InvocationAuditBinding`，因此terminal audit capsule被收走以后，后续Wait/Take/Close仍能从同一个live对象证明
provider/interface/policy/mode provenance；getter只在crate内可见，不形成新authority。formal的32KiB Thread/idle
stack、24KiB IPC live-set和8KiB余量已成为编译期硬门，当前组合live-set为21224B。host 661 tests与exact stable
RV64 `formal-c3` cross check均通过。该提交点仍只接通caller Start：Receive/Reply/Invocation Wait/TakeResult/Close
尚未全部进入active formal dispatcher，因此当时的B3b2a仍未完成。

**Progress（2026-08-31，B3b2a ordinary Invocation Wait）**：block/rng当前Active root现在可以对同一
canonical MM operation 1 Invocation执行`WaitOne(INVOCATION_TERMINAL)`。入口保留调用者提交的observed
sequence并原样交给WaitCore，不把fresh handle常见的`expected == 0`写成ABI限制；它在WaitSource注册前固定并在
commit机械重验current Process/Thread/SATP/frame/stack、active generation、双方`StartFact`与
`SealedCaller`、caller/provider HandleTable snapshot、exact Invocation capability、MM Endpoint
publication/epoch/route，以及live Invocation的reply/context/audit/request/policy/NoBulk事实。立即terminal或
deadline只返回本次Wait结果，不取消Invocation；真正进入Waiting时则复用既有Ready选择或resumable kernel-idle
边，禁止自旋、返回伪成功或形成全局pending-resume。prepared token为2168B，不进入Receive的24KiB组合门；
ordinary-wait四项host对抗测试与独立exact stable RV64 `formal-c3` cross check通过。该提交点的
Receive/Reply、zero-attachment TakeResult copyout和typed Close仍未全部接入，因此当时的B3b2a仍未闭合。

**Progress（2026-08-31，B3b2a ordinary TakeResult与typed Close）**：block/rng当前Active root现已在
active formal入口取得zero-attachment Invocation结果。TakeResult先从同一live Invocation重新证明current
execution、exact HandleTable snapshot/capability、active generation、canonical MM route及
reply/context/audit/request/policy/NoBulk事实，再以结果的exact encoded length取得单一写permit；同一prepared
buffer按`revision=0 -> body -> commit_take_result -> final revision`发布，所有commit前失败均abort而保留结果，
final revision失败则fail-stop，禁止把已经消费的结果伪装成未领取。Invocation的meta Close也在generic Close前
被typed路径截获，只能调用`prepare/commit_invocation_close`；Pending Close仍不取消调用，terminal且最后一个
observer的未领取结果不得借Close丢弃。聚焦host测试、带64MiB测试线程栈的kernel 669 tests与exact stable
RV64 `formal-c3` cross check均通过。专用uaccess fault-injection harness作为测试强化后置，不为其引入production
分支；该提交点的 Receive/Reply 仍是 B3b2a 剩余的唯一 active-formal transport 缺口，因此当时本阶段尚未闭合。

**Progress（2026-08-31，B3b2a active-formal Receive/Reply 闭合）**：current MM 现在也已进入同一
`formal_runtime_dispatch_rust` 纵切面。`Endpoint::Receive` 只接受 canonical MM endpoint 的 bounded
Receive，请求信封必须由 kernel-owned live Invocation 重新解码并与 active generation、current MM route、
caller `StartFact`/`SealedCaller`、BootRoot blueprint/receipt 对齐；若本次交付存在 envelope copyout，则先以
exact user-range permit 完成 `revision=0 -> body` 预写，再在同一 current HandleTable snapshot 上机械重验并一次
commit FIFO pop、ReplyHandle publish、Received fact 与 future wake batch，最后写入 final revision。`Reply::Commit`
则只接受 zero-result-attachment 的 typed Reply handle，provider status 继续单真源地来自 decoded deadline
ticks，transport status 仍由 IPC terminal 决定并直接作为 trap 返回值；future wake 预检失败、current MM/caller
身份漂移、route/policy 漂移、table snapshot 漂移或 precommit copyout 失败都只会 abort，不会留下半提交状态。
新增 dispatcher route tests 已把 Receive/Reply 的顺序与唯一入口钉死；focused host tests验证了 Receive/Reply
exact shape 与 transport/provider status 解码分离。另一个 kernel-owned canonical op1 fixture 在同一
`IpcAuthority`/policy/handle graph 上真实执行
`Start -> bounded Receive -> Reply(Success/Reserved) -> terminal Wait -> prepared TakeResult -> typed decode -> Close`，
没有生产测试分支、MM registry或业务receipt；带64MiB测试线程栈的kernel 676 tests与独立 exact stable RV64
`sos-kernel --lib --features formal-c3` cross check 均通过。
至此 B3b2a 的 zero-request-attachment、zero-result-attachment op1 transport seam 正式闭合；下一出口转为
B3b2b 的 op4 one-`DelegateExact` result attachment，以及 B3b2c 的 SnapshotControlBuffer、MM op6 与 typed
Buffer Close continuity。

ordinary WaitOne的deadline只终结本次wait，不取消或伪造Invocation terminal。当前formal idle timer只汇总
WaitCore deadline；Invocation自身deadline的production driver仍按`ipc.md`既有债务单独接线，并与同一terminal
readiness/WakeBatch事务闭合。B3b2a的canonical provider立即回复路径不以此伪造完成，也不把deadline driver扩张
混入ordinary Wait切片。

Device layout的Project/Cancel/Observe/Acknowledge、`AcquirePinnedDmaWindow`、MMIO/DMA/interrupt仍全部属于
B3c；其中Observe/Project是现实MM首次Reserve的前置依赖，不是可被B3b2测试投影代签的后续优化。若B3b2只证明
业务拒绝回复，或没有至少一次canonical transport-success + provider-success，以及B3b2b要求的result attachment
delivery/take/close机制闭环，只能记为部分IPC路径可达，不能宣称B3b完成；即使这些机制门全部通过，也只能宣称
active-formal IPC闭环，真实MM Reserve、driver Ready与generation可达性仍分别由B3c/B3d验收。

B3c只开放exact C3 block/rng profile已授权的Device路径：MM预留并绑定的MMIO、pinned DMA
window、`MapMmio`/`BindDma`、device WaitSource与exact readiness-sequence interrupt ack。这些是两个driver
到Ready且raw-store能真实读块的P0；可后置的是多设备发现、通用用户驱动分配、更多queue与完整
workspace数据面，不是这条exact VirtIO路径本身。B3d最后以真实test BootGeneration/QEMU证明
`PM→MM→{block,rng}→{raw,entropy}`可达：PM等raw先选MM，MM endpoint wait再选block，ordinary
Ready唤醒exact PM WaitId，后续provider wait使Ready PM最终获得CPU。B3a–B3c只有host/schema证据不得
宣称exact-six runtime完成；Package Store、catalog/assembler、normal workspace与泛化设备数据面仍属后续里程碑。

**Decision（2026-08-31，B3c按唯一owner拆成五个原子切片）**：B3c不新增Native `UnbindDma`、通用
Device dispatcher、第二套PLIC/Device authority或物理身份ABI。formal路径只能使用
`FORMAL_RUNTIME_STORAGE.runtime`中的唯一`ProductionRuntimeAuthority`；SoS继续持有现有
`DeviceGenerationOwner`，HiveBase继续持有现有`PLATFORM_AUTHORITY`与`BOOT_PRIVATE_HANDOFF_OWNER`，
physical IRQ、PLIC source、HPA和private claim tuple永不进入VU ABI。实施和验收顺序固定如下：

1. **B3c-1，MM layout与pinned DMA route**：只接current MM的canonical MemoryControl op1
   `Project`、op3 `Observe`和op5 `PublishPinnedDmaWindow`。layout走联合ledger/lifecycle/current
   HandleTable/object/MemoryControl的唯一短事务；op5复用既有DMA production composite。证明
   Observe-absent→Project→Observe同一projection，以及错误root/generation/profile/Device/deadline/rights
   零副作用；禁止调用`crate::proc::dispatch_current_memory_control`或legacy runtime global。
2. **B3c-2，driver descriptor与Device初始化**：仅为exact active block/rng开放所需的
   `ProcessSelf::SnapshotControlBuffer`、typed Buffer Close、Device `MapMmio`/`BindDma`，并仅为block开放
   `DescribeBlockNamespace`。唯一production composite必须联合current StartFact、caller HandleTable、
   ObjectAuthority与live DeviceGenerationOwner；descriptor snapshot→Device call→typed close必须连续，
   不泛化给ordinary VU，也不开放VU侧DMA teardown。本项只有在ordinary block/rng还能通过同一个MM
   Endpoint发起exact `AcquirePinnedDmaWindow`、MM以一个`DelegateExact`结果attachment返回op5已发布的
   exact DmaWindow Buffer、caller可据此成功进入`BindDma`后才算闭合；MM op5本身可达不能替代这段
   request/reply transport证据。
3. **B3c-3，ordinary Device WaitOne**：仅接受exact block/rng Device handle；interest mask只能是
   `InterruptPending|Terminal`这两个bit的任意非空子集（包括二者组合），并要求canonical observed
   sequence/deadline。通过现有ObjectAuthority解析唯一Device WaitSource；Invocation wait与Device wait
   各自持有一个短生命prepared token，不合并成新的通用union，也不新增wait状态机。在修改WaitCore前完成
   scheduler/idle/future-publication整批预检，分别证明immediate、blocked、deadline、terminal及错误
   sequence/right/root的零副作用。
4. **B3c-4，HiveBase QEMU PLIC与VSEIP**：只从Frozen D121 inventory导出QEMU PLIC controller、
   decision-hart S context及block/rng source绑定；HS physical SEIP执行claim+mask、记录现有平台claim并注入
   VSEIP，private function 22/23只读取/完成同一个exact tuple且可精确幂等重试。`hideleg`只新增VSEIP，
   physical SEIP保留在HS；设备仍assert、未知status或身份漂移时不得complete/unmask。
5. **B3c-5，VS external trap publication与Device Ack**：formal trap只新增exact supervisor external
   interrupt。VSEIP按level持续到旧claim完成；普通entry先清`sie`，active restore/idle只从唯一Device pending
   fact动态导出VS SEIE，idle再按WaitCore deadline决定STIE，禁止pending且无target/deadline时进入无进展WFI。
   claim→Device readiness→WakeBatch必须先联合预演、再由FormalPublicationState整批预检、最后不可失败提交。
   active cause9不推进`sepc`、不写reply、不阻塞或抢占current。VU `AcknowledgeInterrupt`使用Wait结果中的同一
   sequence，经private function 23完成物理claim后才清readiness；stale ack、future-wake漂移或回复丢失均不
   得造成半提交。

B3c-1至B3c-3完成时只能称“formal Device调用面闭合”；B3c-4与B3c-5完成后才称exact block/rng Device
happy path production-reachable。即使五片全绿，仍必须由B3d的外部key-backed raw slot、signed bundle和真实
QEMU test BootGeneration证明六根启动，不能把host fixture或源码门冒充阶段出口。B3e普通root失败收口继续
后置，不混入happy-path切片。

**Decision（2026-09-01，B3d 独立 formal raw-slot QEMU harness）**：B3d不再增加bundle/profile/raw-image
producer，也不修改旧`run.sh`的VERIFY/NORMAL、loader、FAT或guest-rotation语义。新增的薄harness只消费
外部boot signing key已经生成并回读认证的`formal-c3.raw`，以RustSBI加载`boot-formal-c3`，让live QEMU DTB
经正式`start_formal_with_dtb -> raw_boot -> BootPrivateHandoff -> sos-kernel-formal-c3`调用图进入系统。
QEMU M1保持单hart、256 MiB与modern virtio-mmio；第一个transport必须是承载signed raw slot的virtio-blk
并匹配machine profile的`0x1000_1000/irq1`，第二个必须是virtio-rng并匹配`0x1000_2000/irq2`。禁止使用
`-device loader`把kernel/root bytes旁路塞进固定HPA，也禁止缺设备时临时放宽D121 inventory digest。

harness的正向证据至少分两级：HiveBase在authenticated source、private owner安装完成后、进入formal kernel
以前输出一个稳定stage锚点；SoS在formal bootstrap后输出BootGeneration resident/source-close、PM-first、
MM Ready和后续exact-six DAG实际到达的稳定线性点。串口锚点只是测试观察，不成为boot authority或成功
receipt；timeout、任一failure stage、DTB/profile漂移或未到达声明终点均必须非零退出。B3c尚未使六根全部
可达时，B3d只能按真实最后线性点分段声明，不能用“QEMU进程仍运行”冒充exact-six完成。临时raw、DTB与
target目录必须使用独立有界路径并在验收后清理。

**Progress（2026-08-31，B3c-1 MM layout/pinned-DMA formal route）**：current Active MM现在可从
canonical MemoryControl handle进入op1 Project、op3 Observe及op5 PublishPinnedDmaWindow；三者都要求
`!MmArmed`、exact HandleType、current execution对应的StartFact/HandleTable，并直接使用同一
`ProductionRuntimeAuthority`。op1/op3进入新的crate-private layout composite，且composite在投影任何
runtime field前再次只允许这两个operation；Cancel/Acknowledge既不能从formal arm进入，也不能直接借
composite旁路。op5复用既有DMA composite，op6保持独立且四条路径均禁止legacy `proc`/global runtime。
行为证据覆盖合法runtime owner上的Cancel/Acknowledge零状态变化，以及
`Observe(absent) -> Project -> Observe(same reservation)`；当前完整kernel 702 tests与stable RV64
`formal-c3` cross check通过。这里只闭合MM的layout/DMA调用入口，尚未开放block/rng的Snapshot、Device
Map/Bind/Describe或中断，因此B3c整体仍未完成。

**Progress（2026-08-31，B3c-2a driver control/Describe）**：formal ordinary路径现在只把exact active
block/rng root映射到各自canonical `ProcessSelf`与`Device` handle；raw-store、entropy、PM与MM不能借
相同raw-handle形状进入该切片。MM专名的Snapshot/typed Buffer Close实现已机械改成root-neutral helper，
不保留兼容wrapper；ordinary driver路由按`root rebind -> uaccess preflight -> mutable current table
projection -> dispatch`固定顺序，避免在live `&mut HandleTable`期间经lifecycle回读同一publication parent。
Device侧当前只开放block的`DescribeBlockNamespace`：composite在投影runtime authority前拒绝其它Device
operation，随后再次核对exact root/canonical Device、live `DeviceGenerationOwner`与current table；rng
Describe按`OperationDenied`关闭。MapMmio、BindDma、Unmap、Ack与Device WaitOne仍不可达。root/op gate的
行为测试与既有Device Describe机制测试通过，完整kernel为705 tests；formal verification已完成host/release、
none-elf、ScriptOS RV64、formal roots与kernel artifact阶段，最终raw-image门因本地未提供
`SCRIPTOS_C3_BOOT_SIGNING_KEY`而按预期停止，不能据此宣称签名BootGeneration/QEMU闭环。

**Progress（2026-08-31，B3c-2b Device Map/Bind route，部分完成）**：同一个formal Device composite现已
为exact block开放`MapMmio|BindDma|DescribeBlockNamespace`、为exact rng开放`MapMmio|BindDma`；Unmap、
Ack、unknown operation及raw/entropy/PM/MM均在runtime field投影前拒绝。composite按
`operation preguard -> current driver root rebind -> canonical Device -> trusted clock -> disjoint runtime fields`
进入唯一live `DeviceGenerationOwner::dispatch_mmio`，没有复制MMIO/DMA规则、第二owner或legacy旁路；完整
kernel 705 tests与stable RV64 `formal-c3` cross check通过。对抗性审阅同时确认这还不能称driver BindDma
闭环：block/rng真实启动在Bind前必须调用MM `AcquirePinnedDmaWindow`，但ordinary→MM当前仍只接受
`ReserveDeviceLayout`，MM active reply也仍拒绝PinnedDmaWindow结果。B3c-2剩余P0固定为一个独立transport
小片：开放block/rng的exact第二个MM operation与canonical profile，核对op5发布事实和DmaWindow
receipt，以one-`DelegateExact`结果attachment返回同一Buffer，并补BindDma请求边界的成功、错误
descriptor/rights/direction与replay行为测试；完成前不进入B3c-3的完成判定，也不宣称driver初始化可用。

**Progress（2026-09-01，B3c-2c pinned-DMA transport闭合，B3c-2完成）**：ordinary block/rng现在只能按
各自BootGeneration中封存的canonical DMA profile请求MM `AcquirePinnedDmaWindow`；raw-store/entropy仍只
允许bulk window，PM/MM及错误root/profile不能借同一operation进入。MM reply从active pre-ready root、
MemoryControl profile、Device binding、boot-owned MappingRecord、resident page facts与既有live
`PinnedDmaBufferReceipt`重建同一个DmaWindow，只接受一个requested bounds全零的`DelegateExact` attachment，
因此把exact Buffer授权委托给caller而保留MM source handle；TakeResult继续沿现有IPC delivery事务完成，
没有专用旁路或第二个transfer owner。`BindDma`把非零`binding_key`纳入pin use与Device attachment身份，
exact replay重新核对caller/custody/Device/lease/pin/window/direction/backing后返回原结果，不mint新operation、
不再调用HiveBase。若generation owner仍持有未决`Binding` journal，dispatcher会在任何本地mutation以前从
live pin与同一个`PreparedDma` attachment重建saved mapping operation并与transport tuple全等比较；new pin、
wrong key/window/direction/device/caller、缺失或漂移attachment均保留旧owner，且operation floor与gateway
调用计数不变。独立验收通过kernel host 710/710及stable RV64 `sos-kernel-formal-c3 --features formal-c3`
cross check。B3c-2至此完成；Device WaitOne、physical interrupt、Ack与driver Ready仍分别属于B3c-3至B3c-5，
不能据此宣称完整driver初始化或QEMU外部中断已可用。

**Progress（2026-09-01，B3c-3 ordinary Device WaitOne闭合）**：formal ordinary `WaitControl`现在先按
target `HandleType`把Invocation与Device显式分流，其它类型不能落入任一路径；PM→MM permit与MM专用wait的
既有优先级不变。Device分支只接受exact active block/rng root各自的canonical Device handle，逐次绑定并在
WaitCore mutation前重验current execution、active generation、root materialization receipt、`StartFact`、
`SealedCaller`、HandleTable snapshot、capability/revocation、Device class/driver/lifecycle/workspace/address space
与唯一interrupt WaitSource。interest只能是`InterruptPending|Terminal`的非空子集；pending或组合观察继续要求
`DEVICE_CONTROL`，Terminal-only的`Rights::NONE`按现有typed resolver拒绝。可信时钟先于lifecycle、table、
source和scheduler读取判定epoch与`now >= deadline`，过期请求不分配WaitId或registration；未过期请求仍用同一
trap时间快照进入现有WaitCore，因此old/future expected都返回当时的current sequence/readiness，不制造第二套
wait状态。阻塞分支复用既有active switch或resumable-idle尾，Invocation与Device各自保留短生命prepared token，
只共享瞬时commit结果。独立验收通过kernel host 714/714及stable RV64 `sos-kernel-formal-c3 --features formal-c3`
cross check，临时target已清理。这里只闭合ordinary Device等待调用面；physical claim、VSEIP、future-wake
publication与Ack仍属于B3c-5。

**Progress（2026-09-01，B3c-4a frozen QEMU PLIC binding）**：HiveBase现已从同一个Frozen D121
inventory导出私有`VerifiedPlicBinding`，exact绑定QEMU PLIC compatible/MMIO、enabled CPU-local
interrupt-controller→decision hart→cause 9的唯一S-context ordinal、非零device source、device register
range与`resource_digest`；重复/缺失context、错误hart/cause/controller、priority/enable/threshold/claim或
VirtIO InterruptStatus寄存器越界均fail closed。`prepare_lease`把该解释复制进现有
`InterruptLeaseState`，后续claim/complete只消费route冻结副本，不再按source动态回查inventory，也没有
新增public ABI、owner或dispatcher。stable RV64 formal-boot check已通过；同文件host负测已经加入，但当前
hivebase lib test仍被`boot_block.rs`/`boot_store.rs`的既有无关编译错误挡住，故不能记为已执行。
该切片只闭合物理身份freeze，不包含CommitLease硬件activation、SEIP claim/mask、VSEIP或function 22/23
production可达性，B3c-4仍未完成。

**Progress（2026-09-01，B3c-4b1 PLIC route事务机制）**：带interrupt的lease已经不能再通过普通
`CommitLease`直接进入Live；它必须先用冻结的`VerifiedPlicBinding`完成route activation全量预检，随后在
同一decision-hart gate内按`priority=1 -> threshold=0 -> enable-bit RMW`提交硬件线性点，并立即把同一lease
推进为Live。第二个相同`(controller, S-context, source)` route、旧activation token、device status非零、
pending bit或已enable source都会在首个MMIO write前拒绝；同一acquire operation的Live replay只返回原grant，
不会重复写硬件。physical ingress同样先冻结全部候选并证明全局无旧pending claim、source唯一且next sequence
可表示；PLIC claim为零不产生本地事实，非零claim后的mask与authority落账尾部不可返回普通错误，全authority
同时只允许一个pending physical claim。completion先证明exact Delivered tuple、source仍masked且VirtIO
InterruptStatus为零，再完成PLIC并RMW恢复source；同一tuple只完成一次，still-asserted时保留pending+masked。
generic AbortLease也已拒绝任何Live interrupt route，防止source仍enable时丢失authority。独立RV64
formal-boot check通过；host lib-test仍受仓库既有host/RISC-V test运行条件限制，当前测试代码不是已执行的
production证据。B3c-4b2必须在同一`device.rs`模块实现真实volatile backend，或只给
`PreparedInterruptClaim`提供只读、零分配的crate-private安全投影；unknown source只能由该消费路径进入
fail-stop，不能由backend伪造任意`ClaimedInterruptRoute`。hardware enable到authority Live之间还必须保持
decision-hart不可重入、HS nested external interrupt关闭。真实PLIC MMIO、HS SEIP claim/mask、SIE/HVIP、
formal trap和function 22/23仍未接线，因此B3c-4仍未完成。

**Progress（2026-09-01，B3c-4b2 HS external-interrupt production闭合，B3c-4完成）**：formal raw-slot
artifact现在只经installed `BootPrivateHandoffOwner`、exact workspace/HGATP/decision-hart provenance和同一
Frozen D121 authority进入真实QEMU PLIC路径。带interrupt的`CommitLease`使用volatile backend提交
`priority=1 -> threshold=0 -> source-enable RMW`；physical SEIP在读取claim register以前证明全部live route
共享同一controller/S-context/hart、全局没有旧pending且sequence可表示，非零claim以后不可失败地mask exact
source、关闭HS SEIE、记录同一claim并以bit-level RMW设置VSEIP。claim为0、无live route、旧pending下再次
进入physical SEIP以及unknown/重复source均fail closed，其中旧pending不会二次读取claim。private function
22/23已经通过同一个formal owner接到production backend：fn22把Claimed推进为Delivered且丢回复重读同一tuple；
fn23先验证Delivered tuple、source仍masked、HS SEIE仍关闭且VirtIO InterruptStatus为0，再按`PLIC complete ->
authority pending=None/last_completed -> source reenable/SEIE reopen/VSEIP clear`提交不可失败尾，相同tuple replay不
重复访问硬件。formal HS CSR边界精确写`hideleg=VSTIP|VSEIP`、`sie=STIE|SEIE`、`hcounteren=TM`，physical
SEIP bit9不委派；HVIP只对VSTIP/VSEIP做RMW。独立stable RV64 `hivebase --features formal-boot` cross check与
scoped diff gate通过，临时target已清理；host lib-test仍受仓库既有RISC-V-only `sbi-rt`条件限制。B3c-4至此只
证明HS物理闭环，VS `interrupt|9` trap、Device pending/WaitCore/future-wake联合publication以及Native Ack后的
不可失败本地尾仍属于B3c-5，完成前不得宣称driver可观察external interrupt。

**Progress（2026-09-01，B3c-5 VS external publication/Ack闭合，B3c完成）**：formal normal trap entry
在进入Rust以前先清`sie`，active restore与resumable idle只从唯一Device pending事实动态投影SEIE，idle另加
STIE；pending且没有Ready target/有限deadline时直接fail-stop，不进入无进展WFI。external cause只接受
`interrupt|9 + stval=0`。fn22取得的claim先与Device/WaitSource做只读preflight，再由
`FormalPublicationState`预演完整future-wake batch和idle canonical target；不可失败尾按Device pending、
WaitCore readiness、scheduler wake、owner read-journal closure固定顺序提交。active VU保持原frame、`sepc`和
Running current，不生成Native reply或隐式抢占。Ack只接受exact driver/HandleTable/Device binding与pending
sequence；已发布claim的终结不依赖过期Control grant，fn23物理完成成功后才由move-only local token清Device/
Wait readiness。completion journal关闭以前强制fn22不会访问transport，关闭后才允许N+1；回复丢失、stale
sequence与local replay均有host interleaving证据。绕过scheduler future-wake的旧whole-tail helper只在测试编译，
production只保留`preflight -> formal scheduler tail -> journal closure`。独立验收为kernel host 719/719及
nightly custom-target RV64 release check通过，临时target已清理。至此B3c只证明exact block/rng Device happy-path
调用图production-reachable；外部签名raw slot、live DTB与真实QEMU interrupt仍必须由B3d证明。

**Progress（2026-09-01，B3d stage-only harness checkpoint）**：新增独立
`crates/boot/verify-formal-c3-qemu.sh`，只消费调用方提供的`SCRIPTOS_C3_RAW_IMAGE`，不生成key/raw、不调用旧
`run.sh`或formal build verifier。它以RustSBI和`boot-formal-c3`启动单hart/256 MiB QEMU，显式把raw-slot
virtio-blk绑定到`virtio-mmio-bus.0`、virtio-rng绑定到`virtio-mmio-bus.1`；QEMU 11 live DTB独立对账为
`0x1000_1000/irq1`与`0x1000_2000/irq2`。HiveBase只在authenticated source和private owner安装完成以后、
进入formal kernel以前输出一个不参与authority/receipt/digest的稳定观察锚点。harness对D121/D124 admission、
raw boot、early trap、formal kernel trap rejection、timeout与进程提前退出均非零失败，并只报告
`stage-only/pass`，不把该锚点冒充resident/source-close、PM-first、MM Ready或exact-six完成。shell/fake-QEMU
分支证据与live-DTB设备位置已通过。固定RustSBI已由受锁定的commit/patch/Cargo.lock/toolchain重建并通过预期SHA-256，构建源码与缓存已清理、
只保留验证后的binary；当前仍缺机器测试信任根对应的外部boot signing key及由它生成的signed raw image，
因此尚未产生真实QEMU运行证据，B3d仍未完成。下一步必须先由正式build链生成并回读认证signed raw，再运行
该harness；SoS侧后续线性点只能按真实已可达阶段逐项增加，不能预写六根成功锚点。

在happy-path B3d后另列B3e闭合ordinary SYSTEM root terminal edge：block/rng/raw/entropy的
`BootRootReadyFailed`、`ProcessExitDeclare`与同步fatal不能复用当前“全局wait registration必须为零”的
PM-first terminal preflight。第一条线性边必须在不丢失PM已注册child-permit WaitId的前提下，联合提交
required-root D90/fault-domain freeze、generation Unhealthy/terminal permit readiness、current root冻结，
并把该provider的全部Endpoint一次从`Unpublished|Published`推进到`Closing`、销毁receive WaitSource但保留
death-journal/FIFO reference。它必须先按“退出进程wait freeze → root-index递增的StartPermit Terminal →
Endpoint ObjectRef递增的source destroy”模拟唯一future wait-event batch；同一WaitMany同时命中多个source时只按
该canonical顺序赢得一次结果。Formal publication随后对exact batch、排除退出Process后的successor/idle和
AddressSpace switch做完全部只读预检，mutation以后只允许不可失败提交并断言实际WakeBatch全等。普通调度规则
以退出Thread的原slot作为只读current-relative扫描锚点，排除退出Process后从下一slot起回绕选择首个
合法Ready Thread；没有候选才进入可恢复idle。这里不增加PM优先级、PM专用handoff或第二个scheduler cursor。

这里的`Closing`不是“全部IPC已经回收”。任意provider可持有多个带bulk的Pending Invocation，而它们会竞争
AddressSpace mutation lease；禁止在退出trap中构造一个无界、无法重试的全量清扫事务。第二层仍复用D90既定
有界进度：PM/内核reclaim coordinator令exact Process进入`Reclaiming`后，每个短事务至多终结一份Pending
Invocation，并分别在首个mapping/custody effect前构造包含其terminal source的future batch；全部Pending、
BorrowScope和bulk journal关闭以后，最后一个短事务才drain retained FIFO、推进Endpoint `Dead`并铸造
`IpcReclaimReceipt`。每次progress产生的WakeBatch都必须先预演再交付scheduler，不能等final receipt再合并，
也不能把“Endpoint已Closing”冒充D90 finalize完成。B3e前可验收exact-six成功路径，但不得宣称ordinary root
失败可恢复或C3 production robust。

B3e的state primitive仍按两个绿色切片收口，不把typed child release或bounded Invocation reclaim混进
termination authority。formal dispatcher拆分本身不进入该state primitive，但它是所有formal trap都必须
先经过的P0 artifact前置门，不能被留在B3e之外继续超出Thread stack。切片A先把ordinary root的D130 freeze
改为直接复用`PreparedD90ExitFreeze`，并增加
BootRoot-aware exact start-identity admission；ledger termination拆成不接触WaitCore的state-only token/commit。
Active中的首次失败把未启动StartPermit投影为root-index有序的`WaitEvent::PublishReadiness(Terminal)`；
already-Unhealthy或exact replay不得再次发布，也不得以空事件跳过核对，而要投影为同序的只读
`ObserveTerminalSnapshot`要求。观察只接受当前source已经是exact Terminal sequence/level；任一source仍Live、
level不同或残留active registration都说明ledger与WaitCore撕裂，必须在首个mutation前fail closed，不能借重试
顺手修复。当前generic `ObjectAccess`不能释放
Endpoint/Invocation/Reply child staging，因此ordinary root的prepared D90若含非零child abort closure，必须在
首个mutation前返回`UnsupportedOperation`；完整typed child router另列独立债务。切片B再由`boot_start`组合
D90 freeze、ledger state token、IPC provider-closing token和`preflight_wait_event_batch_after_freeze`，固定提交
顺序为“lifecycle/fault freeze -> Endpoint metadata Closing -> canonical WaitEvent batch -> ledger termination”，
第一步以后不得出现任何可恢复失败。

**Audit correction（2026-09-01，formal runtime stack是B3e前置P0）**：exact RV64 release
`.stack_sizes`证明旧`formal_runtime_dispatch_rust`单frame为157,360 bytes，远超formal每Thread与idle
stack的32KiB；旧ordinary terminal还分别有19,792-byte preflight frame、12,720-byte publication tail、
15,936-byte lifecycle D90 commit与8,928-byte future-wake commit。host test通过不能覆盖该artifact失败。
因此先把共同dispatcher收为只做route/cause/decode的小入口，并按terminal、MM/ordinary/PM capability、
Yield、Wait与Ready继续拆成`#[inline(never)] -> !` handler；每条release可达路径都必须有独立frame和exact
call-target证据，不能把单函数`.stack_sizes`冒充整条call depth。

**Progress（2026-09-01，dispatcher S1 checkpoint）**：共同入口已拆到1,296-byte release frame，host
kernel 794/794；MM basic、PM、Yield与route selector也已经分离。该checkpoint仍不是stack-safe出口：exact
artifact同时测得MM Receive production preflight路径58,256 bytes、ordinary capability handler 29,376 bytes、
MM Reply handler 24,272 bytes、Wait 13,808 bytes与BootRootReady 12,336 bytes。前两项确定越过32KiB，
MM Reply与后两项还缺真实call-depth/8KiB reserve证明。因此下一步先按OperationId继续拆ordinary/MM
Reply/Wait/Ready，并为MM Receive提供可回滚、非terminal的operation-local in-place scratch；不能复用下述
fail-stop terminal scratch，也不能提高stack ceiling掩盖aggregate复制。

**Progress（2026-09-01，S1b active MM Receive scratch）**：active MM Receive现已改为独立的
non-authority same-trap scratch，formal path不再复制第二份`PreparedBoundedReceive`，而是对原始token做
原位重验证，并把prepared receive、future wake与compact outcome直接写入kernel-private scratch后再提交；
所有可恢复出口都在reply前清空scratch。host `cargo test -p sos-kernel --lib` 已达795/795。exact RV64 release
`.stack_sizes` 当前测得 `formal_runtime_dispatch_rust` 1,296 bytes、`formal_mm_receive_path` 416 bytes、
`preflight_formal_active_mm_receive_into` 1,232 bytes、`prepare_bounded_receive_into` 7,776 bytes、
`preflight_publish_readiness_batch_into` 1,296 bytes；保守直达preflight路径合计12,016 bytes，已回到32KiB
thread stack与24KiB token ceiling/8KiB reserve可接受区间。该收口仅覆盖MM Receive这一路；ordinary
capability、MM Reply、Wait、Ready与B3d签名raw image仍各自保持未完成状态。

**Progress（2026-09-01，S1c ordinary capability classifier）**：ordinary capability现已按
`(OperationId, HandleType)`拆成八个独立`#[inline(never)] -> !` leaf；classifier release frame由29,376
bytes降至96 bytes。这里的HandleType不是栈优化附带条件，而是接口域安全边界：Clock Now、Process Snapshot
与MM Reserve均复用`OperationId(1)`，MM Start必须只接Endpoint、Clock Now只接Clock、Process操作只接
Process，禁止仅凭operation值把不同接口的调用误路由。exact RV64 release当前测得MM Start leaf 21,120
bytes、其直接preflight callee 5,136 bytes，保守live path为26,256 bytes，仍超过24KiB token ceiling并侵占
8KiB reserve；因此classifier与接口域分派已闭合，但ordinary MM Start仍是独立P0，下一步只对该leaf采用
route-local direct-out/in-place scratch。TakeResult 5,744 bytes、Invocation Close 4,864 bytes、Snapshot
512 bytes、Buffer Close 368 bytes、Clock/Describe/Device各96 bytes已经脱离union frame；仍须保留最终
call-depth门，不能仅凭单frame把这些leaf写成整个S1完成。

**Progress（2026-09-01，S1d ordinary MM Start scratch）**：ordinary MM Start现已使用独立
`FormalMmStartScratch`，Start token、future-wake proof与既有`InvokeStartResult`均从producer起direct-out并
原位abort/commit；production旧by-value formal入口已删除。首个IPC mutation以前重新绑定current execution、
硬件trap事实、exact caller/provider HandleTable snapshot与拓扑，并由IPC core重查Endpoint route/revocation、
canonical request/context、reply binding及audit reservation；任一失败先abort unpublished Invocation并清槽。
成功顺序固定为“IPC Start commit -> 当前trap frame reply -> future-wake publication -> postcheck -> scratch
Empty -> restore”。host kernel现为799/799。exact RV64 release测得Start leaf 304 bytes、production preflight
1,792 bytes、core prepare 6,624 bytes、caller prepare 4,080 bytes，已知最宽direct preflight链为12,800 bytes；
commit侧leaf 304 bytes、production wrapper 496 bytes、core commit 4,048 bytes、Endpoint readiness/FIFO commit
5,344 bytes，已知链为10,192 bytes，均低于24KiB ceiling并保留至少8KiB余量。formal ABI/ELF/debt门已通过，
全脚本仍只在外部缺失`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止；完整自动call-depth gate仍与其余S1
leaf一并保留，不能由本切片的手工已知链代签整个formal runtime。

**Progress（2026-09-01，S1e active MM Reply scratch）**：active MM Reply现已使用第四块独立的
`FormalMmReplyScratch`，既有prepared Reply token、可选future-wake proof与`ReplyCommit`从producer起
direct-out，并在同一trap内原位abort/commit；通用by-value入口只保留为薄wrapper。首个mutation以前重新绑定
current execution、硬件trap事实、provider/caller HandleTable snapshot、Reply capability/revocation、Endpoint、
Invocation readiness及MM delegated-result proof；任一可恢复失败都先撤销未发布result staging再清槽。成功顺序
固定为“result/request preterminal commit -> terminal与one-shot Reply消费 -> 当前MM trap frame -> future wakes ->
postcheck -> scratch Empty -> restore”。host kernel现为801/801。exact RV64 release测得Reply leaf 256 bytes、
production preflight 4,048 bytes、core prepare最大10,400 bytes、Invocation terminal-readiness preflight 2,640 bytes、
Wait readiness preflight 3,376 bytes，最宽已知preflight链为20,720 bytes；commit侧production wrapper 192 bytes、
core terminal commit 6,192 bytes、Invocation joint commit 3,008 bytes、terminal-state tail 3,424 bytes，连同leaf的
已知链为13,072 bytes。两者均低于24KiB token ceiling，并分别保留12,048 bytes与19,696 bytes的32KiB
Thread stack余量。formal ABI/ELF/debt门已通过，全脚本仍只在缺失外部
`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止；这些手工已知链不替代其余S1 leaf的最终自动call-depth gate。

**Decision（2026-09-01，S1f Wait先拆语义叶、再闭合原token）**：当前约950行的formal Wait handler把
zero-spec sleep、PM对MM permit的pre-Ready特例、ordinary Invocation/Device、MM pre-Ready/active Endpoint、
PM post-MM child permit与PM pre-Ready block permit的prepared/commit aggregate压在同一frame。S1f-A只按
`(FormalCurrentRoute, WaitOperation, HandleType/exact boot handle)`拆成八个独立`#[inline(never)] -> !` leaf，
删除无意义的ABI request重包装；`OrdinaryTerminalOnly`和`MmStartFailedPm`不得先进入active scheduler preflight。
这一切片不增加Wait scratch，因为WaitCore与Thread publication已经是WaitId、registration、result和saved frame的
唯一跨trap owner。拆分后必须分别测量preflight失败/Immediate、Waiting后切到Ready Thread、Waiting后进入
resumable idle三类exact RV64调用链；任一路径仍越过24KiB时，才允许给该单一路径增加仅
`Empty -> Writing -> Empty`的same-trap scratch，且必须在`commit_wait -> Waiting`以前清空。

**Progress（2026-09-01，S1f-A Wait语义叶checkpoint）**：formal Wait入口已收为96-byte的纯
route/operation/handle classifier，八个`#[inline(never)] -> !`叶分别承载zero-spec sleep、PM等待MM
permit、ordinary Invocation、ordinary Device、MM pre-Ready、MM active、PM active child与PM bootstrap
block事务；terminal-only route在任何scheduler/WaitCore preflight以前fail-stop，ABI request的无意义二次包装
已经删除。exact RV64 release测得各叶frame为2,432、128、5,856、4,112、944、2,432、2,432与
1,344 bytes；以汇编stack-domain boundary为终点的保守直接调用链最大值依次为18,688、16,384、
24,352、23,344、17,200、18,688、18,816与18,864 bytes。ordinary Invocation只比24KiB ceiling少
224 bytes，当前不为此预造scratch；S1f-B的direct-output/in-place原token闭合必须同时降低或至少由自动
call-depth门锁住该链，禁止把这224-byte偶然余量视为长期预算。

这一测量同时纠正了一个独立stack domain：`commit_wait -> Waiting`后源Thread经
`formal_resumable_idle_entry`放弃原栈，未来timer/device trap运行在kernel idle stack，因而不能把两段frame
简单相加；但该idle恢复域本身的已知链仍约46,240 bytes（`formal_resumable_idle_arm_rust` 1,216 +
`formal_resume_wait` 9,648 + `preflight_formal_resumable_wait_resume` 1,136 +
`validate_published_health_consistency` 21,744及其约12KiB嵌套一致性/digest尾段），真实越过32KiB idle
stack。S1f不得在此红门下宣称完成：下一独立切片必须按health/revalidation阶段拆叶或direct-output，不能提高
stack、复用same-trap Wait scratch或删减身份校验。host测试在显式16MiB host test-thread stack下801/801；
formal host/cross/ELF/debt门通过，完整脚本仍只在缺失外部`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。

**Progress（2026-09-01，S1f-A2-1 published-health借用/分叶）**：`BootGenerationBlueprint::root`
已经改为借用，`validate_published_health_consistency`从21,744-byte的按值聚合收为64-byte coordinator，
按header/source/mask、canonical root scan、PM retained handoff、MM retained、MM exact handoff/MemoryControl
digest与first-cause拆成顺序`#[inline(never)]`只读叶；Active、Unhealthy、PM StartFailed特殊形状及全部
拒绝条件保持不变。RV64中root scan为2,368 bytes、MM exact为864 bytes、MM handoff/digest叶为1,600
bytes，既有idle arm与resume链随之降到23,904与22,688 bytes。这关闭了32KiB idle stack硬溢出，但还不是
S1f-A2出口：当前完整published-health仍由target resume preflight在`WaitCore::expire_due`之后调用；下一步必须
在每次idle arm/trap、首个WaitCore或Device effect以前完成全局health校验，再以同一次interrupt-disabled
activation观察到的generation做selected target局部root/lifecycle/AS重绑定。观察值不是authority，不能跨WFI
缓存；Active与Unhealthy都必须保留，不能通过删掉Unhealthy cleanup恢复路径来降栈。

**Progress（2026-09-01，S1f-A2-2 resumable-idle健康线性化）**：每次resumable-idle arm与timer/
external trap现在都在`formal_boot_now`、`WaitCore::expire_due`、Device publication preflight/commit和任何
scheduler/AS mutation以前完成一次完整published-health校验；同一interrupt-disabled、single-owner activation
只携带观察到的`BootGenerationId`标量，spurious timer、external WouldBlock或重新进入WFI都会丢弃该观察值并在
下一次entry重新校验。wakeup选定target以后只重验generation/policy/phase与exact root/lifecycle/AS身份，不再把
全局拓扑扫描嵌套进prepared wake域；局部重绑定覆盖Process/Thread/AddressSpace、execution context/issuer、
launch operation、final layout seal、lifecycle epoch、ABI revision、start-commit sequence及尚未终结事实，
`initial_grant_digest`仍只是审计事实，不伪装成可与resident receipt比较的authority。Active、Unhealthy以及
canonical pre-Ready started root均保留，观察标量不得缓存、序列化或跨WFI使用。

exact RV64 release测得health coordinator/header/root/PM/MM-exact/MM-handoff叶分别为64/96/2,368/1,392/
864/1,600 bytes；`formal_resumable_idle_arm_rust`、`formal_resume_wait`和timer trap外层frame分别为1,232、
9,664和832 bytes。去掉恢复域中的重复全局扫描后，arm→expiry resume最大已知直接链为10,896 bytes，timer
trap→resume为10,496 bytes；external事务叶为14,384 + 10,144 = 24,528 bytes，仍低于24KiB prepared-token
ceiling 48 bytes，连同832-byte trap外层的物理链为25,360 bytes，低于32KiB idle stack并保留7,408 bytes。
external WouldBlock经`formal_resumable_idle_entry`重新设置`sp`，属于新的stack domain，禁止把旧frame与新arm
相加。host kernel为811/811；formal host/cross/ELF/debt门通过，全脚本仍只在缺失外部
`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。S1f-A2由此闭合，但48-byte事务叶余量必须由后续自动
call-depth门锁住，任何新prepared aggregate都不得进入该leaf。

S1f-B随后闭合与栈优化无关的安全边界：现有PM/MM prepared wait必须保存并在首个WaitCore mutation以前重验
原current Process/Thread/frame/stack/satp、硬件trap、HandleTable snapshot、resolved capability/object/revocation、
exact WaitSource及active generation/root provenance。production preflight采用direct-output、commit采用in-place，
通用by-value入口最多保留为薄wrapper；`prepare_wait_control`以后不得再出现普通错误。Immediate只消费exact result
并写当前frame；Waiting以后只允许“frame block -> Running→Waiting(exact WaitId) -> AddressSpace/hardware ->
selected target Running或resumable idle”的不可失败机械尾段。S1f-A的frame下降不能代签S1f-B，也不能用当前
single-vHart下漂移难以发生为由删除这道最终授权重验。

**Decision（2026-09-01，S1g BootRootReady按事务域拆叶）**：Ready classifier只允许exact Live
`Ordinary`、`Pm`、`MmArmed`和`MmActive`，分别尾调ordinary Ready、PM Ready、MM首次Ready与committed-MM
lost-success replay四个`#[inline(never)] -> !` leaf；`OrdinaryTerminalOnly`与`MmStartFailedPm`只能走既定terminal
operation，不能进入Ready。先删除handler中的ABI request重包装并取得四条真实RV64 call-depth；不得因旧总leaf
12,336-byte单frame或多个by-value aggregate尚未测量，就预先新造Ready scratch。若ordinary/PM链仍超限，它们可
共享一块仅`Empty -> Writing -> Empty`的same-trap `FormalBootRootReadyScratch`，只原位持有既有
`PreparedBootRootReadyWait`与future-wake proof；MM首次Ready属于import/handoff/MemoryControl/PM恢复的另一事务域，
不得复用该scratch，先消除深层未使用root aggregate再决定是否需要独立槽。

MM首次Ready还保留一项独立正确性债务：权威契约允许window close后的exact-idempotent scrub/revoke暂时失败并由
同一MM重试，当前formal leaf却把`dispatch_formal_mm_boot_root_ready`全部错误升级为fail-stop。S1g栈切片不得顺手
扩大范围；后续typed failure-classification只允许pre-import暂时失败或`WindowClosedAwaitingScrub`返回确定错误并
保持StartedNotReady，Candidate/identity/invariant漂移仍fail-stop，进入gateway import/materializer retire/handoff/
Ready最终不可逆尾段后则不再存在普通错误。

**Progress（2026-09-01，S1g-A Ready事务叶checkpoint）**：Ready入口已经成为零frame的exhaustive
tail classifier，ordinary、PM、MM first与MM replay四叶frame分别为12,368、496、1,392与496 bytes；
terminal-only两类route继续fail-stop，原preflight/commit/reply/wake/AddressSpace顺序及MM错误语义未改，
没有预造scratch。exact RV64保守直接调用链分别为34,784、35,056、81,968与28,224 bytes，因此该
checkpoint只证明事务域隔离，不能声称Ready stack-safe。ordinary/PM/replay首先应消除ledger blueprint/
receipt按值复制并采用direct-output/in-place，再测量是否仍需ordinary/PM专用scratch；MM first不得复用该槽，
其主要红链是`commit_boot_memory_handoff_and_mm_ready` 39,248-byte frame继续嵌套
`commit_retire_after_mm_import` 39,728-byte frame，必须在保持“import/handoff/MemoryControl/ledger Ready后
无普通错误”的前提下拆成原位不可失败commit叶。禁止提高32KiB stack、把两个materializer aggregate搬进
Ready scratch或用classifier零frame掩盖真实调用深度。

**Progress（2026-09-01，S1g-B1 Ready ledger借用）**：Ready热路径中
`active_runtime_root_is_mm`、`ready_receipt_from_lifecycle`、`preflight_root_ready_from_lifecycle_with_wait`、
`preflight_mm_handoff_ready`、`root_is_pm_or_mm`与`preflight_root`现在都直接借用ledger内唯一blueprint/
resident receipt；只在既有返回ABI确实需要时复制一个最终root plan/receipt，没有新增scratch、token、authority
或状态。RV64 release中Ready receipt由7,424降到1,008 bytes，root preflight由6,480降到48 bytes，ordinary
Ready ledger preflight由6,480降到4,400 bytes，MM handoff preflight为3,152 bytes；所有identity、digest、
termination、dependency与replay检查保持不变。

重新按实际直接call target核算后，ordinary最宽preflight链为12,368 + 4,128 + 4,400 + 1,008 + 48 =
21,952 bytes，commit链为12,368 + 4,432 + 128 = 16,928 bytes；PM链约15,856 bytes，committed-MM replay
约15,392 bytes，三者均已低于24KiB ceiling，因此正式裁决为**不创建**ordinary/PM Ready scratch。
MM first仍为81,968 bytes，原因仍是39,248-byte materializer commit嵌套39,728-byte retire，不得把本次
借用优化误写成MM Ready闭合。host kernel为811/811；formal host/cross/ELF/debt门通过，全脚本仍只在缺失
外部`SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der`处停止。下一步继续完成ordinary/PM direct-output/in-place与
committed-MM窄replay composite；它们用于消除剩余by-value事务边界和重复observation，不是创建scratch的理由。

**Progress（2026-09-01，S1g-B2 ordinary/PM Ready原位提交）**：ordinary Ready的ledger preflight现在把
`PreparedReadinessBatch`直接写入调用者最终`PreparedBootRootReadyWait`槽位，ledger与WaitCore commit均消费
同一原位proof；保留的by-value API只是一层`MaybeUninit`适配，不再成为formal热路径。formal ordinary leaf以
两个局部最终槽分别持有Ready proof与future-wake proof，并在任何ledger/WaitCore mutation以前比较预测wake；
之后唯一机械顺序仍是ledger/WaitCore commit -> trap reply -> future wake publication -> restore。PM继续先重验
exact current PM execution与sealed initial HandleTable snapshot，再使用同一ledger原位primitive；非空wake同样
在首个mutation以前拒绝，没有绕回generic MM dispatcher，也没有新增scratch、authority、phase或兼容路径。

RV64 release中ordinary leaf由12,368降至7,760 bytes，ordinary production preflight为672 bytes，ledger
preflight由4,400降至1,216 bytes，WaitCore direct-output preflight为1,296 bytes，ledger/WaitCore原位commit
分别为144/128 bytes；按真实直接调用目标计算的ordinary最宽保守链为10,944 bytes。PM leaf为496 bytes，PM
composite为4,768 bytes，其最宽保守链为7,776 bytes，二者均不需要Ready scratch。host kernel 811/811，
formal host/cross/ELF/debt门全部通过；全脚本仍只在缺失外部签名密钥处停止。下一独立切片是committed-MM
lost-success窄observation composite；MM首次Ready的81,968-byte commit/retire红链与Wait最终授权重验均不得
混入本切片结论。

**Progress（2026-09-01，S1g-B3 committed-MM Ready窄重放）**：`MmActive` formal leaf现在只从
authority-owned publication取得当前table，再进入一个只读composite。composite重新从lifecycle派生完整
current Process/Thread/AddressSpace SATP/frame/kernel-stack与`StartFact`，要求Active generation仍是exact
PM+MM started/ready健康形状，随后校验当前MM table只有canonical ProcessSelf、BootMemoryHandoff、
MemoryControl、Clock与SystemMemory Endpoint五个live attachment、固定selector/type/exact rights且没有
unpublished staging，最后只调用一次committed handoff + Active MemoryControl + ledger联合observation。它不再
先用handoff内digest观察、再经generic Ready dispatcher用调用digest重复观察，也完全不借用WaitCore、resident、
gateway、scrub或retired materializer；成功只返回既有health，formal reply不构造第二个`WakeBatch`。

错误域同时收口为：零digest是`InvalidDescriptor`；generation/handoff/MemoryControl阶段不成立是`WrongState`；
canonical selector、handle类型、rights、重复/额外attachment或unpublished staging是`OperationDenied`；execution、
StartFact、authority fact或digest漂移是`StalePermit`。committed-MM不得比较完整initial HandleTable snapshot：首次
Ready以前合法关闭临时control Buffer会推进vacant-slot generation，重放只能重验仍存活的canonical五对象。
RV64 replay leaf由496降至112 bytes，窄composite由624降至480 bytes，committed current validator为1,632 bytes，
最宽保守直接链由约15,392降至3,184 bytes。host kernel 811/811，formal host/cross/ELF/debt门绿色；全脚本仍只
在缺失外部签名密钥处停止。MM first的81,968-byte红链保持原样，下一步必须单独拆解其不可失败
materializer-retire/Ready commit tail，不能把重放快路径当作首次Ready的实现或恢复旁路。

**Decision（2026-09-01，S1g-C MM首次Ready原位关闭与错误域）**：保留
`MM_BOOT_IMPORT_MAX_RESIDENT_PAGES=1024`及其closed-world codec/machine profile；当前少页fixture不是缩容
依据，禁止用256/512上限掩盖按值聚合。`PreparedBootImportWindowCommit`收缩为小型close元数据，每页
`PreparedPageUnmap`直接写入materializer已有`prepared_page_unmaps`，resident retire proof直接写入
import-window authority已有`retirements`；失败只按exact initialized prefix撤销/清空。whole-window preflight
仍必须全部完成后才提交首个PTE clear，不能改成逐页preflight/commit。`Closing`本身就是window permanently
closed/awaiting scrub，不新增`WindowClosedAwaitingScrub` phase、scratch、journal或authority。

retire不得再以`BootImportWindowAuthority::new()`构造完整临时值，改为只在`Closed`且既有token前缀已消费时
字段级原位reset。Closed后的gateway import -> materializer retire -> handoff commit -> MemoryControl activate ->
ledger/WaitCore Ready收进private `#[inline(never)]`无`Result`叶；所有可失败preflight与PM wake/publication证明
必须在调用前完成。错误分类按产生stage形成typed outcome，不按宽泛`KernelStatus`事后猜测：首个PTE mutation
前仅明确零effect的gateway prepare暂时失败可回复重试；`Closing`后仅exact scrub/recycle未完成可回复重试并
保留同一Candidate、prepared import和已关闭window；identity/digest/authority/phase漂移一律fail-stop。formal
trap对retry只回复并恢复同一MM，成功才进入MM reply、PM wake和AddressSpace switch尾段。

实施拆为两个可独立验收的切片：S1g-C1只做close proof direct-output、prefix abort、import-window原位reset和
RV64 stack重新测量；S1g-C2再做无`Result`最终commit leaf与typed retry reply。C1不得顺手改变错误语义，C2不得
重新扩大codec/profile、引入新恢复实体或混入Wait最终授权重验、D130、Package Store、PM teardown。两片均需
host kernel、formal host/cross/ELF/debt与exact RV64 call-depth绿色；外部C3 signing key缺失继续作为环境门单列。

**Progress（2026-09-01，S1g-C1 MM import-window原位关闭）**：
`PreparedBootImportWindowCommit`已经只保留close lifecycle gate、retry phase和page count；整窗page-unmap proof
直接写入materializer既有`prepared_page_unmaps`，resident retire proof直接写入import-window authority既有
`retirements`。任一中途失败或显式abort都只逆序消费exact initialized prefix并把两组槽恢复为未初始化；成功
则在全部preflight完成后一次进入`ClosePrepared`。`commit_close`原位消费unmap，但detach只借用复制retire
proof，后者继续由`Closing`持有并只在exact page recycle时唯一消费，避免“detach先读空、recycle再读”的
未初始化槽。`Closed`以后authority以字段级reset清空seed/digest/projection/armed/counts、page facts和全部
token arrays，不再构造一个profile-sized `new()`临时值。

RV64 formal release实测materializer commit由39,248降到15,200 bytes，retire由39,728降到224 bytes，close为
368 bytes，formal MM-first leaf仍为1,392 bytes。按当前真实嵌套保守相加，最宽链约24,224 bytes，低于24KiB
ceiling但只剩352 bytes，因此C1只是原位所有权和栈红链checkpoint，不能代签C2或允许继续向该链添加普通
preflight。host kernel在既有测试线程16MiB stack配置下811/811；默认host test stack在HEAD基线同一失败物化
回滚用例也会溢出，已做基线对照，不归因于本切片。formal custom-target kernel/ELF与architecture-debt门通过；
受磁盘压力未重复执行会构建全部roots的完整formal脚本。下一步仍按C2裁决拆出无`Result`最终commit leaf并
把retry/fail-stop在产生stage类型化；同时要把MM-first exact route-depth纳入正式artifact门，不能依赖人工加法。

**Progress（2026-09-01，S1g-C2 typed MM Ready原子闭合）**：
production resident transport现在显式区分`Uncertain`与`Fatal`；只有exact scrub exchange的前者可以形成
`ResidentScrub/WouldBlock` retry，且`PendingUncertain`以同一operation id重发。gateway prepare在零staging
条件下只形成`ImportPrepare/ResourceExhausted` retry。authenticated reject、provider death、malformed wire、
identity/correlation/phase漂移均不可由formal按status猜成retry；fatal transport进入sticky quarantine。
formal first-MM路径删除了committed validator fallback，retry只回复并恢复同一MM，不取PM wait result、不发布
PM、不切换AddressSpace；成功后才读取caller-owned commit output并继续唯一PM wake/switch。committed-MM仍只走
零唤醒observer。

MM Ready的ledger/Wait proof已经改为ordinary Ready同形的direct-output
`PreparedReadinessBatch`，最终ledger leaf只原位调用`commit_publish_readiness_batch_in_place`，普通
`publish_readiness`/`publish_terminal_readiness`不再位于该call graph。为同时保持gateway staging前零effect
拒绝和24KiB栈门，复合事务采用四个`#[inline(never)]` sibling：transfer admission；一次构造后丢弃的
staging前ledger/Wait admission；可恢复close/scrub progress；`Closed`后重新构造并唯一消费exact proof的
finalization。第一份proof不跨retry、不进入authority或journal；第二份proof紧接gateway import -> materializer
retire -> handoff commit -> MemoryControl activate -> ledger/Wait Ready无`Result`尾段。这个顺序已经由错误
ready-contract保持gateway `prepare_calls=0`的host断言锁定。

最终RV64 release `.stack_sizes`显示公共formal/dispatch/production/orchestrator前缀为7,056 bytes；transfer
admission链为17,680 bytes，staging前ledger/Wait admission为16,272 bytes，Closed后final preflight为17,184
bytes，最终commit为13,936 bytes；close/scrub的gateway直达链也低于这些硬门。全部低于24KiB token ceiling并
为32KiB Thread stack保留至少8KiB。host kernel为814/814，formal custom-target kernel/ELF、fmt、diff和
architecture-debt门通过；完整root/signing脚本仍受外部key与磁盘预算约束，不由该checkpoint代签。S1g-C2至此
闭合，但它不代表post-MM exact-six、外部key-backed QEMU或NORMAL用户闭环已经完成。

**Progress（2026-09-01，S1f-B PM/MM Wait最终授权重验）**：PM/MM/sleep 的 prepared wait 现在保存
current Process/Thread/frame/stack/satp、generation、StartFact、sealed caller、HandleTable snapshot，
以及 resolved capability/object/revocation 与 exact WaitSource（zero-spec sleep 为全空）。production
preflight 改为 direct-output，commit 改为 in-place；通用 by-value 入口只保留为薄 wrapper。commit 在
首个 WaitCore mutation 以前重验上述身份，随后 `prepare_wait_control`/`commit_wait` 的普通错误改为
fail-stop。Immediate 只消费 exact result；Waiting 仍走既有
`frame block -> Running→Waiting(exact WaitId) -> AddressSpace/hardware -> selected target 或 resumable idle`
不可失败尾段。formal 叶子在 commit 前核对硬件 trap CSR，preflight 成功但未提交的 token 由
`abort_prepared_wait` 释放。不新增 Wait scratch。ordinary Invocation/Device wait 的既有身份快照保持不变。
host kernel 在 16MiB test-thread stack 下 816/816；formal ScriptOS RV64 custom-target kernel check、fmt、diff
与 architecture-debt 门通过。该切片不代签自动 call-depth 门、B3d 外部签名 raw/QEMU 或 B3e ordinary terminal。

**Progress（2026-09-01，S1 自动 call-depth artifact 门）**：`verify-formal-abi.sh` 现在对 S1 叶子做
保守直接调用链测量：`depth(f) = .stack_sizes(f) + max(depth(g))`，jal/jalr 注解为边，
`.Lpcrel_*` 不改当前函数，`formal_resumable_idle_entry` / `formal_terminal_entry` /
`formal_kernel_idle_entry` / `formal_restore_leaf` / `*_end` 为栈域终点。限值就是 ELF 里的
24KiB token ceiling。诚实 walker 下仍低于该限的 gated 叶子：Wait 八叶、TakeResult/Close/Receive、
Ready 四叶、Yield、ordinary terminal 两栈域、MM Reply、ordinary capability、MM Start。
未纳入本门的剩余栈债：PM StartCommit conservative 全 DFS 仍约 29,184 bytes
（abort 上 `commit_terminal_failure` admission 与 validate/canonicalize 附件数组），
不得用叶子白名单冒充已闭合。B3d 外部签名 raw/QEMU 与 B3e 失败恢复仍未完成。

**Progress（2026-09-01，S1 MM Reply 24KiB call-depth）**：`formal_handle_mm_capability_reply`
已纳入 `verify-formal-abi.sh` ROOT 列表。live prepare 把 descriptor/attachment reservation 与
unpublished abort 拆成 `#[inline(never)]` sibling（`prepare_reply_stage_result_attachments` /
`abort_reply_unpublished_result_attachments` / `prepare_reply_terminal_into`），terminal commit
把 zero-ref `destroy_source` 从 Invocation state tail 提到 `destroy_zero_ref_expect_empty`
sibling，不再叠在 10,400-byte prepare 或 joint-readiness frame 上。未新增 scratch，未提高
24KiB LIMIT。conservative DFS 由 29,728 降到 21,680 bytes；最热子链仍是 stage attachments →
`prepare_handle_reservations` → `IpcObjectRouter::release` → `WaitCore::destroy_source`。

**Progress（2026-09-01，PM StartCommit / unpublished-detach 栈切片）**：PM capability 的
StartCommit 已从 Clock/Close 分类器拆出独立 `#[inline(never)] -> !` 叶
`formal_handle_pm_post_mm_start_commit`（MM StartCommit 仍走既有 dispatch，不当作求和
root）。unpublished detach 的 `[Option<ResidentPageId>; RESIDENT_PAGES]` 双向日志改为
1024-bit slot bitmap + reverse `previous_page`，identity 检查（process generation、
lifecycle epoch、permit、layout seal）保持原样；reclaim attachment 改为 in-place
canonical visit，不再按值复制整份 `ResidentDetachFact`。post-MM 入口拆成 abort-plan
sibling 与 live finish sibling，失败才在 coordinator 上提交 unpublished detach。

exact RV64 release 测量（walker `depth = .stack_sizes + max(jal)`，与 artifact 门同规则）：
before 整条 dispatch 扇出为 71,312 bytes
（`formal_handle_pm_capability` 736 + `dispatch_formal_start_commit` 800 +
`start_production_post_mm_root` 32,016 + `preflight_boot_unpublished_detach` 30,944 +
`for_each_reclaim_target_attachment` 5,520）。after 专用 post-MM 叶 frame 128 bytes；
unpublished identity/bitmap 前向扫描约 2–4KiB，`commit_boot_unpublished_detach` 由
14,960 降到 4,448，单页 commit 为 10,976-byte sibling。真实 DFS 最热链现为 live finish
19,440 + `publish_terminal_readiness` 13,584，整叶约 53,216 bytes，仍高于 24,576。
macOS awk 对超长 Rust v0 符号会漏边，artifact walker 会把该叶显示为 224 bytes；因此**没有**
把它加入 ROOT 名单，不能把 walker 漏边写成 StartCommit 已闭合。B3d 外部签名 raw/QEMU
与 B3e ordinary-failure 恢复均不是本切片。

**Progress（2026-09-01，S1 call-depth walker 首条 CALL）**：artifact walker 把
`formal_handle_pm_post_mm_start_commit` 显示成 224 的原因不是 llvm-objdump 截断（`--wide`
对本 LLVM 无效，反汇编最长行约 770 且带闭合 `>`），也不是 BSD awk 记录长度（macOS
awk 20200816 可吃 200KiB 字段）。真正的洞是 `formal-call-depth.awk` 用
`caller SUBSEP ncall[caller]` 做边键：未初始化的 `ncall[caller]` 在字符串拼接里是 `""`
而不是 `"0"`，于是**每条函数的第一条 jal** 存进 `caller SUBSEP ""`，DFS 按 `i=0,1,…`
去取 `SUBSEP 0` 时永远拿不到。StartCommit 的第一条边是长 v0
`dispatch_formal_post_mm_start_commit`，第二条是 `return_formal_reply`（96），叶 frame
128，所以看起来像 224。图记录改为 TAB 分隔；`ncall[caller]+0` 后第一条边可检索。
漏边修复当时的 ELF：StartCommit 诚实 DFS **53216**（finish 仍嵌套 terminal publish）。
MM Reply 由漏边时的 21,680 变为 **22,128**，仍 OK。ordinary capability **28368** 与
MM Start **28272** 现在 FAIL：它们的第一条 jal 就是 preflight，abort 尾部叠着
`destroy_source` 13,200-byte frame；先前“OK”只是漏了这条边。回归：
`formal-call-depth-long-v0.in` 要求长 v0 caller 的第一条热边计入 50100，而不是只剩
196 的冷边。本切片不拆这两叶、不提高 LIMIT。

**Progress（2026-09-01，StartCommit finish / terminal-publish 栈切片）**：post-MM 成功路径把
`publish_terminal_readiness` 从 `finish_post_mm_start` 拆成 `#[inline(never)]` sibling。
WaitCore 增加 `preflight_publish_terminal_readiness` + 不复制 registration 表的
`commit_publish_terminal_readiness_in_place`；StartCommit 成功只走
`commit_terminal_permit_readiness`，不再把 ordinary `publish_readiness` 留在该 sibling 上。
finish 不再保存 32 槽 endpoint/facet plan 数组，auxiliary 内逐条 re-preflight 后提交；
ledger Started 位在 auxiliary 内 `commit_root_started_without_wait`，terminal wake 在
finish 返回后提交。coordinator 不再持有 abort-plan 聚合：admit sibling 只证明可 abort 并丢弃
plan，失败再由 `commit_post_mm_start_failure` 重做 abort preflight 并提交 unpublished detach。

exact RV64 release `.stack_sizes`：before 整叶约 53,216（`start_post_mm_root` 10,960 +
finish 19,440 + `publish_terminal_readiness` 13,584 + `commit_boot_start_with` 3,520）。
after 公共前缀 128 + 800 + 2,848 + coordinator 2,048；成功 sibling 为 admit 2,272 /
finish 6,000 + `commit_boot_start_with` 2,688 / wait 16 + 880 + in-place 112。成功路径约
18–22KiB，低于 24,576。conservative 全 DFS 仍约 37,648，最热链是 abort sibling：
`commit_post_mm_start_failure` 8,768 + `commit_boot_unpublished_detach` 4,448 +
`commit_one_unpublished_resident_page` 10,976 + `commit_address_space_detach` 6,320。
walker 已能看见第一条 jal，**仍然没有**把该叶加入 ROOT。未新增 scratch，未提高
24KiB LIMIT。`commit_permit_readiness` 的 Result-returning ordinary publish 仍是
PM/root 失败路径债务。B3d / B3e 恢复不是本切片。

**Progress（2026-09-01，StartCommit abort unpublished-detach 栈切片）**：abort 把
unpublished page detach 从 `commit_boot_unpublished_detach` 拆成 bind / page-loop /
per-page / hashed-commit sibling；`commit_address_space_detach` 的 scrub-only 路径只
validate + 写 `Detached`，不再二次拷附件数组；`commit_post_mm_start_failure` 变成
32-byte trampoline，preflight 收进 `commit_terminal_failure` 并在 unpublished 前
destructure admission。hasher 只活在 page-loop sibling。未新增 scratch，未提高
24KiB LIMIT，**没有**把 `formal_handle_pm_post_mm_start_commit` 加入 ROOT。

exact RV64 诚实 DFS：before 37,648 → after **29,184**。最热链仍是
`commit_terminal_failure` 6,064（admission）→ unpublished coordinator 976 →
page-loop 3,936 → `commit_one` 4,208 → hashed-commit 2,864 → thin detach 112 →
`validate_prepared_address_space_detach_with_mutation` 3,856 →
`canonicalize_attachment_set` 1,296 → memcpy。下一步应让 validate 不再重建整份
`ResidentDetachFact` 附件数组，或把 admission 从 unpublished 调用栈上拿掉。
host kernel 829/829。B3d / B3e 恢复不是本切片。

**Progress（2026-09-01，S1 ordinary MM Start 24KiB call-depth）**：walker 诚实化之后
`formal_handle_ordinary_mm_invoke_start` **28272** 与 classifier
`formal_handle_ordinary_capability` **28368** 是 FAIL，因为第一条 jal 就是
preflight，abort 尾部把 `WaitCore::destroy_source` **13200** 叠在 live prepare
上；先前“OK”只是漏边。两叶仍留在 ROOT 名单。live Start prepare 现把 unpublished
abort 与 generic attachment `release`→`destroy_source` 拆成 `#[inline(never)]`
sibling（`prepare_invoke_start_live_into` / `prepare_caller_invocation_live` /
`abort_created_caller_invocation` / `prepare_caller_stage_request_attachments`），
zero-ref 仍复用既有 `destroy_zero_ref_expect_empty`，未新增 scratch，未提高
24KiB LIMIT。

exact RV64 release conservative DFS：MM Start **22176**（leaf 288 + production
preflight 1,792 + thin `prepare_invoke_start_into` 80 + live_into 7,088 +
caller live 4,080 + create closure 2,784 + enqueue 2,672 + readiness
preflight 3,376 + memcpy 16）；classifier **22272** = 96 + 该 Start 链。
最热路径已是 live enqueue/readiness，不再经过 abort/`destroy_source`。
abort sibling 约 288 + 480 + 2,192 + 13,200，低于 live。MM Reply **21968**
仍 OK。`formal_handle_pm_post_mm_start_commit` 诚实 DFS 仍约 **37648**
（abort unpublished-detach），**没有**加入 ROOT。B3d 外部签名 raw/QEMU 与
B3e ordinary-failure 恢复不是本切片。host kernel 828/828。

**Audit correction（2026-09-02，Reply/StartCommit 原子性与栈证明）**：此前“formal
custom-target/ELF 门已过、只缺外部 signing key”的结论不成立。旧 call-depth extractor 只记录带符号调用，
walker 又把 self edge 当作零深度，因而会同时漏掉自递归、互递归、函数指针/vtable 与本地 jump table。门现已
改为对可达无符号 `jal/c.j/jalr/c.jr/c.jalr`、未知间接调用和任何未获证明的递归 fail closed；`ICALL`只允许
绑定exact callsite与唯一callee，`RECURSION_BOUND`只允许由独立输入上限证明的direct self recursion，多节点
SCC继续拒绝。boot bundle的BLAKE3 serial recursion由`MAX_BOOT_BUNDLE_BYTES=64MiB`推出最多17个active
frames；root依赖visitor由`MAX_BOOT_ROOTS=16`约束。默认`verify-formal-abi.sh`现在先执行24KiB runtime roots、
两个StartCommit blocked probe和64KiB `formal_bootstrap_root_active`，任一超限/递归/UNKNOWN都在签名与QEMU门
以前非零退出，不能再把“外部key缺失”写成唯一阻塞。

同一审计修正了两个真实事务裂口。Reply prepare过去在撤销未发布result attachment以前记录provider/caller
HandleTable snapshot；deadline-won或`AlreadyCompleted`带Move时，cleanup推进表generation，外层formal token
随后必然把合法结果误判为`StalePermit`。现在两张snapshot只在Move恢复、Delegate释放和caller reservation清理
完成后写入，active-MM deadline/AlreadyCompleted两条production-shaped测试锁定outer+inner revalidate、零pending与
Move恢复。post-MM StartCommit过去把ledger StartPermit terminal readiness带出lifecycle composite，在Process
Live/Thread Ready之后另行提交；endpoint/facet又在auxiliary内重新做可失败preflight。现在三类boot root都保存
exact publication token，并在lifecycle auxiliary内按“initial views/typed producer → ledger started + terminal
readiness/WakeBatch → Process Live → initial Thread Ready”提交；fresh StartCommit先拒绝已经terminal的WaitSource，
replay保持零变异。真实waiter、terminal snapshot与endpoint/facet/ledger/table快照测试已覆盖这条线性顺序。

栈侧只做有测量依据的收束，没有新增scratch或放宽阈值。root-local endpoint abort从错误的整代512槽收回到
checked 32槽；Endpoint publication与machine-facet activation按同一canonical InitialHandle序列共用一组32槽。
MM拆成2,080-byte入口、3,632-byte effect-free admission与11,024-byte finish；对应joint lifecycle commit
specialization为3,840 bytes。PM start frame为19,840 bytes；post-MM finish为14,048 bytes、joint commit为3,520
bytes。host kernel **832/832**、fmt/check/diff全绿，但这组单frame数字不是call-depth验收。新ELF中post-MM与
MM-root两个probe都先在`StartCommitAuthority::current_formal_execution`的无符号间接跳转处得到`UNKNOWN`，所以
尚无可签字的≤24,576 numeric DFS；不得把它们加入enforced ROOT或宣称StartCommit栈门闭合。

64KiB bootstrap门是另一项独立P0：当前`formal_bootstrap_root_active`先在
`initialize_runtime_storage`遇到`UNKNOWN`，并可达`BootGenerationLedger::begin` 75,888、
`BootRootMaterializer::init_from_transaction` 115,408、`verify_boot_root_plans` 69,920、
`boot_to_pm_active` 82,896、`ProductionRuntimeAuthority::init_in_place` 162,560与
`begin_production_generation` 163,312-byte单frame。下一步不是继续拆StartCommit的已收束局部，而是先为final
ELF建立exact local-jump/callee分类；当前既有enforced runtime roots也在
`current_formal_execution`、`validate_formal_current_started_root_trap`等exact callsite遇到`UNKNOWN`而整体红灯，
此前记录的各叶numeric OK只能视为旧extractor历史数据。取得numeric hottest path后，只拆真实超限链。
bootstrap大frame作为独立
BOOT P0逐项direct-output/in-place化。在这两个blocked probe与bootstrap root都进入enforced ROOT以前，C3不得
记为formal stack gate complete；这不阻止与其无依赖的Package Store/Assembler/VFS host机制并行推进。

**Split P0（不混入本切片，Device StartCommit local tail）**：对post-MM driver的对抗性复核还发现一个既有
窗口：`activate_boot_reserved_device`可能已经让HiveBase lease与本地Device slot进入Live，随后
`arm_interrupt_wait_source`才调用`WaitCore::create_source`；若此时source容量耗尽，当前路径返回普通
`AuthorityRejected`并可能进入StartFailed cleanup，而不是保留同一Device reconciliation owner。这违反“外部lease
成功以后本地publication half不可失败”的既定契约。独立修复必须在首个HS effect以前为exact Device预留/准备
WaitSource，或把任何post-lease本地拒绝统一留在同一reconciliation owner中；不得靠扩大WaitCore、把错误改成
`AlreadyCompleted`或释放live Device来掩盖。验收要注入最后一个WaitSource容量失败，证明HS调用数为零；并注入
lease-success后的重入，证明operation/resolution/Device object/StartPermit全等且不会terminalize generation。

ordinary terminal随后采用两个栈域：源Thread栈只做effect-free preflight，并把prepared D90、formal
publication、AddressSpace、expected wakes与bounded wake staging逐项写入kernel-private
`Empty -> Writing -> Armed` scratch；汇编在第一次D90 mutation以前切到既有kernel idle stack，Rust
continuation再以`Armed -> Consuming`原位提交`D90 -> future wake -> AS/hardware -> successor/idle`，全部
消费完成才回`Empty`。scratch不是authority、journal、recovery phase或兼容dispatcher；切栈后不得出现
`Result`、lookup、preflight、scheduler重选或aggregate by-value搬运。runtime stack/token/reserve按当前裁决为256KiB/240KiB/16KiB，
与D126 64KiB bootstrap input stack分别由最终ELF证明。上述dispatcher、scratch、
in-place tail及artifact gate全部绿色以前，B3e只能记为“host语义已接线”，不能记为formal runtime可执行或
ordinary failure可恢复。

**Next P0（B3e之后，PM whole-generation teardown）**：旧PM-loss只清未StartCommit child和PM，
不能清理已经Live/Ready的MM或ordinary root。按256KiB runtime stack预算，将其拆成effect-free
prepare与不可失败commit；PM trap完成全部child/PM/ledger/wait/scheduler/AS预检，首写前切kernel栈。
首个固定root上限gate内依次完成未启动child typed cleanup、真实PM D90、ledger首因/Terminal与
wake处理、AS/current清除。Active由PM作为首因进入Unhealthy；已有Root/AuditCapacity首因保持。
PM termination提交后，所有formal用户恢复路径必须拒绝；不再由旧PM尾段直接进入永久idle。
随后continuation逐started ordinary D90/Endpoint Closing、MM专用revoke/D90以及IPC/bulk/fault/
D130/completion推进，只从既有事实选择可推进项，不增加公开phase或持久teardown cursor。
这个边界沿用Live PM先清Prepared child的契约，不新增ExitPending coordinator/pin retention规则。
全部root及资源闭包仍是2.4出口；仅完成prepare/commit或准入检查不能勾选。详见startup-and-exit
正文与临时决策§32。

provider-closing prepared token必须区分`NoEndpoints`、`Fresh`与`AlreadyClosing`，不能把后两种零新增事件
都压成同一个空batch；`PreparedD90ExitFreeze`同时绑定lifecycle已有的sticky `requires_ipc_reclaim`，不从
Endpoint反推它；replay还要绑定exact ExitRecord中opaque IPC closure是否已经提交。Fresh lifecycle只接受
`requires=false + NoEndpoints`或`requires=true + Fresh`。exact replay在closure未提交时只接受
`false + NoEndpoints`或`true + AlreadyClosing`；closure已提交时必须`requires=true`，并允许已经保留Dead槽的
`AlreadyClosing`或已最终释放全部槽的`NoEndpoints`。其它组合均说明provider ownership、D90与Endpoint事务
撕裂，必须fail closed；open和terminal混合继续是`WrongState`。动态创建provider Endpoint必须与
`require_ipc_reclaim`处于同一Live lifecycle gate，不能先留下一个`false + Fresh`窗口。

**Audit correction（2026-09-01，provider replay必须证明WaitSource已销毁）**：
`Closing|Dead + source_live=false`只证明Endpoint metadata first-half已经写入，不能证明随后同批
`DestroySource`也完成。`AlreadyClosing`准入必须逐个用retained exact `WaitSourceId`观察旧generation为
`StaleHandle`；仍Live、畸形ID或任一Endpoint缺口都在首mutation前拒绝。slot复用到N+1时旧ID仍可作为销毁
证明，但replacement source必须保持不变。该门不回收FIFO/Pending Invocation，也不代签最终IPC closure。

**Audit correction（2026-09-01，ordinary terminal routes仍未闭合）**：当前 production helper
`terminate_current_system_root`/`terminate_current_system_root_ready_failed` 已存在，但
formal dispatcher 仍只把 `ProcessExitDeclare` 与 `BootRootReadyFailed` 接给 `pm_current`；
`ordinary_current` 尚无对应 route。与此同时，trap 顶层对非 PM 的
`SynchronousFatal` 仍直接 `formal_runtime_stop()`，没有进入 generation-aware terminal
coordinator。因此 B3e 的真实最小切片不是再造新 helper，而是：为 ordinary root 接通这三类
入口，统一复用现有 current-root production composite；同时把旧helper拆成可预演的state-only
termination commit，补齐D90 freeze、StartPermit Terminal与Endpoint source destroy的whole-batch
preflight/commit证据。Pending Invocation不混入这条首次退出大事务，而必须在随后每份D90 progress中各自完成
terminal preview、custody closure和wake交付。
同一 C3 formal dispatcher 在六根闭环验收前还必须接通最终 `Yield`；PM/MM现有结构化
`BootRootReadyFailed`与`ProcessExitDeclare`专用边不得重新退化为先返回
`UnsupportedOperation` 再靠后续 illegal-instruction fault 代替，所有 child 完成后的 PM 也不得以错误回复
占住唯一 VU 自旋。这些路由复用既有 generation-aware D90/scheduler authority，不新建 PM 私有退出或
yield 状态机；`Yield`不混入当前 MM pre-Ready timed-wait切片，但属于 key-backed QEMU 前置门。
其中`Yield`只保持通用`Running -> Ready -> 选择下一Ready Thread`语义：无其它Ready
Thread时必须同线程成功返回，不得偷换为kernel idle或PM私有park。该闭环现已按最小
契约接通：PM在全部child启动后先执行一次checked `Yield` 让其它Ready root取得运行权，
再次被调度后进入Native ABI已有的zero-spec WaitMany/`sleep_until(deadline)`并复用同一
WaitCore与timer/idle，不新增PM-only ABI；`runtime-native` 已提供canonical
`sleep_until(deadline)` constructor，`WaitMany(count=0, raw=INVALID)` 只保留给这条sleep
语义，不能再回退为错误拒绝或第二套sleep状态机。该项从B3e待实现清单移除，但保留为
QEMU前置回归门的一部分。

**Audit correction（2026-09-01，B3e prepared tail仍未机械化）**：现有wait-event preview已经保存
每个source的before/after、canonical winner、未来`WaitId/WaitResult`与最终`WakeBatch`，但commit仍逐事件调用
返回`Result`的publish/destroy函数；formal future-wake尾段也仍在事件提交后重新`preflight_take_result`。
这两处都不是可接受的两阶段提交。修正只能是：首个mutation前统一断言全部保存事实，之后直接写source after、
按保存WaitId提交Terminal并detach、返回保存WakeBatch，再由formal以不可失败exact consume发布Ready；不得在
commit尾段重新定位、扫描或调用返回`Result`的API。B3e专用event preflight还必须直接借同一个
`PreparedWaitFreezeBatch`，把freeze排除集、event排除集与formal D90 ThreadKey集证明为同一集合；generic
raw-ThreadKey接口仍保留“同slot不同generation不被排除”的正常语义，不能为了B3e全局收紧。

**Audit correction（2026-09-01，freeze/publication exact集合与单一写入者）**：
`PreparedWaitFreezeBatch`不能只保存active registration计数；它必须固定每个pending Wait的canonical
`spec_index -> WaitSourceId`形状，并在final preflight拒绝missing、extra、duplicate、等量置换和source ABA。
publication与WaitCore对完整ThreadKey集合必须双向全等，不能因为某个Thread没有pending Wait就允许任一侧
遗漏。formal B3e只接受`WaitingWaitCore`，不得继续把legacy IPC wait折叠成同一Waiting证据。Thread
`Frozen + wait=None`由lifecycle publication唯一写入；formal terminal token随后只做exact assert和自身阶段
推进，不能二次写状态来修补缺失的lifecycle commit。`ObserveTerminalSnapshot`和terminal exact retry的
mechanical tail必须物理不写回相同source state。

**Audit correction（2026-09-01，B3e ledger fixture必须生产可达）**：ordinary termination 的 state-only
准入不能只校验 mask、首因和 per-root termination 数组。进入该 gate 前还必须证明 exact source lease/epoch、
canonical root-view identity、started/termination 与 unpublished lease presence、非 PM StartPermit wait-source
集合，以及 PM/MM typed handoff topology。PM-StartFailed normalizer 前全部非 PM wait source 存在，完成后必须
同时为空；任何混合形态均 fail closed。当前手工把这些字段留空的 host fixture 必须替换为 production-shaped
构造或完整同构事实，不能把绕过 materialization/adoption 的状态计入 B3e 证据。MM initialization diagnostic
的完整字段重算作为独立 ledger-hardening 债务，不扩大 ordinary terminal 最小闭环。

**Progress（2026-09-01，B3e remaining-audit host evidence）**：四条 2026-09-01 audit
现已有 host fail-closed 证据，但 B3e 仍不是 formal-executable，也不是 ordinary-failure-recoverable。
dispatcher / scratch / in-place tail / artifact gate 必须继续独立绿色；本切片只闭合 host 语义证明洞。

1. AlreadyClosing WaitSource destroy：prepared token 现保留首次观察的 exact `WaitSourceId`。
revalidate 观察该 retained ID 为 `StaleHandle`，不再用 Endpoint 槽上的 live 字段代替。missing destroy、
slot 复用 N+1 后的 replacement 证明、畸形 ID / Endpoint gap 均在首 mutation 前拒绝；FIFO/Pending
Invocation 仍不回收。`NoEndpoints | Fresh | AlreadyClosing` 三态保持。
2. Freeze/publication exact set：`PreparedWaitFreezeBatch` 继续绑定 canonical `spec_index -> WaitSourceId`；
final revalidation 现另有 source ABA 与 wait-free ThreadKey 等量置换/遗漏拒绝。`ObserveTerminalSnapshot`
commit 按事件种类物理不写回 source。lifecycle publication 仍是 `Frozen + wait=None` 的唯一写入者；
formal terminal token 只 assert。formal 表的 `Waiting` 是 WaitCore 等待，没有 legacy IPC wait。
3. Prepared tail：wait-event commit 在首 mutation 前断言全部 before，随后只写 after / Terminal / detach /
保存的 WakeBatch，不再调用 `publish_readiness` / `destroy_source` / `preflight_take_result`。formal
future-wake 只 `observe_terminal_snapshot` + exact consume。B3e event preflight 借用同一
`PreparedWaitFreezeBatch`；generic raw-ThreadKey 接口仍允许同 slot 不同 generation 不被排除。
4. Ordinary termination ledger fixture：view identity/lease 走生产 adoption commit，receipt 用
materializer constructor，其余 published topology 为完整同构事实。hand-empty phase/mask/termination
不得作为 B3e 准入证据。PM-StartFailed 混合 wait-source 仍 fail closed。MM initialization diagnostic
完整字段重算仍是独立债务。

未闭合：formal runtime 可执行性、ordinary failure 恢复、PM whole-generation teardown，以及
`commit_permit_readiness` 仍走 Result-returning publish（PM/root Start 路径，不是 ordinary D90 尾段）。
host `cargo test -p sos-kernel --lib` 现为 823/823。

MM pre-Ready 的 Endpoint `WaitOne` 不允许以“请求期限足够短，进入kernel时大概率已过期”作为
实现假设。若调用时尚未到期且队列为空，MM必须真正进入WaitCore Waiting；当PM也在等待下一root时，
scheduler将当前AS切到kernel-owned idle domain，按`next_deadline`编程machine timer并在到期后通过
唯一terminal CAS恢复MM frame。该切片不同时实现普通VU时间片抢占，但必须使用正式timer/idle机制，
不得伪造`DeadlineExceeded`、增加boot-only poll或在trap stack上WFI。

最终接线必须在同一 runtime owner 上使用真实 SBH1 Bind/Frozen、resident backing/scrub、BootMonotonic 与
预绑定 DMA control page，依序执行 `RootsMaterialized -> PM Live/Ready -> MM StartedNotReady/Ready ->
post-MM root`；随后才把 Device CapInvoke/interrupt route 与真实 driver artifact 一次开放。DMA Buffer 必须保存完整
MemoryObject window/custodian/scope/live-pin observation并在 mint 与每次 BindDma 时重查 pin ledger，不能
退化为只携带裸 `DmaPinId` 的别名。synthetic Endpoint、零容量 object arena、永久
`ProviderDead` 的占位 control page、只会 Ready 的 driver、boot-only layout handle、legacy PID bridge或
第二套 dispatcher 都不能作为阶段桥。这个次序只是 C3 production binding 的内部前置门，不重新打开
已 phase-exit 的 C1/C2 mechanism，也不要求把整个 C7 cutover 拆成兼容双轨。

验证按风险分层：

| Tier | 证据 |
|---|---|
| T0 | `cargo fmt --check`、`git diff --check`、布局/生成物一致性检查 |
| T1 | host unit/property tests，覆盖边界、错误、ABA、重复消费和原子失败 |
| T2 | `riscv64gc-unknown-none-elf` release build；检查 ELF/section/relocation/镜像预算 |
| T3 | QEMU当前phase的正常路径：C3验证headless七根，C4验证十一根无用户准备，C5起验证单normal workspace；只通过公开接口观察结果，并按任务覆盖 D121 的 `-m`、`-smp 1/2/4`、block capacity 资源轴 |
| T4 | QEMU 故障注入：stale generation、资源耗尽、reply/cancel/freeze 竞争、provider crash、非法地址/权限 |
| T5 | 多 Thread、多 workspace 与 focus 在 `-smp 2/4` 下的深层并发、跨 hart wake/TLB/teardown 竞争；不代替 T3 的基本 enabled-hart 资源覆盖 |
| T6 | raw store 重挂载、unclean boot、journal replay、rollback/restart、clean shutdown receipt |

一个任务只有在其 `Required gates` 全部通过后才是 `VERIFIED`。宽泛的“QEMU 能退出 0”不能证明某个具体不变量；测试必须命中对应公开状态或故障结果。

