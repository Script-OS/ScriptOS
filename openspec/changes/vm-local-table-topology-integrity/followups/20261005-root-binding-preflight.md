# 原拓扑 change 的 root/ASID binding 待闭合项

## 复审结论与原任务归属

P2；`30bddf99` 的共同拓扑预检已经拒绝重复、环、跨级和树外 PTE 入边，但没有检查已发现的子表是否同时是另一条 ASID binding 的 root。ASID root 引用不表现为 PTE 入边，不能由树外 parent 扫描覆盖。

原 [design Decisions 1](../design.md) 已要求复用 pool 和 sparse root/ASID/lifecycle 事实，核对其它仍持有 root 的引用；原 [tasks 2.1–2.2](../tasks.md) 拥有这一范围。本项是原 change 的未闭合要求，不另建重叠 change。原 8/8 checkbox 保留实施声明，独立复审不接受其等同于全部 root-reference 完整性已经成立。

## 已确认事实

在 `214a998b` 同源隔离副本中，将空的 peer root 接到 target root 下，`prepare_detach_resident_root(target)` 接纳，`free_root(target)` 回收 peer 表页。peer active=1 的情况下仍会成功；active=0、resident=1 的情况下也会成功，target closure 均只覆盖自己的空 hart 集。peer 的 root/ASID binding 留存，表页已 stale 并可在下一 generation 重用。

这是内核私有夹具人工腐化后的通用 `VmCore` 预检遗漏。采用正式 supervisor seal 的对照在首个 effect 前拒绝，独立合法 peer 的对照保持存活；没有证明普通用户或完整 D130 消费者能构造坏状态。四项观察、原 task/spec 逐项核验及可重构输入见[独立报告](../../poc-to-target-cutover/reviews/20261005-vm-topology-and-scan-receipts.md)。

## 限定修复设计

页表池只有 allocated/generation 元数据，root 的现有 ASID owner 已在稀疏 `asid_bindings` 中。另一 root 被纳入 target 树以后，不再属于树外 parent；其 ASID root binding 又不在 PTE 扫描中。`free_root` 仅检查 target active set，之后清整树、关闭 target translation、释放所有发现的表页，因而遗漏 peer owner。

复用现有 ASID root binding 和 exact table identity，在共同 topology preflight 内覆盖这种 root 引用；detach prepare、commit 最终重验、free 必须在任何 PTE、attachment、表页、ASID 或 closure effect 前拒绝。不能将 peer hart 并入 target closure，以此合法化错误回收。

校验绑定 root 的 generation/索引时遵循既有身份与生命周期合同，修复前核清 stale、重复绑定和未绑定 abort 周边代码。不增加新的 root registry、持久 owner ledger、wire 或 profile 容量。未绑定 root 的角色问题没有在本次观察中得到独立 owner 事实，不借此扩张设计。合法独立树、data-page alias、external supervisor branch 和无 ASID fresh root abort 保持原语义。

正式 `alloc_root` 在采用 seal 后写入 opaque supervisor entry。本次 peer root 作为 child 的控制会在其 external entry 被按非根遍历时拒绝；这是可达性限制，不取代通用机制的归属检查。新增预检预算仍需目标 ELF 栈/资源门证明。

## 实施和复验

- [x] R1 完整核 bound/unbound root owner 与生产消费者，确定利用现有 exact root/ASID/generation 事实的有界预检；保留无 ASID fresh root abort，不增加持久 owner ledger。
- [x] R2 在 detach prepare、commit 最终重验和 free 首个 effect 前统一拒绝其他绑定 root 被作为 target 子表；不扩大 target shootdown 集或 profile 容量。
- [x] R3 将 active peer 与 inactive resident peer 两项错误观察转换为拒绝且零效果回归，覆盖 commit 漂移、sealed/独立 active peer/data alias/unbound/stale/capacity；核 PTE/meta/root-ASID/active-resident/closure 状态，完成适用 VM/C4/D130 回归及正式 ELF 栈/资源门，区分 host 与硬件证据。
- [x] R4 归档源码、命令、失败与成功收据，核 strict/链接/diff 与 Cargo 清理；由原实施 owner 更新原项目完成结论，不推进无关登录/shell/app-deps。

复验收据见[owner 边修复证据](../evidence/20261005-root-binding-fix.md)。
