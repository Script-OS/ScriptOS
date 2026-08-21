# ScriptOS (SOS)

从零设计的操作系统探索项目：以 **Workspace 为核心抽象**、**HiveBase 为虚拟化资源底座**、**极简微内核**、**一切皆服务/皆包**、面向 RISC-V 虚拟化与分布式异构设备的系统。

**定位**：研究/学习型探索（非产品），RISC-V + QEMU 起步，全 Rust，复用基础设施（rustsbi / QEMU / lore）、自研核心。

## 文档导航

入口与阅读顺序见 [`docs/index.md`](docs/index.md)。目录速览：

| 目录 | 说明 |
|---|---|
| `docs/architecture/` | **权威系统架构**（单一事实来源）：分层、模块边界、不变量、ADR 对应正文（入口 `architecture/index.md`，含章节地图） |
| `docs/roadmap/` | 实施计划（`roadmap/plan.md`）、里程碑（`roadmap/milestones/`）与演进触发条件（`roadmap/deferred/`） |
| `docs/development/` | 人类/AI 实现纪律（`implementation-guidelines.md`）、构建/测试/调试手册 |
| `docs/interfaces/` | 精确 ABI/协议/格式：Native kernel ABI v1 在 `interfaces/kernel-abi/native-abi-v1.md` |
| `docs/decisions/` | 架构决策记录（ADR，编号 DNNN） |
| `docs/reference/` | 术语表、不变量/状态机/对象索引、错误码 |
| `docs/operations/` | 使用、诊断与恢复 |
| `docs/platforms/` | riscv64 / QEMU / HiveBase 平台约束 |
| `docs/archive/` | 历史证据（原笔记区 + 已退役专题文档，不维护、不具权威性） |
| `crates/` | POC 代码目录（Cargo workspace，成员见 `crates/README.md`） |

## 阅读顺序

1. [`docs/architecture/index.md`](docs/architecture/index.md)（架构定稿入口与章节地图；ADR 见 [`docs/decisions/index.md`](docs/decisions/index.md)）
2. [`docs/roadmap/plan.md`](docs/roadmap/plan.md)（如果准备开始实现）
3. [`docs/development/implementation-guidelines.md`](docs/development/implementation-guidelines.md)（动手前必读）
4. [`docs/archive/`](docs/archive/) 按需回溯设计动机（历史素材，不维护）

## 项目速览

- **核心抽象**：Workspace（统一抽象，隔离级别是属性——虚拟机级 VS / 轻量沙盒级）
- **存储底座**：lore（内容寻址 + 不可变修订链 + 稀疏物化），软件包仓库与 workspace 同步共用；shadow 是上层挂载模式
- **安全**：typed capability/Grant 主干；HiveBase 管 workspace/设备边界，SoS
  管进程内权；SYSTEM 是用户不可控的运行时信任域，其 root roles 只由不可变
  boot generation 建立和替换
- **内核**：极简微内核（IPC+调度+分页+中断），其余全用户态服务
- **执行形态**：ScriptOS Native ELF 与 WASM 双轨一等公民；同一入口存在合规
  Native variant 时 assembler 默认选择 Native，并写入 AssemblyRevision

## 维护规则

- 新架构决策：先更新 `docs/architecture/`（正文 + `docs/decisions/` ADR 表），再动实现。
- 任务推进：按 `docs/roadmap/plan.md` 的任务规格执行，禁止越界扩展。
- 架构债务：运行 `crates/boot/check-architecture-debt.sh`；现有 POC 命中只许减少，最终以 `--expect-zero` 收敛。
- Formal ABI/CORE 门：运行 `crates/boot/verify-formal-abi.sh`；它从生产服务外部
  执行 host ABI tests、RISC-V kernel build、ELF 常量与债务检查。
- 代码与架构冲突时：先把代码视为当前实现事实、把冲突记为迁移债务；如果新证据确实要求改变架构，必须先完成 ADR 与权威正文更新，再修改实现。
- 文档归档：除本 README 外，架构、计划、契约类文档一律放 `docs/`；本 README 仅保留入口导航。
