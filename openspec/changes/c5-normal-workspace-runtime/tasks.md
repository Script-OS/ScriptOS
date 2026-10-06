# Tasks: 两VM与本机可信调用

> 当前窗口只完成设计交接；以下勾选不代表wire、代码、资源预算、guest或M1完成。未来实施步骤在[implementation-plan.md](implementation-plan.md)，领取前投影当前切片并检查umbrella phase。不得因本文件设计清单已完成就归档本change。

## 1. Design handoff

- [x] 1.1 按D132–D139将本change语义与权威正文/ADR对齐，保留当前实现与目标的区别。
- [x] 1.2 补齐4个实施切片的前置、模块范围、提交/失败/恢复合同和真实consumer，见implementation-plan。
- [x] 1.3 固定正向/拒绝/故障/恢复的验收交接及非目标；数值wire分配与真实工件预算归首个适用实施切片，不冒充已验证。

## 2. B1 分阶段签名画像

- [x] 2.1 shared 层固定两 VM 的 Foundation/WorkspaceSeed 角色、StartAfter 最小依赖、稳定 kernel revision/root profile 批准及独立 M1 digest 域；host 正反测试见[部分证据](evidence/20261005-b1-shared-profile.md)。这仅是 authority-free 画像合同，不代表签名源或启动运行已迁移。
- [ ] 2.2 machine manifest/packaging 生产真实 normal kernel、Foundation、seed 来源，绑定新代 header/digest 与九个受限 raw caller domain，拒绝旧统一 root 健康解释。九 caller 的[值层和摘要](evidence/20261005-b1-raw-domain-policy.md)、v2 [slot/control codec](evidence/20261005-b1-slot-control-codec.md)、host [签名 header 预备器](evidence/20261005-b1-signed-slot-host.md)、[真实 ELF 对批准 pair 的局部重建门](evidence/20261005-b1-elf-approval-rebuild.md)、[双 bundle 对账入口](evidence/20261005-b1-source-reconciliation.md)、[根对象语义核对](evidence/20261005-b1-root-object-semantics.md)、[PM 本地授权表形状](evidence/20261005-b1-pm-grant-topology.md)、[PM StartupData/真实 ELF 局部转换](evidence/20261005-b1-pm-startup-selection.md)及[PM complete root artifact](evidence/20261005-b1-pm-root-artifact.md)已先行；尚无由 machine manifest 授权的真实双 VM artifact producer 或运行授权。
- [ ] 2.3 HiveBase 与两个 kernel 消费分类、实际来源 lease、初始 grants/Ready/失败边界；完成 B1 T1 负向语料、每 VM owner 表和真实工件资源预检，再移交 B2/F1/A2。MM 的[本地 typed 合同/complete artifact/Entry gate](evidence/20261005-b1-mm-local-contract.md)已先行，actual local kernel 批准/adapter、完整 machine producer、MM/seed 生命周期及 guest 仍开放。

2.2/2.3 的实现前置及验收补充见[无环构建审计](../poc-to-target-cutover/reviews/20261005-b1-kernel-build-graph-review.md)：局部编译输入先于 kernel ELF，完整 machine manifest 后于 exact ELF revision；topology v3 在同一画像批准实际 plan/image 的固定局部索引和两个 object digest。真实生成/整组工件对账、同 policy 双序号及私有 handoff 的局部批准/全代关联须共同闭合。未交付前保持两项开放，不以规格修订或 codec 测试勾选。

shared 已将两侧固定索引与 pair 摘要纳入 v3 画像值层，正反测试及明确未覆盖范围见[局部证据](evidence/20261005-b1-kernel-pair-policy.md)。它尚未从真实 kernel ELF 派生批准值，也未在 manifest/HiveBase 对 actual pair 执行核对，2.2/2.3 保持开放。

2.2 的无环编译前置另有[本地 typed 源码投影与后置对账](evidence/20261006-b1-local-kernel-source.md)：复用原 root/grant/内存序列化器和 M1 同一结构检查，输出本 VM 的 epoch、角色选择、placement 与 stack/page-table 参数；生成 API 不接收任何最终 kernel 或全机摘要。合成两侧输入的源码编译回读只证明 host 投影闭环。真实 root artifact/provenance、唯一机器 provisioning、两份 kernel 构建及完整 manifest producer 和私有 handoff 尚未接线，2.2/2.3 不勾选。

原 2.2 的[完整机器输入分型与 source 投影](evidence/20261006-b1-complete-machine-input.md)在既有 Manifest 内绑定两侧 placement 与唯一 topology v3，以 v6/tag2 固定完整 preimage；source 对账入口从同一 Manifest 取得 topology、workspace 与槽容量。旧 C3/C4 消费者在原副作用之前拒绝 M1。此为数据与拒绝门前置，实际九/四根 producer、九 raw caller grants、私有 handoff、资源与 guest 尚未完成，2.2/2.3/2.5 保持开放。

原 2.2/2.3 的 [Assembler preparation 依赖迁移](evidence/20261006-b1-assembler-seed-dependencies.md)已同步初始五 handles、两 bulk profiles、Ready v7、真实 ELF/linker 与 kernel 路由，移除 pre-Ready Identity 调用；当前 Package/raw 验证、domain-4 Head 持久化和 heap 释放语义保留。实际新 C4 十一根 preparation guest RC=0，完整原 formal 仍被既有 PID/裸地址债务门拒绝。该局部闭包不交付 M1 九/四根 producer、Identity 未就绪隔离或普通 LaunchAuthority/PM/Identity admission consumer，2.2/2.3/2.5 与 F1/F2 保持开放。

原 2.2 的 [完整 root provenance 输入门](evidence/20261006-b1-source-provenance.md)现已在同一 approved source encoder 必需消费九/四根 canonical detached attestations，以同一 Manifest 的 roster/epoch 验已核对 PackageRevision。完整 packaging lib 154 passed/10 ignored，覆盖全部 13 根的拒绝与合法同 package 跨 VM 复用；合成 host fixture 不代签真实 producer、source lease、grants、资源/guest，2.2/2.3/2.5 保持开放。

原 B1 2.2 的 [两侧 Foundation 六工件生产入口](evidence/20261006-b1-foundation-artifacts.md)现已复用既有 M1 PM/MM 与 Audit builder，固定两侧3/7/11、组内 workspace/gen 一致及跨 VM workspace 不同；新 M1 配置实际 PM/MM/Audit ELF 生成六份完整 artifact。packaging lib 157 passed/11 ignored，独立 actual 用例1 passed；fixture 部署/provenance 不代签唯一 provisioning 或最终 Manifest 批准。完整九/四根、两 kernel、source/handoff、grants 和运行时仍开放，2.2/2.3/2.5 不勾选。

原 B1 的 [SYSTEM boot RawStore 三项投影](evidence/20261006-b1-system-boot-raw-bindings.md)复用已检查 topology：同一 SYSTEM roster 的实际 `u64` role 与九 caller policy 中 Audit/Package/Assembler 的 domain/mask 配对，最终按实际 role 排序；非序数 role 与独立 domain/mask 的三项、30 个 operation 决策及 boot gate 拒绝路径已测。合法 ordinary User 与 System 均在 SYSTEM workspace 下拒绝；同 generation/同 role 但属于 normal workspace 的 BootRoot 也拒绝。shared 默认配置 230 passed、`boot-handoff` 配置 273 passed，均 RC=0。它只用于 final-kernel 批准后的只读数据对账，不是 pre-ELF 编译输入、grant 或真实 runtime table consumer。普通 SYSTEM issuer/授权、实际 raw ELF/Ready/staging 预算及逐字段 topology 对账仍须同一 provisioning 闭合；其余六项 ordinary/normal caller 的 grants/transport consumer 未交付，九域业务 stream/staging 状态不得以三行 boot 表替代，B1 2.2/2.3/2.5 保持开放。

原 B1 2.2/2.3 的 [RawStore 业务域消费迁移](evidence/20261006-b1-raw-provider-domains.md)让同一 owner 的 stream/staging roster 严格等于 canonical 业务域集合，boot caller 表继续只参与 Receive 授权。M1 九域从同一 checked raw policy 在 pre-ELF 阶段派生；九槽 host 接点、constructor 拒绝及原 ticket/replay/abort/scrub 已测。最终 shared 默认238、`boot-handoff,raw-store-format`351，真实 C3/C4 RawStore ELF 的原完整工件/Ready/0与256页检查通过；packaging lib157 passed/11 ignored，另 actual1 passed。初版测试 admission 数据失败保全并仅修 fixture。真实 M1 RawStore ELF、九域资源 freeze、普通 SYSTEM issuer、ordinary/normal grants 与 transport 尚未交付，2.2/2.3/2.5 保持开放。

原 2.2/2.3 的 [M1 RawStore 编译与工件闭包](evidence/20261006-b1-m1-raw-store-profile.md)已用同一 checked 九 caller policy 与实际 RawStore/Audit/Package/Assembler role 生成 pre-ELF 源码；target 同一 PROFILE 派生 boot3/provider9、576页 staging、v6 Ready及200字节 readonly metadata，原 packaging owner逐字节核对实际 ELF 后生产完整 artifact。生成源码编译回读、完整9/4 topology 后置重发及 role/domain/mask 漂移拒绝通过。最终 shared 默认240/runtime354，packaging lib159/12 ignored，实际 C3/C4/M1 两用例2 passed；真实 M1 staging linker bounds576页、plan640/image823296/mapped3891200通过。公开 fixture role77与部署/provenance 只证明同输入到工件的内部一致；唯一全机 provisioning、真实九域预算 freeze、ordinary/normal issuer/grants、transport、完整启动及 guest仍开放，2.2/2.3/2.5不勾选。初版 test 编译错误、section flags过严及used触发GNU OSABI拒绝均保全；最终保持原Native ABI门。

- [x] 2.4 修复 v3 golden assertion 的 feature 边界：仅在 `boot-handoff` 启用时调用 `policy_digest()`，默认 feature 保留同一 topology 值层正反测试；原 E0599、双配置完整 shared test target 与清理见[修复证据](evidence/20261005-b1-v3-feature-gate.md)。未改 production feature 或 v3 preimage；原[独立审计](../poc-to-target-cutover/reviews/20261005-b1-v3-and-assembler-review.md)的 B1 2.2/2.3 仍开放。


原 B1 2.2 的 [SYSTEM Entropy 局部制品片](evidence/20261006-b1-m1-entropy-artifact.md)复用原 Entropy owner、C4 MM v3 单项 client operation/Ready、五 handles 与一页 WriteTransferred 源窗口；从既有 QEMU 实际 role 常量核 role7，固定 local index6/object27，M1 artifact 同时要求 Audit bit2 和 RNG bit4，旧 C3/C4 RNG-only 投影与新入口互拒。M1 缺 c4-memory-import 在 target 编译前拒绝。实际三种 RV64 ELF 与完整 plan/image/context/handles/provenance 已验；C4/M1 五个 LOAD 的布局和加载字节相等，whole ELF 与 PackageRevision 分别绑定，不宣称二进制全等。完整9/4 producer、唯一 provisioning、两 kernel/source/handoff、普通调用者及 guest/failure consumer 仍开放，2.2/2.3/2.5 不勾选。

原 B1 2.2 的 [SYSTEM Package 局部制品片](evidence/20261006-b1-m1-package-artifact.md)复用原 owner 和同一 checked RawStore pre-ELF 输入；target 从语义 caller 读取实际 Package/Assembler role，保留 200B readonly metadata，Ready v6 绑定消费事实而 artifact getter 对完整 profile 全等。M1 精确三读 mask7、Audit/Raw 依赖36、local index7/object31，原 C4 v5 及新入口互拒；Ready 相同的 Audit role/normal row 漂移仍拒绝。shared240/355、Package88、packaging163/14 ignored 通过，实际 C4/M1 双 ELF 用例显式1 passed；保留初版 alloc/LTO recipe 错误及原门拒绝记录后按原 formal codegen 通过。Catalog/provenance StartupData、五 handles、一页 Raw Bulk 与原 MM 2MiB heap 生命周期保持；完整9/4 producer、唯一 provisioning、两 kernel/source/handoff、普通 authority/transport、failure/guest 尚未交付，2.2/2.3/2.5 不勾选。

原 B1 2.2 的 [SYSTEM Assembler preparation 局部制品片](evidence/20261006-b1-m1-system-assembler-artifact.md)复用原 owner 和既有 checked RawStore pre-ELF 输入：实际语义 Assembler/Package/Raw role 与 Assembler domain/mask 进入 Ready v8，原 200B readonly metadata 和完整 profile getter 全等门拒绝 Ready 等值漂移。固定 SYSTEM index8/object35、Audit/Package/Raw 依赖164、精确9项 Raw operation mask511（排除 ReleaseObject）；五 handles、两 Ordinary Bulk 及 Ready 前3个64KiB allocator页（48个4KiB MM页）的 heap 释放沿原 consumer。shared240/356、原业务49、packaging165/15 ignored、显式双actual1与四条编译拒绝通过；初版测试E0425保全并修复。两工件plan576/image86016/mapped393216，额外196608B临时heap不包含在mapped内。该片只闭合 SYSTEM preparation seed 的输入到工件；唯一完整9/4 producer、最终资源/两kernel/source/handoff、ordinary LaunchAuthority/PM/Identity、NORMAL transport、seed failure与guest仍待共同交付，2.2/2.3/2.5及F1/F2/BP3保持开放。

原 B1 2.2 的 [SYSTEM 九根组合制品入口](evidence/20261006-b1-m1-system-nine-artifacts.md)已按原 owner 生产 canonical PM/MM/Audit/Block/RNG/RawStore/Entropy/Package/Assembler 九份完整 artifact，固定3..35对象与实际roles1,2,3,4,5,6,7,8,11；同一deployment/Catalog/完整RawProfile及独立trust roster/epoch逐项复验，Block/RNG复用同一C4 MM v3/DMA合同并拒绝M1缺feature。九实际RV64 ELF、45二进制parts与9facts、packaging166/16 ignored和显式actual1通过；typed pre-kernel source编译运行核36对象摘要及九PackageRevision/Ready。静态mapped7741440B含SystemSecret3215360B，另Package2MiB持续heap与Assembler192KiB临时heap；显式memory fixture不是资源freeze。此片不交付NORMAL四根、完整唯一provisioning、两kernel/source/handoff、ordinary authority/transport、seed failure或guest，2.2/2.3/2.5及F1/F2/BP3保持开放。

- [ ] 2.5 闭合 2.3 同一代的 seed failure consumer：消费 machine-approved Foundation/WorkspaceSeed 分类，区分 StartCommit 的已认证目标终态与 PM 的错误 grant、非 canonical 回复及未完成/未知结果；seed 失败保留诊断并按依赖范围阻止就绪，独立 seed 仍按已批准依赖继续，Foundation 失败保留冻结语义。必须共同交付 kernel health/readiness、PM 终态观察、合法 Wait/Close 和原 owner 的 D90 回收，不能只按 status 值吞错或在当前 Unhealthy/Live/Consumed 前置下猜测重等、重发、close、退款。验收覆盖 normal/system、独立与依赖 seed、Foundation 对照、错误回复、stale/replay 及合法资源释放点；[固定输入反例和消费者前置](../poc-to-target-cutover/reviews/20261005-b1-seed-failure-consumer-review.md)。本项是原 B1 的细分交付，不另建启动或清理 owner。
