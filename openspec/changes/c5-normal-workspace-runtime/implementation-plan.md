# Implementation Plan: 两VM与本机可信调用

> 状态：B1 shared 画像合同 PARTIAL / runtime NOT IMPLEMENTED。本文件是umbrella plan的逐片展开，不是第二份进度账本。B1 局部进展投影到tasks；生产签名源、kernel consumer及其余切片尚未完成。
> 权威：[M1运行组成](../../../docs/architecture/lifecycle/m1-runtime-composition.md)、[D139](../../../docs/decisions/D139-m1-runtime-composition.md)。共同的规格产出、资源和验收规则见[实施总交接](../poc-to-target-cutover/m1-implementation-handoff.md)。下列语义名不是已分配opcode；标为“计划”的文件尚不存在。

## Scope and files

- `crates/hivebase/src/boot_kernel.rs`（既有语义/模块入口；不代表目标已实现）
- `crates/hivebase/src/boot_private_handoff.rs`
- `crates/hivebase/src/workspace.rs`
- `crates/hivebase/src/formal_start.rs`
- `crates/sos-kernel/src/boot_generation.rs`
- `crates/sos-kernel/src/ipc.rs`
- `crates/packaging/src/c3_profile.rs`
- `docs/interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md`

计划新增（实现前按邻近模块组织确认，不复制legacy服务）：

- `crates/shared/src/local_workspace_channel.rs`
- `docs/interfaces/kernel-abi/local-workspace-channel-v1.0.md`

## Ordered slices

### B1 — 分阶段signed profile与来源闭包

| 项目 | 合同 |
|---|---|
| 前置 | D132/D139；先关闭m1-e2e-plan §6对应boot/import审计债务 |
| 交付与提交点 | 版本化Foundation/WorkspaceSeed分类、每VM身份/入口/初始handles/StartAfter/Ready/失败边界。Foundation三根；SYSTEM六seed、normal一seed；九raw caller domains及SYSTEM普通服务授权来源逐项有producer/consumer。machine approved source中绑定normal kernel/root/seed来源，在设备交给driver前留有界lease。 |
| 拒绝/失败/恢复 | 拒绝普通包请求seed、错误阶段/依赖环/来源复用、域串用；同一header不可接受旧统一root健康语义与新分类两种解释。未知新资源不填旧C4数值。 |
| 必须验收 | T1 parser/profile canonical与负向语料；输出每VM启动输入/内存owner/初始grant/退出表；以真实artifact预检总页/槽/栈，数值待B2/B4实测后freeze。 |
| 交接给 | B2、F1、BP1/BP2、A2 raw授权 |

当前已交付[shared authority-free 画像合同](evidence/20261005-b1-shared-profile.md)与[九 raw caller 值层合同](evidence/20261005-b1-raw-domain-policy.md)：两VM固定 roster、现有root profile字段复用、Foundation/seed 分类、最小依赖及独立摘要。现有C4机器manifest仍签旧统一十一root；normal kernel/root/seed签名producer、物理source lease、九raw domain生产授权、SYSTEM普通服务issuer和启动consumer未接线。B1不算完成，不把shared摘要当成已签机器profile或原T1完整parser。

新一代同槽双VM签名source的[canonical字节与消费边界](../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md)已固定为B1实现输入：一个A/B identity签两份局部bundle、slot/control v2硬切，并将machine topology、两kernel及两VM source lease纳入核对。[shared纯parser的局部证据](evidence/20261005-b1-source-codec.md)不代表signed producer或生产consumer，B1状态不变。

v2 [slot/control 无权威 codec 的局部证据](evidence/20261005-b1-slot-control-codec.md)已覆盖 exact source identity、签名槽头检查、control 页容量/CRC/状态拒绝；它仍未从 M1 machine manifest 取得签名策略，也未让 HiveBase 消费或切换生产 A/B 状态机。

host 包装层可按调用方给定的 M1 policy、签名 key 和受信 roster [预备签名 slot header 与完整 source control identity](evidence/20261005-b1-signed-slot-host.md)。这只是字节级 producer；生产机器 manifest、真实双 VM artifact、物理写入与启动 consumer 仍属于 B1 2.2/2.3。

shared control identity 另有[完整槽头字段对照](evidence/20261005-b1-identity-binding.md)，host 联合测试证明 control 页选出的 identity 与已验签 header 的物理槽、槽代际、source 序号/长度/摘要须全等。对照只给数据结论；HiveBase 仍需先核当前 machine policy，再按原 durable attempt 顺序建立私有授权。

v2 control 的[逐页当前策略选择](evidence/20261005-b1-control-policy-selection.md)进一步把机器 epoch/digest 与 Candidate attempt ceiling 过滤放在 record generation 比较之前，避免较新的旧策略页遮蔽当前策略页。此 shared 数据选择不代替生产 HiveBase 的 machine admission、签名槽认证或持久 InFlight。

原 C4 private handoff 的 `CommitMaterialized` 会物理关闭整份 source，再与唯一 inventory freeze 联合提交；M1 必须按新规格改为每 VM 成功 resident local loan/aperture closure + 本地 Frozen 的联合提交，失败 rollback 分型 Failed，父 backing 在 normal 延后启动期间保留。若让 SYSTEM 等父物理释放，PM 与 normal 启动会形成前置环；B1 2.3 的 terminal/幂等 key/回滚及双 VM Candidate 验收语料必须覆盖此处。

生产 manifest 前先关闭[无环构建审计](../poc-to-target-cutover/reviews/20261005-b1-kernel-build-graph-review.md)所列合同缺口：现有 exact kernel revision 包含完整 ELF，而正式 SoS 内嵌完整 machine manifest；新 M1 policy 纳入两 revision 后不能沿用该依赖。按 [source §1.1](../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入) 与 [D125 补充](../../../docs/decisions/D125-machine-generation-manifest.md#m1-两-kernel-的无环构建边界2026-10-05)，先审阅两 VM 的局部 root/bootstrap 输入、构建 kernel，再派生 exact revision 与完整 manifest；HiveBase 批准全代，SoS 复核本地输入和私有 handoff 关联。2.2 交付真实构建/生成对账与错误 ELF/revision 拒绝，2.3 同时替换旧 full-digest 比较并闭合 VM/workspace/source/attempt/lease 与 receipt；不另造 source-revision 承诺或用占位 digest。当前 C4 无环，此处是原 B1 的规格前置，非已复现的旧 runtime 故障。

v3 [pair/index 画像值层](evidence/20261005-b1-kernel-pair-policy.md)已验证；真实 producer、完整 machine manifest、HiveBase 对实际 pair 的批准及两 kernel 私有 handoff 仍须在 2.2/2.3 交付。

同一批准还须补齐从原 ELF 到运行时归一化 pair 的关系：`M1WorkspaceBootPolicyProfile` 与 topology v3 固定各侧 revision、局部 plan/image 索引及两个非零 object digest；host 重建实际整组，HiveBase 在物化前与 machine approval 全等，SoS 私有 handoff 再核。不得把 plan header 的 revision 或 bundle 内部自一致当作批准。只推进 topology 摘要合同，不更改 source/slot/control v2 字段布局；旧局部证据保持旧域，shared 字段/hash 测试仍不完成 2.2/2.3。真实双 generation sequence 用例须证明稳定 policy 不变而 source/binding 不同。

`a04064ac` 的 golden assert 漏掉 hash 方法所需的 `boot-handoff` gate，默认 shared test target 发生 E0599，原 2.4 按[固定输入复现](../poc-to-target-cutover/reviews/20261005-b1-v3-and-assembler-review.md)限定修复。独立审计另将旧十一根 artifact/initial grants、assembler pre-Ready Identity 调用与 Ready 后 sleep 的实际消费者移交 2.2/2.3、F1/F2/BP3；它们是 D139 的原迁移任务，不在此回归中复制或改造 producer/runtime。

PM 已有[四/九根本地授权表拒绝门](evidence/20261005-b1-pm-grant-topology.md)和[StartupData/真实 ELF 局部转换及运行消费](evidence/20261005-b1-pm-startup-selection.md)：同一 M1 PM ELF 由签名 RootImageBytes 内的唯一 `system`/`normal` 参数选择本地 permit/clock 窗口，source 编码前核对 VM roster/Entry/Ready/grants。[complete PM root artifact](evidence/20261005-b1-pm-root-artifact.md)现已在既有 owner 中生成 plan/image/context/grants/provenance 并投影 machine profile：QEMU 唯一 typed input 明确 revision 4、有限 launch window、逐 handle deadline 与 clock facet；真实 ELF 的两侧 artifact 正反语料及 machine 输入的 no_std 交叉编译通过。完整双 VM machine producer、MM/Audit/seed、两 kernel runtime 批准与资源/guest 验收仍未接线；2.2/2.3 不因此完成。

2.3 的失败消费进一步拆为原 tasks 2.5，见[独立 seed failure 审计](../poc-to-target-cutover/reviews/20261005-b1-seed-failure-consumer-review.md)：PM 的 wait-terminal 局部修正不覆盖 StartCommit 返回的已认证目标 StartFailed，也不提供 kernel 的 M1 分类。当前 ledger 对任意 non-PM root 失败置全代 Unhealthy，正式 Wait 要求 Active 且健康，Close 要求 exact started target 的 Live Process/Consumed permit，不能直接用再次 Wait 或 mock Close 补齐目标终态。实现须在同一代 consumer 中消费受批准分类，区分 PM 自身错误、未知结果与目标失败，闭合依赖范围的 readiness/诊断、合法 observation 关闭和原 owner 的 D90 回收；以两 VM 的独立/依赖 seed、Foundation 失败及 stale/replay/资源释放语料验收。该前置保持开放，不将 status=ResourceExhausted 一律解释为 seed 失败，也不为局部 host 测试放宽现有身份和生命周期校验。

2.4 已按[双配置修复证据](evidence/20261005-b1-v3-feature-gate.md)只给 golden assertion 加相同 feature gate；默认 223/223 和 `boot-handoff` 265/265 通过。测试编译回归已关闭，真实 producer、grants、assembler 主链和运行时批准仍属于 2.2/2.3/F1/F2/BP3。

MM 的[本地 typed 合同、complete artifact 与 Entry gate](evidence/20261005-b1-mm-local-contract.md)现已在既有 shared/packaging/registry/Entry 中交付：按实际语义角色固定九/四表，Ready 同时覆盖 mode/role/op/Endpoint；实际 kernel import 的完整 roster 先核对，再沿原 Receive 身份门服务。M1 MM 的实际 RV64 ELF 与两侧 artifact、strict import 正反语料通过。旧 kernel adapter 尚无受批准 M1 local input，F1/F2 assembler 主链及普通 launch 仍开放；本片不切换旧 generation，不完成 2.2/2.3/2.5 或 full MM/guest 验收。

无环编译前置已增加[本地 typed 源码投影及后置逐字节对账](evidence/20261006-b1-local-kernel-source.md)。现有 M1 workspace 构造器与 pre-ELF 投影复用同一 root 结构检查；后置对账从完整 workspace profile 取得同一本地 root 集合，保持最终 ELF revision/pair digests 在编译输入之外。生成源码实际编译回读采用明确合成的九/四根输入，不证明这些根的工件、provenance、资源或授权已交付。完整 producer 须从唯一 provisioning source 验证实际 artifacts、审阅该投影并构建两个 ELF，再重建 exact pair、核对完整 manifest；正式 SoS 入口与私有 handoff 迁移仍归 2.3。

原 B1 2.2 已增加[完整机器输入分型与 source 投影](evidence/20261006-b1-complete-machine-input.md)：唯一 Manifest 的 M1 分支包含既有 topology v3 和 SYSTEM/normal placement，完整摘要为 v6/tag2；approved source encoder 从该 Manifest 投影既有 source policy 并保留实际 ELF/root/object 对账。旧 root-set/placement 消费者明确拒绝 M1。合成 host 画像不等于真实机器 provisioning；完整 artifact orchestration、两侧 local source adapter、raw caller/grant、HiveBase/SoS 私有关联及 guest 仍按原 2.2/2.3/2.5 交付。

原 B1 2.2/2.3 的 [Assembler preparation 依赖迁移](evidence/20261006-b1-assembler-seed-dependencies.md)已按 D139 移除 Identity pre-Ready 调用并硬切五 handles/两窗口/Ready v7，实际 artifact、ELF、kernel route 与 guest observer 一致。Package/raw 当前验证、Head exact CAS 和 MM heap 释放保留；新 C4 十一根 preparation guest 通过，原 formal 仍因 PID 808/800、裸地址 626/610 拒绝。M1 实际九/四根生产/启动与失败隔离仍待交付，普通 LaunchAuthority/PM/Identity admission 与 Ready 后 launch 继续归 F1/F2/BP3，不能把本片准备合同当成完整 seed 运行合同。

B1 的 [完整 root provenance 输入门](evidence/20261006-b1-source-provenance.md)已补入既有 approved source encoder，按同一 Manifest 的 canonical 九/四根、PackageRevision、epoch 和 roster 验签。此 host 前置仍不完成 B1 2.2/2.3/2.5；实际完整 producer、lease/handoff 与分类 consumer 必须共同交付后才能签收 B2 前置。

原 B1 2.2 的 [两侧 Foundation 六工件生产入口](evidence/20261006-b1-foundation-artifacts.md)现已复用既有 M1 PM/MM 与 Audit builder，固定两侧3/7/11、组内 workspace/gen 一致及跨 VM workspace 不同；新 M1 配置实际 PM/MM/Audit ELF 生成六份完整 artifact。packaging lib 157 passed/11 ignored，独立 actual 用例1 passed；fixture 部署/provenance 不代签唯一 provisioning 或最终 Manifest 批准。完整九/四根、两 kernel、source/handoff、grants 和运行时仍开放，2.2/2.3/2.5 不勾选。

同一 B1 数据前置新增 [SYSTEM boot RawStore 三项投影](evidence/20261006-b1-system-boot-raw-bindings.md)：由 checked topology 将实际 SYSTEM role 与原九 caller policy 的 Audit/Package/Assembler domain/mask 配对并按真实 role 排序；非序数角色/独立策略值和 30 项 operation mask 行为已核对。合法 ordinary User、ordinary System（均在 SYSTEM workspace）及同 generation/同 role 的 normal-workspace BootRoot 均被 gate 拒绝。shared 默认配置 230 passed、`boot-handoff` 配置 273 passed，均 RC=0。该投影发生在 final kernel 批准之后，只是只读对账输入，不是无环 pre-ELF 编译值、grant 或 provider runtime table。仍需一个原 provisioning 闭环共同完成 pre-ELF 机器值到真实 RawStore ELF、初始 grant、Ready 与实测 staging 预算，再与 final topology 逐字段对账；ordinary/normal 的真实 grant 与 transport consumer 也未接线。不要由三行投影勾选 B1 2.2/2.3/2.5。

原 B1 2.2/2.3 的 [RawStore consumer 迁移](evidence/20261006-b1-raw-provider-domains.md)已解除 stream constructor 对 boot role/mask 的依赖：同一 owner 的 stream table 仅消费严格数值升序、互异、长度恰等于 slot 数的业务 domain roster；原 boot bindings 继续由原 Receive 授权门消费。C3 保持零域/零页，C4 的四域从原四行 policy 的 domain 字段派生并排序，原 Ready、grant、operation mask 与 256 页保持同值。M1 从同一 checked 九 caller raw policy 提供 pre-ELF 域值投影；不从 final topology 或三项 SYSTEM boot subset 建立九域状态。实施范围限 shared policy/stream、原 RawStore owner 和现有完整 root artifact 验收。policy→九槽 host 接点、canonical/exact constructor 拒绝、原 stream 重试/提交/清理语料及实际 C3/C4 ELF 工件检查已通过；最终 shared 默认238、runtime feature351、packaging lib157/11 ignored及 actual1均RC=0；host 九槽不代表 M1 真实资源或授权已 freeze。真实 M1 ELF/Ready、唯一 provisioning 逐字段对账、ordinary/normal grants 和 transport 仍归原 2.2/2.3，seed failure 仍归 2.5。

[M1 RawStore 编译与工件片](evidence/20261006-b1-m1-raw-store-profile.md)已交付同一 `M1RawStoreRootBuildProfile` 的 pre-ELF source、实际 target、Ready v6 与原完整 artifact consumer，boot3与provider9均由原checked policy派生。actual ELF要求唯一200字节readonly metadata、原Native ABI与精确576页 Secret scratch tail；原五handles、两个一页Bulk、SYSTEM-local RawStore index5/object23及Audit+Block依赖保持明确。完整9/4 topology只后置重发源码，不成为编译依赖。实际三配置与两artifact用例通过；M1测试部署的whole mapped3891200 bytes、stack512KiB是本工件事实，不替代正式机器资源freeze。初版used导致GNU OSABI，被原门拒绝；最终使用exported static与原linker KEEP，原ABI whitelist未放宽。仍须由唯一provisioning共同批准真实roles/MM clients/grants、九/四根、两kernel、source/handoff及ordinary/normal caller transport，原B1项保持开放。


原 B1 2.2 的 [SYSTEM Entropy 局部制品片](evidence/20261006-b1-m1-entropy-artifact.md)复用原 Entropy owner、C4 MM v3 单项 client operation/Ready、五 handles 与一页 WriteTransferred 源窗口；从既有 QEMU 实际 role 常量核 role7，固定 local index6/object27，M1 artifact 同时要求 Audit bit2 和 RNG bit4，旧 C3/C4 RNG-only 投影与新入口互拒。M1 缺 c4-memory-import 在 target 编译前拒绝。实际三种 RV64 ELF 与完整 plan/image/context/handles/provenance 已验；C4/M1 五个 LOAD 的布局和加载字节相等，whole ELF 与 PackageRevision 分别绑定，不宣称二进制全等。完整9/4 producer、唯一 provisioning、两 kernel/source/handoff、普通调用者及 guest/failure consumer 仍开放，2.2/2.3/2.5 不勾选。

原 B1 2.2 的 [SYSTEM Package 局部制品片](evidence/20261006-b1-m1-package-artifact.md)复用原 owner 和同一 checked RawStore pre-ELF 输入；target 从语义 caller 读取实际 Package/Assembler role，保留 200B readonly metadata，Ready v6 绑定消费事实而 artifact getter 对完整 profile 全等。M1 精确三读 mask7、Audit/Raw 依赖36、local index7/object31，原 C4 v5 及新入口互拒；Ready 相同的 Audit role/normal row 漂移仍拒绝。shared240/355、Package88、packaging163/14 ignored 通过，实际 C4/M1 双 ELF 用例显式1 passed；保留初版 alloc/LTO recipe 错误及原门拒绝记录后按原 formal codegen 通过。Catalog/provenance StartupData、五 handles、一页 Raw Bulk 与原 MM 2MiB heap 生命周期保持；完整9/4 producer、唯一 provisioning、两 kernel/source/handoff、普通 authority/transport、failure/guest 尚未交付，2.2/2.3/2.5 不勾选。

原 B1 2.2 的 [SYSTEM Assembler preparation 局部制品片](evidence/20261006-b1-m1-system-assembler-artifact.md)复用原 owner 和既有 checked RawStore pre-ELF 输入：实际语义 Assembler/Package/Raw role 与 Assembler domain/mask 进入 Ready v8，原 200B readonly metadata 和完整 profile getter 全等门拒绝 Ready 等值漂移。固定 SYSTEM index8/object35、Audit/Package/Raw 依赖164、精确9项 Raw operation mask511（排除 ReleaseObject）；五 handles、两 Ordinary Bulk 及 Ready 前3个64KiB allocator页（48个4KiB MM页）的 heap 释放沿原 consumer。shared240/356、原业务49、packaging165/15 ignored、显式双actual1与四条编译拒绝通过；初版测试E0425保全并修复。两工件plan576/image86016/mapped393216，额外196608B临时heap不包含在mapped内。该片只闭合 SYSTEM preparation seed 的输入到工件；唯一完整9/4 producer、最终资源/两kernel/source/handoff、ordinary LaunchAuthority/PM/Identity、NORMAL transport、seed failure与guest仍待共同交付，2.2/2.3/2.5及F1/F2/BP3保持开放。

### B2 — 一次性物化与分阶段启动

| 项目 | 合同 |
|---|---|
| 前置 | B1；boot-precontent-backing-cleanup及boot/MM import合同门 |
| 交付与提交点 | 复用现有materializer/handoff：预备所有Foundation/seed且全部计账，Foundation先执行、MM接管时materializer退役，Audit CollectingReady后PM才消费seed permits。分别参数化SYSTEM/normal本地对象域；SYSTEM seed推进到唯一assembler。 |
| 拒绝/失败/恢复 | MM前后失败沿唯一journal和D90；未启动seed亦回收；禁止MM Ready后补seed物化或读已交设备；seed失效阻止就绪链，不能误写基础root死亡。 |
| 必须验收 | T1每提交点owner唯一性；T2两kernel/seed ELF与Wired/栈；T3观察OSReady时上层零执行、seed随后真实Ready；T4未启动seed失败回收和Foundation死亡冻结。 |
| 交接给 | F2/SYSTEM loader；B4 normal物化 |

### B3 — 有界本机通道与typed导出

| 项目 | 合同 |
|---|---|
| 前置 | B1、A1；先host机制，guest SYSTEM端在B2后 |
| 交付与提交点 | HiveBase绑定Wired channel，两kernel局部export/proxy与in-flight表；消息绑定machine/两workspace/kernel/channel generations、seq、interface与trusted origin。实现consumer白名单：raw/Package、Identity admission、Terminal streams/状态；local handles重新mint，Buffer有界copy。Move escrow、Borrow寿命、完成/取消槽独立预留。 |
| 拒绝/失败/恢复 | 错代/串域/扩大rights拒绝；超时/取消只处理原seq，unknown不能重发或恢复Move source。发布前确定失败可撤销，发布后/未知隔离到D90/通道退役；peer死亡撤销exports，控制资源不依赖pager/死peer。 |
| 必须验收 | T1授权/重放/Move各发布点/secret scrub/队满cancel；T2Wired调用链；T3两个真实kernel原consumer RPC、身份/计费/audit双方记录；T4 peer death后无stale handle复活和双重退款。 |
| 交接给 | B4、A3、D4、E、F、C4 |

### B4 — 默认normal容器及完整资源交接

| 项目 | 合同 |
|---|---|
| 前置 | B2/B3；SYSTEM F2与BP3已可运行；normal loader用同一F2/BP3能力 |
| 交付与提交点 | 启动machine预配置normal，绑定真实generation；本地PM/MM/Audit/assembler单实例，导入机器只读初始Assembly、恢复本地Head，SYSTEM不写它。接normal loader最小交接；D才创建用户membership。冻结真实两VM profile、hart/frame/transport预算。 |
| 拒绝/失败/恢复 | 启动失败回收本normal拥有集合；SYSTEM服务死亡撤销受影响引用；无用户不能生成User EnvView/admission。无通用CreateWorkspace、第二normal或role handoff。 |
| 必须验收 | T3真实独立G-stage/VMID/本地handles，两MM/PM/Audit互不操作对方对象；T4资源不足、source lease清理与peer death；所有enabled hart跑实际normal workload后对账。 |
| 交接给 | BP4 normal图、D4首次admission、J2资源矩阵 |

## Exit and evidence

每片输出实际修改文件、唯一wire/codec版本、原operation与commit边界、测试命令/输入/exit及证据位置；未运行项目显式标记。先关闭对应consumer所需机制，再扩大场景。外部harness只观察/注入规定测试能力，不改变production安全状态机。各slice完成投影到umbrella plan；本计划无运行完成勾选。


### 2026-10-06：SYSTEM 九根组合制品

原 B1 2.2 的 [SYSTEM 九根组合制品入口](evidence/20261006-b1-m1-system-nine-artifacts.md)已按原 owner 生产 canonical PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler 九份完整 artifact，固定3..35对象与实际roles1,2,3,4,5,6,7,8,11；同一deployment/Catalog/完整RawProfile及独立trust roster/epoch逐项复验，Block/RNG复用同一C4 MM v3/DMA合同并拒绝M1缺feature。九实际RV64 ELF、45二进制parts与9facts、packaging166/16 ignored和显式actual1通过；typed pre-kernel source编译运行核36对象摘要及九PackageRevision/Ready。静态mapped7741440B含SystemSecret3215360B，另Package2MiB持续heap与Assembler192KiB临时heap；显式memory fixture不是资源freeze。此片不交付NORMAL四根、完整唯一provisioning、两kernel/source/handoff、ordinary authority/transport、seed failure或guest，2.2/2.3/2.5及F1/F2/BP3保持开放。


### 2026-10-06：初始 root 内存预检

原 B1 2.3 的[初始 root 内存预检](evidence/20261006-b1-initial-root-memory-preflight.md)现由原 RootImagePlanView 向 kernel C4 与 approved M1 source encoder 提供同一三维页用量；输出 source 前按已批准每根上限及实际 workspace 总量拒绝超限。guard 只计 virtual，全部 mapped 页计 resident，非 SealedImage 页计 preserve；不合计 child ceilings 或增加预算。SYSTEM9/NORMAL4 的每根/每维与 workspace 边界、重叠 ceilings 已测；packaging167/16 ignored、shared240/356、kernel1048/1144通过。固定九实际 plan 回读总1908/1606/1890页，Audit352 resident、Raw850 preserve/950 resident均拒绝旧 fixture。动态heap、kernel/页表/handoff、唯一双VM provisioning与物理资源freeze尚未闭合，2.2/2.3/2.5仍开放。

原 B1 2.3 的[M1 protected control 与 source 校验前置](evidence/20261006-b1-m1-protected-control.md)在原 boot-store 内从完整 Manifest 明确选择 M1，绑定两侧 placement、topology/workspace 与原物理资源/roster；v2 当前策略恢复、严格 header 验签、Candidate/LastGood/attempt 及 committed InFlight 后 exact source 校验复用原 owner。两种格式共用原 D124 WRITE→retire→same-queue FLUSH 票据，提交值只能由其完成路径产生；payload 仅返回 view。host 直接编译原 boot-store/boot-block，M1 配置35、默认25用例通过，其中3个 scripted adapter 用例执行实际 begin/poll 状态机，覆盖7类失败和queue回执拒绝；真实RV64 formal-boot+c4 release lib构建通过。初始SBI host recipe、脚手架编译及fixture attempt错误保全。该片没有激活原raw-boot M1入口，没有两kernel pair核对、immutable parent/two local loans、private handoff、资源freeze或设备/guest持久性验收；2.2/2.3/2.5仍开放。

原 B1 2.3 的[M1 source 读取、kernel pair 与父 source 封存](evidence/20261006-b1-m1-source-parent.md)复用原 D124 读取和 D121 reservation/FrameLedger：allocation capability 固定 v1/M1 两种上限，M1 父 envelope 可超过单 bundle 的64MiB；两种 payload 票据均绑定 source reservation epoch，M1 再绑定当前 committed InFlight、完整 policy/resource 与 queue epoch。同一 Manifest 投影两侧 kernel revision/对象索引/plan/image digest，核实际 pair 和 image mapping 后消费 reservation 与 quiesce receipt，封存并持有在原 source owner 的 M1 状态；旧 v1 lease/closure API 拒绝该状态。原模块 host enabled128/default114通过，16个两侧 canonical 重新签名反例、2个真实host backing/ledger生命周期用例及1个原读→seal→retain集成覆盖失效票据、5类读取失败与signed prefix；真实RV64 formal+c4 release库和default check通过。host设备完成/quiesce是scripted事实、根对象是model，未证明设备持久性或DMA/guest。尚无两侧local loans/typed terminal、parent合法关闭、private handoff、raw-boot M1入口、实际双kernel工件/producer或资源freeze；B1 2.2/2.3/2.5保持开放。

### 2026-10-06：4KiB source mapper 与原页表 owner 前置

原 B1 2.3 的[4KiB source mapper 与原页表 owner](evidence/20261006-b1-m1-source-aperture.md)已统一原 private aperture 的 source 叶粒度：HPA/window 要求4KiB对齐，原 kernel G-stage plan 预留32个L0页（128KiB），逐页核同一原extent的连续性与空表，最坏175页仍受原1个2MiB extent上限约束。prepare无发布，commit核owned/disjoint table和backing后先填L0再填L1、最后发布root；source close完整预检后清L1/L0并沿原单决策hart fence，control/resident保留，Drop先撤root/fence再清表。原模块host enabled141/default127、268 executions/142 distinct以及真实RV64 formal+c4 release库/default check通过；新增3个mapper用例覆盖1/511/512/513/16384页、表页别名、active/unused损坏与close拒绝无部分清理。host使用真实aligned表数组与synthetic HPA，不证明硬件TLB；native kernel owner只交叉编译。M1两侧exact local capability/loan/terminal和原parent合法关闭仍未接线，当前生产source capability仍来自整份reservation，因此本片不能声称实际M1 header/peer隔离、private handoff、资源freeze或guest；2.2/2.3/2.5保持开放。

### 2026-10-06：canonical M1 双bundle backing推导前置

原 B1 2.3 的[canonical M1 双bundle backing推导](evidence/20261006-b1-m1-local-source-bounds.md)在原sealed reservation和M1 parent中复用原BootSourceApertureBacking：只接受同一CPU parent指针/长度的实际M1 parser view，固定SYSTEM offset4096、normal起点为SYSTEM 4KiB取整end、normal exactend为parent visible；单bundle rounded window不超过64MiB、完整rounded end不超原parent backing，HPA偏移checked并继承同一parent epoch。SYSTEM尾部是canonical zero padding，normal最后一页进入已scrub且sealed后不可写的parent tail；wrapper从已核两kernel pair的authenticated seal重parse并核stored epoch。原host enabled142/default128（270 executions/143 distinct）、真实RV64 formal+c4 release库/default check通过。新增原reservation用真实host aligned bytes/ledger检查Prepared/foreign同值view/stale authority拒绝、实际prefix与zero tail及Drop quarantine；原signed9/4 scripted-reader集成核wrapper/retain后同一两backing。输出是copyable placement事实，固定顺序不是VM loan身份，未发布M1映射、改变loan状态、mint terminal或释放parent；old v1 lease/closure API继续拒绝M1。完整VM/workspace/attempt/source/local身份、borrow/typed success/rollback/fence联合提交、Unused abort、parent合法关闭、设备gate、native M1 handoff、完整producer/资源freeze/guest仍开放，2.2/2.3/2.5不勾选。

### 2026-10-06：M1 local source 完整身份与 mapper 关闭事实

原 B1 2.3 的[M1 local source 完整身份与 mapper 关闭事实](evidence/20261006-b1-m1-source-identity.md)将source规格九元组作为authority-free数据投影，经原committed attempt、physical slot generation及sealed parent epoch派生，嵌入原opaque局部BootSourceApertureBacking；两侧canonical bounds/outer与local digest、VM kind和logical workspace均来自同一authenticated parser view。原mapper close preflight捕获完整source capability、physical WorkspaceResourceIdentity与hgatp root，commit在首个PTE store前逐项核对并重新validate live mapping；closed fact保留这些身份，只撤本地source映射/fence，control/resident与peer表不受影响。旧v1 BootPrivatePresentation拒绝M1-tagged mapping，不能以局部mapper fact触发整父source关闭。原host enabled143/default129及shared source2测试通过（274 executions/146 distinct），真实RV64 formal+c4 release库/default check通过；反例包括同parent epoch/HPA/length/local digest替换semantic tag、foreign预检、错physical workspace/root且无PTE effect，signed9/4 scripted-reader集成核committed seal至backing与retain身份链。本片只绑定local identity和mapping removal事实，没有唯一Borrowed loan、kernel/inventory联合typed terminal、Unused abort或parent release；logical manifest workspace到physical workspace/VMID的approved native route仍未消费，未发布M1 native execution/private handoff、完整producer/资源freeze/guest，2.2/2.3/2.5保持开放。

### 2026-10-06：M1 private handoff v2 局部身份合同与原消费者

原 B1 2.3 的[M1 private handoff v2 完整局部身份传输与消费](evidence/20261006-b1-m1-private-handoff.md)把同一 authority-free 九元组迁到无 feature 条件的原 shared receipt 合同；页采用 SOSBHP02/version 2、480-byte body 和 v2 Page/Receipt/InventoryBound domain，追加完整 120-byte canonical 局部身份。原 SourcePresented/Bound/Frozen/Failed 请求、响应、回执和 SoS ledger 比较完整身份及原 correlation，拒绝合法但不同 VM/workspace/outer digest/offset 的串线和 Some→None 降级；M1 success 数据回执保留 exact resident rootset，原 materializer cleanup→rollback ledger 保留身份且 v3 digest seed 绑定它。单 bundle 明确采用 None/zero 扩展，v1 wire 不回退解码；D123 已同步。原 committed sealed parent 可投影两份局部 presentation 数据，但没有生产 publisher 调用或 Borrowed 授权；独立 host seal 投影测试和原 session/SoS client/ledger fixture 测试不能合称真实 producer 通路。当前两处 single-kernel native entry 在 PTE admission 前拒绝 Some。五套测试配置共 1989 executions，两个 RV64 formal+c4 库 build、SoS formal bin check 和两侧 default check 均通过；全部十项最终控制 exit 0。logical workspace→physical workspace/VMID native route、唯一 local loan、双 VM 原 inventory/kernel/resident/source 联合 terminal、Unused abort 和 parent release 仍开放；完整 producer、native execution/资源 freeze/guest 未交付，2.2/2.3/2.5 不勾选。

### 2026-10-06：B1 2.3 SourcePresented authenticity consumer 修复

原 B1 2.3 的[SourcePresented authenticity consumer 修复](evidence/20261006-b1-m1-authenticity.md)补齐 f90bae33 的确定遗漏：原真实性 helper 对 M1 Some 使用既有 from_m1_local 构造器，保留完整九元组、原 trust epoch/generation；None 仍走原单 bundle 构造器。原 source-lease 纯比较接收真实性 receipt，两处既有 caller 均仍从已 verified semantic 取 receipt，不改变语义校验、完整 tuple 比较或 native Some 准入门。真实调用原两种 helper 与原 predicate 的定向测试覆盖 SYSTEM/normal、None/None、双向 Some/None 及相同 epoch/local digest 下 workspace、outer digest、VM kind+合法 offset、normal offset 漂移；红控制真实 5 tests 中 2 fail，修复后 formal+C4/default 5+5 与旧 semantic/native gate 1+1 全部通过（12 executions/7 distinct），三项 SoS RV64 控制通过。首次不存在 feature gate 导致只跑两项旧测试的 exit 0 不计为红证据，原日志和两阶段源码均保留。fixture 页不证明 protected physical provenance 或真实 M1 producer/native execution；唯一 loan、双 VM terminal、Unused abort 和 parent release 尚未接线，2.2/2.3/2.5 继续开放。

### 2026-10-06：B1 本地 kernel 编译消费前置

原 B1 2.3 的[M1 本地 kernel 编译消费前置](evidence/20261006-b1-m1-local-compiler.md)沿原正式 SoS entry 引入一个不可变编译输入：两个 thin bin 共用原 entry ABI、relocation、bootstrap 与 runtime body，SingleKernel 保留 full policy/None，M1 只消费早期本地 epoch、VM/workspace、root/grant/memory、placement 与 stack/table 尺寸。复用原逐对象真实性校验、root policy 与 effect-free planner，拒绝身份、epoch、对象字节、固定索引、尺寸及 live entry/placement 漂移；合法 M1 在返回 Prepared/PTE permission 前明确 NativeNotAdmitted，原 terminal loop 的 a0 仅保留拒绝诊断。synthetic 9/4 source 经原 emitter 生成，两份实际 ScriptOS Native SoS ELF 经原 ELF producer 得到真实 revision/plan/image，再核本地输入字节与实际 mapping 容量；release 反汇编确认 entry 实际调用 consumer。formal-M1/default bootstrap 14/10 与 packaging7通过（31 executions/21 distinct），两份 M1 与旧 C3 release ELF 构建通过，缺编译输入拒绝。开发夹具与 copy-stage 错误保留但不计最终控制；测试窗口32MiB/table256KiB是合成编译事实，不改正式容量。唯一 provisioning→emitter/build/完整批准 driver、实际 NORMAL4 producer、protected native route/loan/双 VM terminal/parent release、完整资源freeze与guest仍开放，2.2/2.3/2.5不勾选。

### 2026-10-06：原 kernel receipt 完整身份消费

原 B1 2.3 的[原 kernel receipt 完整身份消费修复](evidence/20261006-b1-kernel-receipt-identity.md)关闭 kernel receipt 未消费完整 M1 身份的确定遗漏：同一 lease tuple 进入原 receipt/v4 摘要、Bound matcher 全等核 Some/None 与九元组，原 finalizer 核 mapper 同一 source capability；现行 single-kernel prepare 在 payload 解释前拒绝 Some。固定旧 matcher 两侧反例均真实失败，修复后 default4/C4原模块148通过（152 executions/148 distinct），两项实际 ScriptOS Native 库控制通过。host 精确 receipt/pure planner 提取与原 mapper 使用 shape/硬件 adapters，不能当 Native owner 或 guest execution；完整 rlib/98 raw.d/110 repo inputs 与 locked deps 保全。仅关闭窄 receipt 子项，正向 authenticated M1 planner/physical route/actual pair、loan/原 composite terminal/parent release、完整 producer/资源freeze/guest 与 2.2/2.3/2.5继续开放。
