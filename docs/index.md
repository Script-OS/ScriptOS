# ScriptOS (SOS) 文档导航

> 本文件是 `docs/` 的入口与阅读顺序指引，不承载架构事实。架构权威 = [`architecture/index.md`](architecture/index.md)。

## 目录

| 目录 | 定位 |
|---|---|
| `architecture/` | **权威系统架构**：语义、边界、不变量、状态机与设计决策（入口 `architecture/index.md`） |
| `interfaces/` | 精确 ABI、协议与持久化格式（线级定量规格） |
| `platforms/` | 平台相关实现约束（riscv64 / QEMU / HiveBase） |
| `development/` | 系统开发者手册（实现纪律、构建、测试、调试、新增服务、变更接口） |
| `operations/` | 使用、诊断与恢复 |
| `roadmap/` | 实现顺序与里程碑；不定义架构真相 |
| `decisions/` | 架构决策记录（ADR，编号 DNNN） |
| `reference/` | 术语表、不变量/状态机/对象索引、错误码、实现状态 |
| `archive/` | 历史证据，不具权威性 |

## 阅读顺序

1. [`architecture/index.md`](architecture/index.md) —— 权威架构入口（项目定位、章节地图、未决问题、维护规则）
2. [`roadmap/plan.md`](roadmap/plan.md) —— 实施计划（任务、状态、依赖、证据等级）
3. [`development/implementation-guidelines.md`](development/implementation-guidelines.md) —— 人类/AI 实现纪律
4. [`interfaces/kernel-abi/native-abi-v1.md`](interfaces/kernel-abi/native-abi-v1.md) —— 线级 ABI 定量规格
5. `archive/` 按需回溯设计动机（历史素材，不维护）

## 权威关系

- 架构语义：`architecture/`（继承原 `docs/architecture/index.md` 的单一事实来源地位）
- 实施任务：`roadmap/plan.md`（原 `docs/roadmap/plan.md`）
- 历史快照：`archive/`（原 `docs/archive/fs-arch-2026-08-19.md`、`docs/archive/shell-app-2026-08-17.md`、`docs/archive/handoff-2026-08-17.md` 已于 2026-08-21 归档）
- 同一类事实只有一个权威来源；冲突时以 `architecture/` 为目标语义、以代码为当前事实、以 ADR 为决策依据。

