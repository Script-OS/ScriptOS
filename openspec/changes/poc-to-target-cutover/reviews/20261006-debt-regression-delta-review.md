# 原债务门三项回归的固定输入对账（2026-10-06）

本轮按原 P0-C、[C6/C7 覆盖/删除合同](../milestones/closed-world-cutover.md)、已完成的[观测范围任务](../../architecture-debt-observation-scope/tasks.md)及各 retained 修复 task 核对。初始 corpus 固定 `4315d58e93d3f905838c5f6a80cfdf3a6abe5e35`，当前固定 `9363f2e14423c1257b0a5a9af11f2c1190943684`；两次都使用后者的原 checker/baseline。并行 lifecycle D90 WIP 与后续 profile 提交不进入此输入。

原 default/details 实际结果为初始 RC0、当前 RC1。完整十二类别中有三项回归，不能只列前后两项：

| 原类别 | 初始 / 当前 / 上限 | 按路径与行文本 multiset 的差异 | 原规则事实 |
|---|---|---|---|
| PID/Message | 800 / 808 / 800 | added30、removed22、unchanged778 | RC1；保留旧协议 consumer 与 regression fixture 命中 |
| fixed_megapage | 236 / 237 / 236 | added10、removed9、unchanged227 | RC1；含两个已确认非用户映射测试反例 |
| raw HPA/GPA | 610 / 624 / 610 | added50、removed36、unchanged574 | RC1；不得把全部注释或私有地址观察称为误报 |

上述差异忽略行号漂移但保留重复次数；改变缩进、换行、导入和注释同样产生 added/removed，不能直接解释为新增 API 或权限路径。Root 逐条核原 details 的行号/原文与固定 Git、输入 blob length/SHA 和日志身份；原规则与 baseline 未改。

## 原 task 与消费者分类

| 审计接点 | 固定事实与含义 | 原任务归属 |
|---|---|---|
| PID 其它8个文件及 PM | 每文件净变化0；有 import/格式调整及相同旧 consumer 文本变化。真实旧路径仍在，净0不是无债务。 | C6 覆盖、C7 旧 Message/PID 退役 |
| retained store | 净+3；`service_store.rs:723/747/754` 是实际 FS root/current branch Message handler/response。`handle_current_branch:759` 经原 sender 回复，`handle_fs_root:724/734` 仍消费客户端物理地址与旧共享块。 | [根来源](../../legacy-lore-fs-root-provenance/tasks.md)、[rollback 发布](../../legacy-lore-rollback-publication/tasks.md)；正式替代/删除归 C5/C6/C7 |
| retained VFS | 净+3；新的 current-branch IPC 使用原 ST_PID/Message；`service_vfs.rs:992` 的 owned Message 是已确认嵌套借用修复。不能以这些修复正确为由隐藏其旧协议身份。 | 上述 lorefs 两项、[请求寿命](../../legacy-vfs-request-borrow-lifetime/tasks.md)；不重新开其已完成局部修复 |
| retained net result host 回归 | 净+2；`sos-services/src/lib.rs:1221–1222` 用实际40-byte Message验证32-byte payload。是旧协议的明确 regression fixture，不是新正式 IPC consumer；原规则仍计入，未擅自排除。 | [结果载荷](../../legacy-net-result-payload-integrity/tasks.md)、C6 旧断言覆盖/C7 |
| 固定镜像布局 | MMU/main 的旧 MM_HPA/IP_HPA→MM_IMAGE_GPA/IP_IMAGE_GPA 及 geometry 变化不是现代动态映射。当前固定槽、kernel user-map 准入/复制路径仍属于退役对象；其中旧 MEGAPAGE 观察净-1。 | [镜像重叠修复](../../legacy-boot-image-hpa-overlap/tasks.md)、C7 |
| DTB 数值反例 | `hivebase/src/platform.rs:2768` 的 HALF用于相邻 enabled RAM union覆盖reservation；宿主测试不安装用户PTE，不是固定用户2MiB ABI。 | 既有平台资源验收；新[限定分类项目](../../architecture-debt-fixed-megapage-scope/tasks.md) |
| Native placement 数值反例 | `packaging/tests/native_deployment_realms.rs:329` 只为checked plan给host bases；`native_load_plan.rs:257–283` 检实际segment alignment/overlap，明确不安装MM或发布进程。不要求用户2MiB页。 | F1静态deployment回归；同一新分类项目 |
| raw 地址注释与诊断 | workspace restart/grow、旧 MM/IPC 镜像、共享块和 DMA 的说明/拒绝消息增加或重写了匹配行；它们解释真实保留路径。不能仅因是注释/diagnostic就整类排除。 | [restart 合同](../../legacy-workspace-restart-contract-reconciliation/tasks.md)、[scatter/prefix](../../legacy-workspace-scatter-prefix-integrity/tasks.md)、旧镜像项目及[DMA状态](../../legacy-net-dma-state-retention/tasks.md)、C6/C7 |

PID 净+8可精确归为 store+3、VFS+3、net regression+2；其余文件净0。前六条净行对应实际 retained runtime/source 身份，后两条是明确的旧协议回归；这是源码/职责分类，不意味着六个新的 API，也不签收未来删除。

两个 fixed_megapage 反例可在原职责内确认，已单独按 OpenSpec 立项四项未勾。**只从当前原命中去除这两条**的审计投影为初始236、当前235；没有运行新 classifier，当前真实原门仍为237/236和整体RC1。原PID/raw债务、错误传播、计数完整性与baseline禁止上调纪律保持。

## 历史摘要勘误与证据边界

从 F1 原归档的 `formal-final-round2.log` 实际读回：第946739行为PID808/800、第946741行为fixed237/236、第946749行为raw624/610，三项均REGRESSION。它们与当前固定源同规则结果及后续D90正式日志一致；先前F1实施正文和Root F1/OwnCall摘要只列两项是报告遗漏，不是本轮或D90增加的新映射。

原日志、工件及原证据包保持历史字节；本轮仅追加勘误和固定来源收据，不将旧报告回写成新的完整门通过。当前没有签名raw、guest、登录/shell/app-deps结果。Root没有改产品、checker、baseline或profile，也没有运行Cargo、producer或QEMU。

固定原/当前源码指纹、完整两次details/RC、三类逐行delta、十二类计数、历史F1日志身份和Root源码/日志读回见[证据包](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/debt-regression-delta-20261006.tar.gz)与[manifest](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/debt-regression-delta-20261006-manifest.json)。原两棵临时导出已由库存执行者清理；本轮不触及共享target或他人缓存。

并行实现方已开始原checker分类WIP；它不属于本轮固定输入或文档提交，Root未运行或签收这份WIP。项目四项任务保持待验收，其新default/details/expect-zero和固定提交须独立复核。本报告中“原规则未改”限定上述固定Git及实际原命令/归档，不描述该后续未提交工作树。
