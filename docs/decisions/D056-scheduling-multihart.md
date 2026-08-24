# 多 hart 调度演进决策（D56–D65，原 `docs/ARCHITECTURE.md` §4 子块）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## 多 hart 调度演进决策（2026-08-17，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D56 | 目标 hart 数 = **2 验证 / 4 验收**；路线 **S0→S1→S2→S4**（S0 规则与登记 → S1 机制面抽象 → S2 多 hart central → S4 前台优先策略）；S3 分层 DSQ 与 N5 等为 Deferred | -smp 2 覆盖「决策 hart + 执行 hart」关键场景，-smp 4 为验收目标；机制面先行保证 S2 时策略面与状态机已就位（用户确认 2026-08-17，可推翻） |
| D57 | **固件升级 rustsbi 0.4.1**（用户建议：已更新到 0.4.1）——S2 preflight 首项；升级后重验 B1/C1/D1 平台事实（SRST panic、getchar 非阻塞、aclint/nakedasm 补丁对应面、sha256 重锁）；若出现阻塞问题**回报用户再决策**，不自行回退补丁链或换版本 | 0.2.0-alpha.3 为历史锁定版本，0.4.1 具备更完整的 HSM/IPI/PLIC 能力面；历史 SRST panic 教训要求升级走 preflight 验证而非随 S2 混改（用户确认 2026-08-17，可推翻） |
| D58 | **目标限制已由 D121 取代**：S2 central scheduling 的机制证据保留；`guest:hart 1:1 + guest 单 vCPU` 仅是旧 POC 迁移形态。目标系统必须让 DTB enabled 的全部 hart 成为同一 normal workspace 的可调度 vCPU；工作窃取、亲和与多 workspace 公平仍可后置 | 固定单 vCPU 会让 QEMU 已分配并在 DTB 中声明的 CPU 资源静默闲置，违反 D121 的资源全集不变量 |
| D59 | 控制台输出模型 = **record 级 AMO 锁**（用户方案）：per-hart 格式化 → `spin_lock_irqsave`（AMO `.aq/.rl`、锁前关本 hart 中断）→ 整条 record 持锁输出；panic = owner hart 选举 + emergency 无锁 raw UART；guest 侧字符粒度输出由归一化锚点（W2_FLAT 先例）容忍；Phase 2/3（先格式化后持锁 / record ring buffer）Deferred | 「锁一条 record 而非一个字符」是用户给出的并发序列化原则；irq-save 防持锁自死锁；panic liveness 优先于排版（用户确认 2026-08-17，可推翻） |
| D60 | 空闲模型 = **建 UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 前提；guest getchar API 在该阶段保持轮询兼容。正式输入 API/路由由后续 D105/D106 取代，D60 只保留硬件唤醒与 POC 零回归结论 | 先解除 WFI 与轮询 UART 的硬件冲突；后续不让迁移期 getchar 自然长成 terminal ABI |
| D61 | **guest 状态机四分（Ready/Running(hart)/Dead/Done）进 S1**，含单所有权不变量 | K210 报告记载「正在执行 + 仍在就绪队列 → 双跑」真实 bug 类的前瞻预防；单 hart 下零行为变化，S2 从重构变启用（用户确认 2026-08-17，可推翻） |
| D62 | S4 优先级策略语义 = **前台优先**（前台 guest 优先获得时间片、后台让路） | scx_rustland「交互优先」思路对应现有交互诉求；EDF 相对截止期为后续设计方向（用户确认 2026-08-17，可推翻） |
| D63 | **旧 VERIFY 载体由 D112/D121 取代**：`-smp 1` 逐字回归只保留历史 POC 证据；正式外部 harness 必须用同一 BootGeneration 覆盖 `-smp 1/2/4` 的资源集合与可调度性 | production test-mode 已由 D112 禁止，且 D121 不允许把多 hart 资源覆盖留到 M1 之后 |
| D64 | per-hart 时间统计（N5，K210 ThreadTrace 思路）= **Deferred** | 不阻塞 S2；trigger = 需要测量 guest 亲和性/决策开销时立任务（用户确认 2026-08-17，可推翻） |
| D65 | **页表与物理内存所有权（ScriptOS 独有，非 Linux 移植）**：QEMU 只声明 RAM，系统发现后自管；VS satp=GVA→GPA、HS hgatp=GPA→HPA，禁止影子页表；HiveBase/内核/MM 三层职责、连续 workspace GPA 窗口、散布 HPA 帧、TLB fence、G-stage U=1、页表页来自帧池和 loader 区保留等结论继续有效。旧结论“VS 默认 2MiB、4KiB 仅在压力触发后 upgrade”由 D93 取代；PT-1–PT-5 的 2MiB block 只保留为消除写死 HPA 的迁移阶段 | 保留两级硬件翻译和权威分层，同时不让早期 block 粒度覆盖 Native ELF/WASM/stack/CoW 所需的正式 4KiB VM |

> D121 进一步把 D65 的发现边界扩展为所有 DTB 平台资源，并要求同一启动资源清单
> 驱动 RAM、hart 和设备权威；D65 的翻译层次与内存职责分工继续有效。
