# 多 hart 调度演进决策（D56–D65，原 `docs/decisions/index.md` §4 子块）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## 多 hart 调度演进决策（2026-08-17，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D56 | 目标 hart 数 = **2 验证 / 4 验收**；路线 **S0→S1→S2→S4**（S0 规则与登记 → S1 机制面抽象 → S2 多 hart central → S4 前台优先策略）；S3 分层 DSQ 与 N5 等为 Deferred | -smp 2 覆盖「决策 hart + 执行 hart」关键场景，-smp 4 为验收目标；机制面先行保证 S2 时策略面与状态机已就位（用户确认 2026-08-17，可推翻） |
| D57 | **固件升级 rustsbi 0.4.1**（用户建议：已更新到 0.4.1）——S2 preflight 首项；升级后重验 B1/C1/D1 平台事实（SRST panic、getchar 非阻塞、aclint/nakedasm 补丁对应面、sha256 重锁）；若出现阻塞问题**回报用户再决策**，不自行回退补丁链或换版本 | 0.2.0-alpha.3 为历史锁定版本，0.4.1 具备更完整的 HSM/IPI/PLIC 能力面；历史 SRST panic 教训要求升级走 preflight 验证而非随 S2 混改（用户确认 2026-08-17，可推翻） |
| D58 | 多 hart 形态：**S2 = central scheduling**（hart 0 独占决策/共享状态/诊断行，执行 hart 经请求槽 + IPI RPC）+ **guest:hart 1:1 分区 + guest 单 vCPU**（内核/服务栈零改动）；S3 = per-hart 本地队列 + 全局队列 + 工作窃取（scx DSQ 模型） | central 形态让现有不变量（trap 边界轮转、诊断行原子、分配器无锁）最大程度存活；1:1 分区亲和无迁移（K210 实证）；scx_central→DSQ 演进历史压缩为我们的路线（用户确认 2026-08-17，可推翻） |
| D59 | 控制台输出模型 = **record 级 AMO 锁**（用户方案）：per-hart 格式化 → `spin_lock_irqsave`（AMO `.aq/.rl`、锁前关本 hart 中断）→ 整条 record 持锁输出；panic = owner hart 选举 + emergency 无锁 raw UART；guest 侧字符粒度输出由归一化锚点（W2_FLAT 先例）容忍；Phase 2/3（先格式化后持锁 / record ring buffer）Deferred | 「锁一条 record 而非一个字符」是用户给出的并发序列化原则；irq-save 防持锁自死锁；panic liveness 优先于排版（用户确认 2026-08-17，可推翻） |
| D60 | 空闲模型 = **建 UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 前提；guest getchar API 在该阶段保持轮询兼容。正式输入 API/路由由后续 D105/D106 取代，D60 只保留硬件唤醒与 POC 零回归结论 | 先解除 WFI 与轮询 UART 的硬件冲突；后续不让迁移期 getchar 自然长成 terminal ABI |
| D61 | **guest 状态机四分（Ready/Running(hart)/Dead/Done）进 S1**，含单所有权不变量 | K210 报告记载「正在执行 + 仍在就绪队列 → 双跑」真实 bug 类的前瞻预防；单 hart 下零行为变化，S2 从重构变启用（用户确认 2026-08-17，可推翻） |
| D62 | S4 优先级策略语义 = **前台优先**（前台 guest 优先获得时间片、后台让路） | scx_rustland「交互优先」思路对应现有交互诉求；EDF 相对截止期为后续设计方向（用户确认 2026-08-17，可推翻） |
| D63 | 验证载体：**VERIFY 保持 -smp 1 逐字零回归 + 新增 verify-mp.sh** 承载多 hart 锚点 | 现有判定集是全部历史证据的回归基线，多 hart 化一次性迁移风险不可控；独立入口可证伪地验证新形态（用户确认 2026-08-17，可推翻） |
| D64 | per-hart 时间统计（N5，K210 ThreadTrace 思路）= **Deferred** | 不阻塞 S2；trigger = 需要测量 guest 亲和性/决策开销时立任务（用户确认 2026-08-17，可推翻） |
| D65 | **页表与物理内存所有权（ScriptOS 独有，非 Linux 移植）**：QEMU 只声明 RAM，系统发现后自管；VS satp=GVA→GPA、HS hgatp=GPA→HPA，禁止影子页表；HiveBase/内核/MM 三层职责、连续 workspace GPA 窗口、散布 HPA 帧、TLB fence、G-stage U=1、页表页来自帧池和 loader 区保留等结论继续有效。旧结论“VS 默认 2MiB、4KiB 仅在压力触发后 upgrade”由 D93 取代；PT-1–PT-5 的 2MiB block 只保留为消除写死 HPA 的迁移阶段 | 保留两级硬件翻译和权威分层，同时不让早期 block 粒度覆盖 Native ELF/WASM/stack/CoW 所需的正式 4KiB VM |

