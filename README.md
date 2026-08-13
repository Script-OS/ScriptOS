# ScriptOS (SOS)

从零设计的操作系统探索项目：以 **Workspace 为核心抽象**、**HiveBase 为虚拟化资源底座**、**极简微内核**、**一切皆服务/皆包**、面向 RISC-V 虚拟化与分布式异构设备的系统。

**定位**：研究/学习型探索（非产品），RISC-V + QEMU 起步，全 Rust，复用基础设施（rustsbi / QEMU / lore）、自研核心。

## 文档导航

| 文档 | 说明 |
|---|---|
| `docs/ARCHITECTURE.md` | **权威架构文档**（单一事实来源）：分层、契约方向、ADR 决策表、未决问题、演进触发条件 |
| `docs/PLAN.md` | POC 任务拆分：9 任务、依赖图、文件所有权、验证标准、里程碑 M1–M4 |
| `crates/` | POC 代码目录（Cargo workspace，成员见 `docs/PLAN.md` §1） |
| `docs/archive/` | 历史素材归档（2026-08-13）：原笔记区副本（设计动机参考，不维护；详见 `docs/archive/README.md`） |

## 阅读顺序

1. `docs/ARCHITECTURE.md`（架构定稿，含 ADR）
2. `docs/PLAN.md`（如果准备开始实现）
3. `docs/archive/` 按需回溯设计动机（历史素材，不维护）

## 项目速览

- **核心抽象**：Workspace（统一抽象，隔离级别是属性——虚拟机级 VS / 轻量沙盒级）
- **存储底座**：lore（内容寻址 + 不可变修订链 + 稀疏物化），软件包仓库与 workspace 同步共用；shadow 是上层挂载模式
- **安全**：Capability 主干（CAP+UserID+Time）+ 场景补充；HiveBase 管边界、SoS 管内权；SYSTEM 仅开机入口
- **内核**：极简微内核（IPC+调度+分页+中断），其余全用户态服务
- **执行形态**：双轨——原生 RISC-V 二进制 + wasm（IR）载体

## 维护规则

- 新架构决策：先更新 `docs/ARCHITECTURE.md`（含 ADR 表），再动实现。
- 任务推进：按 `docs/PLAN.md` 的任务规格执行，禁止越界扩展。
- 代码与架构冲突时：实现正确则同步修正架构文档，实现破坏约束则生成修正任务。
- 文档归档：除 README 外，架构、计划、契约类文档一律放 `docs/`；本 README 仅保留入口导航。
