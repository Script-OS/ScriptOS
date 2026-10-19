# 2026-10-19 Native Namespace 主线规范候选状态

## 范围

本记录对应 `namespace-mainline-final-freeze-v2.md` 与 `namespace-mainline-paths-v1.json` 中的 `normative_candidates_and_finite_ledger_record_separate_CAS` 十路径组。本候选新增 Native ABI 25.1（major25）和 Namespace Interface 1.1，更新当前规范索引，并同步首 profile 的 filesystem/namespace、startup/exit、initial capability source 与 handoff 文本。未更改历史版本文档、142 checkbox 序列或父任务状态；没有新增 task ID。

## 固定的规范候选

- 首 SYSTEM Native consumer 保留原 EntryContract、argv、NoEnvironment、AbsentProvisioning、`answer@SOS_TEST_1` 与 exit status；Required 初始能力为 slot0 ProcessSelf、slot1 Namespace，无 Clock。
- 完整 `CoreInitialPlan` 固定为 11 个 little-endian words；StartPermit `CreateNamespace=5`；PM service revision 2 的 Start 携带 200-byte plan+两 Move，并对两项分别 stage 后共同 commit。
- Namespace interface 固定 Read1、DescribeGrant2、DescribeBinding3；metadata intrinsic 使用三个 Kernel result words。Read descriptor 120 bytes、两 Borrow 精确同 scope/E，最大 count/path 480 bytes；业务错误与 transport failure 分域。
- path resolver 使用 exact checked node ordinal、package instance 与原 manifest object index；保留 `/app` 全对象与 `/deps` exact direct selected export，初始 catalog adapter 在同次受检 ordered PackageInput 中捕获原 OwnedPackage locator；provider/checked view 回转不以 magic、revision 首查或 code closure 替代 identity。component-by-component 解析后再处理 `.`/`..`。
- provider 在原 RuntimeAssemblyOwner retained assemblies 中按 exact revision+instance 定位；selector 只关联原 binding/factory memo。所有 operation 使用实际 grant/request attempt E；Unknown 保原 call、稳定 VA 与 capability custody。

## 实现与验证状态

本节记载 frozen-v2 当时的**规范候选/实现候选/待验证**状态；当时未执行验证或规范 CAS。之后的 exact CAS 和首轮编译结果见下文。尚无本轮 Host 实际测试、producer、Guest、启动或运行 PASS，整体候选不能称为已编译或生产接通。

后续 gates 仍包括 shared codec canonical decode、source/profile pre-effect rejection、真实 Kernel Namespace variant/refcount/factory/typed bridge/Reply gate、PM revision2 Acquire/双 stage/commit 与死亡 rollback、runtime Native consumer/provider 同 attempt cursor 与稳定 VA、exact retained content/source identity，以及 root 原要求的生产/Guest/退出/D90联合门。具体 argv、输入、产物和次数依冻结与后继 gate 单独确认；旧 PASS 不替代新门。

## 后续步骤

Root 已完成 frozen-v2 精确 52 路径（含规范10）CAS，主审独立 postcheck 通过；下个 gate 为本文记录的有限编译修正及剩余编译门。M1、F2、2.1、第7/8与整代生命周期状态保持原样。

## 冻结 v1 静态审查后的主链修正候选

沿原 F2、2.1、第7项 healthy 主链检查发现两处阻断，尚无执行失败 RC：

- 动态 System Namespace Read 已通过专属 lineage、真实 Namespace grant/provider 检查后，仍无条件经过只接受 BootRoot/Endpoint 的 local-workspace peer-source gate，导致正常 Start 在 typed IPC transaction 前被拒绝。修正候选将这项旧检查限定到原 BootRoot 分支，动态分支继续沿已校验的 Namespace source。
- 真正的 typed AuditCapacityFailure 在原 generation 后果处理前又被 BootRoot-only current gate 拒绝；即使后果提交，Unhealthy 的 System current 也会被终态回复尾的 false-only 分支排除。修正候选保留 BootRoot 原门禁，动态分支验证实际 current content execution、同 generation 与原 InvocationAuthority admission/acknowledged cut/attempted sequence/readiness；后果提交后沿既有 exact execution/hardware/continuation 终态回复尾返回 AuditUnavailable。未从通用 status 伪造 capacity fact，未扩展整代物理收尾。

上述为冻结后有限 delta，旧冻结证据不改写；Host/Guest/D90仍待后继 gate。没有新增 task ID 或更改父项完成状态。

静态复核 collector 的同 revision 完整 publication 一致性与原 checker 顺序后，未证实 Package 数据错绑。本候选只澄清 provider/checked view 回转禁止 revision 首查的边界；现有重复 bytes 测试覆盖 retained locator 关系，尚未执行，也不作为 duplicate catalog 收集端到端证据。

冻结 v1 的 rootless reducer 另有静态阻断：完整 Snapshot 集合被提前覆盖成仅 child frame，随后从该集合取 Assembler provider snapshots 必为空，合法两读也会被拒。候选保留完整集合，再分别派生 child/provider 视图；原数量、独立 frame 与每次 64/72-byte 检查不变。现 synthetic 阳性本来就使用不同 child/provider frame；尚未运行，不记为实测 red/green。

旧 `canonical_pm_staged_loss_preflights_whole_barrier_and_restores_real_pair` 的静态边界为真实 Namespace 已 Stage、whole reject 零变、PM Term 后相同 Namespace source capability/表快照恢复；未断言该 PM source 的最终 Namespace Close。它与其它 Buffer/Delegate/fresh prepared 反例不合并代签 PM source/整代物理收尾。该范围保持 open。

新增 genuine Host 候选在同一个真实 factory/PM 双 staging fixture 中保留原成功读测试，并复用两项有区分度的场景：其一，真实 Namespace Start prepare→abort 累积耗尽原 audit window，取原 arena 生成的 typed failure，校验实际 child current 接受、旧 PM execution 拒绝、原 ledger 发布 AuditCapacity first failure、System 进入 terminal-only 且后续 content gate 拒绝；其二，已结束 IPC/Invocation/Buffer 后，明确断言 child 仍拥有真实 Namespace 及 inner EP 多一个引用，再执行原 Exit/D90 和原两步 address-space reclaim/backings callback，断言旧 Namespace stale、inner EP 回 birth 前引用基线、Assembler provider 保持原 revocation。只读 refcount observer 为 cfg(test)，不增加生产 authority/owner。D90 线性化与后续 physical reclaim 分步记录；这些测试未执行，也未执行 Native consumer/retained resolver/Guest。

## 首轮 Host 编译：真实失败与有限修正候选

按原 F2、2.1、第7主链推进。首次 v3 runner 在指定旧 Cargo home 不存在时以 RC1 停在 preflight，未启动任何 profile；该失败保留。匹配审查后的 v4 runner 使用既有默认离线 Cargo cache，实际 shared、package-native-core、runtime-native 三个 profile 仅编译 RC0，各保存原 test executable 与 .d；这不是 Host tests PASS。第四个 system-services profile 实际 RC101，其 packaging 依赖在 `machines/qemu-virt-m1-c3.rs:705` 引用了 system_boot 的私有 import `M1_SYSTEM_ROOT_COUNT`，报 E0603。Kernel default、Kernel source-caller-host 与 Python unit 均未启动。

修正候选仅将这一引用改为常量既有公开 owner `shared::boot_policy::M1_SYSTEM_ROOT_COUNT`，数值和表达式不变；不加 re-export、复制常量或改资源/权限策略。原失败全 stdout/stderr/request/RC、已产三 exe/.d、df、Root content/meta/index稳定检查均保留在 `m1-native-namespace-8ecf039f-20261019-host-gate-logs-v1`。前三 .d 不含该 machine 路径，拟保留其编译产物并复用同 task target，仅在后继明确 gate 继续剩余四步。有限 delta 未写回或重试，未运行 Host tests/producer/Guest。

N4/8ecf 已执行的同名 PM staged-loss 测试使用 generic PS+两 Buffer；frozen-v2 改为 PS+Namespace 后的 staged rollback，以及新增 owned-Namespace D90 反例，均仍待新门实跑。旧 PASS 不代签。142 checkbox 序列和父项状态不改。

## 独立静态 P1：M1 local root index 与 C4 role-table index 混用

此项独立于上述 E0603。原 M1 SYSTEM roster 有9根，Assembler local ordinal为8，blueprint/receipt/Ready mask 使用该 generation 的 root-table index；system_boot::ASSEMBLER_ROOT_INDEX=10 用于11项 C4 全局 role 表取 role ID11。原 ledger active_bulk_window_owner_runtime_facts_for_profile 分别核 M1末序号、role ID 与 EntryContract，明确区分两个域。

冻结 v2 新 Namespace factory/current provider、provider object、Read Start/revalidation、Received caller provenance、Receive/Reply 路由误用10比较local index或查Ready bit10，原真实9-root fixture在factory入口即被静态条件拒绝。修正候选仅将这些新 Namespace local ordinal 比较改用既有公开 M1_SYSTEM_ROOT_COUNT-1，Ready按已认证 provider receipt index 检查；global10保留原 QEMU role ID查表，原非Namespace C4索引分支不改。同generation/role/entry/实际receipt/Ready/sourceSystem与typed IPC proof保持；不改roster/mask/容量，不伪装child Root，不增authority/registry/helper。12处逐点域表见 runtime-index-fix-v1/domain-table.json。

正向保留原真实9-root factory/read/receive/reply与owned-Namespace D90测试，不改fixture到10绕过。该修正未写回或执行；与E0603独立保留证据，待组合gate后继续剩余编译和后继实际Host/Guest门。前三compile产物的.d不经这两份Kernel源码，可精确复用；不称Host运行PASS。父F2、2.1、第7与M1仍open，未新增task ID。

## Kernel 默认 profile 的真实编译阻断

组合有限修正通过独立CAS后，续门的 system-services c4/package-verification/m1-boot 实际编译 RC0并保存原exe/.d；紧随的 Kernel default 实际 RC101，原 stderr有35条诊断（含同一泛型重名的级联）。Kernel source-caller-host 与 Python unit未启动，仍无Host实际测试或Guest结果。完整原日志和收据保留在 m1-native-namespace-8ecf039f-20261019-host-gate-logs-v2，source/index检查稳定。

本有限候选四Kernel源只处理已证实错误：method const H改名SOURCE_HANDLES而不改外层容量；ipc_core从原公开owner补双Borrow的imports；internal security::Deadline只有ticks/epoch无reserved，删除两次不存在的is_well_formed方法，保所有finite/nonzero ticks、epoch及exact grant/custody/E门和原wire reserved parser；production_runtime同一Host seam补对应cfg imports，Host non-RV64 test的fatal明确panic失败，RV64原spin loop不变，未将CSR或硬件路径扩Host。未改warnings或未证实问题。

前四profile仅compile RC0，保原exe/.d/receipt；四.d均不含本delta四个Kernel代码路径，拟在明确后继gate复用，不重跑、不称Host tests PASS。后继只继续Kernel default、Kernel source-caller-host no-run和原Pythonunit各一次；首失败停止。候选尚未写回或重试，producer/install83/四machine binding/Guest/VM/Git/cleanup均未执行。仍按原F2、2.1、第7主链追踪，不新增task ID、不开父项checkbox。

## source-caller-host 的真实编译阻断

Kernel 默认 profile 在上一轮实际编译 RC0（14.045s），随后 source-caller-host 实际 RC101（11.202s），原 stderr 有18条错误。原始 gate、各 profile request/stdout/stderr/RC/exe/.d 收据保留在 m1-native-namespace-8ecf039f-20261019-host-gate-logs-v3；Python unit 未启动，Root源码和Git index保持稳定。这只是 compile 结果，无实际Host test、Native consumer、producer或Guest PASS。

本候选六个 Kernel 路径只适配已证实阻断。四测试文件复用 Rights bits 构造、InvocationArena wait lookup、原 publication handle table 与 EndpointArena Namespace 查询，reply status使用原 u32；既有 provider 反例从真实 InvocationAuthority call_context 快照取得同一上下文，保留所有比较和负向断言。生产 provider 使用实际 CallId slot/generation 比较并拒绝零 generation；失败回收在消费 custody 前保存原 Namespace ObjectRef，随后继续同一 binding.target 和 release precheck。未增加 custody Copy/Clone、owner、production shim，未改 fixture 为10，原9-root角色、案例及142checkbox序列不变。

production_runtime.rs 属于 Kernel default 的真实 .d 依赖，因此旧默认 Kernel 产物不能代表本候选；下轮需重编 default 和 source-caller-host。仅保留原前四库的 compile 证据，它们的 .d 不含本轮六个Kernel代码路径。后继续门仍复用同一 Host target，各 profile 与原 Python unit 各一次、首失败停止。候选尚未写回或执行；F2、2.1、第7/8和M1父项仍 open。


## Native25 原排序来源审计候选

原 full producer 的 sort checker 刻意将 caller/module 来源与已审 recursion bound 绑定。当前 Namespace 主链改变九个既有 source pin，Audit 条件表另涉及 system_boot（lib 两项重复），原检查将拒绝沿旧 source 签名授原排序界限；未执行 full producer，不记作实际失败。

本候选仅重新绑定已经复核的来源，并为新 Namespace wire、PM codec、SDK client/module/Trap 和 retained view 补同一 source fingerprint 闭包。原 sort_bound、audit_sort_bound、checked_bounds 控制流、未知递归拒绝、Rust sort source pins及所有 count/key/下降界限均不改：ContentMount 仍 /app+最多64 binding=65；provider/client 最多64×32；declaration order最多64；symbols/relocation最多4096；两version表各4096 headers+4096 aux合计16384；Audit select_prefix仍2048 records。新 ContentMount.node 不进入比较键或持久projection；原 count/parser guard未改。Namespace retained read以480byte/240component固定栈迭代处理，from_checked仅遍历受检有限 mount/object（manifest最多256），无新sort或递归。Assembler/PM cursor与provider pump为迭代控制流，无预算抬升。

既有 alias-drift 测试追加四种真实 Namespace count/module alias 变动：保所有旧方法/反例和原计数，验证新来源不能默默继承旧bound。候选未写回或执行，旧失败记录和父142checkbox保持；实际ELF callgraph/Native13原预算及Guest门仍待同源执行。此项只为完整主链producer解除已证实的来源阻断，不处理无关架构债务。


## Native25 主链生产首拒与有限策略修正

原 full producer 在 native25-full-producer-v1 实跑一次（220.324s，RC1）。host producer、root profiles 和13个 Native 编译调用成功；第16个 prepare-kernels 返回 SYSTEM roots rejected: InvalidArtifactProfile。Kernel、assemble-source、HS、Native 静态预算与 Guest 未运行。原失败、15个成功调用及全部原日志保留，不将 Native 编译成功记作预算或主链运行 PASS。

当前 shared NoBulk 策略要求含 Buffer 的规则只能有一个附件，实际 Namespace Read 是 Start/Own、inline2、descriptor1，带 Buffer Borrow READ/budget0/depth0 和 Namespace Borrow NONE/budget0/depth0；120-byte descriptor 包含头与附件，不等于15个 descriptor words。本修正仅承认此结构，泛用 NoBulk 规则和真实 Kernel publication/provider/grant 校验不变；原 canonical codec 增加 round-trip 正例及20种结构变异拒绝。source fingerprint 同步，排序算法、容量、预算不变。

完成记录 verifier 另有静态预期错误：该普通 consumer 没有发布 provider 或使用 Device，普通 StartCommit 沿原生命周期保留 ipc_reclaim_required=false，完成记录应为 canonical IPC None。校验改为 marker0和20-byte零尾部，synthetic 正例去除伪造 Some，保原负例并增加同身份 Some及None非零尾部拒绝。原1280-byte、process/AS/backing、status1、Device None和ACK门不变；未向 Kernel 制造额外 IPC 回收义务。此前60个Python unit仅为旧 oracle 结果，后继须重跑，不作 Guest PASS。

consumer ELF页数与声明8-page资源限制的差异不是本次已观测的 admission failure。当前实际 MM 仍按父 workspace memory policy收费，per-instance ResourceLimits 的布局接入缺口单独留待资源策略项处理；本主链不调高声明8。142 checkbox与父项状态保持不变。

Catalog/helper evidence collection correction: the original runner stripped lib from the top-level Cargo artifact debug/libpackaging.rlib, so its first libraries.json recorded packaging dep_info=null. The actual existing debug/libpackaging.d was saved as a named supplement, matched to the same Cargo message and rlib pin. Original receipts were retained; no build or helper call was repeated. This is a collection error, not a product defect. Append this correction to the existing Native Namespace mainline OpenSpec evidence in the final evidence update.



## 窄策略回归首轮执行

namespace-policy-diagnostic-v1 使用H原Cargo消息对应的公开packaging/shared rlib，真实原规则 well_formed=false、canonical=false（attachments2、inline2、descriptor1）。W候选写回后 shared策略8测试实跑7PASS/1FAIL，新测试fault8把唯一Buffer改为Namespace，形成原泛用NoBulk允许的两个非Buffer附件；这是新增负测oracle错误，不应扩张生产拒绝范围。有限修正保留生产谓词，仅把fault8改为Buffer+File错误第二kind，保所有其它case与原失败日志；原60Python和12sort当次未运行。后继需要重跑三项。

shared Rust source已变化，旧corpus provenance的rust-source-inputs.record不能代表本次来源；后续须原四corpus流程重建与17pair、83差分、原catalog helper及四派生binding，再启动新的原fullproducer。未运行的native25-full-producer-v2请求作废保留，不执行。


## 窄策略修正后实际回归与同源产物

namespace-policy-fix-v2 三项实际运行均RC0：shared InvocationPolicy原7项及新增精确Namespace回归共8 PASS，原verifier60 PASS，原sort12 PASS。W1 fault8首失败保留；未扩张生产NoBulk边界。独立审查指出W1/W2 composite的原52 actual_subset部分after仍旧，已在native25-fixture-production-v2/post-composite-v2.json作纯metadata勘误，旧文件保留，source718 projection不变。

原corpus四流程fresh-v2各执行一次成功（14.955/11.099/3.781/0.311秒），17对公开产物逐字节相同；83个候选中32差异in-place安装，51相同未写，原inode/mode/flags保持。Root三个约定fixture只stat；生成candidate可以hash，旧对照pin来自原P1安装记录。Native-notes仍是历史parser-only v24样本，不作为提升后的执行程序。

原catalog/helper三调用fresh-v2全部RC0（4.844/0.275/0.556秒），helper源2928字节完全原样，仅输出公开四绑定和roster，Source1004字节在原编译checker内部处理。top-level libpackaging.d采集路径已在新runner修正，原H1 collection错误与supplement保留。本次四32-byte绑定及catalog268字节来自H2事实；mask四数组后C3其余字节完全相同，固定domain/roster/roles/limits均不变。之后原fullproducer须使用这一冻结继续，仍无Native静态预算、Kernel/Guest或正常退出/D90 PASS。


## Native producer PASS and focused Host first failure

Original full-producer-v3 completed all 20 calls (266.076s, RC0), including both Kernels, assemble-source and HS. Original Native static budgets passed for 13 roots/15 executions; completed716 matched J2/P2. This does not certify Guest or normal exit. First actual focused Namespace3 run returned RC101: all three tests stopped at the same newly added boot_generation_m1_caller_tests.rs:99 assertion, expected PM initial handles5 versus actual checked blueprint11. Namespace was not exercised. Original executable, .d, requests, logs and return code remain in native25-host-mainline-v1.

The original machine and shared slots specify ProcessSelf0, child Permits1..8, Clock9 and Start endpoint10: exact count is root_count+2=11. This finite correction changes only the new test oracle and message; root_count9, Assembler8, production profile and capabilities remain unchanged. Kernel cfg(test) source is outside the corpus runtime-native/shared collector, so P2 remains current. The full producer's716 snapshot includes this test file, requiring a fresh full producer before Guest. Focused Host tests first use the v3 Source whose production/profile inputs are identical, with exactly this one cfg(test) source difference explicitly checked.


## Host-v2 Namespace staging fixture correction

Focused Namespace3-v2 returned RC101 (121.193s including compile; actual92.98s). All cases passed ProcessSelf Stage at4845, then Namespace Stage at4847 returned InvalidDescriptor. The initial working note incorrectly attributed4847 to the first Stage; independent review corrected this before any further source change. The new helper encoded words=[namespace_slot,1] for one Namespace Move, but original parse_start_stage_handles requires word_count==attachment_count, and the existing shared encoder uses exactly one slot word (80-byte descriptor). The finite fix removes the extra count word in this cfg(test) helper only. Production parser/codec/grants and all old negative assertions remain unchanged. Old-v2 executable/.d/raw logs and failure are preserved. First the healthy read case is run alone to avoid repeating expensive fixtures while locating a mainline failure; final3+1+1 remains required. The only v3 producer716 differences are the two explicitly identified cfg(test) files; P2 provenance stays current, and Guest requires a fresh full producer.


## Actual Namespace Start commit rejection

Healthy Host read-v1 reached PM pair staging and StartCommit, then failed at production_runtime.rs:10264 with UnsupportedOperation during final Start revalidation (58.944s including compile, actual30.51s). The typed prepare path already selected validate_namespace_start_prepared, and inner revalidate_prepared_invoke_start_mode already resolves the exact live Namespace grant and backing Endpoint. Its outer revalidate_prepared_invoke_start still unconditionally applied the generic control predicate, which only accepts Buffer Borrow followed by Source Move, rejecting the real Namespace Borrow before the typed inner revalidation.

This finite production fix selects the existing Namespace predicate when the retained endpoint capability actually has Namespace kind; all other calls keep the original generic predicate. The unchanged inner path still checks table snapshots, actual grant/revocation, Namespace-to-Endpoint identity, publication/provider and admission. Runtime and IPC commit both use this same repaired revalidation. No new token, authority, NoBulk rule, guard exception or capacity. Kernel ipc_core is outside the existing Native13 sort source closure; its pin is not in that checker, so no artificial pin is added or replaced. Kernel resource gates remain separate. Kernel-only changes do not alter P2 consumer provenance. Host functional tests use the explicitly pinned v3 Boot Source fixture and newly compiled Host Kernel; they are not a same716 Guest or budget proof. A new full producer is required before Guest.


Healthy-v2 passed Namespace Start prepare/commit, then actual provider Receive preflight returned Ok with no encoded envelope (first panic at Namespace test258, RC101, actual31.85s). The test now asserts the existing public prepared outcome and terminal KernelStatus enum list before decoding. This is a read-only cfg(test) observation through the existing prepared_slot/request_releases accessors, no new production observer or private layout dump; it distinguishes delivery, empty queue and prepared transport rejection without fabricating an envelope.


## Receive transport rejection and revocation domains

Healthy-v3 actual public prepared outcome was WouldBlock with terminal statuses=[StalePermit] (RC101; actual31.41s). This distinguishes a prepared transport rejection from a successful delivery or missing queued request. Static tracing confirms CallContext.revocation is copied from InvocationBinding.revocation=request.invocation_revocation, minted by Runtime for the Invocation observation. Namespace current revocation follows the actual inner Endpoint. namespace_scope_binding incorrectly compared these different domains for equality.

The finite fix removes only that cross-domain equality. The exact published Namespace Borrow grant is still checked with grant.permits against current Namespace source revocation; pending Invocation/call, exact Borrow/raw/rights, provider/view owner, origin/target, endpoint epoch, audit/interface, operation and deadline checks remain. Invocation stamps are not rewritten. The genuine test asserts that the actual two stamps differ and still requires Receive/Reply success, providing a regression for this domain distinction. Old actual failure evidence is retained; Kernel-only source changes do not invalidate P2's runtime/shared provenance, while Guest requires a fresh full716 producer.


The first domain-regression build (healthy-v4) returned RC101/E0433 because the new test referenced InvocationAuthority without its owner path. No test ran. The finite correction qualifies crate::invocation::InvocationAuthority; production code is unchanged and the failed compile logs remain intact.


## First actual healthy Namespace Host PASS

healthy-v5 executed the existing genuine healthy-read case with RC0: 1 PASS/0 ignored/1637 filtered, actual31.28s (55.479s including compile). It passed actual factory/weak replay, PM pair staging/StartCommit, dynamic System current, Namespace Start/Receive/DescribeBinding/Reply, Wait/TakeResult/Close and normal Exit/D90 backing callbacks. It also proved the actual Invocation and Namespace revocation stamps differ while normal delivery succeeds. This is Host behavior with the pinned v3 Source fixture and current compiled Kernel; it does not run the real Native consumer/provider ELF or certify Guest, the owned-Namespace D90 case, AuditCapacity or PM pair rollback. Those remain required.

The next frozen source runs complete3+1+1 and a new original full producer before Guest. Original current Kernel resource roster is54 runtime roots plus separate bootstrap and restore domains, total56 per side; the earlier review shorthand53 was inaccurate. Native13 static budgets do not certify these Kernel domains or16-ELF cost/HS runtime peaks. Parent142 checkboxes remain unchanged.


## Complete focused Host and static resources; actual Guest first failure

Host-mainline-v3 executed all3+1+1 cases successfully: Namespace3 actual93.41s, PM pair stage61.46s and staged-loss rollback127.14s. This includes owned-Namespace D90 and actual typed AuditCapacity. PM rollback still does not certify the dead PM source's final Namespace Close or whole-generation physical tail. New original full-producer-v4 completed20 calls in276.151s/RC0, original716 facts matched the frozen source, and Native13 static gates passed. Original dual Kernel gates each passed54 runtime roots plus bootstrap1 and restore1, with16 public ELF comparisons against preceding Native25-v3. Runtime max248448<=507904, SYSTEM/NORMAL bootstrap64224/64064<=65536, restore0; no runtime/HS peak claim.

Actual first Guest-v1 returned FAIL (GDB1, no timeout, inputs stable, verifier220.054s): kernel placement, nine canonical Ready pairs, then failure reason entered stop; no ordinary consumer event. Old run/raw/observer/logs/receipt stay intact. No Guest, /app+/deps or M1 PASS is claimed. To locate this real stop, only the Namespace observer gains a bounded last64 public CapInvoke request/return wire ring and stop architectural PC/RA offsets/current public frame registers. No descriptor payload, StartupData, business argv/env/provision, opaque Source/raw or private Rust layout is inspected. Original acceptance checks and non-Namespace observers remain unchanged; on success the diagnostic context emits no extra event. The verifier Python is outside original producer716, whose Rust/source inputs remain identical, so the same current full-v4 artifacts remain valid for a fresh Guest run.

The first complete six-profile gate stopped at Shared: actual541 tests,533PASS/8FAIL/0ignored/0filtered; later five profiles did not run. Old stable-libtest collector reported tests0 because it only parsed JSON events; original raw text is authoritative and retained, with a named collection supplement pending. The eight failures are topology golden, three interface-contract framing, three package-manifest framing/contract and one Namespace factory negative oracle. They remain unresolved while Guest mainline is prioritized. No parent checkbox changes.


## Guest-v2 PM pair routing rejection

Actual Guest-v2 returned FAIL after225.937s (GDB1, no timeout, stable inputs), with placement and nine Ready pairs followed by entered stop. The bounded public wire ring shows successful Namespace factory5, then the Assembler PM Start operation1/Start/inline0/attachments2 with a200-byte descriptor returning InvalidDescriptor11. No descriptor/business/Source/raw/private-layout bytes were inspected. Architectural RA offset0x16ad40 identifies the later ordinary-process-exit stop, not the original rejection.

The real descriptor encoder and lifecycle parser agree on11 plan words, two Move attachments and200 bytes. The outer C4 service routing gate still required the old one-Permit count1; its received-request shape also retained zero descriptor words/count1. This deterministically rejects the observed request before PM Receive. The finite fix sets the PM shape to the existing Core plan11 words and exact two attachments at both routing gates, preserving all other providers. The genuine Host pair helper previously entered below this routing gate; it now asserts actual outer Start admission and canonical request admission, with malformed attachment0/1/3 and old word-count/count rejection. Kernel-only changes preserve P2 runtime/shared corpus provenance; a fresh full producer is required before a new Guest. No Guest PASS is claimed.

Collection correction: the preserved full-v4 Shared stdout has541 unique tests,533PASS/8FAIL/0ignored/0measured/0filtered, matching its libtest summary. The offline collection supplement native25-host-full-v5/collection-supplement-shared-v4-v3.json corrects the old runner's tests0 field without rerunning Cargo or altering old evidence. The factory_descriptor_is_exact_and_typed failure is its first positive roundtrip, not a negative oracle: a Shared codec valid-word-range defect is confirmed, while Kernel uses a different dynamic slice and Guest causality is not established. The other seven failures also remain individually unresolved; prior broad oracle wording is superseded here. Shared fixes remain deferred behind the Guest mainline.


The first PM route regression build returned RC101/E0433 after11.206s: the new assertions used RootRoleId without its lifecycle path. No test ran. The finite correction qualifies the two references as crate::lifecycle::RootRoleId; production routing remains unchanged, and original failed stdout/stderr remain preserved.


PM route-v2 compiled and executed one test, failing before the new routing assertions at source_caller_tests824: the genuine Namespace binding returned OperationDenied (actual29.74s,53.533s with compile). These two PM pair tests still requested the existing one-slot child fixture; lifecycle Namespace birth correctly requires resource_budget>=2 for the ProcessSelf/Namespace pair. Only those two calls now select the already existing staged-child fixture (ceiling3 within the unchanged machine ceiling16), matching the genuine formal pair fixtures. General one-slot fixtures, lifecycle guard and all production capacity stay unchanged. The prior failed executable/.d/logs remain retained; the route assertion itself has not yet run successfully. The unexecuted full-v5 request is retained as a superseded draft pending a new source freeze.


Route-v3 passed the Namespace birth and new actual outer Start positive/negative assertions, then the new canonical request assertion failed (actual27.91s,60.112s with compile). The assertion incorrectly guessed the Assembler role from the full C4 array at local M1 index8, yielding role9 instead of the actual checked M1 Assembler role11. The assertion now reads both roles from the actual ledger runtime_root_role at local8/0. Production gates and policy are unchanged. The old first failure remains retained, and the unexecuted full-v6 draft is preserved rather than executed against stale metadata.


## Guest-v3 live PM envelope projection rejection

Full-v8 completed20 calls/RC0 in277.340s, original716 matched Fv5, and Native13/15exec passed. Dual56 Kernel/16-ELF costs againstA4 passed20.071s (runtime248448, bootstrap64224/64064, restore0, BSS30908416). Route-v4 Host passed1/0ignored/1637filtered in29.30s (55.900s with compile), covering the two actual root-routing gates and original history closure. These are finite facts.

Actual Guest-v3 still returned InvalidDescriptor11 for Assembler PM operation1/Start/inline0/attachments2 descriptor200 after nine Ready pairs (228.728s, GDB1, no timeout, stable inputs). No consumer event or Guest PASS. Original failure evidence is retained. The next production projection in prepare_formal_ordinary_invoke_bulk_publication_in_place filled handles only for count1, leaving both PM Move slots INVALID. Its synthetic generic envelope also used deadline(1,1), inconsistent with PM rev2's exact Core plan deadline. Both old projections reject a valid pair.

The finite fix checks the existing typed proof and actual two Move object/rights records, preserves lifecycle revalidation, projects both original caller source raw selectors and the actual retained deadline, then runs the unchanged strict PM decoder. This is a precommit structural projection; actual Receive still creates provider-local handles through the original reservation. Other C4 single-attachment resolution and MM synthetic helper calls stay unchanged. The existing publication method gains cfg(test) visibility. The genuine formal pair helper now reuses the full existing Runtime preflight/publication/commit aggregate instead of manually rebuilding the narrower IPC transaction. Read-only inventory confirmed all callers restore actual Assembler current in healthy Active; Unhealthy/revocation occurs afterward. No new helper, authority, budget, codec relaxation or runtime entity. SDK/shared corpus provenance is unchanged; a new full producer is required before Guest.


## Actual Guest-v4 timeout and bounded public progress diagnostic

Full-v9 completed20 calls/RC0 in372.473s, original716 matched this freeze and Native13/15exec passed. Host-mainline-v4 complete3+1+1 passed with the actual full Runtime aggregate: Namespace3 actual97.69s, pair-stage105.17s, staged-loss184.98s. Fresh A9 dual56 Kernel/16-ELF costs againstA8 passed. The known narrow Host scope and unproved dead-PM final source-table Namespace Close remain unchanged.

Guest-v4 returned RC124 at the original300s limit (actual300.282s, inputs stable), with nine Ready pairs but no Namespace/consumer acceptance event, no entered-stop event and no failure-context record. This does not prove PM Start succeeded or any specific stall cause. The timeout and original files remain retained.

Only the Namespace observer gains a separate bounded diagnostic file, outside acceptance events/reducer. It arms at the first Assembler PM Start wire and observes architectural U-mode ECALL cause8 at the delivered ELF's exact formal_dispatch_entry symbol. It records public syscall request/return registers and SEPC for PM, Assembler and Namespace consumer frames, skips Clock and interrupts, retains at most64 calls, and performs at most256 atomic snapshot writes. Entry is persisted before return so a blocked call survives timeout; WaitControl is included through the shared public dispatch. No descriptor payload, StartupData, business argv/env/provision, opaque Source/raw, key or private Rust layout is read. The original success predicates, event stream, timeout300, producer arguments and non-Namespace observers are unchanged. Both edited sources are outside producer716; the current A9 artifacts remain valid for a fresh Guest after original Python regression.


The v1 original60 Python tests and synthetic public-frame probe passed, but review identified unbounded extra breakpoint stops despite bounded writes. Before any new Guest, v2 keeps the additional dispatch breakpoint disabled until the existing capability hook sees the exact first Assembler PM Start. It disables that breakpoint at256 writes or1024 extra trap callbacks, records the stop reason and hit count, and stops return sampling. Thus Clock/interrupt filtering cannot keep adding debugger stops after the sample cap. The final64 describe only the bounded sampled prefix, never the entire run after sampling stops. Original observer breakpoints and all acceptance predicates remain unchanged. The same finite fake-frame probe is extended for both disable limits; no new Root test/product entity is introduced.


## Guest-v5 first PM Snapshot rejection and healthy route repair

Guest-v5 reached the original300s timeout (RC124, actual300.242s, inputs stable) with nine Ready pairs and no consumer acceptance. Its bounded public prefix records Assembler PM Start success, actual PM Receive of296 bytes and StartPermit AcquireTargetProcess success. The next PM ProcessSelf Snapshot of72 bytes returned UnsupportedOperation5 before StageSelf. The prefix reached1024 extra trap callbacks and stopped sampling; it does not describe the remainder of the Guest run. Original timeout, traces and receipts remain retained.

The existing PM blueprint already grants ProcessSelf Snapshot. The RV64 PM capability router omitted both Snapshot and Buffer Close, required twice by the real72-byte Self and80-byte Namespace staging descriptors. This finite fix sends only healthy PM unmatched requests to the existing MM-basic dispatcher, admits the exact PM ProcessSelf selector to its existing Snapshot prepare/dispatch, and permits only Buffer Close for PM. Exact current publication table, current-process copy permit, lifecycle/thread/AS checks and canonical control/close validation remain unchanged. MM selector and AddressSpace behavior are preserved; terminal-only PM does not gain these calls. No new handler, root, grant, capacity, profile, ABI or SDK change. Kernel-only provenance leaves the original P2/H2/J2 SDK-derived artifacts current; fresh original full producer and dual56 Kernel/16-ELF gates precede a new actual Guest.

After the Snapshot failure the sampled PM aborted its Permit successfully, then Namespace Close returned UnsupportedOperation5. That separate failure-cleanup route also needs exact PM provenance; the generic ordinary-root classifier deliberately excludes PM. It remains recorded debt behind healthy mainline progress and is not a dead-PM final handle-table Close proof.

Diagnostic evidence correction: synthetic probe-v1 tested interrupt filtering only while unarmed. The retained target-only probe-v2 also checks the armed interrupt branch, with no Root code change or Guest rerun. Both caps, first PM Start arming and public-frame restrictions pass. This does not turn any timeout into a Guest PASS. Parent142 checkboxes remain unchanged.


## Guest-v6 real StageSelf success rejected by PM decoder

Full-v10 completed20 calls/RC0 in230.947s with same original716 and Native13/15exec PASS. Fresh dual56 Kernel/16-ELF gates passed18.994s at unchanged limits; all54 per-root depths equalA9. Snapshot3 actual tests passed. The first scripted PM attempt selected an m1-boot profile whose target tests are cfg(not(m1-boot)), resulting0 executed/27filtered and a preserved first_failure. Corrected c4-only PM three exact tests each passed1/32filtered; these scripted tests do not certify RV64 routing.

Actual Guest-v6 timed out300.241s (RC124, stable inputs,9Ready, no consumer acceptance). The bounded public prefix proves PM Snapshot72 succeeds, then the first StageSelf succeeds with wire[0,1,0,0]. PM repeats that exact StageSelf and gets InvalidDescriptor11, closes Buffer and Permit successfully, then reaches the known Namespace Close Unsupported5. Sampling stopped after1024 trap callbacks,20 calls/39 writes; the remaining run is not sampled. Original evidence is preserved.

The production Stage leaf returns the cumulative number of staged entries: genuine existing Kernel tests assert Self[0,1,0,0] and then Handles[0,2,0,0]. PM wrongly uses expect_empty for both, retaining a successful call as NonCanonicalSuccess. Its existing scripted happy test also feeds incorrect empty Stage results. This first finite test-only correction supplies the real1/2 result schema to that same original test so the current decoder must fail; production is unchanged pending the observed regression. SDK/shared/Kernel and original sort checker stay unchanged. process-manager.rs has no sort fingerprint in that checker, so there is no pin to replace or invent. Namespace failure cleanup remains separately unresolved. Parent142 checkboxes stay unchanged.


The corrected real1/2 mock executed the original happy test against unchanged production and failed exactly at NonCanonicalSuccess (RC101,0PASS/1FAIL/0ignored/32filtered,3.335s including compile). Original executable, .d and logs remain in native25-host-pm-count-red-v1. This observed regression precedes the decoder repair.

The finite production repair accepts only exact cumulative Self[1,0,0] and Namespace[2,0,0] successes. All other successful words remain NonCanonicalSuccess with the same pending call/descriptor/source custody; known Kernel failures keep the original abort/descriptor-close path. The existing happy test now feeds the actual schema and also exercises both Stage phases with empty/opposite/too-large counts, each nonzero reserved word, and unknown status before the same exact call succeeds. Only canonical Namespace success clears namespace_in_source; existing known StageSelf failure cleanup remains unchanged. No new test method, helper, SDK API, Kernel replay change or budget. The current ABI document records the existing cumulative schema. Fresh full producer/Native13 and dual56/16-ELF gates still precede the next actual Guest; no success is inferred from these edits.


## Actual Guest-v7 consumer entry and observer copyout failure

Full-v11 completed20 calls/RC0 in228.528s with current716 and Native13/15exec PASS. Fresh dual56/16-ELF costs passed18.538s, max runtime248448/bootstrap64224 and64064/restore0 unchanged. The real-count regression passed within the full PM c4 run, which remains27PASS/6FAIL/0ignored/0filtered (RC101). The six older fixtures disagree with current staging, fixed plan epoch or Namespace failure cleanup and remain individually pending; the original complete failed profile, roster, executable and .d are retained, not relabeled PASS.

Actual Guest-v7 returned FAIL after221.557s (GDB1, no timeout, inputs stable), with9Ready and real consumer Namespace calls. The bounded prefix now proves Self count1, Buffer Close, Snapshot80 and Handles count2. A new dynamic frame successfully describes its Namespace grant, snapshots the public /app path and120-byte Read descriptor, starts Namespace Read and receives an Invocation, then closes the descriptor. Assembler subsequently receives the request successfully (232 bytes). The observer then fails with MemoryError at that Receive output user VA; no Read/exit/Completion PASS is claimed.

The Namespace observer incorrectly read the user output VA at restore after the production uaccess success path had cleared SUM. The delivered RV64 copy ABI already supplies exact kernel buffer, user VA, length and direction, with an existing ELF-bound success hook. This finite observer repair captures only the existing selected public Namespace outputs through that hook: direction1 kernel input bytes after successful copy, bounded by the public output range, including revision/body/final-revision segments. At return, only fully covered bytes within the public success count are emitted; failure supplies no invented bytes. Snapshot direction0 retains its exact single-copy checks. No user-VA debugger read, SATP/CSR write, private Rust layout or expanded business-data scope. Internal coverage is removed before emitting the original event schema; reducer, success predicates, original300s and other observer scopes are unchanged. Both edited paths are outside original716, so A11 remains the current Rust/Native/resource artifact source. Original Python tests and a bounded fake-copy regression precede another actual Guest.


Before any new observer execution, adversarial inspection found the provider WouldBlock early return would bypass the new copy-hook teardown. The v2 finite correction moves that same teardown immediately after the original event emission, before provider Receive/ACK/cursor branches. A known empty Receive now releases the active observation and disables both extra copy breakpoints; a later cursor can arm normally. No Guest used v1. The bounded copy probe must cover this early-return path as well as segmented success, missing coverage and wrong direction/ranges.


## Actual Guest-v8 response Buffer Read rejection

Observer copyout-v2 original60 Python tests passed (RC0,2.281s). The target-only copy probe passed segmented revision/body/final-revision, coverage/range/identity/direction rejection, failed status and WouldBlock rearm checks. Its v1 zero-user-read field was constructive whitelist evidence; retained v2 explicitly counts across all fake contexts:8 kernel reads/0 non-kernel attempts. Negative helpers prove rejection without pinning every exact exception reason. The original4 bounded-progress functions have identical AST to the previously validated v2. No Rust rebuild was needed for these observer-only changes.

Actual Guest-v8 timed out300.252s (RC124, stable inputs,9Ready). It captured515 public Namespace calls and one Wait, without ProcessExitDeclare/Completion. The first Read now passes provider Receive232, DescribeBinding, path Buffer Read16, response Snapshot64/descriptor72, Reply Commit and client terminal Wait/TakeResult56. The next client response Buffer Read64 returns OperationDenied7 (sequence13); later empty Assembler Receives do not establish a second Read or normal exit. Original full evidence is retained.

The RV64 Buffer Read leaf first validates the immutable-Control capability, exact READ grant/revocation, zero-budget permitted use, finite deadline and range. It then incorrectly requires every current execution to be an active BootRoot. The outer caller already accepts healthy dynamic System content execution; the inner BootRoot lookup cannot find that actual ordinary child. This is a confirmed independent blocker; the public status alone does not exclude every earlier preflight cause. The finite repair selects the existing exact healthy dynamic-System content provenance for System subjects, preserves the original ledger gate for BootRoot and all non-C4 behavior, and retains current execution and writable-uaccess checks before copying. MM remains on its old BootRoot path; using the content helper unconditionally would incorrectly reject MM. No grant/budget increase, new helper, owner, registry, ABI, SDK or data-copy change. The original control-read adversarial test and fresh original full/Native13, dual56/16-ELF and Guest gates follow.

### Separate confirmed observer scheduling debt

Receive success can explicitly readiness-preempt after successful user copy and before restoring its source frame. copyout-v2 still retains one namespace_uaccess_frame until that source restore; another selected frame could trigger a false nested/wrong-frame failure, and unselected uaccess must not be treated as that source copy. This is confirmed by the production preemption chain, not reproduced by Guest-v8, which reached the real Buffer rejection. Follow-up should reuse namespace_pending[frame].capture and a synchronous copy tuple carrying its frame, with an interleaved source/target probe; it is not mixed into this product fix. Existing failure-cleanup Namespace Close, Shared8 and the PM six fixture failures remain pending. Parent142 checkboxes stay unchanged.


## Actual Guest-v9 normal exit and post-exit progress scope

Full-v12 completed20 original calls/RC0 in227.825s with source716 stable and Native13/15exec PASS. Fresh dual56/16-ELF costs againstA11 passed18.195s at the unchanged limits (runtime248448/507904, bootstrap64224/64064<=65536, restore0, BSS30908416). The existing Host immutable-control-read test passed1/1202filtered; it does not execute the RV64-only branch. Independent review verified the finite source/resource and public Native artifacts. Original20 individual receipts have RC0; their40 raw logs exist, but those per-call receipts do not carry expected stream pins. The outer wrapper logs and Native30 execution streams have independently matched their recorded pins.

Actual Guest-v9 used A12 and the unchanged original300s parameter, reaching RC124 (actual300.249s, wrapper300.998s, inputs stable), with9Ready,540 public Namespace calls,2Wait observations and1 ProcessExitDeclare. Both TakeResult56 succeed; both client response BufferRead64 now return[0,64,0,0]. Client Buffer/Invocation closes and same-Namespace Close succeed, followed by actual child ProcessExitDeclare status1/requested_reason0. This verifies progress beyond the old dynamic-read rejection; it does not certify completed D90, final content-reducer success or Completion/ACK. No PM ReadCompletion/ACK or final mainline marker appeared before timeout. Original receipt/events remain retained. A stale A11 placeholder label in wrapper-v10 draft metadata does not describe the executed input: its actual runs request argv and original verifier request use native-v12. The executed request is preserved with a named target-only clarification, not rewritten.

The Namespace provider already transitions known empty Receive to WaitEndpoint and updates the returned readiness sequence. Repeated empty Receive alone therefore does not prove a missing park or a specific scheduling cause. The prior bounded public-progress sampler stopped during PM staging at its1024 extra trap callback cap; that sampled prefix cannot explain post-exit PM Observe/Progress or Assembler Wait returns.

This necessary observer-only diagnostic reuses the same single sampler, moving its arm point from the already-proved PM Start to the strictly checked actual child ProcessExitDeclare hook. It preserves64 retained public calls,256 atomic writes,1024 extra trap callbacks, original frame/Clock/interrupt filters, and stop/disable behavior. No second window, private object/layout/payload read, product/ABI/budget/timeout change or acceptance event/reducer change. The prior PM Start snapshots remain immutable historical evidence. Both observer paths remain outside producer716, so A12 and its resource proofs remain current. Original60 Python tests and a fake-public-frame probe precede one fresh Guest. Shared8, the PM six fixture failures, failure-cleanup Namespace Close and the separately recorded unobserved copyout interleaving debt remain deferred behind this mainline. Parent142 checkboxes stay unchanged.


## Actual Guest-v10 post-exit window and missing PM observer entry

The exit-anchored observer passed original60 Python tests (RC0,2.130s), the fake Exit-hook sampler probe and the current copyout probe (8 actual fake-kernel reads/0 non-kernel attempts). Exact AST review retained the original Exit u32 validation, duplicate handling, events and reducer. Historical PM-Start probe bytes were restored to their original5599/983ec3206d3ffed8d43cb043d1cd55490b525e0fd344c23fbe9564150dde6409 after an accidental target-only draft overwrite; its receipt was not rewritten and target metadata was not continuously unchanged.

Actual Guest-v10 again used A12/original300s and timed out RC124 (actual300.245s, wrapper301.196s, stable inputs), with9Ready,532 public Namespace calls,2Wait observations and1 child Exit request. The sole post-exit diagnostic window recorded5 calls/10 writes, then stopped at1024 additional trap callbacks. It shows Assembler descriptor Close success, Receive WouldBlock, WaitEndpoint(expected0) success[0,0,4,0], another empty Receive, and WaitEndpoint(expected4) with no sampled return before the cap. This does not establish PM absence, missing provider park, committed D90 or a product-side reclaim stall; original complete artifacts are retained.

Static trace inspection then found a definite acceptance-observer coverage hole. The ordinary extension installs only MM-basic and ordinary capability entry breakpoints. Namespace PM completion filtering and copyout logic already exist, but no breakpoint enters them from formal_handle_pm_capability. Actual PM Observe/Progress/ReadCompletion/ACK requests route directly through that separate handler, including its own reclaim branch, without passing either installed capability entry. The actual A12 public Kernel ELF contains the unique formal_handle_pm_capability symbol at offset0x15bfd0. Thus absence of PM completion events in prior Guest traces is not evidence those requests did not execute.

This finite repair binds that existing symbol only in native_namespace_mainline mode and installs its callback alongside the existing Namespace entry hooks. The callback reuses its existing pre-Ready guard, exact actual PM-frame/Process-operation filter, public completion1280 copyout and original restore/ACK reducer logic. No acceptance predicate, event schema, product code, ABI, budget, timeout, second sampler or new authority is added. The earlier bounded diagnostic remains unchanged with its honest sampled-prefix limitation; removing its broad dispatch breakpoint is separate and unnecessary if this confirmed missing entry resolves the mainline. Both original60 regression tests and current copyout/entry-hook probes precede the next same-A12 Guest. No D90/Completion success is inferred from source presence alone; parent142 checkboxes and the deferred local debts remain unchanged.


## Actual Guest-v11 complete public tail and two reducer errors

The PM entry repair passed original60 tests (RC0,2.102s), current copyout probe (8 fake-kernel reads/0 non-kernel attempts) and an actual-registration synthetic probe: namespace_entry installs the real PM callback, its pre-Ready guard emits nothing, unmatched PM fallback does not create duplicate pending state, and that installed callback observes Read1280/ACK/a later restore. The latter is a transport probe, not a real D90 or authorization proof. Both public A12 Kernel ELFs independently contain exactly one PM handler symbol; the SYSTEM offset is0x15bfd0.

Actual Guest-v11 then finished without timeout (GDB0,actual225.640s,wrapper226.543s,stable inputs), with9Ready,41 public calls,2Wait,1 normal Exit request and the original post-ACK/mainline-complete/finish markers. Actual PM sequence41 reads1280 bytes successfully[0,1280,9,1], sequence43 ACK returns[0,0,0,0], followed by another real PM restore. The original verifier still reports FAIL: ReceivedInvocationEnvelope is not canonical Namespace Read. All original failure receipts and bytes remain immutable; neither captured tail markers nor synthetic probes replace final validation.

The first mismatch is the reducer's hardcoded received-envelope revision1. Both actual232-byte public envelopes have revision3/header192/interface1/operation1/inline2/descriptor1/attachments2. Shared ReceivedInvocationEnvelope's canonical encoder and decoder require revision3, also inherited by Native25.1; the old hand-built Python fixture incorrectly used1 and concealed this oracle error. The finite correction requires exactly3 and rejects legacy1/2; CompletionRecord v1, Namespace interface1 and result-envelope1 remain unchanged.

After correcting only revision in memory, the same retained trace reaches the next false assertion: the reducer orders provider Reply Commit return before client terminal Wait/TakeResult. The real Reply publication may readiness-preempt the provider before restoring its source frame, allowing those client returns before the provider's return event. The correction preserves Start<Receive<Wait<TakeResult and explicitly requires both provider response-body and descriptor Snapshots before terminal Wait. Existing Receive<response/descriptor Snapshots<Commit-return<descriptor-Close<next-Receive, exact Invocation/Reply/local-Buffer identity, deadlines, immutable content, all client closes before Exit, full typed Completion and ACK/next-restore checks remain intact. Both legal return schedules must pass; a Wait before either response Snapshot and wrong framing/identity must still fail. This corrects the observation order without weakening the capability or content contract.

A target-only in-memory diagnostic applying precisely these two corrections plus that stricter Snapshot-before-Wait edge validates the entire original Guest-v11 trace against its original A12/public-fixture pins, including both exact ELF64 prefixes and typed completion closure. The real public completion reports1 closed thread/1 closed handle, Published address space with15 leaves/15 unique pages/15 scrubbed pages,0 retained pages/attachments/owners/pending and absent IPC/Device attachments. This finite no-Device case is not an HS or whole-M1 resource-peak proof. A new exact source/test freeze, original regression tests and fresh same-A12/300s Guest will establish the final verdict. No original Guest FAIL is rewritten, no product or SDK changes, and parent142 task checkboxes remain unchanged. Deferred Shared/PM fixture corrections follow after the mainline succeeds.


## Actual Guest-v12 strict PASS and subsequent fixture alignment

The fresh original verifier now reports PASS (RC0,GDB0,actual222.536s,wrapper223.424s,no timeout,inputs stable), using A12, original300s and the frozen strict reducer4970ae. Original receipt45666/72d2fc216d385339043de7fa85c4d7dec71defb2fdfceabfa2e1839c9cc2d937 and67-event stream18837/2ad4bb063303302bbb67018c170966186d172d3ee6f2a64ce9cc92ef8ba0dab6 are retained unchanged. The original full reducer validates9Ready, both exact public ELF64 reads and their authenticated identity/deadlines/Move/Close transactions, normal consumer status1, complete Published D90 record, exact PM ACK and another actual PM restore. Independent review matched receipt embedded events and physical completion scalars (1 thread/1 handle closed,15 leaves/15 unique/15 scrubbed pages,zero retained pages/attachments/owners/pending,IPC and Device absent). This closes the healthy no-Device ordinary Namespace mainline only; parent7/8,F2,wholeM1,provider/activeDevice/Unhealthy/Assembler durable consume and HS peaks remain open.

The wrapper-v13 draft root_freeze.status_paths label incorrectly says142, the task-checkbox count. Its actual frozen status snapshot has122 NUL entries and the runner verifies that exact status pin and full state, so the original execution is unaffected. A named target-only clarification records122; original requests/receipts are not edited or rerun for a metadata label.

After the mainline PASS, the six already-recorded PM c4 test fixture failures are aligned with the current contract. Acquire is followed by the existing six Snapshot/Stage1/descriptor-Close/Snapshot/Stage2/descriptor-Close calls before Commit; the same original two-request custody test checks target/process/epoch/count after every step, through Permit Close and Reply. TargetFailed closes the restored source Namespace before replying. Known-noeffect retry fixtures advance attempt ticks within their immutable Core plan epoch; their synthetic ClockEpochMismatch replies do not prove actual clock epoch rollback recovery. Production logic, all test names/roster and unknown exact-call custody rules are unchanged; a test-only call-vector helper avoids duplicating the six canonical requests. Original failed33 profile27PASS/6FAIL remains retained, and the complete same33/2-thread profile follows this new finite freeze. PM test source belongs to original716, so old A12 is historical evidence for the prior mainline; the final combined current candidate will use a fresh original producer after the remaining Shared fixes, without relabeling A12.


The first complete aligned PM33 run returned32PASS/1FAIL/0ignored/0filtered (RC101,7.670s), preserving all33 original names/multiplicities and the failed executable/.d/logs. The remaining target-outcome test inserted the known Namespace Close at queue index6, after its Reply at index5. The actual service correctly calls Namespace Close first. The finite test-only correction moves that one insertion to index5; all production, canonical stage counts, exact retry and per-step custody assertions remain unchanged. The same original33/2-thread profile is rerun, not a filtered substitute.

### Public Completion field semantics clarification

The preceding historical G11/G12 phrase '1 closed thread' describes a boolean inaccurately: completion_record encodes threads_released=true, while closed_handle_count=1 is a count. The public fields are cause=ExitDeclared, actor=ProcessSelf, address-space details=Published and outcome=Reclaimed. Fifteen leaf/unique/scrub page counts, zero retained/remaining/pending facts and absent IPC/Device remain as recorded. The real record and original Runtime typed release/closure/MC-retirement pipeline together support this finite physical tail; the record's binary format alone is not independent physical proof. The original snapshots and Guest receipts remain unchanged.


## PM 完整夹具回归通过与 Shared 对齐范围（2026-10-20）

PM 完整 c4 非 m1-boot profile 的原 33 项测试已实际重跑通过：RC 0，33 passed、0 failed、0 ignored、0 filtered，原 2 个 test threads，2.749515582981985 秒。receipt 为 `native25-host-pm-fixtures-v2/runs-v1/receipt.json`，5272 bytes，SHA-256 `6f2b465e61b51362bc9fd80c1f182c7752fb0d92d7ae4a9cfa958868d1bb0f48`。保留原 27/6 与中间 32/1 失败记录；这只关闭六个过时 PM 测试夹具的回归失败。

Shared 本轮有限对齐使用独立 Python fixture producer 的显式 ABI 25 literal，重建 InterfaceContract 与 PackageManifest canonical golden，并保留旧 ABI 24 拒绝路径和历史拒绝测试。BootPolicy 预期值从独立公开字段 preimage 推导。Factory decoder 修复固定容量 scratch 的尾部误传：精确 13 个有效 word 中，前 2 个为 provider/selector，后 11 个为 CoreInitialPlan；不把 16-word scratch 的剩余 3 个零 word 交给精确 plan decoder。原精确 framing/handle gates 保留，同一测试补充 12/14 word_count 和错误 provider 类型拒绝。

这里只记录实现范围；Shared/六个完整 Host profiles、新 SDK corpus/full producer/Native 资源与 Guest 验收需要基于本次最终 Source 重新执行。此前 G12 实际主链 PASS 仍只绑定此前冻结输入。未据此关闭 parent 7/8、F2、whole M1、active Device、provider IPC 或 Unhealthy 分支。


## 同源 A13 / G13 实际主链通过，完整 Host 回归尚待收口（2026-10-20）

Shared 541 项完整回归及原 sort 12 项均实际通过。Shared receipt 为 `native25-shared-fixture-alignment-v1/shared-full-v1/receipt.json`，166042 bytes / `84de2601930065b19500f8d818dcff31090399f76f621b682d44eb38b61acc55`。P3 原四个 producer 全 RC0、17 组成对字节相等、83 项原位安装中 28 项不同于 P2，55 项相同。H3 原三步全 RC0；新执行重新确认四项 Source/catalog 派生绑定与 H2 相同，J3 patch 为空、两个机器文件实际字节变化为 0，不能描述为本轮改了四个数组。

A13 原 20 calls 全部成功、Native13 静态门通过，716 原 producer 输入事实与最终 freeze 逐项相同，231.653774625 秒。receipt 为 `native25-full-producer-v13/runs-v1/receipt.json`，2833 bytes / `bca841b7c2928b1f4e251ffa544908eebf6efa33693ffbbcb265a2df897d7e43`。双侧原 Kernel 各 54 runtime + 1 bootstrap + 1 restore、16 个公开 ELF 成本门通过；resource-v7 receipt 167548 bytes / `857fedb6c64997aea6344c4e798b425572a281933847937addb11461bff74104`。原预算未变。

G13 在相同 freeze 上实际通过原严格验收：actual 227.276013209 秒，wrapper 228.205159375 秒，RC0、GDB0、非 timeout、inputs_stable。原 receipt 位于外部 `m1-native-namespace-8ecf039f-20261019-guest-v13/receipt.json`，45666 bytes / `cdb8bc0830a2322cf3f87b46f9b498681930a4bc4397358d8519f65c46bd4b49`。9 Ready、两次真实 64B Read、Exit、1280B Completion、exact ACK 与后继 PM restore 由原 reducer 联合验收。Completion 为 ExitDeclared / ProcessSelf / status1，threads_released=true 为 boolean，closed_handle_count=1；Published/Reclaimed，leaf/unique/scrub=15/15/15，IPC/Device absent。此为健康无 Device 的实际闭环。

Host full-v6 保留原失败：前三个完整 profiles 为 Shared541、Package11、SDK80，均通过；Services 完整476为469P/6F/1I/0filtered，其后两项当时未跑。单独 Kernel supplement 的 default 完整1203为1197P/2F/4I/0filtered；SourceCaller 启动1638项后出现多个失败，Root用同一已保存 binary 的单方法诊断定位共同 Namespace factory fixture 的 scope.resource_budget=1 不满足双初始 handle 所需的 >=2。为避免继续重复已确认失败，明确中断该 profile；部分输出保留，无终端 summary，绝不当完整1638项结果。两份 exact diagnostic 各实际1FAIL/1637filtered，只用于定位，不代签完整门。

有限后继修复只校正测试输入与预期：25B 路径的 Segment 长度9；按公开 ELF program headers 重建8个 image windows；完整 ELF Vec 从24576到32768分配 class 导致两项峰值差8192，保留原2688辅助残差、2527请求余量和18*32768物理峰值；provider death 的 EndpointEpoch 与对象 generation/revocation 分域；源码路由测试区分 Namespace Read 与 Endpoint Start；只有实际 Namespace-bearing fixture 采用现有 staged helper，生产 machine ceiling/准入规则不变。全部候选仍需实际重跑，不能将这些定位结论写成全 Host 通过。

已清理两个结束的 Cargo v11/v12 缓存，移除逻辑数据 4,117,932,464 bytes；848个 dep-info、4个 producer executable 和32个外部公开 ELF 均保全并核对。未声称 APFS 物理回收量。下一个现有主链条目是 `ORDINARY-DYNAMIC-COMPLETION-ACK-01` 的 Assembler 持久 consume/确认、typed Close 与行复用；parent7/8、F2、完整 M1、active Device 和完整 Unhealthy 仍开放。


### 剩余两项旧计数与 A15 检查点

测试修复 v1 的原 Services476 已从六失败推进到474P/1F/1I；剩余 emitted_pages 仍写旧9。相同公开 ELF 几何独立给出 consumer10 + provider3 =13，保留整对象与逐页物化的字节全等、RELRO2及 relocation 断言。Scope fixture 修正后 PM exact deadline 方法实际1P/1637filtered（138.980711125秒），同一 Life 方法已越过旧 binding 拒绝，随后在 Receive 槽计数失败。原 Receive 先新建 Reply，再提交2个 Move handle，增量为3；原 +2 少计 Reply。v2 只补这两处测试计数及 MM 源指纹，无生产变更。

A14 尝试使用旧 Cargo target 被原 producer 自身的新目录检查拒绝：RC1、0.033秒、零构建步骤；原失败收据保留，未放宽 producer。随后 A15 恢复原 fresh-target 合同，实际原20 calls / Native13通过，227.356835791秒；receipt2833 bytes / `6b6a442530010d6ee74ca82e7541cc3e98ec2bb1fcd06302dcd554fa47231944`，仍只绑定 v1。后继验证将先确认全部 Host fixture 回归，再构建最终同源 Native/Guest，避免在每个测试计数修复前重复构建。SourceCaller Host 使用显式固定的已认证 A15 输入；最终 producer 的公开输入事实与实际工件需要再绑定核对，不能把已保存 A15 的产出时间或源码事实改写为未来版本。


### rootless D90 夹具接齐原双初始 handle

v2 实际 Services476 = 475P/0F/1I，13.698829417秒；Kernel default1203 =1199P/0F/4I，13.232207334秒，均0filtered。原 exact Life 方法仍1F/1637filtered，但越过 Receive 计数，失败推进到 generic StartCommit 的 OperationDenied。独立源码复核发现 helper 只接收了真实 Namespace+permit，没有实际 StageSelf/Namespace；validate_ordinary_namespace_initial_pair 正确要求原两个 staged grants，不是生产准入缺陷。

本片仅接齐同一测试 helper：真正成功 Receive 且后续要 Commit 的路径经原 owned Stage API 安装 ProcessSelf/Namespace（5/7槽、deadline80/epoch3、原 READ/budget1/depth0）；Namespace Move 保留原 provider escrow，Commit/rollback 决定终态。Stage 返回累计数量1再2，以原 pair validator 检查目标，未把 provider 的 escrow 误算为目标表。generic Commit/replay 与最终 D90 只组合既有 NamespaceObjectRouter，既有 owned 两路径、非 Namespace 路径、早退失败与 AdmissionRevoked 单槽负例均保留。没有生产源或预算变更，所有原测试名单不变。后续仍需实际 rootless D90/完整 Source caller 与最终同源 producer/Guest，当前不声称通过。


v3 原 transferred-owner 模块在编译阶段返回 RC101，未启动 libtest；不能记为零项通过。finalizer 的参数要求原 BootObjectRouter，而且其内部 IPC router 总是把 Namespace 交自身的 EndpointArena。因此 v3 外套 Namespace router 的草稿组合无效。本片仅修夹具：将原 PM/Namespace arena 原样移交 D90，四个槽容纳 PM、Namespace provider 和原最多两个 child providers，替代先前分开的3+2两份容量；相同原 Namespace identity 全程留在同一 owner arena。finalizer 与 BootObjectRouter 接口/生产源码均不变，并直接断言 D90 后该真实 Namespace view 已 Stale。之前编译失败原始日志与 v3 冻结全部保留。


v4 原34项 transferred-owner 模块实际30P/4F/0I、1604filtered，20.405409917秒；先前 LiveProof 路径与其余 rootless D90 路径已执行，完整Source矩阵尚未通过。余下夹具前置分三类：Namespace view 本身也占 EndpointArena 槽，最大实际为 PM endpoint + Namespace endpoint + view + 两个 child provider =5（等于旧3+2总容量）；原 Coordinate Acquire 必须在 Stage pin 之前；关闭 permit 不会关闭独立收到的 Owned Namespace。后继分别改为同原arena5、保留原Acquire返回值并先Acquire后Stage、通过原capability Close单独关闭实际Namespace。所有既有负例、生产SUT与预算不变。该有限机制测试不代签原PM失败清理路径的Native Namespace Close路由，已记录的Unsupported问题仍单独开放。


### A17 / G15 真实主链与完整 Source 首轮

A17 原20步、Native13和冻结716源事实通过，226.910921250秒；原receipt2833 bytes / `221d63fbb10d85b2782d1323b27e519b97a9ead90ea12d0a33bf96e4c5f16bd5`。resource8双侧各54+1+1和16公开ELF成本通过，原预算保持；receipt167548 / `54d0fac1dab6607e716ae0fb3d6a0c791a4f35f1112ef5d4c25e9cea706babaa`。G15在相同v5冻结上通过原严格验收：原229.102753875秒、wrapper230.232823秒，RC0/GDB0/noTimeout/inputsStable；9Ready、两次真实64B Read、Exit/full1280/exact ACK/同PM postACK Restore均由原reducer验收。原Guest receipt45666 / `bf1be4bed3c38a5320e4dce3e63621335d92a0cd7ebeab45bd564e4648f69d57`，只签正常无Device cohort，不签完整M1或全部Host。

完整Host9前五profile实际通过，Source1638自然完成为1617P/16F/5I/0filtered，1193.075107042秒；profile receipt542324 / `4d1c244b1945274b2b432b084005fc55bdd2ebe9417b572515bcbc28e28e73c9`，Root仍稳定。16项失败和所有原始streams保留，不将其描述为PASS或partial。其多数来自测试前置：已Stage的3个AS观察仍用fresh无coordinator接口；5处direct ownedCommit需要原Namespace router及真实pair；PM-loss仅received+invalidation3需在有效LA时先Stage才测后继过期；uncached discovery必须在Stage所需的真实Acquire/Commit后以原typed Close移除本地Coord，保持历史witness并由后继真实Discover重新铸造。相同Host9保存binary的exact deadline实际1F/1637filtered准确落在Stage后旧AS accessor，未进入production Commit leaf。

另两处旧oracle按真实合同校正：Namespace Move花费source槽后，第二Reply可先复用较低空槽，使用原table preflight_issue取得应分配的raw，再保留原旧Reply stale、原新Invocation/Reply/grant及target不变负例；不贴13常量或要求allocator跳过合法低槽。SYSTEM Assembler现已按角色发布Namespace provider，C4 projection测试应精确匹配Shared Namespace tuple且receives=true，原Package6条route与其它拒绝仍保留。本片只修改两个cfg(test)文件和既有记录，candidate83→84/status134→135，Source718同集合/715hash+3stat、SDK122和生产路径不变。后继实际回归、最终producer与Guest仍须据各自冻结记录，不将A17/G15旧源事实改写为新冻结。


### Source 失败用例复测与最后四项夹具前置

v6 对原16项失败方法逐名复测，实际12P/4F/0I、1622filtered，198.898953333秒；receipt8285 / `b8822daa64e81b6a69928690f1a35b74b06ad6d84a7975232cef4b5abbe11a9e`，固定认证A17仅作诊断，不称最终同源矩阵通过。两项active provider IPC的descriptor实际仅编码一个control Buffer Borrow，但header/request误写2；本片恢复1/1，保原Borrow和ProviderDead回收。replacement completion的测试yield helper原固定4轮不能覆盖SYSTEM9现有Ready roster，改用原物理thread-slot容量作有限遍历，生产scheduler与预算保持。

PM-loss仅received+invalidation3真实Stage双grant，D90应退回authority/issuer的两个staged配额，draft与AS/backing责任保持。测试在两个descriptor已创建、Stage前保存完整PM表，D90后精确核整表恢复、原permit unpin及Namespace capability归还，replay与后继parent沿post-abort余额断言；其余六世界保持原值。同时对照同一AS object和MC key，明确lease仍AddressSpaceOwned、未closing/未physically closed且initial backings尚未全部释放；`initial_backings_complete`的实际含义是所有backing条目为空，不能把该谓词为真写成保留backing。只改两个cfg(test)文件及此记录，保持84候选/135状态、Source718与SDK122集合。后继定向4项、最终新producer/完整Host/Guest/resource结果另据实际收据，不重写任何旧失败。


### 最终同源验收与有限交付

最终v7源码冻结 `42584b4905909a8872a849b585a2138bad8d26304d5f163fb95011c529aa657c` 实际完成全部六组Host：3939P/0F/10原ignored，全0filtered；Shared541、Package11、SDK80、Services475P1I、Kernel default1199P4I、Source1633P5I。Source共1638项，777.773030459秒自然完成，原16项失败在这次完整矩阵也全部通过。原Host9所有方法/属性/ignored reason/多重度逐项一致，原失败及其exe/.d/streams保留。最终汇总收据 5650 / `9bb521f7c45e11a36425803d301cc9c955759e89806aee2263deafec348e1e44`；完整Source收据 542252 / `38c8c1ee12bb37471c5886435d50686e72a5c435eb2f1cf9f441ce7a83950ef3`。

A18全新原20 calls、Native13静态证明及716源事实匹配v7，231.561503500秒；收据 2833 / `7f96afab923fd48bc86c4d42c702ac34ba6a7fd69d6a2988dc497f8d7f45a9ba`。Resource9双侧各54 runtime+1bootstrap+1restore及16公开ELF/32 section表通过，原预算保持，相对A17两Kernel BSS均维持30908416 bytes；收据 167547 / `92528c9999f80600e8546155744b78a6b2907113a287eb44c6985758e34af8aa`。G16在同一v7/A18上通过原strict300：原234.870826625秒、wrapper235.974900041秒、RC0/GDB0/noTimeout/inputsStable；原receipt 45666 / `44447e4f3d4e3ac027ca00c6df74ac549e60e35b29162a085df5f92380dc617e`。原observer与verifier不变，67实际events验证9Ready、两次真实64B内容Read、原业务status1退出、完整1280 Completion、精确ACK及同PM再Restore。五份完成身份一致，ExitDeclared/ProcessSelf；Published AS的15leaf/unique/scrub已闭合，retained/attachments/owners/pending为0，IPC和Device均absent。

本片交付Native25.1/Namespace1.1与PM revision2硬切下的真实首ordinary主链：Assembler/MM/StartPrepare → 原两Move → Native PM Receive/Acquire/实际Stage/Commit → required ProcessSelf+Namespace → retained content Read → Exit/D90/完整PM journal接受与Kernel ACK。Rootless原transferred-owner34项已实际通过；最终完整Source也包含并通过其真实Namespace Close、同arena refcount与typed terminal路径。测试SUT、预算与原失败门没有为过测试放宽。所有临时原始产物与详细request/日志/哈希留在target证据；这里保留可提交的范围与实际结论。

后继直接沿现有174补Assembler持久consume/确认 → PM原Coord typed Close → 原journal/cache行复用，复用原RawStore ObjectPut/RefCAS和32行容量。当前PM Kernel ACK仍只是完整RAM journal先接收后的确认，不能冒称Assembler已持久消费。生产provider/sticky、owner-client、dynamic bulk、active Device、完整Unhealthy、父7/8/F2/DYNAMIC及完整M1仍开放，142项checkbox序列保持原样；未插入非必要局部修复或新增parent。
