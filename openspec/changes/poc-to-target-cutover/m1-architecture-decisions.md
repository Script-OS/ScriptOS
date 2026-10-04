# M1 架构裁决记录

> 2026-10-03：D1–D5范围与工程语义均已收敛。用户确认由D132–D138记录，继续补齐工程合同的授权由[D139](../../../docs/decisions/D139-m1-runtime-composition.md)落地。当前交付设计，wire/工件/运行由[实施交接](m1-implementation-handoff.md)逐片完成，不冒充M1实现。

## D1 — 有界异步审计

普通业务先成功、审计随后持久，断电可失有界成功业务审计，压力先停新业务。选择创建序已闭合前缀，一次一批；kernel binding只存有限窗口状态，Audit保存Drain记录并写自己raw域Head，durable后exact ack退款。Pending与未交付Terminal不可跳过，撤回项参与闭合但不造Terminal；不新增公开receipt/kernel摘要。

启动/关机checkpoint触发先返回Accepted、终结该调用再推进，避免等待自己的Terminal。每kernel独立窗口和维护reserve，normal经SYSTEM raw的两侧成本必须实测。无法交付可停机诊断；无零丢失/准确丢失计数保证。详见[D136](../../../docs/decisions/D136-bounded-asynchronous-audit.md)及[A实施](../c5-durable-audit-delivery/implementation-plan.md)。

## D2 — 本机VM、单assembler与调用边界

SYSTEM control VM与一个normal VM各有本地PM/MM/Audit、各一个持续持有AssemblyHead的assembler；SYSTEM只提供normal初始只读输入，无双writer/BootRoleLease热交接。HiveBase持物理帧/G-stage/VM/设备，normal为机器预配置容器，用户membership只来自真实enrollment。

本机通道是两kernel局部export/proxy与HiveBase绑定Wired有界channel，无gateway daemon/网络协议。可信origin来自source kernel，目标重验代际/rights，重新mint局部handles；Buffer bounded copy保持Move escrow/Borrow寿命，unknown不盲重发或提前归还。详见[D132](../../../docs/decisions/D132-local-sos-authority.md)、[组成§1/4](../../../docs/architecture/lifecycle/m1-runtime-composition.md)及[B实施](../c5-normal-workspace-runtime/implementation-plan.md)。

## D3 — 三阶段启动与可替换加载器

基础OS仅PM/MM/Audit执行并Ready。固定workspace就绪随后以提前准备的signed seed启动存储/包/assembler，末项普通launch所选loader；loader最小交接即就绪蓝图完成。原一次性materializer只扩展固定seed且MM Ready永久退役；seed不能用普通包名动态请求。C4 Identity/Credential从root迁为上层普通服务。

默认loader独立常驻、DAG服务级编排，各替代实现自定格式。config/next-start/last-usable由本地assembler单writer存raw元数据，给loader exact RO Buffer view；用户受权编辑只改下次选择。默认目标是可信登录入口及其前置，不等真人登录。坏图停止、保留诊断/匹配工件，由明确选择恢复；登录不可用时用停机后的受信host provisioning，不新增免认证guest shell。

Terminal内login-control发布交互门并执行D128 typed流程；Credential/Identity持认证与admission，assembler普通launch，PM/D90回收。SecretBuffer跨服务Move。loader普通服务子树BoundToLauncher，死亡由本地PM关其子项，seed不受此关系支配。无自动重启循环、在线换图、认证步骤工作流或M1网络。

详见[D134](../../../docs/decisions/D134-startup-blueprint-switch-boundary.md)、[D135](../../../docs/decisions/D135-staged-startup-blueprints.md)、[组成§2/3/6](../../../docs/architecture/lifecycle/m1-runtime-composition.md)及[BP实施](../c5-service-startup-blueprint/implementation-plan.md)。

## D4 — 存储CoW、fork与静止恢复

fork初始与父本选定持久tuple一致，共享未改内容、后续独立写且可重启恢复；不新建UserId/WorkspaceId/membership，不复制运行态。clone留给未来其他语义。M1先停writer、收尾后取同cut；fork创建不自动激活。

VFS选择不可变路径复制B+树，目录/inode/extent树；4KiB节点payload、≤256-byte inline、≤64KiB extent、4KiB部分更新。普通持久write/rename/unlink成功须Head durable，不加后台脏写层/在线CDC/pack。各分支独立Head，旧handle保持branch/FileId。

assembler有界目录和原operation journal协调snapshot/选择：先保留完整引用再发布；rollback决定先durable，各owner完成同tuple后才开准入，重启forward-complete或停诊断，不开放混合版本；重新登录，凭据不回退。物理回收后置、满盘拒写、逻辑unlink不伪refund。详见[D133](../../../docs/decisions/D133-storage-cow-principle.md)、[D137](../../../docs/decisions/D137-workspace-persistent-fork.md)、[E](../c5-workspace-vfs-environment/implementation-plan.md)/[H](../c5-workspace-revision-projection/implementation-plan.md)。

## D5 — 最小有序关机

先停新准入/用户，再收必要数据和选定业务审计，normal先收尾，SYSTEM raw最后完成Close/flush，剩余根/transport后退出，HiveBase唯一reset。provider保留到其最后收据消费。运行期强制/失败可Unclean，盘上Closed只证明既有数据关闭，不需要最终reset witness或让死亡store补写失败flag；末尾维护审计可失。

详见[D138](../../../docs/decisions/D138-minimal-orderly-shutdown.md)、[组成§9](../../../docs/architecture/lifecycle/m1-runtime-composition.md#9-普通应用shell与关机交接)及[I实施](../c5-orderly-shutdown/implementation-plan.md)。

## Handoff

以上不再列为用户待确认项。真实wire、代码、资源实测、C6完整证据与C7删除manifest各有明确slice；若实施发现需要新增owner、扩大权限或改变已定失败保证，记录具体冲突并回到架构，否则按既定切片推进。
