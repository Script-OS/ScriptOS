# F1 2.1.2：原 Package owner 的不可变内容读取

## 闭环与独立来源

沿既有 Package endpoint、机器 `CatalogBinding`、`VerifiedCatalog` 和真实 revision Ref，向当前受权 SYSTEM assembler 提供 catalog 内 exact PackageRevision 的 winner record、manifest content object 和 provenance 的有界范围读取。请求只携带 revision 与原 manifest object index，不接受 Raw ObjectId、不向 assembler 增发 Package domain 1 的 Raw handle。源输入查询不构成 Assembly、Action grant、LaunchAuthority、Prepared 或 Start。

原 Package 在 Ready 前已按独立 machine catalog、当前 selector trust roster、真实 Ref 与完整 record/mapping/Native/profile/provenance 链核全部 winners。新的读取仍沿同一 owner：先认证 live Receive 的直接 assembler，再从已绑定 catalog 选定节点，读取其固定 winner record，核真实 Ref、record identity/revision、当前独立 provenance trust、完整内容与 storage mappings；没有 later Head/name fallback。调用者请求一个 revision 不能扩大 catalog 范围或建立启动权。输出最多原两页窗口，只有整个所需验证完成才回复 Success。

## 协议与资源

原接口硬切 revision 2 / operation set `0x534f53504b470002`。保留 catalog 操作 1/2，增加 RecordRange 3、ContentRange 4、ProvenanceRange 5；成功回复 `[complete_component_length, copied]`，失败全零，状态编号保持。每个 range 为 1..8192 bytes，checked offset/length 加法；record 上限仍 156000，object index 沿原 manifest 上限。record 上限不是整包或 provenance 总量上限。

机器 provider invocation rules、assembler bulk operation allowlist、本地 kernel wire shape 和跨 workspace 的 transport shape 同源更新；不会只改 user-space decoder 绕过生产 gate。旧 interface revision 拒绝；Observation 正文仍是原 SOSPCV01 bytes。

Package 复用原 allocator、record scratch、64 KiB mapping scratch 和 Raw owner window，临时完整内容沿原 Native verifier 的 `try_reserve`/真实 heap commitment 门。当前 GlobalAlloc 仅在 Ready、active query binding 与 MM/local backing 均 quiescent 时，将已核准 typed allocation refusal 返回为 null；其余 heap 错误仍沿 fail_heap。原 Commit 容量拒绝须 Close/exact abort，取消或超期须整个 request 从未 Start 且 owned snapshot Close/exact abort 成功。MM backing 已绑定同 query outer absolute end/epoch 与 ABI14 OWN_GUARD，有限 grace 仅收束原 request；query Drop 保留 committed backing。实现及 host 边界由独立 [package-query-memory-lifecycle](../package-query-memory-lifecycle/tasks.md) 记录，真实 Native 容量拒绝、Buffer 与后续服务验收仍开放。assembler 使用原两页 Package owner window与 caller-owned scratch；每次 terminal/custody 成功后才 copy，任何 IPC 之前结束 owner-page 的 Rust 借用。record/provenance/object 的总长度、预期 hash 来自已认证的独立 publication/record，不从本次 range reply 自导。

本片 query 的独立 machine policy 在原 `system_boot` owner 固定：一份 record 的所有 content 加 provenance 最多 1 MiB，provenance 最多 64 KiB，整次 query 最多 2048 次 Raw business invocation；单 object 同样受 aggregate 1 MiB 门限制。这三项进入原 Package Ready/机器批准摘要，不能由请求或 record 提供。读取并认证 record 后、任何 mapping/大对象分配之前，以 checked 加法、fragment/index/payload 页数核字节及保守两次完整 mapping walk 的 work floor；超界返回 ResourceExhausted。每次实际 Raw invocation 再消耗同一有限计数，包括 session、Ref、record、mapping 和末次 Ref 对账；短复制不能突破计数。1 MiB 是本机本片的 query 上限，不保证真实 heap commitment 足够，也不是全图准入证明。原历史/Ready 前整包工作预算债另拆处理。

嵌套 Raw 查询必须受外层 Package request 的 absolute deadline 限制；每次沿原 Clock/epoch 检查，不能每个 fragment 重置外层预算。取消后的有限 grace 只 reap 同一 Invocation，不继续业务读取。assembler 的整次 immutable-input 检查共享一个 absolute end 与 32768 次 Package invocation 计数，二者进入原 assembler Ready 摘要；短回复不能无限重置窗口。Ready 前原启动恢复没有外层 request，继续原 machine window。

range callback 仅写 private ≤8192-byte staging；完整 record/revision、Native/current provenance 与 `ObjectVerifier.finish` 全部成功后，才 Describe caller 的 live Buffer 并在没有后续 trap 的区间复制。请求的未覆盖后缀若腐坏，同样必须拒绝前缀请求且 caller Buffer 不变。非 catalog revision 在触及 Raw 前返回 NotAuthorized；不存在的 component/越界 offset 返回 InvalidRequest；真实来源损坏或不可用返回 Unavailable；kernel/terminal custody 不明确是 fail-stop，不以业务错误恢复。

## 外部测试输入与证据保留

此前临时验证目录与外部测试 provenance 私钥已不可用。本次从原 host fixture 的测试签名输入重建外部 PKCS#8，实际提取的公钥逐字匹配原机器 builder 输入，机器原 trust roster、普通 Native content 公钥与内容证明保持原值。私钥存放在 checkout/证据/编译 target 之外的持久测试 key 目录。新 host/producer/guest 保留新命令、源输入与产物；历史 reviewer 副本仅记录旧代际，缺失的临时原始产物不补写。

## 原机器内存准入

Package 继续按需 Commit 原有 2 MiB heap arena。启动 producer 的原 per-root/workspace 核对现在为完整 arena 计入 512 个 4 KiB virtual/preserve/resident 页，而非仅 catalog、record 与 mapping 三个显式 scratch；验证器的 Vec 和 allocator size class 同样使用该 arena。机器原 SYSTEM preserve/resident 批准额度从 2048 页调整为 2560 页，virtual 4096 页与 per-root 1024 页保持原值。批准输入先于 ELF 选择，producer 仍逐 root 加总独立 RootImagePlan 与启动 allowance，并拒绝不足的批准额度；真实 MM backing/metadata 准入继续强制执行。 原历史 `qemu-virt-m1-profile.rs` 的重复 memory 投影由原 typed emitter 两次实际生成并比较后更新；原 roots/ELF/Ready 摘要保持其历史值，不将其称作本次新十一根证据。

此前实际 guest 在 Package Ready 前已提交 136 页，下一次原 Preserve 请求再提交 8 页；仅 1909 页启动映射加这 144 页就达 2053 页，超过旧 2048 页批准额度。原 64/96 页 scratch 准入不能覆盖验证器，现有负门明确拒绝它。完整 arena 准入是有限启动预算，不证明任意 1 MiB query 可恢复、MM deadline 已受 outer request 约束或完整 dependency graph 已获准。


旧容量诊断该代 guest 的公开 MM descriptor 与真实 delivered ELF 分支进一步定位到 kernel resident 表：原 op28 的 Preserve `base=136,count=8` 在 page 139 扫描完 2048 个槽仍无 Vacant，随后局部回滚并返回同一 operation 的规范 Aborted / ResourceExhausted。1909 个启动 resident 页与 139 个 heap 页恰好占满原表；提高机器批准额度并未扩大原物理 arena 及其派生元数据。

因此本片同时将原 `c4-memory-import` resident arena 从 8 MiB 调整到 10 MiB，使用同一原常量派生 2560 个 resident slot、boot/import/gateway 元数据与 HiveBase exact backing lease。每个 local 增加一个 2 MiB extent；原 runtime G-stage aperture 起点沿 arena end 移动，长度仍为原 64 extents。原 4096 个 VM leaf、DMA pin、frame ledger、kernel/HS stack 与 table ceilings 保持其独立准入。新的 import 最大正文为 78982 words / 631856 bytes / 155 页，不将这些 schema ceiling 当成额外 live 容量；原 semantic+transport 合计门及 Preserve 的逐页 resident/VM 预留、部分失败回滚继续执行。host 覆盖生产 slot 上的跨容量 Prepare 规范 Aborted、已有 owner 保持与 replay 不复活，实际 backing/启动结果另由新 producer/guest 验证。

## 验证和开放项

Assembler 的当前 provenance 输入沿原机器批准的 RootImage/StartupData 交付，与
Package 共用完整 CatalogBinding/epoch/key roster 视图和同一 canonical trust encoder。
最终 Manifest 对两侧实际 StartupData 逐字核同一独立 policy；compiler profile 和
Ready 摘要不复制另一份 trust owner。`kind=2` 的旧固定 376-byte 尾区硬切为
catalog/source prefix 加完整 trust preimage，见 [ABI v14 §4](../../../docs/interfaces/kernel-abi/native-abi-v14.0.md)。

生产 Assembler client 在原 outer end 和 32768-call 计数下先核全部 content bytes，
结束 record/manifest 借用后复用同一 private scratch 保存完整、不超过 64 KiB 的
provenance blob。任意短 range copy 仍按原 offset/total/hash 和 custody 门累计；再按
record 的非零 attestation_count 检查每个 512-byte slot 的 current epoch、独立 roster、
exact manifest revision、签名和原严格 slot 字节序。历史 record policy 不参与选择
current trust。本接点只产生内容/签名事实；完整 graph 和 namespace 重建、参与者
覆盖、Assembly/exact target 和实际普通启动仍沿原后续检查器推进。

保留 wire/角色/来源/Ref/record/mapping/current-trust/长度漂移/窗口/terminal 正反门，运行真正的 provider/client 与 kernel grant/bulk 接点，再以实际机器 producer 和 SYSTEM guest 验证新读取。范围只关闭 Package immutable input 读取与完整性；完整独立 composition evidence、source→checked Action/LoadPlan、闭包强保留、整图预算、Assembly/exact target、machine grant、普通 MM Prepared/Start、NORMAL 及 M1 继续开放。SOSWSEL2 workspace finals 不作为自身独立 evidence。

本次共用实现的实际 host、RV64 producer、静态 HS 栈门和失败 guest 见[实施检查点](evidence/20261008-f1-package-content-input.md)。新 producer 的 SYSTEM 启动映射为 1947 页，不能沿用旧容量诊断的 1909 页。该实施检查点当时尚未通过首次严格门，未运行同盘重启；当前窄门验收见下文2.1.2r，完整task 2.1.2仍保持开放。

该实施检查点的公开请求/回复定位了当时阻碍：Package 的 Raw `ReadObjectRange` Start 经原审计容量失败分支返回 `AuditUnavailable(20)`，随后 descriptor Close 和 Heap Clock 返回 `ProcessExiting(15)`，最后 Package 发出 Heap 阶段的退出声明。源码绑定的原调用路径将这一容量失败提交为 BootGeneration Unhealthy；该轮没有观察退出完成或 D90。持久提交及 exact ack 后归还审计额度归已有 [c5-durable-audit-delivery A2/A3](../c5-durable-audit-delivery/tasks.md)，不通过扩大 spool、丢弃记录或未经持久提交的 ack 规避。后续严格首次/同盘重启的有限验收见下文2.1.2r；Package query 的内存生命周期及真实 Native 恢复验收继续由独立 memory-lifecycle change 持有。

### 2.1.2r：原严格门的同盘重启输入

2026-10-09 producer14 的原严格首次 SYSTEM9 已通过，历史失败与成功分别保留；见[首次门证据](evidence/20261009-f1-package-system9.md)。原 gate 每次从 producer 初始 raw 复制磁盘，不能据此声称同盘重启。本有限片只扩展这个既有 gate 的输入合同，原九 Ready command/reply、同一 saved frame/PC +4、额外 restore/finish、只读 GDB observer 与 strict reducer 保持。

`--restart-from` 仅接受前次新外部 output，必须同时提供 `--restart-receipt-sha256`。前次 receipt 必须为真实完成的 PASS、gdb RC0、无 timeout/提前退出/输入漂移，request、receipt、完整 events.jsonl 与原 strict reducer一致，并有原 finish marker。核前次 before/after 与 canonical input hash，再与本轮同一 producer 的完整源码清单、全部实际编译/dep/include绑定、ELFs、Manifest、初始raw、firmware及工具事实逐字比对；前次冻结 verifier/observer/config/GDB命令及退出后的 run.raw 按实际 path/size/SHA/mode 核验。前次 verifier 与本轮当前 driver 相同，不接受另一个脚本自报成功。

新 output 复制前次退出后的 run.raw 并记录复制后的初始事实，QEMU 只写新盘；前次盘、receipt、observer 输入和原 producer 不变。本轮结束必须再次核父证据完整文件集及所有字节/mode，父盘漂移即拒绝。错 pin、旧代、partial/FAIL、changed seed、事件 residue 或 frozen-code 漂移在新 QEMU 前停止。首次模式继续从原 producer 复制，不改或伪造 producer.completed/raw_image。

复审确认首版 validator 有 validation/capture 竞争窗口：receipt 先校 SHA 再重读解析，seed 校验后又重采全部父事实；后一次读取会把改变后的文件提升为新基线。original unit-v1 的16例实际通过；修正临时路径别名后的 race-reproduction-v2 单独在首版执行两个 read/fact hook，两个拒绝断言实际失败，且都断言 hook 确实执行。race-v1 和 unit-v2 的未触发 hook 失败另保留为 fixture 历史，不能作为竞争反例。修复必须先冻结12项身份，用同一次 receipt bytes 完成 SHA 与 parse，末次完整 capture 仍与初始核对并返回已验证的初始事实；生产 copy 再核 seed 与这个已验证事实相等，不能重新信任后来的 seed_before。QEMU 前和结束后的父 capture 先核完整成员集合、regular/no-symlink，再核所有已固定字节/mode；校验后新增、删除或替换成员也须在新 QEMU 前拒绝。未完成的 first 和 first-v2 均主动停止并保留，最终版重新跑同一新版 first/second；不放宽 frozen verifier 相等规则。

验收包括真实正反输入测试、current producer 首次九 Ready 和由其实际结束盘启动的第二次九 Ready；分别保存完整命令、工具、源、事件、前后盘事实和退出收据。同盘启动仅证明这个窄门，不代表完整 query 生命周期、持续压力或 full M1。2026-10-09 当前有限验收完成：同一producer19、634项源、67实际producer输入、原driver/observer/strict reducer及1800秒预算下，首次835.396秒、同盘重启1155.235秒均为PASS；各自21事件、九Ready成功及额外restore/finish。复制盘绑定首次停止盘SHA `4f2115fc25845e4648fc0976fff23cc8cd681599eeb186af5ddc0b0ed8a40eba`，首次receipt pin `5e873f26854446eb1b8906963e5b57838105217decaad1884e837f26c971e1e5`；父12文件结束后全不变。最终21个validator回归通过，独立first/second三读准入分别通过；second外层scope误写first18仅为历史文案，实际argv/seed/receipt始终first19，原件保留并另附更正。见[证据](evidence/20261009-f1-system9-restart.md)。仅关闭2.1.2r；query memory lifecycle、Native背压恢复、A3压力、普通launch/app/deps及完整2.1.2/M1各按原项继续。

### Raw Start 背压实现片

producer32的末次Ref规范Start WouldBlock与有限恢复由[A3 d11](../c5-durable-audit-delivery/tasks.md)单独实现：仅无Invocation且原descriptor Close成功后重试，原四次界、同logical absolute end/epoch、每attempt累计Raw/Block成本与失败停止不变。该原因定位不证明内核拒绝来源、caller Buffer不变或真实Native容量恢复；严格首次/同盘重启与完整2.1.2仍按各自验收。

### F1 2.1.2l：本地声明的共用重建入口

`WorkspaceSelectionProjection::with_checked_local` 接收完整 expected owner、独立 checked graph 和按声明顺序排列的完整 namespace。它拒绝 remote related witnesses，复用 `NativeSelectionProjection::with_checked` 的同一 code/forest、capability、provider policy、state writer 和 deployment checker；owner 是原完整 workspace policy 的一部分。重新生成原 SOSWSEL2 并逐字比较成功后才调用 callback。空 owner 保留显式 policy，原 deployment coverage 仍要求空 Native/policy/action 表，不造虚拟部署或 Package 输入。

这只是声明一致性。SOSWSEL2 不携带外部 reverse clients；新增一个不进一步收紧 aggregate 的外部 client，owner bytes 仍可能相同。没有 remote 行不能证明完整参与者覆盖，也不能认证 source publication、当前 grant/branch/lease 或运行准入。实际普通启动仍须取得这些独立来源。

原 `qemu_system_source_fixture` 已从完整、唯一的 SYSTEM Native 声明独立建立本地范围，先导出实际 source，再经此入口重建，最后沿原 Action reference/NativeLoadPlan 产出机器输入。其 source/action codec、ABI14、Package trust、Ref、预算和目标字段保持原合同。该 producer 接点不代表 Native assembler 已执行完整重建，也不产生 AssemblyHead、LaunchAuthority、MM Prepared 或 Start；完整 F1/F2/BP1/M1 继续开放。

### F1 2.1.2g：真实 Assembler 的完整 graph/Action 检查

原 range client 保留独立 CatalogBinding、publication、current trust、全部 slot、原调用数与单一 absolute end 的检查；私有 collector 按 catalog forest 顺序保存完整 manifest、所有 content objects 和 provenance。object 的目标 Vec 在 private record 借用区间先分配，owner window 借用区间只复制到已分配目标，没有分配或 MM trap。原签名验证成功后才保留 provenance。

全部输入交给原 `DependencyBindings::check_forest`，逐 catalog Action 调用原 `entry_contract` 与 `native_code_closure`。原最后一次 Clock/epoch/end 检查覆盖完整检查器；所有临时 graph/input Vec drop 后才清 outer binding。begin 失败不会清除先前 binding，原 MM pending stream 拒绝绑定替换和 clear。该接点产生临时 graph/Action 事实，source 的 Action 与 checked deployment 关联、Namespace、参与者覆盖、Assembly/LA、MM Prepared 仍由后续原 owner 完成。

实际 Assembler 使用原 NativeHeap 与唯一 GlobalAlloc。可分配检查器不持有可变 heap 借用；alloc 沿原 bootstrap_heap 与同一个 MM end，dealloc 只归还本地 allocation。全部临时值结束后，原 `dealloc_and_decommit_reporting` 只释放真实 empty committed runs，再完成原 Virtual Release，之后才 Ready。SourceSome 批准完整 64×32KiB=2MiB arena；SourceNone 保持原 preparation scratch 的 40 个4KiB页。不能用 RawStore source-byte 上限推导检查器 heap，也不能对 demand-commit reservation 做整段 Decommit。

原两节点 Host 分配 trace 有214个事件、107 alloc/107 free，原 Heap replay 的最小成功容量为21页，8页在第3个事件拒绝。它是这份 Host 输入的实测，不证明全部64-node Catalog 的 RV64容量。

完整 Package 和 Assembler arena 使旧独立机器额度不足。历史 Source77 的原 typed checker 实测 V3117/P2750/R3099，原4096/2560/2560 policy控制明确拒绝；该值不能用于新 artifact。当前原 C4 resident backing 为14MiB、派生3584个4KiB slots，与独立 SYSTEM preserve/resident policy3584一致；virtual4096、per-root1024、VM leaf4096、全部原 stack ceilings保持。原最大 MM import schema 为106630 words/853040 bytes/209页，semantic和transport仍共同计账。原 typed emitter 两次生成历史十一根 profile 的两项 policy投影，所有旧roots/ELF/Ready字段保持其历史事实。当前 Native51 的真实 roots、Manifest及两个内核另由原 producer 重新生成并通过准入。

两处必要配置沿原生产合同处理：Assembler 与 Package 共用原 alloc/fat-LTO 构建，以满足原 NoRelocations gate；Audit sort 的 system_boot whole-file pin 只因 cfg(test)容量期望变化而更新，2048输入界限、sort逻辑及其余closure inputs逐字不变。全部失败版本与新门分开保留。

Native50 的原严格首次在8个成功Ready后失败。另一次公开MM诊断观察到17次Commit成功、整段Decommit成功、同一Release的13次Pending及最后未Close的Invocation；它没有观察MM→kernel/HS内部ACK，不能据此签定旧严格门的内部根因。原kernel的Decommit ACK每次最多退休一个已Released且已上游确认的Preserve来源。当前共用cleanup限制每次回收1个Nativepage（8个4KiB页），仍走原empty preflight/quarantine和exact MM结果；原多页Preserve只有全部页被精确discard后才可Released。未知结果停止维护并保留原pending/quarantine，明确拒绝按原abort保留committed计费。Query Drop继续只free本地allocation并保留backing。MAX_PAGES=64外层及每请求64 normal polls/原终态Close allowance均不变。该consumer修复同时影响Package，原四组Host门另加mem/runtime-native C4门及多页分批回收测试；Native51的新原严格首次仍是实际接受门。

该有限接点的实际验收已完成：Host六组2784/0/30、Native51原20calls/17artifacts/Native13、两侧kernel51/bootstrap/restore-prefix/HS原门，以及未修改原严格首次SYSTEM9的21events/9SuccessReady/postnine restore-finish全部通过，outer RC0/566.569秒。当前Host/Native/guest沿同一637份源。见[有限证据](evidence/20261010-f1-assembler-package-graph.md)；完整2.1.2/F1/M1及后续owner/Namespace/coverage/source Action/Assembly/LA/MM Prepared/ordinary Start继续开放。

### F1 2.1.2o：独立完整 owner 输入

`WorkspacePolicy` 的原模型和 canonical codec 统一放在无分配的 Shared 边界，core 原路径重导同一类型。SOSWSEL2 writer/import reader 复用该 codec，字段顺序和原 source bytes 保持；codec 只核 framing，原 deployment checker 继续承担语义核对。

独立 typed machine 在 ELF 之前批准完整 workspace、isolation、assembler deployment key 和11项 owner limits。BootNativeSourceSelection 硬切为 SOSBSRC2/revision2/exact456 bytes，保留独立 selected instance limits，并要求其 fits_within owner。owner codec 最长169 bytes，定长区剩余字节必须全零。原 readonly Profile 增至680 bytes，StartupData provisioning prefix 增至560 bytes，由现有大小常量派生；最终 Manifest/RootImage/Ready 摘要核全部字节。真实 Entry 先比较 compiled machine profile，再核 sealed ProcessSelf 的 root role/system workspace。assembler key 的批准来自这条原 root/profile 链；解析成功不构成批准。

实际 RawStore reader 保持 store/domain、claim/business Ref、ObjectId、长度、终态/custody与范围边界。复制完整 source 并核原 ObjectId 后，使用同一 codec 解析 owner prefix，与独立 selector 的完整 owner 相等才接受。它只新增 owner 比较，不重建 composition，也不认证 named Action。SourceNone 只接受整个456-byte区域全零；旧272-byte framing或混合owner残留拒绝。

Host首轮发现正向 ELF fixture 的 metadata 跨出原唯一 PF_R LOAD 168 bytes，生产只读门正确拒绝。fixture 改为从原 LOAD end 减实际 metadata size 派生 file offset/VA，LOAD及生产门不变。原失败与修复后真实 Host/Native/static/strict gate 分代保留：Host四组2698/0/30、Native52/638源及原Native13/两侧kernel/HS门通过，新原strict首次21events/9SuccessReady/post-nine通过，outerRC0/630.781秒，见[有限证据](evidence/20261010-f1-assembler-owner-input.md)。完整 Namespace、独立参与者覆盖、source Action 到 checked deployment、Assembly/LA/MM Prepared/普通Start及M1继续开放。

### F1 2.1.2n：独立完整 composition 与 Namespace/source Action 消费

机器批准完整原 `NativeDeploymentBindings::selection_projection()` 的 SOSNSEL2 RawStore ObjectId。它与 SOSWSEL2 source ObjectId 分开：owner projection 不含外部 reverse clients，不能以 owner bytes 相同或没有 remote 行证明参与者覆盖。当前唯一 kind 独立批准完整 sole-local SYSTEM Native window、所有 source canonical PackageInput 的 `workspace=owner.workspace, user=None` 以及完整 StateBinding、ExternalDescriptor 空集。该 kind 不表达通用 SYSTEM 数据授权。

selector 硬切 SOSBSRC3/revision3/exact496 bytes：原完整 owner 区域截至 offset456，随后为 kind、六个零 reserved bytes 和完整 selection ObjectId。readonly Profile 为720 bytes，StartupData provisioning prefix 为600 bytes，继续由原大小常量派生。独立 machine literal pin 为 `7184658a07384c9fd1ac94425697bde00d8dbc36d242438130d9c973de74e032`；原 typed Profile/RootImage/final Manifest/StartupData 核全部字节。未知 kind、零 pin、旧 framing、reserved 残留拒绝，SourceNone 只接受整个496-byte区域全零。原 SOSWSEL2 fixture bytes 和其 ObjectId 保持。

真实 collector 在成功绑定原 outer end 后、首次复用 private scratch 前核 source 并保存副本。按 source canonical revision 查找实际 catalog 包，而非复用 catalog ordinal；相同 revision 的 bytes 可复用，原 source forest 的节点与 sharing topology 保留。全部 catalog 输入仍先经过原 current-trust、完整 graph 与 catalog Action 检查，再将 source 顺序的 manifest/content/provenance 交给原 `check_forest`。

原 `StateBindings::check` 使用上述完整 package scopes 和空 state rows；原 `ExternalViews::check` 使用空 descriptors。逐 local instance 核 owner workspace、SYSTEM realm，解析并完整重建 Namespace；明确拒绝 direct Object data/mount 和 View binding，不能把 ExternalViews 空集解释成没有 Object grant。原 `with_checked_local` 重建完整 checked deployment，重新生成完整 SOSNSEL2 核 machine pin；原 `NativeLoadPlan::check_action_reference` 与 `resolve_action_reference` 核同一 source Action，再核 exact target、selected EntryContract 和独立 selected limits。

所有临时 source、graph、Namespace 与 deployment 值在原最后一次 Clock/end 核对覆盖范围内释放，collector drop 后才清 outer binding。原 begin 失败不清先前 binding；owner-window 借用不跨分配或 MM 调用。原64×32KiB arena、32768 calls、deadline、MM cleanup、C4 backing 与全部栈预算保持。

真实 Native 消费需要两项等价改动：`/deps`、`/data` 路径用 `String::push_str` 保持相同字节，避免 `format!` 的两组 formatter vtable relocation；完整 deployment 的 expected workspace/user 两个原 `BTreeSet` 用逐项 `insert`，保留去重有序 Coverage 比较，避免 bulk stable sort 的 quicksort/drift 多函数递归。原 NoRelocations 与 self-recursion proof 门保持。只为实际新增的四种 unstable sort 绑定 exact type/caller 和原数量上限：ContentMount≤65、provider rows≤2048、每 provider clients≤2048、instance ordinals≤64；完整 MAX/module/Cargo 闭包逐文件 pin，未知类型或调用继续拒绝。原 dynamic/version/Audit bounds 不变。

本片验当前静态 composition/Namespace/source Action consumer；临时 checked deployment 不成为持久 Assembly/exact target，也不产生当前 grant、LaunchAuthority、NamespaceHandle、MM Prepared 或普通 Start。完整2.1.2/F1/F2/NORMAL/M1继续开放。实际门与失败历史见[有限证据](evidence/20261010-f1-assembler-composition.md)。
