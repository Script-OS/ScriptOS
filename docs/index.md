# ScriptOS (SOS) 文档导航

> 本文件是 `docs/` 的入口与阅读顺序指引，不承载架构事实。权威架构手册入口见 [`architecture/index.md`](architecture/index.md)，具体语义由 `architecture/` 各章正文持有。
>
> **文档分离约定（2026-09-06）**：`docs/` 只维护**事实**——事实架构、事实接口、决策记录与粗粒度里程碑事实，面向人类开发者理解这个项目。**开发过程文档**（实现纪律、实施计划、活跃变更）以 OpenSpec 形式移至 [`openspec/`](../openspec/changes/README.md)，不在本目录维护。

## 目录

| 目录 | 定位 |
|---|---|
| [`architecture/`](architecture/index.md) | **权威系统架构**：语义、边界、不变量和状态机 |
| [`interfaces/`](interfaces/index.md) | 已定量化 ABI、协议与持久化格式的精确规格 |
| [`platforms/`](platforms/riscv64/index.md) | riscv64、QEMU 与 HiveBase 的平台约束 |
| [`operations/`](operations/installation-and-boot.md) | 使用、诊断与恢复手册 |
| [`roadmap/`](roadmap/milestones/m1.md) | 粗粒度里程碑事实：M1 范围裁决（D111）与演进触发条件；不定义架构真相，不含任务账本 |
| [`decisions/`](decisions/index.md) | ADR：记录决定、理由与取代关系，不复制完整系统语义 |
| [`reference/`](reference/glossary.md) | 术语、不变量、状态机、对象、错误码与实现状态索引 |
| [`archive/`](archive/intent-ledger.md) | 历史笔记归档（**本地目录，不入库**；不再维护）；原始设计意图/决策的吸收账本 [`archive/intent-ledger.md`](archive/intent-ledger.md) 已入库，是唯一权威索引 |

### 开发过程（OpenSpec 管理，位于仓库根 `openspec/`）

| 位置 | 定位 |
|---|---|
| [`openspec/project.md`](../openspec/project.md) | 项目上下文与开发过程管理约定 |
| [`openspec/dev/`](../openspec/dev/implementation-guidelines.md) | 实现纪律、构建、测试、调试、新增服务与接口变更 |
| [`openspec/changes/poc-to-target-cutover/plan.md`](../openspec/changes/poc-to-target-cutover/plan.md) | 实施计划（任务、状态账本、依赖、证据等级）；不定义架构真相 |
| [`openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md`](../openspec/changes/poc-to-target-cutover/milestones/closed-world-cutover.md) | 当前执行窗口（C1–C7 与 phase 游标） |
| [`openspec/specs/README.md`](../openspec/specs/README.md) | 规格单一权威规则（能力需求以 `docs/architecture`+`docs/interfaces` 为准） |

## 阅读顺序

1. [`architecture/index.md`](architecture/index.md) —— 权威架构入口（项目定位、章节地图、未决问题、维护规则）
2. [`openspec/changes/poc-to-target-cutover/plan.md`](../openspec/changes/poc-to-target-cutover/plan.md) —— 实施计划（任务、状态、依赖、证据等级）
3. [`openspec/dev/implementation-guidelines.md`](../openspec/dev/implementation-guidelines.md) —— 人类/AI 实现纪律
4. [`interfaces/kernel-abi/native-abi-v5.1.md`](interfaces/kernel-abi/native-abi-v5.1.md) —— VU 线级 ABI 定量规格；[`interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md`](interfaces/kernel-abi/kernel-bootstrap-abi-v1.1.md) —— HiveBase 首次进入 SoS 的机器状态；[`interfaces/kernel-abi/boot-resident-gateway-v1.1.md`](interfaces/kernel-abi/boot-resident-gateway-v1.1.md) —— formal resident私有wire

## 文档类型与权威关系

- `architecture/` 继承原 `docs/ARCHITECTURE.md` 的目标语义权威；`index.md` 只是入口，具体语义由章节正文持有。
- `interfaces/` 是精确编码的归属目录。只有明确标记为 versioned normative specification 的文件才固定数值；“待建”索引页不能被解释为已经作出默认决策。
- `openspec/changes/poc-to-target-cutover/plan.md` 继承原 `docs/PLAN.md` 的实施任务权威；代码和 crate README 记录当前实现事实，但不能反向改写目标架构。
- `decisions/` 记录决定、理由和取代链。ADR 与架构正文必须原子更新，不接受二者长期冲突后再临时选择优先级。
