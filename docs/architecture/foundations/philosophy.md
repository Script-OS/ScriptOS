# 设计哲学与历史设计意图吸收（原 §2.8）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../index.md)。

## 2.8 历史设计意图吸收清单（2026-08-13）

原始笔记中的设计意图经重新整理后并入权威文档（D32）。本表保留来源追踪；经后续 ADR 收束的项目以对应主小节和最新 ADR 为准。实现若冲突，应登记迁移债务或重新发起架构决策，不能未经确认反向覆盖本文档。

| # | 补充项 | 内容摘要 | 来源笔记 | 归属 |
|---|---|---|---|---|
| E1 | 资源治理语义 | sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 可冻结/缩减空闲 workspace 资源投入远程计算；进程迁移时存储资源一并迁移；核间调度网络化的序列化安全问题 | HiveBase原始设计 | 设计方向；B2 静态配额之上演进。**MEM-1/5/6 起步**：动态 guest 相邻 grow/shrink + quota 查询（无鉴权/无冻结/无非相邻） |
| E2 | 指令执行注册表 | 任何行为（执行/IPC/RPC）在系统指令表中按类型注册；RPC 可封装为指令而非新二进制 | SOS基本哲学 | typed action/interface operation 与分离命名空间已由 D71 收束；无需包装二进制的直接 RPC 命令仍是长期目标（2026-09-07 确认），M1 后置，完整命令契约待设计 |
| E3 | data/safe/temp 三层数据空间 | data = 经 DataGrant 暴露的用户/workspace 所有数据；safe = package-private、版本化持久状态；temp = activation-scoped 临时态 | 原始设计文档 | 已由 D74/D76 收束，见 `docs/architecture/workspace/app-deps-safe-data.md` §2.13.3 |
| E4 | workspace 切换 freeze 语义 | 切换时有界 freeze 非 daemon；daemon/服务继续在后台配额中运行 | 原始设计文档 | 已由 D73 收束，见 `docs/architecture/workspace/lifecycle.md` §2.2 |
| E5 | 进程与地址空间绑定 | 进程拥有独立地址空间；程序包装记录自己的区块表（内部看连续虚拟内存）；Task C 两进程共享内核页表为 POC 简化 | 系统组成讨论/内存管理草稿 | `docs/architecture/system-model/object-and-identity-model.md` §2.7；Task D 输入 |
| E6 | IPC 耗尽回收与归因 | 原笔记提出 IPC 池 OOM 时重复回收直到成功、消耗归因初始调用者，并识别调用链开销 | HongMeng 笔记/IPC设计文档 | 归因与独立回收资源由 D86 保留；“无限重复直到成功”被 D86 取代为有界回收、预算耗尽返回结构化失败，见 `docs/architecture/kernel/ipc.md` §2.16.8 |
| E7 | 同步安全风险 | 远端进入 quarantine branch；temp 不同步、safe opt-in+E2E、data 按 SyncPolicy、package 仅 Package Store；禁止同步结果直接成为 exec/assembly 输入 | 文件版本控制底层设计 | 已由 D79 收束，见 `docs/architecture/storage/hivebase-layout.md` §2.3 |
| E8 | 组网实验线范围 | 设备入网双向认证（好心人网络 + 物理 PIN）、能力播报与网关选举、同账号设备注意力机制 | 分布式组网实验 | `docs/architecture/system-model/layer-model.md` §2.6 D17 实验线范围 |
| E9 | 栈表统一管理 | 栈是 Preserve+Movable 的 execution-context 内存；guard page + demand growth，虚拟连续而物理可移动，不设固定物理栈区 | 堆栈设计草稿 | 已由 D78 收束，见 `docs/architecture/system-model/layer-model.md` §2.5 |
| E10 | IR 检查点执行模型 | block 边界 checkpoint、caller 保存现场、block 参数进 IR、block 间 temp 隔离、不兼容现有调用约定 | IR可行性草稿 | 设计方向；Task I 输入 |
| E11 | 镜像创建三类型 | clone 统一为 assembly/data/safe 可选子集的投影；parent 只保留 lineage，无通用 merge | 原始设计文档 | 已由 D73 收束，见 `docs/architecture/workspace/lifecycle.md` §2.2 |
| E12 | 包管理器系统级优先 | 包管理器提出来源与版本期望；Package Store 校验/提升全局对象，assembler 按 consumer binding 和 policy 解析，不能按同名全局覆盖 | 原始设计文档 | 已由 D67/D68/D71 收束，见 `docs/architecture/storage/immutable-package-store.md` §2.12 |

**已被后续决策取代的原始想法（不再作为目标）**：「完全模块化 kernel（no kernel）」（D7 定极简微内核）、「内核提供 Linux 兼容层 syscall」（定为 Service adapter/libos 非核心）、「每 CPU 一个内核取全局共享队列」（D15 本地调度先行）。
