# C5 服务启动蓝图 — 当前文档窗口任务

> 设计交接已完成；实施状态逐项记录于第 2 节，切片边界见[implementation-plan.md](implementation-plan.md)。BP1 的 host codec 证据不代表 BP2–BP5 或生产 guest 验收。

## 1. D139 document handoff

- [x] 1.1 读取D139与M1运行组成正文，将Foundation/WorkspaceSeed/普通服务图、assembler配置owner、loader职责、Terminal登录控制、显式恢复和故障策略转写入design.md；保留C4为历史迁移事实。
- [x] 1.2 编写BP1–BP5实施交接计划，逐切片记录依赖、现有/计划文件、交付、失败/验收和消费者；明确BP1/BP2 codec可先行、BP3需F2、BP4先SYSTEM后normal。
- [x] 1.3 同步proposal的范围、影响、D139权威引用与未完成状态；将后续runtime步骤留在implementation-plan，不伪称wire、预算或实现完成。

- [x] 1.4 读取zinit固定commit的限定源码并记录平台耦合/合同差异；按用户后续澄清改为设计参考，移除BP1/BP3强制移植前置，同步D139与正文；仅低成本独立代码可选复用，未声称移植或节省实现量已验证。

## 2. Implementation window

- [x] 2.1 BP1：固定[格式无关loader入口合同](../../../docs/interfaces/service-protocols/workspace-loader-v1.0.md)与[默认DAG v1线级格式](../../../docs/interfaces/storage-formats/service-blueprint-dag-v1.0.md)，交付无权威共享codec、canonical正反语料和逐节点父ceiling/授权检查入口；子ceiling可重叠，真实需求/预留由原owner核对。host证据见[BP1收据](evidence/20261005-bp1-loader-dag-codec.md)。本勾选只覆盖结构与资源检查，不代表启动目标身份、真实loader、普通launch或guest Ready。
- [ ] 2.1a BP1/F1：定义普通 SYSTEM 与 User 服务共用的持久 exact Action 目标引用，绑定选定 Assembly 来源、已检查 deployment/variant/依赖选择、PackageRevision 与目标身份；据此修订 DAG node codec 并在首个 launch 前由原 owner 独立核对。当前 PackageManifest Entry ordinal 不是 Action，host NativeAction 的输入 instance ordinal 也不是持久 PackageInstanceId；F1 静态前置已将普通部署、Action 与 load-plan 硬切为 SYSTEM/User v2；这些 host 摘要仍不是获批准的持久 exact target，不可把自报字段当作 SYSTEM launch 权。
- [x] 2.1b 原 2.1a 的无权威 host 引用/codec 切片：共用 F1 的 [112-byte Native Action Reference](../../../docs/interfaces/storage-formats/native-action-reference-v1.0.md)，默认图硬切 [DAG v2](../../../docs/interfaces/storage-formats/service-blueprint-dag-v2.0.md)，原完整 checked owner source/ObjectId/realm/name 经原 LoadPlan 重建。SYSTEM/User、输入重排、同包不同 provider、非 canonical 和实际超限来源的 host 验证见[证据](../c5-native-application-launch/evidence/20261006-f1-pinned-action-reference.md)。不完成独立来源授权、闭包保留、BP2 记录、整图真实准入或 runtime；2.1a 保持开放。
- [x] 2.1c 原2.1a与F1 2.1t的无权威target合同：DAG v3与configuration v2共用144-byte完整Assembly record ID+原Action；declared dependencies同时包括record/source，Selection v1/128不变。沿F1同一checked SYSTEM/User/provider/reorder语料及shared canonical/拒绝门验收，Host1492/0/26、本代Native与原静态预算门、独立v209通过；归档/清理见[同一有限证据](../c5-native-application-launch/evidence/20261011-f1-exact-assembly-target.md)。来源批准、完整保留、SYSTEM grant/User admission、实际loader与launch继续开放。
- [ ] 2.2 BP2：本地assembler持久配置/next-start/last-usable与同盘选择、受限RO view及管理授权。

原 2.2 的历史无权威 [配置/选择 v1 字节合同](../../../docs/interfaces/storage-formats/blueprint-selection-v1.0.md)先行：immutable opaque config 绑定本地 workspace、revision、原 exact ordinary SYSTEM loader reference 与声明 raw 依赖；parser/encoder 拒绝合法 User loader reference，普通 User DAG target 的 admission 合同保留。同 owner 的选择记录分别保存 next-start/可选 last-usable，并绑定 StoreId/workspace。声明列表不是完整闭包批准或递归 retain；实际 Head/CAS、durable claims、管理 grant、RO view、必需目标事实和运行 consumer 未切换，2.2 保持开放。最终源码/测试/保全见[局部证据](evidence/20261006-bp2-selection-codec.md)。

当前配置合同硬切[configuration v2](../../../docs/interfaces/storage-formats/blueprint-selection-v2.0.md)，loader引用固定完整Assembly record与原source，声明依赖必须同时含两ID；Selection仍为v1/128。上述历史收据只验原v1字节；当前合同的有限验收见2.1c/F1 2.1t，原2.2运行consumer保持开放。

BP2 journal 的有限前置已切到[operation v2](../../../docs/interfaces/storage-formats/native-assembly-operation-v2.0.md)：同一原 Ref 中编码 Assembly/Selection kind，恢复完整链后只从最近已提交 Selection terminal 得出持久选择，pending Prepare 保留上一版。shared codec 9 项、system-services recovery 6 项、旧 Assembly writer 8 项及 formal-sort-bounds 12 项 host 测试通过，OpenSpec strict 有效。这是当时的记录/恢复前置；后续 writer 与 Entry 接点见下段。RO view、管理 grant、last-usable 报告和 Guest 验收仍开放，2.2 保持开放。

初始 boot selector 的受信输入字段已先行：assembler `StartupData kind=2` 在原 Native source 后独立携带 32-byte Blueprint Selection ObjectId，MM 的前缀不变；signed BootRoot 的这组字节只提供待核验对象定位。共享 ABI、host encoder 与 guest selector 的局部正反测试通过，[有限证据与 main 基线失败对照](evidence/20261020-bp2-initial-selector-wire.md)已记录。assembler 原 RawStore client 的精确 Selection/config 读取、`RuntimeAssemblyOwner` 的 loader/图 exact target 静态核对，以及同一 journal 的 Selection Prepare→terminal writer 已接入 Entry 的 Assembly 提交后、Ready 前路径。原 writer 核验混合历史的 Selection/config 保留 Ref 与字节，Selection writer 的 10 个持久回复丢失边界及 Assembly-first 重启顺序经 Host 模型验证；双特性 RawStore 44 项测试与 RV64 assembler 的编译型检查通过。机器 producer 仍未预置实际普通 loader 的配置/Selection/闭包，当前生产输入仍为空 locator；编译型检查使用非运行临时 profile，不构成真实机器或 Guest 验收。RO view、独立管理 grant、last-usable Ready 报告和实际 loader 启动保持开放，2.2 不关闭。

已提交 Selection 到本次 loader 的只读配置路径现接入原 Namespace provider：assembler 保留 exact config ObjectId/长度，借 Kernel 返回的 selector/revision/instance 限定`/system/loader/configuration`，每次通过原 RawStore client 读取不超过480字节；详见[局部证据](evidence/20261020-bp2-config-namespace-view.md)。生产机器仍未选择/运行真实 loader，且尚无完整 loader 读取与启动上下文核对、Guest 证据，因此 2.2 继续开放。

M1 SYSTEM assembler 根产物构造现可接收可选的初始 Selection ObjectId，并把它写入原已签 StartupData；产物重读核对该值，NORMAL 或无独立 Native source 的 SYSTEM profile 拒绝非空 locator。生产 CLI 仍传空值；Host 构造/拒绝测试与 CLI 检查见[局部证据](evidence/20261020-bp2-selection-root-artifact.md)。实际 RawStore 预置、真实 loader 包和 Guest 路径仍待交付，2.2 保持开放。

离线原盘 provisioner 现可在同一个 assembler domain 预置初始 Assembly/configuration/Selection 对象及原 assembler retention Ref，并核第二遍盘内 Package Ref sequence 与 Assembly 中的每条发布事实；M1 writer 拒绝已签 locator 与预置 Selection ID 不一致。两遍测试与边界见[局部证据](evidence/20261020-bp2-initial-raw-seed.md)。生产 CLI 仍未构造真实 loader 的首启记录，2.2 保持开放。

生产 M1 构建入口现可从[外部三记录目录](evidence/20261020-bp2-seed-cli-input.md)取得初始 Blueprint，在前后两阶段以相同 locator 构造 SYSTEM root，并由原 raw image writer 预置同一组字节。在该阶段，机器仍选择 `native-content` fixture，真实 loader 的已签包、独立 source approval 和有效首启记录未生成，2.2 保持开放。

后续机器已改为固定两个真实签名普通 SYSTEM 包的 source/catalog，并从原 Package Ref 生成初始 Blueprint。预置只保留 configuration/Selection；Assembly Record 由 Guest 原 owner 在 Source Ref 之后提交，避免混合 journal 回放的 retention 顺序倒置。[generation 10 的严格 SYSTEM9 Guest 收据](evidence/20261020-bp2-real-machine-system9-guest.md)证明 Assembly 与 Selection 的 Prepare/Committed 均在原盘出现，九个基础 root 均 Ready。普通 loader 消费、last-usable 和恢复仍未验证，2.2 保持开放。

后续 [generation 11 真实机器 grant 收据](evidence/20261020-bp3-loader-grant-system9.md)已将所选 loader 与 reporter 的初始 Namespace 权限改为各自原 owner 要求的有限组合；完整 producer、静态栈证明及严格 SYSTEM9 Guest 再次通过。旧 fixture 的扩展观察器在第九个 Ready 后只看到 assembler 空 Receive，未见真实 loader Namespace 请求并超时。配置消费与 last-usable 仍未验收，2.2 保持开放。

- [ ] 2.3 BP3：真实普通loader进程、图推进、Ready/失败/退出观察、停止与死亡子树清理。

BP3 的正式 `system-services` 包现有有界默认 DAG 推进核心：整图 admission 先于任何 Start；`Requires` 等 Ready、`StartAfter` 只排序；原 launch/stop operation 在结果未知时保留，错实例/重复序列拒绝；失败沿 `Requires` 传递，Stop 按逆依赖次序等待原 owner 收据。Host 状态测试及适用范围见[局部证据](evidence/20261020-bp3-loader-state-core.md)。现已有[实例绑定的只读配置 view](evidence/20261020-bp2-config-namespace-view.md)、[可构建的普通 loader ELF/包候选](evidence/20261020-bp3-loader-elf-package.md)、[来自原 assembler 的 SYSTEM workspace/预算绑定](evidence/20261020-bp3-loader-context.md)、[PM 启动回执的精确进程 epoch](evidence/20261020-bp3-pm-start-epoch.md)和[assembler 保留的所选 loader 启动事实](evidence/20261020-bp3-loader-instance-owner.md)；机器尚未选择该包，loader 在本地整图预算准入后仍主动失败，见[配置读取证据](evidence/20261020-bp3-loader-config-binding.md)。scoped assembler/PM/Ready provider wire、`BoundToLauncher` 与 loader Guest 验收未交付，2.3 保持开放。

已提交配置的 revision/长度/摘要现在由 assembler 附在选定 loader 的普通 StartupData 末尾参数，loader 经真实 `ReadClient` 循环读取配置，且有界 helper 在返回 DAG 字节前核对 Namespace view 的 EOF、长度和摘要；[原局部证据](evidence/20261020-bp3-loader-config-binding.md)仅覆盖当时的 Host producer 与纯 consumer，后续接线见 `service-loader.rs`。assembler 另有[最小交接的原 owner 接受条件](evidence/20261020-bp3-loader-handoff-owner.md)：仅在精确绑定且原 PM Started 后记录原 epoch，拒绝过早、错实例与重复报告。该原证据不包括调用 wire、scoped grant 或 provider 接线。

最小交接的[受限 Namespace wire 与 provider 入口](evidence/20261020-bp3-loader-handoff-wire.md)已接入原 Kernel/PM/assembler 链：仅精确选中 loader 能获得 Report bit，provider 以 Kernel binding 接受，成功回原 PM epoch。loader 缺少完整 scoped 控制能力而未调用此入口；机器未预置实际 Selection，Guest 与 Ready/停止链未验收，2.3 继续开放。

Selection terminal 返回的已核验 DAG 字节现由 assembler 原 owner 保留；[局部证据](evidence/20261020-bp3-retained-node-target.md)验证按 Kernel 描述的精确 loader 绑定和节点 ID 解析原 checked Action，且拒绝交接前、错实例、错节点、错摘要及长度。该收据只覆盖只读解析，后续 scoped 接线见下段；2.3 继续开放。

后续[局部接线](evidence/20261020-bp3-scoped-launch-start-lineage.md)把 scoped `LaunchNode` 接到原 assembler LA/MM/PM 路径，并在 PM Start 同次请求传递、核验和记录 loader epoch。Kernel 存活进程 D90 Stop、loader 的 Ready/失败/退出及 Stop consumer、真实首启 Guest 均未完成；2.3 继续开放。

PM 现在可通过原 endpoint 接受已批准 Assembler 的 exact child Stop 请求，按原 `BoundToLauncher` cache 取 coordinator 发起 Kernel D90；launcher 死亡 journal 行触发同一子树停止，父行 durable Confirm 等待已知子 Stop/死亡事实。[局部收据](evidence/20261020-bp3-pm-stop-endpoint.md)只覆盖 PM wire/owner 与 Host 验证；scoped Assembler/loader Stop、完整 cleanup receipt 和 Guest 仍未完成，2.3 保持开放。

[所选 loader 的 scoped Stop 接线](evidence/20261020-bp3-scoped-stop-chain.md)现把 Namespace operation7 经 Kernel 精确 view、Assembler 原节点启动事实和 PM operation4 接到 D90；使用测试密钥的完整离线 producer 与 PM 同源 Core 请求/回复测试通过。loader 入口尚未驱动该操作，也没有 Ready/失败/退出观察和原 owner cleanup receipt consumer；当前 Guest 仍选 fixture，故 2.3 保持开放。

[普通节点 Ready 报告](evidence/20261020-bp3-node-ready-report.md)与[所选 loader 的 exact 节点观察](evidence/20261020-bp3-node-observation-view.md)已分别接入 Namespace operation8/9：报告方只持自身 view 的 Ready bit，Assembler 用 Kernel 认证的原启动绑定取 PM epoch 并分配单调序号；查询方须给出节点 ID 与该 epoch。此阶段只产生 Ready，后续 PM completion 接线见下段。

[PM completion 的原 owner 观察回填](evidence/20261020-bp3-pm-completion-observation.md)现于 history 持久提交和 Confirm 后才把精确节点更新为 Failed/Exited，并保留 D90 exit；错进程、epoch、SYSTEM context 与重复终结拒绝。此阶段的 loader 消费见下段。

[loader 运行循环](evidence/20261020-bp3-loader-live-loop.md)现接入本地请求 token、scoped Launch/Observe/Stop 与 Confirm 后 PM completion 的状态消费；该 ELF 已独立构建。该阶段的节点启动失败处理限制见下段；last-usable 发布、真实首启机器来源和 Guest 验收仍待交付，2.3 保持开放。

[PM TargetFailed 的节点回复](evidence/20261020-bp3-target-failed-reply.md)现只对已证明释放 Start authority 的此一终态回复 `Unavailable`，loader 据此阻断 `Requires`；其它启动失败仍按原 fail-stop 处理。last-usable 发布、真实首启机器来源和 Guest 验收仍待交付，2.3 保持开放。

[普通 Ready reporter 候选](evidence/20261020-bp3-ready-reporter-candidate.md)现具备独立 EntryContract/Native ELF 和经原 Namespace owner 的一次 Ready 报告入口；离线 service package builder 支持显式合同 ID。该阶段候选尚未纳入机器 source/catalog 或实际 Guest 图，2.3 保持开放。

后续[真实机器首启收据](evidence/20261020-bp2-real-machine-system9-guest.md)已将 `service-loader` 与 `ready-reporter` 纳入机器批准 source/catalog 和初始单节点 SYSTEM 图；严格 SYSTEM9 Guest 在 assembler 完成初始 Selection terminal 后通过。该门停在第九个基础 root Ready，尚未观察普通 loader 读取配置、Handoff 或 ready-reporter Ready，因此 2.3 保持开放。

真实机器初始 grant 的缺口已按[后续收据](evidence/20261020-bp3-loader-grant-system9.md)修正并重过 SYSTEM9；扩展诊断仍未观察到 loader 的第一个 Namespace 请求，普通进程的 fault/exit 或调度边界待查。2.3 保持开放。

后续[首个普通内容应用严格 Guest 收据](evidence/20261021-bp3-content-app-guest.md)已在同一签名机器来源中贯通初始 Selection、真实 loader、Ready reporter、`Requires` app、两次 provider 内容读取、退出与 PM Completion ACK；正式 fresh Guest 为 PASS、1988 公开事件且输入稳定。DAG v4 仅为节点携带逐次显式 argv。last-usable、管理 grant、完整恢复与 BP3 死亡/停止/失败矩阵尚未验收，2.2/2.3 仍开放。

[loader 死亡回执门](evidence/20261023-bp3-loader-completion-gate.md)把原 PM 已持久 Confirm 的 loader 本体 Completion 也回填到 assembler：精确 epoch/context 拒绝错代与重复，已终结的 loader 不再发起新节点启动或使留存的 Ready 事实发布 last-usable。Host 验证通过；死亡子树的实际 Guest 收据及完整失败矩阵仍待验收，2.3 保持开放。

[迟到 Ready 拒绝](evidence/20261023-bp3-late-ready-after-loader-death.md)沿同一 loader Completion 的 `cleanup_exit` 事实，阻止已启动子节点在 loader 终结后再写入 Ready；两组原 owner Host 测试各22项通过。Native producer、死亡 Guest 与子树 cleanup 仍开放，2.3 不勾选。

[Stop 已知拒绝重试](evidence/20261023-bp3-stop-refusal-retry.md)修复正式 loader 在 PM 零效果期限拒绝后永远等待 Completion 的停滞：复用原子节点 Stop token，只在 Namespace 已返回 `Unavailable` 后重新请求，下一轮先观察已确认 Completion。两组 `service_loader` Host 各11项及正式 RV64 loader check 通过；Stop/死亡 Guest 矩阵仍待验收，2.3 不勾选。

[generation 45 last-usable 首启收据与重启边界](evidence/20261021-bp2-last-usable-fresh-and-restart-boundary.md)已证明原 owner 在必需 Ready 事实后提交更新 Selection，正式严格普通主链 Guest PASS，原盘保留 Ref 可独立读回。同盘重启在 assembler Ready 前因 Audit 持续写入耗尽当前 Raw 区失败，沿 A3 单独处理；BP2 恢复、RO view、管理 grant 与整体 2.2 仍开放。

后续 [128 MiB M1 有限同盘重启收据](../c5-durable-audit-delivery/evidence/20261021-a3-m1-normal-capacity-restart.md)已使父/子严格普通主链均 PASS，并从子停止盘读回 last-usable Ref 与前后 Completion Head。BP2 的这一条具体恢复路径已验证；持续容量、RO view、管理 grant 与完整 2.2 仍开放。
- [ ] 2.4 BP4：SYSTEM和normal实际默认服务图及Terminal交互门consumer。
- [ ] 2.5 BP5：显式next-boot恢复与停机host provisioning。

BP1只固定无权威入口和默认配置格式；实际数值资源预算、grants、服务工件与guest运行仍由后续切片从真实生产链取得。不得把本轮host codec当作BP2–BP5或M1完成。
