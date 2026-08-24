# M1 里程碑范围收束（D111–D112，原 `docs/ARCHITECTURE.md` §4 子块）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/ARCHITECTURE.md`（已拆分）迁入，正文与编号未改写；
> 原章节编号保留为稳定引用锚点。章节号 → 文件映射见 [`architecture/index.md`](../architecture/index.md)。

## M1 里程碑范围收束（2026-08-20，用户确认）

| # | 决策 | 理由 |
|---|---|---|
| D111 | M1「最小相对完善系统」不是机制演示：单 UserId/单 normal workspace 在 D121 定义的 QEMU `-m`、`-smp 1/2/4` 和 block capacity 资源矩阵下，formal ABI、PM-first boot、4KiB pager、Package Store/assembler/Native 工具链、typed VFS+symlink+容量、Workspace Environment Service、单 TerminalSession、shell/coreutils/pipeline、持久 revision 与关机必须形成真实用户闭环；WASM、多 workspace focus、多用户完整 enforcement、每进程多线程和性能快路径后置。完整验收集见 `docs/roadmap/milestones/m1.md` §3.1 | 关闭“架构骨架存在但系统无法实际使用”的范围漏洞，并让每个 M1 组件都能被公开用户路径验收；原单 hart 限制由 D121 取代（2026-08-24 用户确认） |
| D112 | P1 采用**增量构建、一次 runtime cutover**：formal ABI/handle/wait/IPC/StartCommit/最小服务与外部 harness 可以在独立代码路径逐步完成，但 production 不引入双 dispatcher、per-service strangler、legacy↔new bridge 或跨世界发现。切换里程碑在同一原子变更中启用 0/1/2、切换完整最小服务闭包和 BootGeneration、删除旧 0–12/Message/loader/VERIFY production path；旧 POC 由 Git branch/worktree 保存 | 目标主干的强依赖使按服务切换需要额外兼容 ABI、身份桥和双生命周期，复杂度大于一次切换；独立构建/测试仍能控制风险（2026-08-21 用户确认） |

> D117–D120 在不扩大 M1 为完整多用户/group 系统的前提下，进一步要求 D111 的
> “单 UserId”必须由真实 Identity/Credential/首用户/typed admission 闭环产生；固定
> UserId、默认密码或 harness 注入不再满足 D111 的“真实用户闭环”。
> D121 同样在不扩大为多 workspace 并发或每进程多 Thread 的前提下，取代 D111 的
> “单 hart”限制；M1 必须消费 DTB 定义的全部受支持硬件资源。
