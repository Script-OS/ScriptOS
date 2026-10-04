# Design: poc-to-target-cutover

## Context

- 2026-10-03新增[M1端到端实施分解](m1-e2e-plan.md)与[架构裁决记录](m1-architecture-decisions.md)，D132–D139已收敛其语义。它们覆盖C5–C7，有限实施状态以plan §2及各change的tasks为准；本文件下方带日期决策保留历史上下文，不把历史设计门当作当前尚未实施的结论。
- POC 运行时主干与目标架构的差距、以及"增量构建、一次 runtime cutover"的四步路线，见 [`plan.md`](plan.md) §0「当前结论」。
- 目标架构完成的唯一定义 = [`plan.md`](plan.md) §1「完成的定义」十六条；M1 只裁剪验收顺序、不裁剪目标（`docs/roadmap/milestones/m1.md` §3.1，D111）。
- 工程边界（实现纪律、capability/wire 纪律、内存与装载、持久状态、完成门）见 [`../../dev/implementation-guidelines.md`](../../dev/implementation-guidelines.md)——本 design 不复制其内容，实现必须全量遵守。

## Goals / Non-Goals

**Goals:**

- 在独立 test BootGeneration/AssemblyRevision 中贯通 closed-world 闭包（C1–C6），最终以一次原子 cutover（C7）启用 formal runtime 并删除旧 POC 路径。
- 每个任务按 [`plan.md`](plan.md) §2 的证据等级（T0–T6）留下可复现验收证据，任务规格见 §6–§14。C7/M1 是中间交付；本 umbrella 的完整目标仍由 plan §1 定义，M1 外 backlog 不进入当前执行窗口。

**Non-Goals:**

- 不维护 legacy↔new 兼容层、双 dispatcher、per-service strangler（D112；closed-world §15.7 明确禁止）。
- 不实现「明确后置」项（异构算子队列、统一虚拟内存、自研组网、UB 网络、GUI、Linux 兼容等；触发条件见 `docs/roadmap/deferred/index.md`）。
- M1 外任务在 M1 收敛前不开工（`docs/roadmap/milestones/m1.md` §1.1 归属表）。

## Decisions

- **C4离线Package池（临时§139）**：原完整raw mount从测试迁为host构建/恢复共用，provisioner先验catalog、Native与全部证明，再以原COW ObjectPutNew/RefCAS填充未发布新文件。catalog直接按raw ObjectId定位，所有子对象保留claim，无伪service journal。实际文件RecoverOpen后已重查；Close plan未实现，保持真实Open，不改anchor伪Closed。见[实施边界](c4-implementation-design.md#离线provisioning接线临时139)。5.1 selector/四服务合同仍开放。

- **C4 catalog v1（临时§138）**：复用完整dependency forest，外层只放按name排序的entry/executable action seed，root顺序由action确定；无User/workspace/Assembly或capability。shared有界codec与真实Native图的host构建/导入落地，commitment全字节分域，换provider/entry需重新验证。见[catalog格式](../../../docs/interfaces/storage-formats/bootstrap-package-catalog-v1.0.md)。5.1的raw provisioning、machine selector和四服务契约仍开放。

- **C4十一根实施窗口（临时§137）**：4.1–4.5设计门完成，当前ActiveBatch为`C4-ELEVEN-ROOT-PREPARATION`。四新root/domain、catalog、无用户输入准备、D130首consumer及资源预算按[实施设计](c4-implementation-design.md)与tasks §5共同接线。新root尚未实现；栈保留既定较大预算，C5用户激活/持久Audit门保持。

- **C4完整Native静态身份设计门完成（临时§136）**：4.2原manifest/self与双合法provider corpus已核对，真实full/stripped样本的选择重建、workspace全文、Action和LoadPlan/cache贯穿同一checked输入，跨provider合法artifact混用拒绝。kernel本地u64身份、发布来源和运行授权仍由后续activation绑定。4.1–4.4完成，下一步4.5联合PKG-1投影十一根窗口，见[装配身份验收](assembly-identity-design.md)。

- **C4发布设计门完成（临时§135）**：4.4的格式、身份、原raw取号/回执与恢复要求已逐项核对；606个实际页镜像Write/Flush前缀执行RecoverOpen后重查，含同revision不同合法record的Existing/Conflict。新候选严格匹配当前policy快照；已发布记录复用完整内容检查并独立重验当前trust，历史结果不恢复执行权限。证据及target后续验收见[发布设计](package-publication-design.md)。4.2/4.5继续开放，exact十一根尚未投影。

- **C4包发布journal（临时§133）**：Package domain单writer、单个未终结Promote；已知Head Ref指向256-byte Prepare/Terminal不可变链。稳定caller namespace加发送前持久token定位重试，exact根记录固定candidate；Prepare记录原索引缺席或winner，区分相同候选的Published/Existing。M1保留全历史/claims，有界扫描未完成不得报告缺席。格式及元数据关系检查见[publication journal v1](../../../docs/interfaces/storage-formats/package-publication-journal-v1.0.md)，实际raw持久写入和挂载恢复仍由4.4完成。

- **C4完整包记录（2026-09-09，临时§132）**：同一根记录在CAS前后分别作为候选/已发布内容，不新建published wrapper。完整manifest、所有Objects映射、原policy preimage及证明集合映射最多156,000 bytes；证明按原512-byte字典序严格递增，全部验签，同key可有多个history，较大集合复用既有分片映射。当前policy只能从machine来源取得，磁盘快照不生成信任。Native候选联合重查self/profile、独立expected revision及全部存储映射，详见[package record v1](../../../docs/interfaces/storage-formats/package-record-v1.0.md)；operation/journal、索引CAS和持久恢复继续按4.4完成。

- **C4包对象存储映射（2026-09-09，临时§131）**：原始bytes固定切成256KiB片段，4KiB链式索引页各存126个raw ObjectId，96-byte根描述绑定完整u64长度/Package ObjectHash；空对象无片段。shared流式校验最多64KiB一读，原始摘要与raw摘要使用已有各自域，每页覆盖与片段顺序严格核对，输入错误使本次校验失效。没有声明长度分配、递归或存储权限对象；格式与实现见[package object storage v1](../../../docs/interfaces/storage-formats/package-object-storage-v1.0.md)。完整包记录/journal/持久恢复仍由4.4完成。

- **C4包发布边界（2026-09-09，临时§130）**：Package Store以exact PackageRevision索引的首次缺席CAS发布完整记录；原始对象、manifest、存储映射及准入证据先durable并保留闭包claim。raw对象存在、包发布和workspace Head提交分开。raw仅保留domain最新回执，上层journal须独立恢复reply-loss；取号和效果未知继续遵守原串行domain/anchor/fail-stop契约。存储分片不改变PackageRevision，详见[发布设计](package-publication-design.md)。定量映射/journal/receipt和恢复corpus尚待闭合，4.4不勾选。

- **C4 NativeLoadPlan静态内容（2026-09-09，临时§128）**：从同一checked Native装配派生source/related/namespace、实际代码闭包和原256-byte ABI note，NEEDED provider与相对重定位不接受独立输入。SOSNLDP1承诺段/RELRO、原始及派生重定位和loader profile，内容摘要直接作为该类计划cache key；实际base由MM选择，distinct member即使raw相同也不能重叠。host计划不铸造sealed装载权威，详见[Assembly身份设计](assembly-identity-design.md#nativeloadplan静态内容与实际地址临时128)。

- **C4 Native内容摘要（2026-09-09，临时§127）**：SOSWSEL1固定Native-only/headless v1，InteractiveProfile明确缺省为空；新增执行类型或交互profile必须换格式/摘要版本。对完整workspace选择、根相关选择和source固定的Action绑定分别使用域分离BLAKE3；完整32字节内容摘要不充当内核u64身份或发布/启动授权。related相等仍须声明键及跨根共享对应，详见[Assembly身份设计](assembly-identity-design.md#native无交互装配的内容摘要临时127)。M1交互装配及LoadPlan/cache、发布证据链继续实现。

- **C4 namespace/DataGrant设计前置（2026-09-09）**：七根使用同一checked Content/State/Action/授权选择，持久binding名称按UTF-8原bytes比较，显示owner alias显式分域。DataGrant撤销关闭新操作及派生，已打开目录/文件/派生流仍受原lineage约束；完成等待旧访问事务和MM typed映射回收，不回滚已接受业务effect。持久撤销独立于workspace snapshot，原provider处理授权，不新增SYSTEM root。详见[namespace授权设计](namespace-authority-design.md)和临时§98；完整wire/identity及运行验收仍待实现。

- **C4完整ordinary manifest外层（2026-09-09）**：唯一128-byte header和七固定表加已有两requirements表，共享parser/encoder使用相同引用校验。原始对象以独立Package Object域hash，PackageRevision只hash完整canonical manifest；Executable的profile、进程内content ordinal mask和进程外service ordinal mask分离。ProvidedInterface须对self contract原始bytes重算ID/revision/digest；这是结构/内容核对，不代签ELF/WASM/ABI/state语义、provenance或发布。详见package-manifest-v2.0.md与临时§80。

- **C4 package interface contract（2026-09-09）**：完整契约使用有界machine operation表及每操作十个固定协议栏目，摘要覆盖完整bytes。业务Invoke/Send/StreamControl映射现有kernel Start/Send，reply结构独立表达，bulk terminal语义不可被部署改变。文本是作者协议声明，parser不证明provider行为；实际资源与授权仍由Assembly policy求交。唯一shared codec和`package-format`摘要feature见interface-contract-v1.0.md，取舍/证据见临时§79。

- **C4服务声明与完整manifest边界（2026-09-09）**：服务表按InterfaceId的两个u64数值排序，固定mandatory、exact revision及whole contract，不引入provider选择或optional/operation子集。完整manifest设计分开接口结构与effective部署规则，PackageRevision通过canonical self manifest承诺原始对象；装配图不包含反向引用它的LoadPlan或live handles，也不以递归instance hash强制服务图成为DAG。详见`package-manifest-design.md`及临时§78；4.2外层格式/contract/Native/identity corpus仍开放。

- **C4内容依赖格式（2026-09-09，依据用户授权采用推荐方案）**：内容表使用包内slot，provider字段明确为logical PackageId；RuntimeCode强制binding，Resource允许显式optional。版本采用数值三元组半开区间，DtNeededOrdinal只属于单个ELF。ServiceRequirements继续以InterfaceId单独表达，不压进内容slot；只先实现无权威shared codec与corpus，完整preimage/Native symbol/manifest及provenance/发布恢复设计门继续开放。定量格式见`docs/interfaces/storage-formats/package-content-requirements-v1.0.md`，取舍见临时§77。

- **Unhealthy 存活 MM 终态入口（2026-09-09）**：新增内部 MmTerminalOnly 路由，复用 Ready-MM 的 canonical StartFact、current execution、Committed handoff、Active control 与 PM 用户执行屏障证明。所有 ecall（包括无效 wire）在解码和能力分发前返回 ProcessExiting；MM 原错误路径产生的真实非法指令仍由原 Ready-MM D90 收尾。外部中断恢复保留同一身份重验，不改变调度或公开 ABI，见临时§70。

- **post-MM StartFailed 原错误回复（2026-09-08）**：失败前固定PM原permit对应的canonical root plan，失败后核对原lifecycle/ledger termination、lease rollback、RootStartFailed首因及错误状态；MM handoff/control保持Committed/Active且wake为空。完整证明后按exact Unhealthy PM回复原状态，由其StartCommit错误分支自行退出；reconciliation与未提交的Active错误保留原规则，见启动退出正文与临时§59。

- **零PC用户故障（2026-09-08）**：通用trap身份由硬件CSR与当前保存帧精确匹配，不要求sepc非零；真实NULL取指故障进入原Fault/Kernel D90。正常syscall仍单独校验ABI continuation，无新状态或接口，见启动退出正文和临时§57。

- **Unhealthy PM 终态入口（2026-09-08）**：原ledger完整health/canonical PM StartFact和当前lifecycle执行共同授权既有PmTerminalOnly路由；普通请求在任何子分发前返回ProcessExiting及零结果，由PM自行声明退出。MM StartFailed保留原更强证明及原错误回复；真实硬件fatal仍走Fault/Kernel D90。保留原首因与PM barrier，不建通知、phase或第二owner，见启动退出正文和临时§56。

- **MM StartFailed ledger 与 registry 收尾（2026-09-08）**：原 lease 在失败提交点把完整 fault rollback fact 移交 ledger 的 RolledBack slot；以原 root/termination/window 身份推进同一 idle scrub。短生命 registry plan 只在 MM 已启动时携带 Armed/control 绑定，失败分支不授权这两类 handle 的最终关闭。全根 Completion/双方 ack 后同 gate 退役原 registry；PM/prepublication rollback 保持原归属，见 D130 补充和临时§55。

- **MM StartFailed transport 关闭（2026-09-08）**：原 sealed window 与 unpublished root detach 联合预检；窗口消费同一 VM closure 保存逐页关闭事实，沿原 HS scrub/recycle 协议推进。正常启动预检不改变窗口状态，不另建 AS closure；ledger 所有权与最终退役单独处理，见 D130 补充和临时§54。

- **Ready MM control 终态（2026-09-08）**：按 D127，在原全根 final wave 首 effect 前核对 ledger 原 activation/termination fact、Revoking binding 和 canonical profiles；全根 Completion/双方 ack 后同 gate 清 profile 并置现有 Retired。普通 close 仍只关闭 observation；不清审计事实、不扩展 guest 重初始化，见临时§53。

- **pre-Ready 原 registry 最终退役（2026-09-08）**：原 materializer/Armed handoff/Prepared control 的完整身份在全部 root 最终 effect 前固定为短生命计划；router 仅借用它放行 exact MM 的最终观察。全根 Completion 与双方 ack 后，在同一不可失败尾部消费原 staged import（如有）并清理原 registry 至 Retired。普通 post-Ready 路径保持 Committed/Revoking 准入，其它 generation owner 收尾继续拆分；见临时§52。

- **混合 root 最终提交（2026-09-08）**：原plan数组联合两种lifecycle token，预检完整canonical root set、ledger槽和全波引用数，按ledger身份确定的PM优先提交。ledger只为exact历史StartFailed+RolledBack fact开放非零status，并比较fault closure digest全等；完成观察要求全部root的Completion及双方ack，不再只看started集合。generation owner退役继续独立闭合，见临时§51。

- **per-root final release 与整代 receipt 解耦（2026-09-08）**：删除 unpublished plan/closure 中仅检查非零的全代 rollback digest，AddressSpaceClosureFact 编码换 v2 域；原整代 inventory/source receipt 保留。draft 与 ledger terminal root 输入共同使用原 typed final-release token，核对 Aborted permit 的 Process/LaunchOperation/LaunchAuthority、唯一 Frozen Thread、原 fault/AS/scrub/table 事实；不重建退休 draft，不添加替代 receipt。混合代 caller 和原 owner 最终事务另行接通；见临时评审 §50。

- **未启动 root 的 detached scrub（2026-09-08）**：整代 D90/IPC/Device/layout 屏障后，将 ledger 持有完整 fault rollback fact 的 StartFailed root 加入原 resident journal 扫描；先核对全部原终止/AS身份，再经真实 HS receipt 每轮清零一页。未 Ready MM 的 transport 仍先关闭，StartFailed 不得再次走 published D130 detach。原 materializer-owned 回滚与混合代最终 Completion 保持独立；见临时评审 §49。

- **未启动 root 的 fault 回滚证明（2026-09-08）**：PM child cleanup、abandonment 和 post-MM StartCommit 失败在首个副作用前准备 typed fault rollback，消费原 lease 后将完整 fact 留在原 ledger view slot。成功发布仍移动 lease；PM/MM 启动失败与整代 materializer 回滚保留原有 journal 所有权。历史证明观察核对静态 root、view 和 StartFailed 身份，不要求已经推进的 transaction sequence 或已经关闭的 WaitSource 不变。未启动 root scrub、Completion 和 generation retirement 另行闭合；见临时评审 §48。

- **未 Ready MM 的 import transport 先行回收（2026-09-08）**：全部 root D90、IPC、Device 和 runtime layout 屏障后，复用原 window journal 关闭整窗 PTE/fence，再逐页 scrub/recycle；只有 Closed 才进入 semantic resident 的 D130。每步重验 exact MM termination、StartFact、Armed handoff 与 Prepared control；保留 registry 和这些 authority binding，不把关闭 transport 等同于 import 成功或整代退役。见临时评审 §47。

- **已发布 root 最终回收整组提交（2026-09-08）**：全部 D130 拆页/清零后，先准备所有 root 的原 typed final-release 与 ledger 槽，核对跨表引用总数，再同 gate 按 canonical root index 提交。C3 PM 首先关闭其 child permit observations；完整 Completion 存入原 ledger 数组后确认 lifecycle 和 ledger，下一 idle 只读核对整个已发布 root 集合，避免查询已回收槽。不新增持久中间相位；未启动 root 与 generation owner retirement 另行闭合。见临时评审 §46。

- **D130 拆页与 MM 观察收尾（2026-09-08）**：全代前置屏障后，从原 AddressSpace phase / scrub journal 每次拆除一个 AS 或清零一页。Ready MM 的最终 control 观察以 Revoking 和 lifecycle exact TerminationFact 证明可关闭，保留 binding/profile 至整代回收。root/ASID、fault domain、HandleTable、Completion 仍须后续 typed final release，不把本阶段无工作视为退役。见临时评审 §45。

- **设备退出分层（2026-09-08，按用户授权采用推荐方案）**：全D90和IPC之后先terminal revoke原DmaWindow，再在原Revoking lease/revoke operation下记录fn25硬件quiesce，保留MMIO/DMA attachment及physical owner。全设备静止后逐项解绑，从原custodian pin journal完成backing unpin/release和resident detach，最后fn24释放Device、销毁其WaitSource，并由ObjectAuthority联合验证pin/Buffer条件后向lifecycle提交driver receipt。terminal Buffer保留引用，交给后续D130/HandleTable闭包释放；不建第二份owner表或游标。见设备正文§7、D72/D90补充与临时评审§40–42。
- **D130最终引用预检（2026-09-08）**：Buffer/Device关闭使用独立的只读终态与引用数量检查，不再用current_revocation代替。原HandleTable计划按exact ObjectRef统计本次release总数，Buffer custody和Device receipt必须已闭合；use/retain权限不变。不新增引用账本，MemoryControl终态另行接线。见D130补充与临时评审§44。
- **D130前的runtime placement收尾（2026-09-08）**：全IPC/Device闭合后，kernel从原slot选择已退出root的placement；双方必须同代Frozen且无active hart/mutation。BulkRevoked复用原逐页scrub journal，DeviceReserved/Released沿用release/ack；BulkReserved先验证exact CallerOwned Buffer、provider无PTE/attachment，再terminal revoke Buffer并release/ack。原MM registry在进程页内保留至D130，不重建第二份账本。未终结publication不能被跳过；见D130补充与临时评审§43。

- **Runtime栈容量（2026-09-08，用户允许扩大）**：按该方向，本轮实现选择Thread/idle stack 256KiB，runtime调用深度/live-token预算240KiB、入口余量16KiB；保留D126 bootstrap 64KiB及HS128KiB独立预算。优先直接编码，不再为旧24KiB阈值增加拆分或scratch。最终ELF深度、kernel image/backing及signed raw/QEMU仍须核实，既有终止原子性与回收所有权保持。初次128KiB取舍见[临时决策§30](decision-review-2026-09-08.md#30-用户裁决扩大内核栈停止围绕旧单帧阈值做优化)，MM联合D90后的256KiB调整见临时决策§33。

- **一次 runtime cutover（D112，取代逐步切换）**：production 不允许双世界；C1–C6 是构建/证据里程碑，不是七个可部署 runtime 版本（closed-world §15）。
- **PM-first 启动与 test BootGeneration（D114）**：raw boot slot、kernel bootstrap verifier 只先 StartCommit PM、RootProcessSpec DAG。架构权威是 [`boot-and-initialization.md`](../../../docs/architecture/lifecycle/boot-and-initialization.md) 与 [`startup-and-exit.md`](../../../docs/architecture/execution/startup-and-exit.md)，精确格式见 [`docs/interfaces/`](../../../docs/interfaces/index.md)；closed-world §15.3 只说明实施窗口约束。
- **C7 原子切换与回滚**：删除清单以 debt scan 动态生成 + 稳定债务类别锚定（closed-world §15.6）；正常回滚目标 = C6 全绿节点，灾难恢复基线 = `c581511`（§15.7）。
- **旧断言 → 新测试覆盖映射（C6 建表）**：无缺口才放行 C7（closed-world §15.5）。
- 若某阶段任务需要超越本 design 的机制设计，先在 `docs/architecture/` 对应正文 + ADR 落定，再回填本 change；不得在任务实现中就地发明架构。

## Risks / Trade-offs

- 「只能通过 test generation 取证」拖慢早期 QEMU 反馈——换取 production 永无双世界（closed-world §15 的既有取舍，维持）。
- C7 删除清单若与实际提交不一致，切换原子性被破坏——由 C6 rehearsal 的自动比对与回滚演练兜底（§15.7）。
- tasks.md 是当前窗口的执行切片，plan.md §2 保存当前状态、§6–§14 保存长期任务规格。勾选只证明对应切片的明确出口；同次更新必须回填 plan 的证据，完整任务的 `VERIFIED` 仍须满足原有 Required gates。窗口完成后更新下一窗口，不能据 CLI 的 all_done 自动归档本 umbrella。

## Open Questions

- **启动期audit drain（2026-09-08，按用户授权采用推荐方案）**：formatted raw mount在ReservedPrefixRead触发AuditUnavailable，生产路径无drain消费者。[D131](../../../docs/decisions/D131-startup-audit-collection.md)已采用独立Audit root、C3七根/C4十一根、C3有界易失spool及C5前持久化门。取舍与复核项见[临时决策记录](decision-review-2026-09-08.md)，原论证见[启动期audit设计](boot-audit-design.md)；公开wire/资源上界及运行接线按tasks独立推进。
  - [AuditStream wire设计](audit-stream-wire-design.md)固定下一次Native6、InitialHandlePlan4与七根生产接线的调用契约；当前v5不提前启用reserved33。内部唯一WaitSource与generation准入共同安装，源保留至重启，首Terminal联合发布、最后Drain exact清level，见D131补充和2.7f。

- **C3 resident arena 的执行权限分层（2026-09-07，用户已批准）**：真实 PM 首取指的 G-stage fault 已定位到 resident arena 首页；其固定 2MiB leaf 为 RW+NX，符合当前正文，却无法承载 BootRootMaterializer 已封存的用户 RX code。证据和 ELF 身份见 plan §2 的「HS 初始化帧收束与首个 VU 取指」。用户已批准下述三层分工，实施时同步权限正文和正反验证。
  - **已裁决：沿用现有三层分工**：普通 resident pool 的 G-stage 允许 RWX，仅表示这个 workspace 的 backing 能承载数据和代码；MM 决定用户 mapping policy，SoS 的 4KiB VS PTE 与 resident attachment 机制独占用户 W^X/NX、alias 与撤销检查。保留两个 2MiB extents、原 resident owner/gateway 和回收闭包，不新增 HS 逐页权限状态。source/control、SoS 自身 image/private/stack 的独立 G-stage 权限保持原契约；该裁决不把整个 private branch 设为 RWX。实施须同步正文、PTE 精确检查与正反测试，并验证 RW/NX 用户页仍不可执行、RX 页不可写。
  - **未采用：HS 也强制 resident 页级 W^X**：需要把 pool 拆成 4KiB G-stage leaves，并在原 page operation/owner 下定义写入完成后的 RX 发布、权限代际、撤销/fence 与 scrub/reuse 顺序。这能在第二级继续限制写/执行，但会让 HS 新增页权限生命周期和相应接口；应先完整设计，不能只给 code 页临时加 X。
- **C3 gateway 控制页的运行期可达性（2026-09-07，用户已批准）**：MM RuntimeContract 已通过，Ready 收尾在当前 MM 地址空间内调用 `scrub_backing`；其写 mailbox `0xc4000000` 触发 VS store fault 15。原 `memory-service.md` 要求 mailbox/scratch/DMA 三页只在 bootstrap root 映射，且不进入任何进程 AddressSpace；D126 仅共享 slot 1，控制页在 slot 3。现有 kernel-idle switch 是调度/退出转换，未定义可嵌套于同步 gateway 的切换与恢复契约，不能直接偷换硬件 satp。
  - **已裁决：纳入共享 supervisor 映射**：把这三张 exact 4KiB transport 页作为 `U=0,RW,NX` 的内核映射纳入 D126 封存/继承与 live digest 检查。在既有共享 supervisor branch 的 `0x7FE00000/+4096/+8192` 建立内核虚拟地址映射，指向原 `0xC4000000/+4096/+8192` GPA；首次 bootstrap root 直接建立 alias，不保留 control GPA identity leaf，保持 HiveBase backing 与 owner 不变；不共享 source window、剩余 control backing 或 resident arena，不允许 VU 访问，不增加 gateway 地址空间切换状态。实施前同步上述正文中“三页不进入任何进程 AddressSpace”的约束；普通用户 mapping API 和 D130 不得操作这些内核页。
  - **未采用：维持 bootstrap-only**：先定义同步 gateway 的 AddressSpace 切出/恢复、VM active/resident-hart 与 current tuple 一致性、异常/失败路径及 trap provenance，再实施；不能只在 transport 中临时写 satp。这个方案保留较窄映射范围，但增加每次调用的切换成本与状态转换。
  - **验收**：三页 exact RW+NX/U=0、相邻未映射、用户取指/读写拒绝；封存/继承/最终释放检查；正式栈预算与签名镜像；真实 MM Ready、后续 DMA gateway 和故障收尾路径。当前 2.2 仍未完成。
- C4 冷启动冲突已于 2026-09-07 由用户裁决：保留 exact 十根，只完成无用户准备；首次 enrollment/admission 与普通用户执行移到 C5。正文与 D125/D128 已同步。
- 每 workspace 选择 kernel/外来 guest、无需包装二进制的直接 RPC 命令均已确认保留，M1 后置，见 D77/D71 补充与 deferred 路标；其具体格式、启动/调用契约仍需后续独立设计，不在当前 C3 推定。
- C4开工所需的PKG-1设计门已由4.1–4.5关闭（临时§137）；当前按tasks §5实施，格式/host证据不能代签实际root、授权和恢复出口。
