# 实施与验证证据

## 修正范围

`crates/hivebase/src/workspace.rs` 的 `ws_create` 现在调用 `next_dynamic_slot()`，只在 `2..WS_MAX` 内按 first-fit 选择 `slot_available` 的槽。因 `slot_available` 仍要求槽空闲且 generation 非零，退役槽仍不可复用。ws 0/1 的占用或空缺不会再被当成动态容量。

没有改变创建授权、guest 生命周期、focus/membership 或 generation 规则，也没有新增状态。注释同步为 ws 1 是 B 的保留槽，VERIFY 中注册 B2 探针，NORMAL 启动时可暂时留空。

## 基线与验证

逐项审计 W17 的基线为：clean NORMAL 下 ws 0 已注册、ws 1 留空；`ws_create` 错选 ws 1 并返回 `err=9`，此时 allocator 仍空闲 `29360128` bytes；注册 B 的控制组返回 id 2。见[原逐项审计](../../poc-to-target-cutover/reviews/20261003-workspace-focus-membership.md)。

验证使用现有 `target/os-review-20261003/workspace-root/observer.rs` host 审计 harness，将其中内嵌的 workspace 模块替换为当前 `crates/hivebase/src/workspace.rs`，保留 harness 的 allocator 和 lifecycle/page-table/MMU 模型。运行结果：

- clean NORMAL、ws 1 空缺：创建返回 `(err=0, id=2)`，ws 1 仍空；创建消耗一个 2 MiB guest 区域。初始空闲 `29360128` bytes。
- ws 1 已注册：动态创建返回 `(err=0, id=2)`。
- B 销毁后 ws 1 为空：动态创建返回 `(err=0, id=2)`；创建消耗 `2097152` bytes。
- 动态槽 2..7 全部占用后：下一次创建返回 `(err=9, id=0)`；空闲量保持 `16777216` bytes，workspace 注册快照不变。
- generation 退役回归：源内单测确认退役的 ws 2 被跳过并选择 ws 3；动态槽均不可用时返回 `None`。现有 generation-reuse harness 也仍观察到 ws 2 的 generation 从 1 增至 2。

源内单测 `dynamic_slot_selection_ignores_reserved_occupancy_and_skips_retirement` 通过。RISC-V target 编译 `hivebase` 库通过。编译与 host harness 使用独占 `/tmp/scriptos-workspace-dynamic-slot-target`，结束后已清除。

## 验证边界

host harness 执行了当前 workspace 源码的 `ws_dispatch`、`ws_create` 候选选择和资源失败路径；guest 生命周期、页表、MMU、console 由审计模型提供，因此这不是 QEMU guest 成功启动的证据。当前工作树的 QEMU NORMAL 启动依赖缺失的 `boot`、`service-shell`、`service-pm`、`service-vfs` 与多个固件/guest image；本轮不扩大构建范围。故本项证明的是 NORMAL 空槽场景下原创建路径不再因保留槽误报 NoSpace，完整 guest 启动仍待其运行时目标可用后验证。

本项不宣称建立 WorkspaceCreatePermit、正式创建授权、focus/membership 或 identity 闭环。
