# changes/ — 活跃变更索引

OpenSpec 工作流：`proposal.md`（why/what）→ `design.md`（how）→ `tasks.md`（执行清单）→ 实现 → archive。
已完成 change 归档至 `changes/archive/`（CLI `openspec archive`）。

## 活跃 change

2026-10-13 [OS影响测试与扩散性review](poc-to-target-cutover/reviews/20261013-os-impact-review.md)：固定a01c810输入，Rust完整成功套件2819次通过/31 ignored、Python60次通过，两个custom RV64库与HiveBase RV64库check通过；失败尝试分别保留。未确认新产品缺陷，不重复立项；债务默认/zero门仍拒绝，实际Source death/ACK、ordinary Start与M1沿原C5/C7门验收。

2026-10-05 [M1设计提交闭包复审](poc-to-target-cutover/reviews/20261005-m1-design-publication-review.md)：承接46片审计，修正设计发布依赖、D139已定owner和A1/C1有限状态；设计与C1机制分开提交，全文档发布不代表登录或普通应用可用。

2026-10-03 的 [M1 端到端分解](poc-to-target-cutover/m1-e2e-plan.md)将剩余工作映射到十二项验收；[五项架构裁决](poc-to-target-cutover/m1-architecture-decisions.md)中，D2本地控制作用域已由D132确认，D4存储CoW原则由D133确认并在[D137](../../docs/decisions/D137-workspace-persistent-fork.md)进一步确定当前fork/静止快照语义，D3蓝图替换时机由D134、基础OS与上层服务阶段边界及加载器失败策略由D135确认，D1异步审计与容量背压由D136确认，D5最小clean边界由[D138](../../docs/decisions/D138-minimal-orderly-shutdown.md)确认；D139已补齐工程语义，[46个切片](poc-to-target-cutover/m1-implementation-handoff.md)给出完整实施交接。A1 local window/typed wire已有限实施并复审；C1局部机制已获host复审，四源码与实施收据随后独立提交。其余wire/真实预算/consumer沿原切片交付，C5出口与C7生产切换未完成；下列C5–C7 change同属唯一ActiveBatch的依赖计划，不构成第二条运行主线。

| Change | 定位 | 状态 |
|---|---|---|
| [`firmware-build-path-reproducibility/`](firmware-build-path-reproducibility/proposal.md) | 原固件路径独立构建与发布失败传播 | 两份候选字节相同已独立核验；P2发布失败/目录目标误报已修复，真实文件操作四控制独立通过；完整平台门与固件摘要准入开放。 |
| [`assembler-publication-source-permission-integrity/`](assembler-publication-source-permission-integrity/proposal.md) | publication-only Source 的 NativeElf 权限预期与 producer 一致 | 有限修正验收完成；正式回归services417、完整Native17 producer及13根原Stack/SP门独立通过；新ordinary MM实现、完整3a/Guest仍沿原门验收。 |
| [`architecture-debt-scan-error-propagation/`](architecture-debt-scan-error-propagation/proposal.md) | 债务扫描失败的退出状态与诊断传播 | 已实施（a1976e33），原4/4；独立错误传播检查13条完整记录、24次实际调用，后续分类器另核，不改实际余债。 |
| [`architecture-debt-observation-scope/`](architecture-debt-observation-scope/proposal.md) | host PID/否定说明/合法私有mapping的债务分类 | 已实施（4f2a15ae），原4/4；609冻结输入/10次独立checker复核成立，baseline PID819→800，当前808/624仍拒绝；收据stdout措辞已校正。 |
| [`poc-to-target-cutover/`](poc-to-target-cutover/proposal.md) | 长期实施程序与唯一 ActiveBatch | `C5-FIRST-USER-ACTIVATION`有限实施中；C3/C4 exit已达，C5出口与C7生产切换未完成，umbrella不归档。 |
| [`c5-durable-audit-delivery/`](c5-durable-audit-delivery/proposal.md) | C5 首次用户激活前的 durable Audit/self-accounting | A1 local window/typed wire有限实施（2c4ec4dc）已复审；A2–A4保持未完成，不代签持续持久交付。 |
| [`c5-normal-workspace-runtime/`](c5-normal-workspace-runtime/proposal.md) | normal VM、本地控制权威与同机SYSTEM gateway | PROPOSED / DESIGN HANDOFF READY；B1–B4，分阶段seed、本地单assembler与typed通道已定。 |
| [`c5-service-startup-blueprint/`](c5-service-startup-blueprint/proposal.md) | 基础层之后的服务分类、DAG蓝图与默认登录流程组织 | PROPOSED；D134/D135策略含四项后续建议已确认；独立常驻/受限读取/必需目标可用/服务级编排已定。加载器故障停止受影响依赖、留诊断并显式恢复，不自动重启循环；D139已收敛配置/生命周期语义，BP1–BP5负责规格与实现。 |
| [`c5-stream-terminal-foundation/`](c5-stream-terminal-foundation/proposal.md) | typed流、ByteChannel、UART与trusted terminal | C1局部机制host复审完成，四源码与实施收据独立提交；2.2–2.4及C2–C4未完成，不直启shell。 |
| [`c5-trusted-user-activation/`](c5-trusted-user-activation/proposal.md) | SecretBuffer、真实KDF/enrollment/session/admission | PROPOSED；真实trusted seat/VM/durable Audit前置。 |
| [`c5-workspace-vfs-environment/`](c5-workspace-vfs-environment/proposal.md) | typed VFS、data/safe/cwd/symlink、Environment | PROPOSED；持久owner/wire与真实用户consumer待闭。 |
| [`c5-native-application-launch/`](c5-native-application-launch/proposal.md) | 用户Promote、AssemblyHead、ordinary Native与多版本deps | PROPOSED；真实admission、VFS/env/stream前置。 |
| [`c5-native-shell-experience/`](c5-native-shell-experience/proposal.md) | 普通shell/coreutils、并发pipeline与退出回登录 | PROPOSED；消费正式用户launch与terminal协议。 |
| [`c5-workspace-revision-projection/`](c5-workspace-revision-projection/proposal.md) | snapshot/rollback/fork最小持久投影 | PROPOSED；[D137](../../docs/decisions/D137-workspace-persistent-fork.md)已确认停止用户应用后的静止快照、默认父本一致的独立可写持久fork，以及rollback后干净启动并重新登录；D139已固定目录owner/同cut/单向恢复，H1–H4负责格式与实现。fork不创建新User/Workspace。 |
| [`c5-raw-store-space-reclamation/`](c5-raw-store-space-reclamation/proposal.md) | 原raw owner内的有限物理空间回收 | PROPOSED；物理回收不是M1硬门；逻辑删除不保证立即物理退款，满盘拒绝写入；有限回收与维护reserve后置设计。 |
| [`c5-orderly-shutdown/`](c5-orderly-shutdown/proposal.md) | 受权关机、durable close与HS ResetCommit | DESIGN HANDOFF READY；[D138](../../docs/decisions/D138-minimal-orderly-shutdown.md)已确认clean仅证明数据关闭事实与选定业务审计持久，最终维护尾部可失；D139已固定停止依赖，I1–I3交付精确接口与真实consumer。 |
| [`c6-m1-cutover-rehearsal/`](c6-m1-cutover-rehearsal/proposal.md) | 同链M1全矩阵、删除映射与Git回滚排练 | PROPOSED；C5出口后开窗。 |
| [`c7-m1-production-cutover/`](c7-m1-production-cutover/proposal.md) | 正式runtime原子切换与M1复验 | PROPOSED；C6全绿/覆盖无缺口/回滚排练后开窗。 |
| [`platform-dtb-structural-admission/`](platform-dtb-structural-admission/proposal.md) | DTB 唯一root/完整END/padding/map准入 | PROPOSED；真实parser错误接纳已保全，未改OS实现。 |
| [`platform-reservation-ram-union/`](platform-reservation-ram-union/proposal.md) | 多RAM相邻联集覆盖保留区 | PROPOSED；两种来源跨tuple误拒绝，纯ledger对照成功，未实施。 |
| [`platform-inventory-node-retention/`](platform-inventory-node-retention/proposal.md) | 拓扑identity/IRQ-only节点全集 | 已实施（d39b120e）；真实DTB导出、host/cross证据见原change；非OS启动验收。 |
| [`platform-mmio-owner-isolation/`](platform-mmio-owner-isolation/proposal.md) | rounded MMIO页对RAM/资源owner独占 | 已实施（ccd219b8）；host parser/ledger证据见原change；非guest MMIO验收。 |
| [`native-version-chain-contract/`](native-version-chain-contract/proposal.md) | Native 版本 header/aux 范围规范冲突 | PROPOSED；审计及既有测试复验已交付，正文与实现未改。 |
| [`native-interface-state-reconciliation/`](native-interface-state-reconciliation/proposal.md) | Native 当前 Kernel ABI 与 host/runtime 证据分层同步 | PROPOSED；限定文档修正范围，尚未实施，不开 C5 apply。 |
| [`filesystem-instance-state-ownership/`](filesystem-instance-state-ownership/proposal.md) | fs实例状态的Rust线程/借用owner | 已实施（5942baea）；23项host/RV64收据见原change，guest未运行；私有消息借用另立项。 |
| [`legacy-assembler-request-borrow-lifetime/`](legacy-assembler-request-borrow-lifetime/proposal.md) | 保留assembler launch的同槽消息借用 | 已实施（1d1c7887），4项已勾；owned Message及RV64 ELF构建收据已归档，guest受独立boot HPA重叠阻塞，不代签formal launch/app-deps。 |
| [`legacy-vfs-request-borrow-lifetime/`](legacy-vfs-request-borrow-lifetime/proposal.md) | 保留VFS请求与嵌套shutdown的消息借用 | 已实施（02a313f7），4项已勾；owned Message及RV64 ELF构建收据已归档，真实shutdown/late FS guest受独立boot HPA重叠阻塞。 |
| [`legacy-secondary-workspace-block-regression/`](legacy-secondary-workspace-block-regression/proposal.md) | retained A/B块读取失败分流 | 4项待完成；原二进制往返后复现B block2144；ready对照仍失败，观察到A迟到完成后错误offset重试；完整根因/最小修复未裁定。 |
| [`legacy-boot-image-hpa-overlap/`](legacy-boot-image-hpa-overlap/proposal.md) | retained kernel真实内存范围与固定服务放置 | 已实施（f571914b），4/5；A NORMAL退出0、A/B MM/IP启动已验。1.4完整guest仍待独立H结果和B块读故障。 |
| [`legacy-normal-harness-process-ownership/`](legacy-normal-harness-process-ownership/proposal.md) | 旧NORMAL wrapper及runner的child进程归属 | 部分实施（0951993b），4/5项已勾；8项隔离宿主测试收据通过，guest task2.1待boot产物与HPA重叠阻塞解除。 |
| [`legacy-harness-wait-terminal-disambiguation/`](legacy-harness-wait-terminal-disambiguation/proposal.md) | 旧wait完成结果与迟到USR1的消歧 | 已实施（1d14d071），4/4；3定向/8原host测试及脚本语法收据已核，Root未重跑，无原项目guest代签。 |
| [`legacy-srst-terminal-guest-reentry/`](legacy-srst-terminal-guest-reentry/proposal.md) | VERIFY再次SRST后无successor的Done guest重入 | 已实施（d5b970eb），4项已勾；收据记录10+7host/RV64库，真实guest受boot产物/HPA阻塞，非正式关机验收。 |
| [`legacy-guest-create-backing-initialization/`](legacy-guest-create-backing-initialization/proposal.md) | 旧identity guest首次Ready前完整backing初始化 | 已实施（e953132b），5项已勾；7项宿主/RV64库收据归档，guest因boot overlap未验收。 |
| [`legacy-guest-lifecycle-contract-reconciliation/`](legacy-guest-lifecycle-contract-reconciliation/proposal.md) | guest槽/PT组容量及destroy守卫说明 | 已实施（caa22fa4），3项已勾；限定注释同步，无运行时代码/测试重跑。 |
| [`legacy-gstage-root-table-separation/`](legacy-gstage-root-table-separation/proposal.md) | 旧RAM/MMIO根项的独立中间表 | 已实施（7b8b6f71），5项已勾；host PTE/allocator及RV64库收据通过，guest翻译未验收。 |
| [`legacy-assembler-transitive-withdrawal/`](legacy-assembler-transitive-withdrawal/proposal.md) | 旧装配图撤出提供者时的反向依赖闭包 | 已实施（646e44e3），4项已勾；收据记录5项宿主回归及RV64 ELF，实际guest仍受boot overlap阻塞。 |
| [`legacy-assembler-replacement-effect-teardown/`](legacy-assembler-replacement-effect-teardown/proposal.md) | 旧装配条目替换与L-Raise的效应撤销 | 已实施（de54b9ae），4项已勾；收据记录10项宿主回归及RV64 ELF，替换下游失效与重名键owner债务另拆。 |
| [`legacy-assembler-inactive-consumer-reconciliation/`](legacy-assembler-inactive-consumer-reconciliation/proposal.md) | 显式图更新中保留 inactive 消费者的恢复 | 已实施82821d3d、4/4；同源host及RV64/原F1收据静态已核，整runner因独立日志判定返回1，非ordinary app-deps验收。 |
| [`legacy-assembler-replacement-dependent-invalidation/`](legacy-assembler-replacement-dependent-invalidation/proposal.md) | 旧provider替换后失效消费者的受影响闭包 | 已实施（37c7571b），4项已勾；本次收据记录15/17/10项宿主回归及RV64服务构建；未重跑guest，formal typed与C5/app-deps未验证。 |
| [`legacy-assembler-provider-key-admission/`](legacy-assembler-provider-key-admission/proposal.md) | 旧有限图在effect前拒绝歧义提供键 | 已实施（b3dee3db），4项已勾；收据记录17host/RV64服务构建，guest仍阻塞；替换消费者失效独立未修。 |
| [`legacy-argv-rust-memory-boundary/`](legacy-argv-rust-memory-boundary/proposal.md) | 保留argv适配器的Rust访存前提 | PROPOSED；safe裸地址/静态引用边界确认，4项修复任务未实施。 |
| [`legacy-argv-write-bounds/`](legacy-argv-write-bounds/proposal.md) | 保留PM argv终止符与容量一致性 | PROPOSED；满长未终止源在safe seam写出1025字节，3项修复任务未实施。 |
| [`legacy-shell-command-completion/`](legacy-shell-command-completion/proposal.md) | 保留shell的完整命令补全 | PROPOSED；九个名字漏列及32项候选容量确认，3项修复任务未实施。 |
| [`raw-store-cli-input-validation/`](raw-store-cli-input-validation/proposal.md) | RawStore formatter CLI 的十六进制输入完整拒绝 | PROPOSED；原CLI三类UTF-8边界panic已保全，byte parser与必要回归未实施。 |
| [`native-entry-bridge-rust-safety-boundary/`](native-entry-bridge-rust-safety-boundary/proposal.md) | Native首次入口bridge的Rust地址与寿命合同 | 已实施（e233ad15），4/4；unsafe bridge及2编译案例、15原tests、2 RV64链接/11服务目标编译收据已核，无guest或普通用户验收。 |
| [`native-trap-rust-safety-boundary/`](native-trap-rust-safety-boundary/proposal.md) | 原始Native trap执行的Rust访存安全契约 | 原5项及[R1–R4](native-trap-rust-safety-boundary/followups/20261005-anonymous-memory-execution-contract.md)已修复；[deefa672独立复审](poc-to-target-cutover/reviews/20261005-anonymous-memory-contract-recheck.md)限定接受client执行契约，302/287 host、四个RV64编译控制及两个实际consumer ELF通过；完整formal、签名/guest和登录/shell/app-deps另验。 |
| [`kernel-stack-fact-reconciliation/`](kernel-stack-fact-reconciliation/proposal.md) | 当前 C4 kernel 栈预算与 Native recipe 数字副本同步 | 已实施150fe892、2/2；C3/C4当前预算与GNU_STACK归属文字静态核对相符，预算/源码/工件未改。 |
| [`scheduler-readiness-preemption-contract/`](scheduler-readiness-preemption-contract/proposal.md) | 正式调度选择与既有事件就绪抢占规则同步 | 已实施（2cd2c8ce），5项已勾；限定正文同步、保全历史host证据，未重跑Rust/guest。 |
| [`entropy-random-quality-rejection-contract/`](entropy-random-quality-rejection-contract/proposal.md) | 生产Random合法quality/profile不匹配的拒绝分类 | PROPOSED；codec合法Test quality应由provider返回NotAuthorized，现返回InvalidRequest；主线未改，无普通用户可达证明。 |
| [`random-secret-reclaim-evidence-reconciliation/`](random-secret-reclaim-evidence-reconciliation/proposal.md) | Random规范当前D90 secret回收证据同步 | PROPOSED；仅一段过期raw receipt/未逐页scrub陈述，保留generic typed owner与证据范围。 |
| [`dma-binding-key-generation-integrity/`](dma-binding-key-generation-integrity/proposal.md) | Device generation内DMA binding key递增与全等重试 | 已实施（d030dd4e），4项已勾；收据记录第二pin同/低key零HS transport effect、1005 host及RV64 C4 ELF通过，未验签名/QEMU/普通用户DMA。 |
| [`raw-store-current-evidence-reconciliation/`](raw-store-current-evidence-reconciliation/proposal.md) | STORE-1完整mount/Ready与transaction范围当前证据同步 | PROPOSED；仅限定状态段，两处八类说明待同步，正文/实现未改。 |
| [`block-dma-mmio-ordering-integrity/`](block-dma-mmio-ordering-integrity/proposal.md) | VU block DMA发布到MMIO通知的硬件顺序 | IMPLEMENTED 2ecd60b6；原5/5，实际RV64 fence/设备trace收据已核；Flush推断、完整门债务RC1及无Ready/SRST限制保留，不代签C5。 |
| [`audit-record-current-evidence-reconciliation/`](audit-record-current-evidence-reconciliation/proposal.md) | Audit record当前typed stream接线及证据说明 | 已实施（abc14faa），4项已勾；仅文档状态与引用同步，未重跑typed Audit/签名/QEMU。 |
| [`raw-store-segment-generation-contract-reconciliation/`](raw-store-segment-generation-contract-reconciliation/proposal.md) | RawStore Free/Active的segment代际递增时机 | PROPOSED；架构回收时递增与格式激活时递增冲突，仅副本同步，不实施GC。 |
| [`raw-store-receipt-admission-order-contract-reconciliation/`](raw-store-receipt-admission-order-contract-reconciliation/proposal.md) | RawStore Receipt准入自身metadata Read与业务效果顺序 | PROPOSED；限定准入I/O措辞，保持业务/Caller payload/COW/Write前置门，未实施。 |
| [`block-unavailable-effect-contract-reconciliation/`](block-unavailable-effect-contract-reconciliation/proposal.md) | Block Unavailable与RawStore首Write恢复的效果语义 | IMPLEMENTED 18f27e7c；原3/3，按Staged/Dispatched区分Write零效果恢复与未知效果；纯合同同步，post-I/O有效Reply可达性仍待证。 |
| [`wait-terminal-snapshot-integrity/`](wait-terminal-snapshot-integrity/proposal.md) | 普通发布进入 Terminal 保留序号、ordinary ACK 清终态 level | PROPOSED；两处隔离 host 复现已保全，主线修正未实施。 |
| [`wait-contract-evidence-reconciliation/`](wait-contract-evidence-reconciliation/proposal.md) | WAIT-1 当前证据与恢复时返回 snapshot 契约同步 | 已实施（8c1a8a6b），5项已勾；限定文档同步收据，无Rust或guest复验。 |
| [`legacy-lore-fs-root-provenance/`](legacy-lore-fs-root-provenance/proposal.md) | lorefs恢复根的成功发布身份 | 已实施（d18dda62）；exact root为内存分支元数据，c27补恢复；非正式durable VFS。 |
| [`legacy-lore-rollback-publication/`](legacy-lore-rollback-publication/proposal.md) | lorefs回滚先验证根再切换 | 已实施（c27b12a5）；独立host恢复复验通过；guest IPC/unknown边界见最新报告。 |
| [`legacy-lore-tree-namespace-validation/`](legacy-lore-tree-namespace-validation/proposal.md) | lorefs恢复树路径与父目录闭包 | PROPOSED；retained库P2立项，未修改实现，不代签正式RawStore/VFS。 |
| [`legacy-lore-disk-mount-admission/`](legacy-lore-disk-mount-admission/proposal.md) | 旧lore磁盘完整准入后落claim | PROPOSED；retained库P2立项，未修改实现，不代签正式RawStore/VFS。 |
| [`legacy-workspace-dynamic-slot-selection/`](legacy-workspace-dynamic-slot-selection/proposal.md) | 动态workspace跳过保留槽选择 | 已实施（3651d034），5项已勾；旧 workspace.rs 槽选择路径已修复，host/RV64收据不建立正式 WorkspaceCreatePermit、focus 或 membership。真实guest/M1仍未验收。 |
| [`legacy-workspace-scatter-prefix-integrity/`](legacy-workspace-scatter-prefix-integrity/proposal.md) | workspace散帧与连续前缀完整性 | 部分实施（6b32b204），4/5项已勾；6项当前源码宿主回归与HiveBase RV64库构建RC0，44.9MiB专属产物已清理；1.4真实guest映射/回收验证仍待boot ELF/HPA阻塞解除。 |
| [`legacy-workspace-restart-contract-reconciliation/`](legacy-workspace-restart-contract-reconciliation/proposal.md) | restart的first-fit说明与实际接口一致 | 已实施（6f91c5fb），5项已勾；shared/HS/runner只改注释，未重跑restart或普通Workspace。 |
| [`network-rx-completion-integrity/`](network-rx-completion-integrity/proposal.md) | 网络 RX 完成记录的范围与身份完整性 | 已实施（2e650400）；host/RV64证据见原change；非guest或NET-1验收。 |
| [`network-tx-completion-custody/`](network-tx-completion-custody/proposal.md) | 网络 TX 超时后的完成关联与 DMA 保留 | PROPOSED；限定P2已审计，未改OS实现，NET-1仍M1后置。 |
| [`network-virtqueue-publication-integrity/`](network-virtqueue-publication-integrity/proposal.md) | 网络 virtqueue 的发布、观察与通知顺序 | 已实施（4d202aa8）；host/RV64/fence收据见原change，本轮未重跑；非guest或NET-1验收。 |
| [`legacy-net-dma-state-retention/`](legacy-net-dma-state-retention/proposal.md) | 旧网络服务初始化保留启动 DMA 地址 | 已实施a84ad953、5/5；反向首次切换GO/descriptor/QueuePFN/8帧echo收据静态已核，临时反转runner返回1，非NET-1/M1验收。 |
| [`legacy-net-result-payload-integrity/`](legacy-net-result-payload-integrity/proposal.md) | 旧H结果32-byte payload边界 | 已实施（c3810d8a），4/4；28host/RV64及H双轮guest收据静态已核，Root未重跑；完整runner仍1，B NORMAL独立待收口。 |
| [`network-roundtrip-metric-correlation/`](network-roundtrip-metric-correlation/proposal.md) | 网络往返时延指标使用真实帧关联 | 已实施（fc16f68b），5/5；原23 host/RV64证据保留。新增H结果载荷越界另立项；NET-1仍M1后置。 |
| [`ramfs-live-inode-retention/`](ramfs-live-inode-retention/proposal.md) | RamFS unlink后live inode内容/身份保留与最后close回收 | PROPOSED；旧引用读写replacement已复现，未改OS实现；FAT adapter归C5 E2。 |
| [`ramfs-file-offset-integrity/`](ramfs-file-offset-integrity/proposal.md) | RamFS FileOps u64偏移缩窄为u32的错误写入 | PROPOSED；4GiB覆盖及最大值append已复现，未改OS实现，不开formal VFS。 |
| [`fat-directory-visible-offset/`](fat-directory-visible-offset/proposal.md) | FAT子目录枚举先skip后过滤点目录项导致可见offset错位 | PROPOSED；五offset真实后端观察已确认，未改实现，不引入formal cookie。 |
| [`wasm-signed-division-semantics/`](wasm-signed-division-semantics/proposal.md) | 旧MVP i32/i64 signed division对MIN/-1的错误成功终局 | PROPOSED；合法Core模块双引擎观察确认，尚未修正，不开正式WASM或C5 apply。 |
| [`capability-current-evidence-reconciliation/`](capability-current-evidence-reconciliation/proposal.md) | AUTH-1 object routing、Native VU 与 D90 当前证据同步 | PROPOSED；历史切片与受限正式路径分开，正文和实现未改。 |
| [`native-uaccess-contract-reconciliation/`](native-uaccess-contract-reconciliation/proposal.md) | 通用/typed uaccess 范围与完整/分段 helper 消费者说明 | IMPLEMENTED 12edf022；原6/6，480B通用/656B typed与完整/分段消费者注释已复核，执行体未改；原host不代签fault guest。 |
| [`vm-local-table-topology-integrity/`](vm-local-table-topology-integrity/proposal.md) | 同根/跨根本地页表 alias 的 detach/free 预检 | 已实施（30bddf99、45b0d3fd），原8/8与root/ASID R1–R4限定闭合；独立151执行/86唯一，实际ELF bootstrap及51 S1 root/打包门通过；完整guest与用户可达性另验。 |
| [`fault-current-evidence-reconciliation/`](fault-current-evidence-reconciliation/proposal.md) | Fault wire、MM 双来源与正式 trap 当前接线说明 | PROPOSED；仅文档/注释同步，47 项既有 host tests 通过不代签完整 PAGER-1。 |
| [`anonymous-current-evidence-reconciliation/`](anonymous-current-evidence-reconciliation/proposal.md) | 匿名内存当前 C4 授权与回收证据分层 | IMPLEMENTED 7d2a80cc；原3/3，Package/assembler限定授权、原C4与host分层已核；普通进程/H4及实际跨层回收仍未代签。 |
| [`native-heap-consumer-evidence-reconciliation/`](native-heap-consumer-evidence-reconciliation/proposal.md) | Native heap 当前 Package/assembler 与 host 控制区证据 | PROPOSED；仅 README 状态同步，保留完整 H3–H6 与普通用户门。 |
| [`phase-current-evidence-reconciliation/`](phase-current-evidence-reconciliation/proposal.md) | M1/umbrella 的当前 C3/C4 roster 与 phase 投影 | PROPOSED；限定两处旧六根/十根表述，不改变 phase owner 或 C5 apply。 |
| [`start-stack-binding-integrity/`](start-stack-binding-integrity/proposal.md) | 初始Stack selector的kind与pager/population机械重验 | 已实施（bde20419），5项已勾；实施收据记录1004 host、定向BootWired及RV64/formal kernel-only构建通过，完整guest/ordinary未验收。 |
| [`request-deadline-boundary-integrity/`](request-deadline-boundary-integrity/proposal.md) | 既有request AbsoluteDeadline等号债务独立修正 | PROPOSED；等号接受有既有host执行观测，不修改grant/authority ceiling。 |
| [`layout-digest-contract-reconciliation/`](layout-digest-contract-reconciliation/proposal.md) | Native ABI的MappingSet v7副本与现行v6契约冲突 | 已实施（2c702f07），3项已勾；两份基础ABI正文统一v6，未改Rust或重生工件。 |
| [`startup-current-evidence-reconciliation/`](startup-current-evidence-reconciliation/proposal.md) | Startup ABI与LIFE-1/production当前证据同步 | PROPOSED；正文/注释未改，保留ordinary producer与完整运行门。 |
| [`identity-recovery-contract-reconciliation/`](identity-recovery-contract-reconciliation/proposal.md) | Identity recovery descriptor、Ready/窗口与当前控制面证据同步 | PROPOSED；限定两份文档，恢复实现与C5登录门不变。 |
| [`credential-recovery-contract-reconciliation/`](credential-recovery-contract-reconciliation/proposal.md) | Credential Ready、调用窗口与当前恢复接线同步 | PROPOSED；限定三份文档，保留秘密生命周期与C5认证门。 |
| [`package-catalog-contract-reconciliation/`](package-catalog-contract-reconciliation/proposal.md) | Package/assembler Ready、catalog Buffer预算与当前C4证据同步 | IMPLEMENTED 0f9f2b02；原4/4，grant/Ready5/6、operation ceiling1与C4/用户执行边界已核；纯合同同步，未新跑guest。 |
| [`boot-slot-negative-corpus-completion/`](boot-slot-negative-corpus-completion/proposal.md) | Boot slot key/signature 与 header/range 专项负例补全 | PROPOSED；限定现有测试模块，未确认认证绕过，尚未新增测试或改实现。 |
| [`boot-precontent-backing-cleanup/`](boot-precontent-backing-cleanup/proposal.md) | Boot Materializing 页经正式 cleanup 入口关闭 BackingLive | 已实施（9fbdf63d）；本轮20项原host复验、6条strict通过；非guest或完整M1验收。 |
| [`boot-memory-import-profile-contract/`](boot-memory-import-profile-contract/proposal.md) | MM import 当前 C3/C4格式、domain与容量契约对账 | IMPLEMENTED 377c45ec；原3/3，C3/C4唯一revision、storage/物理/leaf边界已核；未改格式/预算或授C5 apply。 |
| [`mm-import-window-retirement-contract/`](mm-import-window-retirement-contract/proposal.md) | 全窗PTE close、逐页recycle与最终Ready提交点对账 | IMPLEMENTED e8bd5cbb；原3/3，全窗close后逐页recycle/全页Closed再Ready已核；后页Uncertain与硬件fence空白保留。 |
| [`start-permit-terminal-observation-lifetime/`](start-permit-terminal-observation-lifetime/proposal.md) | StartPermit终态观察与target finalization的关闭寿命 | 已实施（3320ef0a），原4/4；独立1,271执行/1,116唯一host、actual C4 kernel入口/51 S1 root/打包门通过；普通PM/真实trap与C5另验。 |
| [`mm-pinned-dma-request-identity/`](mm-pinned-dma-request-identity/proposal.md) | Pinned DMA接入MM原Process/request受理事实 | 已实施（38ef6ab3），原4/4；独立77执行/62唯一host、actual C4 MM ELF 20,656/131,072栈门及容量断言通过；完整Endpoint/MM/op5 guest与C5另验。 |
| [`bulk-profile-single-publication/`](bulk-profile-single-publication/proposal.md) | 同一 bulk profile 的单次发布与原 request 恢复 | 已实施（2844b1bb），原4/4；49次/36唯一host复验MM/kernel双门与Close寿命，正式ELF值转引收据，非十一根guest或普通app-deps验收。 |
| [`mm-commitment-candidate-overflow/`](mm-commitment-candidate-overflow/proposal.md) | MM四态候选分账合计的溢出拒绝 | PROPOSED；15项既有host tests与4个当前panic观察已保全，未修复，不代签生产接线。 |

逐项审计记录：[Native host 加载路径](poc-to-target-cutover/reviews/20261003-native-load-path.md)、[Buffer custody 与 D130](poc-to-target-cutover/reviews/20261003-buffer-custody-d130.md)、[WaitCore / Invocation / D90](poc-to-target-cutover/reviews/20261003-wait-core.md)、[Capability / IPC 授权链](poc-to-target-cutover/reviews/20261003-capability-authority.md)、[Native uaccess / copyout](poc-to-target-cutover/reviews/20261003-native-uaccess.md)。Buffer、capability 与 uaccess 审计没有确认新的实现修正；wait 审计确认两处机制边界缺陷及文档冲突，已分别立项，尚未实施。capability 文档同步另立项，49 个既有 tests 与一个隔离 Borrow Duplicate 补验通过不代签完整 AUTH-1；uaccess 的14项host tests也不代表真实fault/CSR验收，范围与消费者说明另立项。新增提案不改变唯一 ActiveBatch 或 apply 状态。

[VM mapping/root/ASID 逐项审计](poc-to-target-cutover/reviews/20261003-vm-mapping.md)确认同根重复本地table与跨root本地table共享两类P2预检缺口，60项既有host tests及三项当前行为观察已保全。人工私有PTE腐化夹具不证明普通用户可达，host fence counter不代签硬件closure；修正另立项，状态PROPOSED。

[FaultDispatch/PAGER-1 逐项审计](poc-to-target-cutover/reviews/20261003-fault-dispatch.md)核对18项key/capture/delivery/reply/install/terminal/D130条款，未确认新的实现缺陷。47项既有host tests最终通过；两个错模块filter和一个属性行边界漏选均精确补跑，原清单/日志保留。Memory Service与模块顶部的过期未接线/ABI7陈述另立限定同步项，尚未实施；本轮没有真实trap/copy/fence或普通用户启动验收。

[MM-2/匿名内存 operation journal 逐项审计](poc-to-target-cutover/reviews/20261003-anonymous-operation.md)核对18项跨层准入、Unknown、关闭/退款、Release、ACK与D90条款，未确认新的实现缺陷。kernel41、MM45、HS43、共享codec13项既有host tests通过；HS直接引入原journal/FrameLedger、使用测试data-plane，不代签实际G-stage/all-hart。当前结语仍称匿名grants与十一根guard关闭，另立限定状态同步项；受限C4与普通用户/完整H4门分开，本轮未实施修正。

[MEM-HEAP-1/Native heap frontend逐项审计](poc-to-target-cutover/reviews/20261003-native-heap.md)核对18项block/backing边界、exact selector、quarantine、same-ID replay、owned handle收尾、empty/drain与非递归慢路径；未确认新的实现缺陷。69项既有host tests通过，Package/assembler正式消费者另静态复核；README旧consumer与host大小、M1/umbrella旧phase/roster分别立项，均PROPOSED未实施。专属Cargo缓存已清理，未执行新QEMU/RV64或普通应用验收。

[LIFE-1/普通启动事务逐项审计](poc-to-target-cutover/reviews/20261003-start-transaction.md)核对20项Prepare/Stage/Commit/Close、escrow/pin、布局/PTE与publication条款，确认初始Stack kind/pager-population缺口；48项唯一既有host tests及两项隔离错误现状观察通过。原request deadline等号债务仍在，MappingSet domain与启动当前文档冲突分别立项；四项均PROPOSED未实施。专属Cargo缓存清理、review worktree归档，主线Rust/规范不变；没有普通User、QEMU或first-entry验收，不推进C5 apply。

[namespace/装配身份逐项审计](poc-to-target-cutover/reviews/20261003-namespace-identity.md)核对26项同源七根、direct exports、full/related投影、owner/Action分域、source-bound身份、导入与消费者边界，未确认新的实现修正。16条命令82个唯一既有host tests通过，无新测试补丁；两个专属Cargo缓存均清理。完整静态选择不授予AssemblyHead/ActionHandle/VFS运行权，普通登录、shell和`/app`/`/deps`仍待原C5门；本轮仅交付审计证据，不重复立项或推进apply。

[Identity创建历史/只读恢复逐项审计](poc-to-target-cutover/reviews/20261003-identity-recovery.md)核对24项单Head/烧号/token与名字、初始membership、完整有界恢复、来源授权、owner/copy收尾及实际Entry/consumer边界，未确认新的实现缺陷。12命令76个唯一既有host tests通过，需formal ELF的1项明确ignored；对应durable test检查16个CAS快照。恢复协议的ceiling/Ready/窗口冲突及过期当前接线说明另立限定文档项，PROPOSED未实施；专属Cargo缓存已清理，没有用户登录、认证/admission或C5 apply验收。

[Credential enrollment/只读恢复逐项审计](poc-to-target-cutover/reviews/20261003-credential-recovery.md)核对24项固定记录、单Head、Identity来源、秘密页分类与owner收尾、真实Entry及专用准入，未确认新的实现缺陷。8命令34个唯一既有host tests通过，formal ELF 1项ignored；本轮durable测试检查64个CAS快照。Ready/调用窗口及过期当前接线说明归限定文档项，PROPOSED未实施；专属Cargo缓存已清理，不代签KDF、登录/admission或普通`/app`/`/deps`。

[Package Store/catalog逐项审计](poc-to-target-cutover/reviews/20261003-package-catalog.md)核对26项record/映射、完整journal与非catalog历史闭包、独立current trust、原Invocation收尾、实际Entry及assembler消费，未确认新的实现缺陷。14命令142项唯一既有host tests通过，formal ELF1项ignored；publication durable corpus实核606次Write/Flush快照与RecoverOpen。Buffer预算/两根Ready版本及过期当前状态另立限定文档项，PROPOSED未实施；专属Cargo缓存已清理，不代签用户Promote、登录/shell或普通`/app`/`/deps`。

[BOOT-1 / slot/source trust逐项审计](poc-to-target-cutover/reviews/20261003-boot-trust.md)核对24项签名/control/source/kernel pair与实际SoS准入条款，未确认新的认证绕过。13条命令41项既有host tests通过；HiveBase26项候选未执行，不宣称实际编译失败或新guest证据。slot owner的weak/malformed key、noncanonical signature与header/range语料缺口独立立项，PROPOSED未实施；原C4实际signature-bit证据与早期magic样例分开。专属Cargo缓存已删除，不改实现、启动信任根或C5 apply。

[BOOT-1 / resident容量与物化逐项审计](poc-to-target-cutover/reviews/20261003-boot-resident.md)核对22项capacity/content/PTE/receipt/rollback，确认内容前BackingLive在materializer使用的cleanup trait被固定Scrub拒绝的P1断点；已独立立项，PROPOSED未实施。25项既有host tests与两项隔离现状观察通过，首次实验配置及overlay缺include的编译失败日志保全，正式features复验不代签HS/guest。专属Cargo与隔离副本清理，主线Rust/authority/wire及C5 apply不变。

[BOOT-1/MM import window与handoff逐项审计](poc-to-target-cutover/reviews/20261003-mm-handoff.md)核对24项stream/profile、Candidate、整窗PTE/fence、scrub/recycle、sole ownership、Ready与丢回复边界。20条既有host命令RC0，27次成功执行、25项唯一通过，0failed/ignored；C3数值只静态核，C4 exact容量已运行。两处P2合同漂移各立PROPOSED，transport内容前cleanup同因扩展沿既有P1，均未实施。自有target按root实际967300KiB观测清理；没有新测试/签名/raw/ELF/QEMU或登录/shell、普通`/app`/`/deps`验收，C5门不变。

[依赖森林/Native装配逐项审计](poc-to-target-cutover/reviews/20261003-dependency-native-load.md)核对18项forest、direct exports、成员拓扑、精确符号/重定位、同源LoadPlan和placement边界，未确认新的实现缺陷。两条命令五个binary的102项既有host tests通过；两个包版本的替代选择与同版多成员拓扑分开，未代签同进程多版本运行。专属Cargo缓存已清理，没有新测试补丁/提案或普通StartCommit、运行期`/app`/`/deps`证据；现有C5 Native launch/VFS门不变。

C4 审计修复子 change 已完成，保留现路径及证据引用；当前[出口复核](c4-runtime-acceptance-evidence/post-repair-acceptance.md)取代旧现在时状态，不改写历史输入：

| Change | 完成范围 |
|---|---|
| [`c4-formal-gate-clean-checkout/`](c4-formal-gate-clean-checkout/proposal.md) | 证明工具交付与最终 clean-checkout 完整正式门 |
| [`c4-package-history-closure/`](c4-package-history-closure/proposal.md) | catalog 外历史成功 publication 闭包及真实 Entry 联合验收 |
| [`c4-runtime-acceptance-evidence/`](c4-runtime-acceptance-evidence/proposal.md) | 最终同链 consumer/重启、真实故障矩阵与完整 Git 证据归档 |
| [`c4-phase-state-reconciliation/`](c4-phase-state-reconciliation/proposal.md) | 当前任务/phase/项目/索引权威同步 |
| [`c4-raw-capacity-classification/`](c4-raw-capacity-classification/proposal.md) | committed-capacity sentinel 分类与原 allocator/COW 容量对照 |
| [`c4-durable-fixture-isolation/`](c4-durable-fixture-isolation/proposal.md) | 并行 host durable fixture 路径唯一性 |
| [`c4-unhealthy-idle-reclamation/`](c4-unhealthy-idle-reclamation/proposal.md) | inactive Unhealthy Waiting PM 的原 D90 barrier 与 all-Ready 后退出回收 |
| [`c4-outstanding-io-evidence/`](c4-outstanding-io-evidence/proposal.md) | host 双退出/错代/retry 与 Native Read/Flush 前终端、资源及 Audit 对账 |

[保留legacy块驱动逐项审计](poc-to-target-cutover/reviews/20261004-legacy-block.md)补查20项FS-BLK/D124条款，4项原tests一次通过；两份仅编译consumer、10条owned-memory观察和冻结原库RV64汇编分别保全。确认safe地址、完成关联、屏障顺序及失败后状态四组退役债务，归已有C6 J3/C7 K1候选清单，不新建旧驱动升级项目。未改实现、任务勾选或验收登录/shell/普通/app/deps；并行实施源码另记，冻结执行与当前状态对照分开。

[纯布局机制逐项审计](poc-to-target-cutover/reviews/20261004-layout-core.md)补查18项layout-core与boot/MM消费边界，9项原tests一次通过，23条纯数值原库观察另计；未确认新缺陷，不新增修复项目。716项输入执行前后保持，熵quality/registry权威仍属调用方，未修改实现或验收登录/shell/app/deps。

[Formal trap汇编逐项审计](poc-to-target-cutover/reviews/20261004-formal-trap.md)补查20项正式入口/frame/CSR/continuation接缝；19个输入全程保持，隔离S/U裸机QEMU实际执行原汇编并验证31 GPR往返。Rust authority为fixture替代桩，未确认新缺陷、不新增修复项目，不代签正式HS/VS启动、256KiB栈或登录/shell/app/deps。

**独立审计（2026-10-04，M1登录/app-deps主链）**：[逐项报告](poc-to-target-cutover/reviews/20261004-m1-login-app-chain.md)核对A/B/BP/C/D/E/F/G共33片；C5设计交接与runtime分开，现有主链缺口仍由原change承接，未确认新独立缺陷。9条严格OpenSpec验证RC0，未编译或跑QEMU，不能代签当前登录、shell、普通应用或`/app`/`/deps`运行。

**独立复审（2026-10-04，lore分支根恢复）**：[报告](poc-to-target-cutover/reviews/20261004-lore-branch-root.md)确认d18的非main重建串树P2，归已有rollback项目；c27修正库经锁定原依赖版本的host复验。12项接缝核对、6条strict通过；无原Rust测试或guest，本轮不代签正式VFS及登录/app-deps。表中五项已提交修复的早期PROPOSED导航已按限定实施收据更正。

**独立复审（2026-10-04，Boot cleanup / M1收尾）**：[报告](poc-to-target-cutover/reviews/20261004-boot-cleanup-m1-tail.md)核对Boot修复12项和H/I/J/K的13片；20项原host tests与6条strict通过，无QEMU。本轮无新finding，不改实现/原tasks；内容前回收修复与完整fork/关机/资源矩阵/生产切换仍待runtime出口分开。网络修复导航按原实施收据更新。

**独立审计（2026-10-04，VFS私有IPC）**：[逐项报告](poc-to-target-cutover/reviews/20261004-vfs-private-ipc.md)核对18项原接收/嵌套shutdown/批准与C5交界，确认RECV共享参数和重新独占借用重叠的限定P2，单独立项、未实施。7条strict成功，初次元数据拒绝另保留；0编译/原Rust tests/QEMU。5942的RamFs实例修复收据单独归属，C7旧runtime退役仍按原计划。

**独立复审（2026-10-04，初始栈绑定）**：[逐项报告](poc-to-target-cutover/reviews/20261004-start-stack-binding.md)核对19项原task/spec。未提交工作树修正已补齐Stack、pager/population与双guard；123项唯一原host、RV64 library、正式kernel-only ELF及2条strict通过。本轮无新finding，不修改实现/原tasks；无signed chain/QEMU/登录/app-deps验收。

**独立复审（2026-10-04，旧网络DMA参数）**：[逐项报告](poc-to-target-cutover/reviews/20261004-net-dma-retention.md)核对18项状态布局/GO/首次构造/switch/guest边界；2项同源原host、真实crate配置的RV64平铺镜像及3条strict通过。未提交修正解决先写后清；task1.4仍待实际反向首次切换，不改实现/原tasks、不代签NET-1/M1。

**独立审计（2026-10-04，保留服务私有IPC）**：[逐项报告](poc-to-target-cutover/reviews/20261004-retained-private-ipc.md)核对20项task/spec接缝；新增assembler launch共享请求与普通checkout同槽重借用P2，单独立项4个未实施任务。store/blk独立回复、PM owned消息与其它已核路径分层；6条strict通过，未构建/测试/QEMU，不改实现/原任务。

**独立审计（2026-10-04，正式对象转移/观察边界）**：[18项报告](poc-to-target-cutover/reviews/20261004-formal-transfer-boundary.md)核对当前入口类型门、InitialHandle staging、Reply失败回滚和本表最后observer；未确认新增修复项。5项唯一原host测试（补充输入后复跑）、2条strict通过，338基础+40外部include资产冻结；未执行guest，不代签普通launch/登录/shell/app-deps。

**独立审计（2026-10-04，Native recipe）**：[16项报告](poc-to-target-cutover/reviews/20261004-native-recipe.md)核对 ELF几何、显式provider、重定位和失败不写输出；6项原host测试、2条strict通过，318输入冻结。无新增修复项，既有kernel stack文字修正仍归原项目；普通launch/登录/shell/app-deps仍需要原runtime切片。

**独立审计（2026-10-04，assembler preparation）**：[15项报告](poc-to-target-cutover/reviews/20261004-assembler-prepare.md)核对当前Identity/catalog消费、domain-4恢复/持久化与unknown effect；39项原host测试、2条strict通过。BootstrapPreparationRecord当前C4出口声明过期，补入既有[phase同步项目](phase-current-evidence-reconciliation/proposal.md)，未直接改正文/实现。原preparation不能代签普通用户/app/deps激活。

**当前启动链复验（2026-10-04）**：[逐项报告](poc-to-target-cutover/reviews/20261004-current-boot-revalidation.md)确认当前官方门在十一根profile精确比较处RC1；双次候选相同，五角色17个digest字段与checked source不一致。已立[整代工件同步项目](formal-profile-artifact-reconciliation/proposal.md)，PROPOSED未实施。3525次host测试执行通过（跨配置，7ignored）；未生成签名raw/运行QEMU，历史C4成功不代签当前工件或C5激活。

**独立审计（2026-10-04，M1持久化/关机/切换）**：[H/I/J/K逐项报告](poc-to-target-cutover/reviews/20261004-m1-persistence-cutover.md)核对剩余13片，与主链33片合计46片。[旧NORMAL进程归属](legacy-normal-harness-process-ownership/proposal.md)由0951993b部分实施，4项已勾、原QEMU task2.1未勾；收据记录8项隔离wrapper宿主测试，原run.sh因缺boot ELF在preflight返回1，未进入guest，HPA重叠沿独立项目。原6strict/2mock仍为历史审计，未代签fork、受控关机、D121或cutover。

**独立审计（2026-10-04，HS轮转/RPC）**：[22项逐项报告](poc-to-target-cutover/reviews/20261004-hs-rotation-rpc.md)核对旧调度、请求槽与正式HS trap接线。原idle资格P2已由[修复项目](legacy-scheduler-idle-watchdog-eligibility/proposal.md)在dbde29f3实施，5项已勾；收据记录13项原模块/接缝host及RV64 rlib通过。原审计10个模块tests和6项宿主观察另记，不代签idle-hook guest、formal多hart或登录/shell/app-deps。

**独立审计（2026-10-04，旧G-stage拓扑）**：[16项报告](poc-to-target-cutover/reviews/20261004-legacy-gstage-topology.md)确认的[中间表分离项目](legacy-gstage-root-table-separation/proposal.md)已由7b8b6f71实施，5项已勾；收据记录完整mmu原模块host PTE/allocator及RV64库构建通过。原4项观察/2strict保留为历史审计，guest/硬件翻译仍因boot overlap未验收，正式C4沿独立后端。

**独立审计（2026-10-04，旧guest生命周期）**：[18项报告](poc-to-target-cutover/reviews/20261004-legacy-guest-lifecycle.md)确认的[完整backing初始化](legacy-guest-create-backing-initialization/proposal.md)已由e953132b实施，5项已勾；收据记录7项宿主测试/RV64库构建。[容量/销毁说明](legacy-guest-lifecycle-contract-reconciliation/proposal.md)由caa22fa4同步，3项已勾；restart说明由6f91c5fb同步。原8项观察与3strict仍为历史审计，guest受独立boot overlap阻塞，不代签正式scrub或M1。

**独立审计（2026-10-04，旧装配器增量）**：[20项报告](poc-to-target-cutover/reviews/20261004-legacy-assembler-reconciliation.md)确认的[替换效应遗留](legacy-assembler-replacement-effect-teardown/proposal.md)及[传递撤出](legacy-assembler-transitive-withdrawal/proposal.md)已分别由de54b9ae/646e44e3实施，各4项已勾；新收据记录10项/5项宿主回归与RV64 ELF。原6项宿主观察及3strict仍为历史审计证据，guest受boot overlap阻塞；替换下游失效和重名键owner债务另拆，普通app/deps沿原C5。

**独立审计（2026-10-04，物理账本）**：[18项报告](poc-to-target-cutover/reviews/20261004-frame-ledger.md)补审HiveBase FrameLedger与typed lease边界；未确认新缺陷、不新增修复立项。最终完整依赖保护下20项原tests与4项宿主观察通过；owner/runtime只静态核对，无新RV64/QEMU/登录/shell/app/deps证据。

**独立复审（2026-10-04，RawStore执行器）**：[20项报告](poc-to-target-cutover/reviews/20261004-raw-store-executor.md)补五个原函数体的host执行，真实ReceiptOnly plan配脚本Block callbacks，7项观察/25场景通过；确认Unavailable效果合同歧义，单独文档立项、3项未实施。B20真实有效Reply可达性仍待证，无RV64/QEMU/硬件或登录/app-deps验收；六项已提交修复导航按实施收据同步。

**独立复审（2026-10-04，retained boot放置）**：[18项报告](poc-to-target-cutover/reviews/20261004-legacy-boot-placement.md)补当前legacy kernel真实ELF：运行时跨度约5.9MiB，平铺约700KiB，仍覆盖MM/IP槽；静态准入下界、B偏移及全部既有容量下18槽条件下界一并核对。沿既有HPA项目，5项未实施；无完整服务构建/QEMU或登录/app-deps验收。四项既有修复导航只按实施收据同步。

**独立复审（2026-10-04，HS terminal退出）**：[18项报告](poc-to-target-cutover/reviews/20261004-hs-terminal-rotation.md)确认的VERIFY Done重入已由d5b970eb修复，4项已勾；收据记原sched10tests与7项host场景、RV64库成功。原6观察为修复前审计，本次仅同步收据；真实guest/CSR/reset因boot产物/HPA仍未验收，普通登录/app-deps沿C5。

**独立复审（2026-10-04，装配器替换消费者）**：[20项报告](poc-to-target-cutover/reviews/20261004-assembler-replacement-consumers.md)中的消费者失效P2现已由37c7571b实施、4项已勾；跨entry同键provider准入由b3dee3db实施、4项已勾。本次收据记录15/17/10项宿主回归及RV64服务构建；原743030de修复前10host/6观察审计保持分开。未重跑guest；formal typed graph与C5普通app/deps仍未验证。

**独立复审（2026-10-04，NORMAL wait终态）**：[20项报告](poc-to-target-cutover/reviews/20261004-normal-harness-wait-result.md)确认child自然返回与wait中断同值、迟到USR1后再次请求kill旧PID的P2，独立4项未实施。原8tests=7wrapper动态+1string、6新host观察、2strict完成；runner仅三原摘录、无QEMU/guest。SRST及provider准入按d5b970eb/b3dee3db收据同步，原NORMAL guest门仍待boot。

**独立复审（2026-10-04，装配器inactive消费者）**：[20项报告](poc-to-target-cutover/reviews/20261004-assembler-inactive-consumers.md)在37c7571b之后确认provider交接/返回无法恢复保留inactive消费者，独立P2、4项未实施。25冻结输入/3Rust source、19原摘录、15/17/10原回归与6新观察、2strict完成；3错误现状+3控制，未执行Cargo/RV64/QEMU/guest，普通app-deps仍独立验收。

**独立复审（2026-10-04，Native入口bridge）**：[20项报告](poc-to-target-cutover/reviews/20261004-native-entry-bridge.md)确认原entry宏生成的safe Rust函数没有承接unsafe raw parser的StartupData义务，独立P2、4项未实施。1份编译前源/31份后采清单/13个consumer声明、3条metadata观察及2strict保全；中间RC1是预期拒绝，无runtime、Cargo/RV64或guest。普通登录、shell与app-deps继续原C5/M1验收。

**独立复审（2026-10-04，H结果载荷）**：[16项报告](poc-to-target-cutover/reviews/20261004-net-result-payload.md)确认fc16f68b样本指标加入后，app写payload32..40与PM同范围读均超出Message实际32B载荷。独立P2、4项未实施；20输入/10原摘录、4现状panic+3紧凑模型、2strict。peer已有guest日志显示8帧byte-exact后net_test:171 panic；本轮0新guest/RV64/Cargo，不混已提交f571914b HPA修复、DMA或B读盘问题。

**独立分流（2026-10-04，B块读）**：[8项复核](poc-to-target-cutover/reviews/20261004-secondary-workspace-block.md)按f571914b已提交收据拆出B读取cmp时扇区2144传输失败，独立4unchecked，根因尚未裁定。11份定位后冻结输入/2strict、0新tests/build/guest；原临时B日志已清理，不伪装独立复现。同步HPA4/5和原RTT5/5收据，保留H结果、DMA及正式C5/M1边界。

**独立QEMU追查（2026-10-04，A/B块读）**：[12项追查](poc-to-target-cutover/reviews/20261004-secondary-workspace-block-live.md)冻结8a3beea构建源并完成五条隔离构建；五轮观察含一个旧日志harness排除案例。B cmp/hello成功后切回A于block2143失败；两诊断在A启动时确认poll耗尽、A也错误套B偏移及reset后status0。原B2144完整因果未裁定、无修复或SRST通过；沿原4项分流，LB17仍归C6/C7。wait 1d14d071/H c3810d8a各4/4收据静态已核。

**独立因果对照与收据复审（2026-10-04）**：[18项报告](poc-to-target-cutover/reviews/20261004-secondary-block-causal-controls.md)保全三轮新QEMU观察：原二进制B往返后重现block2144；恢复ready仍失败；保持Err的观察确认A请求迟到完成后错误套B偏移。两次隔离RV64构建/两strict，三个runner均外部TERM/143，无修复或SRST通过。82821d3d assembler4/4、a84ad953 DMA5/5、150fe892 stack docs2/2收据静态已核，Root未重跑其验收；三个stopped-child宿主对照未确认缺陷。原B四项仍待完成，LB17归C6/C7，正式登录/app-deps独立。

**独立复审（2026-10-05，block ordering与合同修复）**：[28项报告](poc-to-target-cutover/reviews/20261005-block-ordering-and-contract-receipts.md)逐项核四项合同原16/16及2ecd60b6 ordering原5/5。相同草稿/提交源、真实RV64汇编摘录与设备读写/reset收据已核；Flush推断、完整trace/ELF未保留、正式债务门RC1/无Ready-SRST均保留。UART固定marker接点交原C6迁移清单。六项目strict通过，Root无新Cargo/签名/guest或产品修改，不代签登录/shell/app-deps。

**独立复审（2026-10-05，架构债务门）**：[24项报告](poc-to-target-cutover/reviews/20261005-architecture-debt-gate.md)确认扫描错误吞掉与host PID/说明误分类两个独立P2，各4项PROPOSED。七次shim/一次真实权限错误/两次live/四次冻结门保全，609源/六项目strict核通过；原847/819、626/610仍RC1。7d2a80cc/18f27e7c各3/3限定文档收据已核。未改产品门/阈值，未运行Cargo/guest；清约4GiB inactive Cargo缓存，28最终ELF哈希未变。登录/shell/app-deps仍独立。

**独立复审（2026-10-05，Block后置复核）**：[20项报告](poc-to-target-cutover/reviews/20261005-block-reply-reachability.md)沿真实Buffer/Reply dispatcher排查B20，原deadline、静态budget与Published revoke等候选路径未证明错误恢复可达；B20仍待证。a1976e33 coherent副本8项既有host测试通过、两strict；初次编译输入遗漏及并行WIP漂移分别保全，无formal RV64/QEMU或登录/app-deps签收，未新增实现项目。

**独立复审（2026-10-05，VM拓扑/扫描收据）**：[24项报告](poc-to-target-cutover/reviews/20261005-vm-topology-and-scan-receipts.md)按原VM8项与扫描器4项核验：三个PTE alias修复成立，root/ASID引用遗漏归原VM change的4项follow-up；扫描错误传播限定接受。554同源文本、VM132次/71唯一、扫描24次/13完整元数据与三strict归档，无新增重叠change或生产实现，不代签正式启动、登录/shell/app-deps。

**独立复审（2026-10-05，分类器/bulk收据）**：[24项报告](poc-to-target-cutover/reviews/20261005-classifier-and-bulk-receipts.md)核两个原4项清单：4f2a15ae历史/当前609输入同规则投影与10次checker成立，2844b1bb在565同源输入上49次/36唯一host通过。修正一处awk stdout收据措辞，保全6次编译含2次副本漏输入失败；三strict/归档，无新增实现finding或重叠change，不代签十一根guest、登录/shell/app-deps。

**独立复审（2026-10-05，VM root owner）**：[20项报告](poc-to-target-cutover/reviews/20261005-vm-root-binding-recheck.md)核原8项及R1–R4：45b0d3fd在active/inactive resident/stale owner/commit漂移时首个effect前拒绝，fresh unbound abort与合法leaf alias保留。151次/86唯一host通过；独立构建实际ELF，bootstrap63,184/65,536、51 S1 root最大425,232/507,904与producer门通过，完整工件归档。无新增finding，不代签十一根guest或登录/shell/app-deps。

**独立复审（2026-10-05，MM DMA request）**：[20项报告](poc-to-target-cutover/reviews/20261005-mm-dma-request-recheck.md)按原4项限定接受38ef6ab3：op5前受理、跨device/bulk/anonymous key冲突、pending与same-profile消费事实成立，device Release原寿命保留。独立77执行/62唯一host（含一次容量数值补验），actual C4 MM ELF shape与20,656/131,072栈门通过，566同源输入/完整工件归档。非Endpoint→MM→op5 guest、硬件DMA或普通app-deps验收。

**独立复审（2026-10-05，StartPermit寿命）**：[20项报告](poc-to-target-cutover/reviews/20261005-startpermit-lifetime-recheck.md)按原4项接受3320ef0a的限定闭合：观察Close与target finalization任一顺序均只归还一次预算，holder D90与BootRoot共用释放点，旧启动权不复活。1,271执行/1,116唯一host；actual kernel bootstrap63,200/65,536、51 S1 root及打包门通过，555同源输入归档。保留should-panic漏数的audit runner RC1与修正；普通PM/guest及登录/shell/app-deps继续验收。

## 为什么 plan.md 是一个 umbrella change 而不是按 P0–P8 拆成九个

- 「一次 runtime cutover」（D112）：C1–C6 的 M1 替代切片共享 C7 原子切换，阶段是构建/证据里程碑，**不是可独立部署的 runtime 版本**。P0–P8 还保存 M1 后任务，不能把全部长期功能误设为 C7 前置。
- §0–§5（当前结论、完成的定义十六条、基线、模块边界、依赖主链）与 §2 全局任务账本是跨阶段共享上下文，拆散会丢失跨阶段依赖视图。
- 阶段窗口成熟时，**可以从 plan.md 对应章节再 propose 独立 change**（例如 C3 六根、C7 cutover rehearsal），并在 archive 时回链本 umbrella。
- 当前 tasks 清单完成后更新下一窗口，不自动归档 umbrella。C7/M1 是中间交付；归档须满足 plan §1 完整目标与 FINAL-2，并迁移仍有效的入口、修复引用。

## 里程碑事实的位置

- M1 范围裁决（D111 验收集/明确不验收/任务归属）与演进触发条件属于**事实**，不在 changes 内维护：见 `docs/roadmap/milestones/m1.md` 与 `docs/roadmap/deferred/index.md`。

[Formal 调度、计时与 idle 逐项审计](poc-to-target-cutover/reviews/20261003-scheduler-time.md)核对18项CORE-1/WAIT-1/Thread-time条款，未确认新的实现缺陷。28项exact tests通过，分别为21项host状态fixture、2项helper、5项源码/汇编字符串断言，不代签guest CSR/WFI/SMP或普通调度。正文缺少plan §389已选定的受限readiness preemption，另立文档同步项；C3/C4栈预算副本补入既有提案。两项均PROPOSED、未实施，不开放C5 apply。

[标准流、terminal与pipeline实现边界审计](poc-to-target-cutover/reviews/20261003-stream-terminal.md)核对20项STREAM-1/TERM-1/SHELL-1合同，未确认新缺陷。Byte tags、EntryContract与装配检查尚不构成ByteChannel/TerminalSession运行机制；新执行16项shared codec tests通过，8项packaging checks明确复用旧证据并核源码/fixture未变。legacy getchar、固定PID/共享块和临时文件顺序管道不代签M1并发pipeline；单seat/session不依赖后置FOCUS。已有C5 stream/shell提案覆盖运行缺口，不重复立项、不开放apply。

[Entropy/RNG逐项审计](poc-to-target-cutover/reviews/20261003-entropy-rng.md)核对22项，确认生产quality拒绝分类偏差与Random§9当前D90证据过期，分别立项、均未实施。六条实际命令共40项host core/codec/helper/source checks通过，分开记录3项既有KAT和1项include_str；不代签guest源熵、物理scrub、enrollment/login或普通Native/WASI消费者。专属Cargo缓存451272KiB已清理；C5 apply未开。

[Persistent RawStore逐项审计](poc-to-target-cutover/reviews/20261003-persistent-raw-store.md)核对STORE-1、C3 task2.5、C4 task5.1/5.2/5.8与格式27项，未确认新的实现缺陷；过期当前证据、segment代际时机和Receipt准入I/O措辞分别立项、均PROPOSED未实施。六组101项唯一既有host tests通过，ScriptOS bin只静态核对；没有新guest/ELF/签名或普通用户执行。专属Cargo缓存650112KiB已清理，长期STORE-1/C5 apply不推进；并行M1设计改动不并入本次审计提交。

Block数据面已按DEV-1、tasks 2.1/2.2/2.3/2.4/2.8/5.2/5.8与D123/D124核对24项，见[报告](poc-to-target-cutover/reviews/20261003-block-data-plane.md)。确认idx→MMIO通知顺序缺口，独立PROPOSED未实施；post-I/O Buffer复核疑点未证明正式成功Reply/RawStore恢复可达，不混入实现项目。8组host命令34项通过（27主范围+7辅助，原33项声明与额外filter命中差异保留），简化RV64 lowering编译RC0不等于正式block ELF/guest。专属926064KiB Cargo缓存已清理，主源码/权威正文/原task勾选/C5 apply未改。

Audit collection已按AUDIT-1、tasks 2.6/2.7/2.8/5.8与D131/record/Native ABI核对25项，见[报告](poc-to-target-cutover/reviews/20261003-audit-collection.md)。未确认新实现缺陷，record当前接线/证据说明过期独立PROPOSED未实施。32条host命令42项通过（14 codec/helper、27 arena/ledger机制、1 capability机制），另外6项Wait/uaccess overlap未运行；Audit host空main不作collector证据。没有新guest/copyout/fault/签名验证；专属934548KiB Cargo缓存已清理，原Rust/ABI/预算/权威正文/task勾选/C5 apply保持原状。

[D121平台清单逐项审计](poc-to-target-cutover/reviews/20261003-platform-inventory.md)核对28项，确认DTB准入、RAM联集保留区、节点全集与MMIO owner四组P2，分别立项未实施。21项既有host tests与22条真实parser/pure-ledger观察保全，包含真实QEMU DTB导出；非OSboot、all-hart schedulability、driver/MMIO或普通/app/deps证明，C5 apply未开。

[Lore-store内容/树根/旧磁盘逐项审计](poc-to-target-cutover/reviews/20261003-lore-store.md)核对26项，确认根身份、rollback发布顺序、树namespace与旧磁盘准入四项P2，分别立项未实施。16项既有tests一次通过，14个真实rlib现状观察保全；不证明guest/掉电或正式VFS/RawStore，DiskBackend仍退役，C5 apply未开。

[Workspace创建/focus/membership逐项审计](poc-to-target-cutover/reviews/20261003-workspace-focus-membership.md)核对24项FOCUS-1/IDENTITY-2与legacy生命周期条款，确认动态槽选择、散帧/连续前缀两项P2及restart说明债务，分别立项未实施。16项既有shared tests通过，8条同源host模型观察保全；非guest/真实MMU，group codec不代签授权，多workspace/group仍M1后置。

[网络Channel/transport逐项审计](poc-to-target-cutover/reviews/20261003-network-channel.md)核对26项NET-1/IPC/Device/SyncPolicy条款，确认RX完成校验、TX未知custody、ring发布/通知、旧服务DMA保存和RTT关联五项限定P2，分别立项未实施。17项唯一既有host tests通过；14条最终观察含13条未修改rlib执行和1条source-derived初始化序列，首次链接E0514及重跑保留。两专属缓存共14248KiB与observer binary已清理；不代签guest、网络、C5用户运行或M1本机通道。

[VFS/Environment逐项审计](poc-to-target-cutover/reviews/20261003-vfs-environment.md)核对27项backend/open/路径、durable与env边界；确认RamFS live inode复用、u64写偏移及FAT可见目录offset三个限定P2，独立提案未实施。27项唯一既有host tests通过，另5项StartupData声明未运行；首轮10项+补充5项隔离观察不证明formal handles/guest。FAT path-reopen迁移归原C5 E2，正式VFS/Env仍未实施，两专属缓存共165724KiB与两个observer binary已清理。

[WASM runtime逐项审计](poc-to-target-cutover/reviews/20261003-wasm-runtime.md)核对22项格式/closure、实例与host-call、数值trap和退出边界；当前正式runtime为占位、WASM-1/M1后置边界保持。两项合法MIN/-1模块确认旧MVP signed division错误成功，独立P2提案PROPOSED未实施。5项既有host测试通过，metadata参数错误的RC1与补跑成功分开保全；8个模块双引擎只对照trap/return，专属缓存与observer binary已清理。

[IPC生命周期逐项审计](poc-to-target-cutover/reviews/20261003-ipc-lifecycle.md)核对28项Start/FIFO、Receive、Reply、Cancel/deadline、结果与provider死亡边界，未确认新的实现缺陷；IPC无日期的composite/registry/receipt缺失陈述纳入原Capability当前证据同步提案，PROPOSED未实施。53条exact host命令通过53项唯一测试，19项声明未运行；106份原始日志保全，专属Cargo缓存已清理，不代签VU/普通应用或C5 apply。

PowerControl、关机/重启已按POWER-1/2/3、D99及最新D136/D138核对24项，见[报告](poc-to-target-cutover/reviews/20261003-power-shutdown.md)。正式受权poweroff/reboot与持久关闭协议尚未实现，既有C5 orderly-shutdown覆盖这些缺口，本轮没有重复立项。formal HS未知扩展失败关闭、旧SRST级联、D90后WFI与盘格式Closed分别记录；5项相邻测试声明未运行。最小关机保证已确认，精确wire/停止依赖/资源继续设计，生产apply未开；未生成Cargo缓存。

[Boot ELF离线准入与page template逐项审计](poc-to-target-cutover/reviews/20261003-boot-elf.md)核对26项，确认分配前有界准入、formal入口边界一致性两个P2，分别PROPOSED未实施；Root当前ABI数字漂移补入原文档同步提案。49项唯一既有host tests通过、1项ignored，13条实际producer/allocator观察保全；首次harness配置/锁/metadata失败与OBS提取修正原样保存。没有guest/签名或普通/app/deps执行证据，C5 apply未开。

[保留命令前端逐项审计](poc-to-target-cutover/reviews/20261004-command-frontend.md)核对27项；51项原host tests通过，两份raw API仅编译、12条原补全helper及4条PM安全假内存观察另计。确认safe裸地址读取、PM终止符容量、补全集合/候选容量三项，均独立PROPOSED未实施；不代签guest、登录、shell或普通/app/deps运行。

[宿主启动与存储产物逐项审计](poc-to-target-cutover/reviews/20261004-artifact-publication.md)核对26项；28项原host tests通过，6项原helper文件系统与9项原CLI观察另计。确认formatter CLI的UTF-8边界panic并新立限定修正，当前构建指南漂移补入既有phase同步项；均PROPOSED未实施，不代签掉电、guest或登录/shell/普通/app/deps。

[Native notes/profile/provenance逐项审计](poc-to-target-cutover/reviews/20261003-native-provenance.md)核对26项，33项唯一既有host tests通过；未确认新的实现缺陷。来源证明当前machine v4/v5域与corpus状态漂移补入原接口同步提案，PROPOSED未实施；完整self/profile/current proof与publication/执行授权分开。137项输入、原日志和harness配置失败/feature零匹配均保全，不代签登录/shell或普通/app/deps运行。
