# Persistent RawStore 逐项审计（2026-10-03）

审计输入 HEAD：`0bf5c98dd1c1c102b95276a21f875a72e1a57c40`。按 STORE-1、C3 task2.5、C4 task5.1/5.2/5.8，以及 RawStore 架构/线级格式核对27项。本轮未确认新的实现缺陷；确认一组过期当前证据说明和两处合同措辞冲突，分别立 OpenSpec，均 PROPOSED、未实施。

权威输入为 [persistent raw store](../../../../docs/architecture/storage/persistent-raw-store.md)、[raw-store v1.1](../../../../docs/interfaces/storage-formats/raw-store-v1.1.md) 和原 [tasks](../tasks.md)。纯共享核心没有存储 authority；host 文件模型、正式 root 静态接线、原 C3/C4 guest 出口和本轮执行分别记账。既有 [Package](20261003-package-catalog.md)、[Identity](20261003-identity-recovery.md)、[Credential](20261003-credential-recovery.md) durable consumer 快照只作背景，不计本轮重跑。

| ID | task / spec | 实现与证据结论 |
|---|---|---|
| R01 | STORE-1 / §2 normal namespace authority | 正式入口只由受权 block `DescribeNamespace` 取得 normal capacity/block bytes，再 checked 构造 geometry；不接触 protected prefix、physical LBA、Device/MMIO/DMA，也不自动 format。formal bin 为静态复核，非本轮 guest 执行。 |
| R02 | 2.5 / 5.2 / §4 domain | C3 binding 为空，C4 只开放 Package/Identity/Credential/assembler 四个 stable role；收到的 kernel caller/BootContext 联合解析，不由 payload 自选 domain。授权在业务 decode/dispatch 以前；5项 synthetic Receive tests通过，不证明用户可达。 |
| R03 | 5.1 / §5 canonical request/Buffer | 固定十项 operation、shape、rights/custody；读对象用 caller WriteTransferred、写 chunk 用 ReadBorrowed，RW/NX 私有窗口与 sealed bulk profile不混成 DMA。service contract/helper17项与授权5项通过；实际 PTE/custody trap 未新跑。 |
| R04 | §7 / format§1–2 geometry/anchors | 两页先 intrinsic strict parse/select unique newest，再核 selected geometry；两有效同 generation、不同 store/history、较新页不匹配 live geometry均拒绝，不回退较旧页掩盖 shrink/block-size 错误。共享 anchor tests通过。 |
| R05 | §7 / format§2 reserved/formatter | 首1MiB的非 anchor reserved 范围要求 exact 连续全零；formatter 仅 generation1/Anchor A，B为零，正常 root 不制造 formatter authority。host image5项和 CLI helper1项通过。 |
| R06 | format§3–4 tree closure | kind/self/digest/segment/range/下降level齐全；internal separator取 child最大key，root walker签发 walked fact。u64按解码数值比较，不能按 little-endian raw key排序；337项固定DFS journal上限。共享 walker/comparator tests通过。 |
| R07 | §8 / format§8 allocation ledger | allocation entry与 exact segment header、generation、live/charged计数逐项join；每段312B实际ledger低于512B硬限。正式 root 的1GiB上限是当前 package-bound scratch能力，不是格式/所有 workspace 容量上限。核心 scratch/重复claim tests通过。 |
| R08 | format§8 current/base物理集合 | 同集合重复、跨role alias、transaction/tree混用、header当data均拒绝；同kind immutable COW current/base共享只计一次live。所有非empty base trees必须关闭；selected transaction offset/digest一次钉定。ledger tests通过。 |
| R09 | format§5 object record | current Object entry/header/table/record slots在mount闭合，header派生连续payload offsets；不把mount当全payload读取证明。真正Read还要逐页digest、zero tail和whole RawObjectId。record/range tests通过。 |
| R10 | format§8 current/base object merge | 两root有序merge只把id/header pair/length/page count全等项当existing；base-only不恢复旧record读权，current new/existing逐项绑定同ledger与root。共享merge tests通过，正式bin两walker接线静态核对。 |
| R11 | §6 / format§6.2 exact write-set | 由ledger重建 current-minus-base树页、新record与新header的strict offset全序并集，排除transaction/anchor/base-only；count/digest与同一selected tx逐项绑定。不是caller提供manifest或只验总live和；对应核心tests通过。 |
| R12 | 2.5 / §7 BootSession与Ready | `verify_mount`完成各tree/关系/write-set后给线性admitted owner；Closed→Open，Open/RecoveredOpen→RecoverOpen，session/unclean checked推进。`commit_boot_session`成功→owner构造→Ready→Receive，源码没有 early fact直接Ready路径。原guest出口不在本轮重跑。 |
| R13 | 5.2 / §6 durable线性点 | 唯一 operation-neutral executor严格执行write-set→tx→Flush1→inactive anchor→Flush2；之后才promotion/install新owner，再typed finalizer回复。host plan/promotion语义通过；formal bin executor这里只静态复核，不宣称新实际Flush验收。 |
| R14 | 5.8 / §6 failure/unknown/deadline | runtime QueueExhausted使用原Receive deadline重试；首次Write前明确无效果 Cancelled/Unavailable可recover原plan owner/context；已有Write效果、DeviceError/CompletionUnknown、Flush或cleanup失败均fail-stop。Snapshot/Invocation terminal与Close错误不能被先前provider结果遮住。真实故障矩阵沿原C4出口，本轮没有新guest注入。 |
| R15 | §6 / format§6–7 Receipt identity | intent绑定store/domain/op/id/canonical fields，不含Buffer/chunk划分；每domain最新Receipt、高水位、同id exact digest/kind Replay、低id或漂移Stale。Replay经shared typed validator重核status/result/generation/capacity，RefCAS/Release不直接拼scalar回复。核心及service replay tests通过。 |
| R16 | 5.2 / format§7 generation耗尽 | Fresh op非0/MAX，domain高水位之上且≤checked(currentG+1)、nextG不能MAX；G=MAX-1仅保留既有合法Replay/Stale，禁止Fresh。future Receipt G、错误result shape拒绝；对应admission/replay tests通过。 |
| R17 | §5.2 ObjectPut staging | C4四槽256KiB有界arena，Begin先Receipt分类再占staging；chunk前缀、长度/hash、exact retry与漂移拒绝，先private copy后再核caller window，失败不推进prefix。volatile Abort为0/0，durable Abort重放原terminal。service helper/stream tests通过。 |
| R18 | §5.2 Commit re-admission/claim | Commit重新以最新mounted root做Receipt readmission、冻结payload并校whole hash；dedup不自动授予跨domain读权，四种Object/claim状态按原typed plan执行，Object缺失+已有claim为完整性失败。COW/core及stream readmission tests通过，普通应用未执行。 |
| R19 | §5.1 ReadObjectRange | domain internal claim→current Object→strict header→完整payload/whole identity后才publish≤64KiB private scratch，再核exact caller live window；late损坏和失败scrub已验证。不是只验请求range就暴露部分bytes。 |
| R20 | §5.3 RefCAS | expected-absent要求零pair；desired必须有本domain claim；Fresh才读current业务树，NotFound/Conflict耐久Receipt且零result，success exact expected/sequence与新G绑定。核心Ref路径与terminal replay tests通过。 |
| R21 | §5.2 ReleaseObject | 删除本domain claim前完整扫描business Ref，无引用closure才删；NotFound/Conflict耐久receipt，成功重算exact logical charge；不删除全局物理record、不伪称charged已回收。原COW/claim/range tests通过，不代表GC。 |
| R22 | §5 / §8 DescribeCapacity | authenticated domain claim-range逐项join当前Object，按exact record pages汇总logical charge，不用RAM账本缓存/跨domain明细；global physical charge与domain logical charge分开。ordered claim/object charge tests通过，bin扫描接线静态核对。 |
| R23 | 5.1 offline provisioning/seed | 新文件、temporary→完整mount验证→sync/原子发布；seed用原ObjectPut/RefCAS plan、两次host sync，每次重新mount文件，保留真实Open由运行期RecoverOpen。seed integration2项通过；不授予runtime Block权、不代表设备掉电。 |
| R24 | STORE-1 / §7 / format§6.2 当前状态 | **[P3] 确认过期陈述**：architecture:1008否认完整mount/服务/Ready，plan STORE-1当前Evidence limit仍只承认旧DiskBackend；architecture:1022与format:319仍写八类范围，现operation1–9包括ObjectRelease。只同步限定当前段，dated2026-08-23/30历史和verifier局部条件不删。见[当前证据提案](../../raw-store-current-evidence-reconciliation/proposal.md)。 |
| R25 | §8 / format§8 segment代际 | **[P2] 确认合同冲突**：architecture:1230写变Free并递增，format:575/597要求Cleaning→Free不增、Free→Active才增/header换代；core:6422亦仅activation checked加一。见[代际时机提案](../../raw-store-segment-generation-contract-reconciliation/proposal.md)，未实现cleaner或改正文。 |
| R26 | §5.2 / §6 Receipt准入I/O边界 | **[P2] 确认措辞冲突**：architecture:950禁止准入前任何Buffer/block I/O，而同文§5.2及bin:1523的准入自身必须读authenticated Receipt metadata。见[准入顺序提案](../../raw-store-receipt-admission-order-contract-reconciliation/proposal.md)：仅澄清必要metadata Read，保持business/caller payload/COW/Write前置门。 |
| R27 | STORE-1 / C5长期门 | 当前append authoring支持Free activation/Sealed/out-of-space，Release仅logical；parser中的Grow/Close/Clean/Reclaim不等于production authoring。受权Close/关机、扩容、物理回收与普通登录/shell/`/app`/`/deps`仍需原后续门。并行本地 `c5-raw-store-space-reclamation` 设计提案尚未提交，本轮不将它作为实现权威、不重复实施或推进apply；部分服务consumer成功不能代签完整STORE-1。 |

本轮[运行摘要](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/persistent-raw-store-20261003/runs/runner.json)：6条命令，101个唯一既有host tests通过，0 failed/ignored；shared core71、service17、authorization5，packaging image5、seed2、provision CLI1。shared开启 `raw-store-format`，stable cargo/rustc绝对路径匹配，`--locked --offline` 与64MiB host test stack；系统raw-store bin没有test声明，其ScriptOS分支不由这些host tests执行。没有新增隔离观察、source assertions、签名、cross/ELF、QEMU或普通用户运行。

[原始证据](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/persistent-raw-store-20261003/README.md)保存argv/env受控项、UTC/RC/stdout/stderr、实际test名称/物理声明、源码切片与baseline SHA；[只读验证器](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/persistent-raw-store-20261003/verify-evidence.py)核对manifest、Git输入、101项选择和提案边界。专属Cargo缓存初始不存在，清理前650112KiB，已删除；其它target、fixture和密钥未动。

只读核对器首版误把“测试完成、清理以前”的post-run快照当成清理后状态，导致缓存状态断言失败；原版本/manifest与一次独立失败复现保留，已按真实时间顺序修正核对器。测试日志和清理记录未改，没有重跑101项测试。

覆盖盘点另保留26份先前报告、479个主表行与65个plan任务的字面映射，属于定位输入，不等于479项互不重复合同或65项全部验收。本轮主线Rust/权威规格/ABI/预算/lock/task完成状态不变，整OS审计继续，STORE-1保持ACTIVE、C5 apply未开。
