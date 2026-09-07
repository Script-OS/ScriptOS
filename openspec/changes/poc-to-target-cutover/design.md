# Design: poc-to-target-cutover

## Context

- POC 运行时主干与目标架构的差距、以及"增量构建、一次 runtime cutover"的四步路线，见 [`plan.md`](plan.md) §0「当前结论」。
- 目标架构完成的唯一定义 = [`plan.md`](plan.md) §1「完成的定义」十六条；M1 只裁剪验收顺序、不裁剪目标（`docs/roadmap/milestones/m1.md` §3.1，D111）。
- 工程边界（实现纪律、capability/wire 纪律、内存与装载、持久状态、完成门）见 [`../../dev/implementation-guidelines.md`](../../dev/implementation-guidelines.md)——本 design 不复制其内容，实现必须全量遵守。

## Goals / Non-Goals

**Goals:**

- 在独立 test BootGeneration/AssemblyRevision 中贯通 closed-world 闭包（C1–C6），最终以一次原子 cutover（C7）启用 formal runtime 并删除旧 POC 路径。
- 每个任务按 [`plan.md`](plan.md) §2 的证据等级（T0–T6）留下可复现验收证据，任务规格见 §6–§14。C7/M1 是中间交付；本 umbrella 的完整目标仍由 plan §1 定义，M1 外 backlog 不进入当前执行窗口。

**Non-Goals:**

- 不维护 legacy↔new 兼容层、双 dispatcher、per-service strangler（D112；closed-world §15.7 明确禁止）。
- 不实现「明确后置」项（异构算子队列、统一虚拟内存、自研组网、UB 网络、GUI、Linux 兼容等；触发条件见 `docs/roadmap/deferred/index.md`）。
- M1 外任务在 M1 收敛前不开工（`docs/roadmap/milestones/m1.md` §1.1 归属表）。

## Decisions

- **一次 runtime cutover（D112，取代逐步切换）**：production 不允许双世界；C1–C6 是构建/证据里程碑，不是七个可部署 runtime 版本（closed-world §15）。
- **PM-first 启动与 test BootGeneration（D114）**：raw boot slot、kernel bootstrap verifier 只先 StartCommit PM、RootProcessSpec DAG。架构权威是 [`boot-and-initialization.md`](../../../docs/architecture/lifecycle/boot-and-initialization.md) 与 [`startup-and-exit.md`](../../../docs/architecture/execution/startup-and-exit.md)，精确格式见 [`docs/interfaces/`](../../../docs/interfaces/index.md)；closed-world §15.3 只说明实施窗口约束。
- **C7 原子切换与回滚**：删除清单以 debt scan 动态生成 + 稳定债务类别锚定（closed-world §15.6）；正常回滚目标 = C6 全绿节点，灾难恢复基线 = `c581511`（§15.7）。
- **旧断言 → 新测试覆盖映射（C6 建表）**：无缺口才放行 C7（closed-world §15.5）。
- 若某阶段任务需要超越本 design 的机制设计，先在 `docs/architecture/` 对应正文 + ADR 落定，再回填本 change；不得在任务实现中就地发明架构。

## Risks / Trade-offs

- 「只能通过 test generation 取证」拖慢早期 QEMU 反馈——换取 production 永无双世界（closed-world §15 的既有取舍，维持）。
- C7 删除清单若与实际提交不一致，切换原子性被破坏——由 C6 rehearsal 的自动比对与回滚演练兜底（§15.7）。
- tasks.md 是当前窗口的执行切片，plan.md §2 保存当前状态、§6–§14 保存长期任务规格。勾选只证明对应切片的明确出口；同次更新必须回填 plan 的证据，完整任务的 `VERIFIED` 仍须满足原有 Required gates。窗口完成后更新下一窗口，不能据 CLI 的 all_done 自动归档本 umbrella。

## Open Questions

- C4 冷启动冲突已于 2026-09-07 由用户裁决：保留 exact 十根，只完成无用户准备；首次 enrollment/admission 与普通用户执行移到 C5。正文与 D125/D128 已同步。
- 每 workspace 选择 kernel/外来 guest、无需包装二进制的直接 RPC 命令均已确认保留，M1 后置，见 D77/D71 补充与 deferred 路标；其具体格式、启动/调用契约仍需后续独立设计，不在当前 C3 推定。
- C4 开工前仍需关闭 plan PKG-1 所列 ordinary requirement schema/corpus 和 provenance roster/epoch 设计门。目标方向的确认不代替这些定量规格。
