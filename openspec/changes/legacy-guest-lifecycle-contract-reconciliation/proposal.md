# 旧 guest 生命周期说明与当前容量、状态守卫对账

## Why

在复核基线 `e953132b8c05a6168e39d9385dd4d901afcc9151`，`lifecycle.rs` 模块头仍称8个guest槽“与页表池组数一致”，而分配器的 `PT_POOL_GROUPS` 为64；destroy说明仍称“仅Dead/Done”，实际守卫只拒绝Running，也允许Ready进入回收路径。历史宿主报告观察到 Ready 回收成功；其受控宿主分配器证据不替代当前守卫，更不证明正式 all-hart stop/drain。

## What Changes

只同步该旧模块的容量说明和销毁允许状态，保留Running拒绝与当前单决策owner边界。workspace 的 `current_guest_ptr()` 是独立的活动 guest 守卫，不扩大 `lifecycle::destroy` 的保护范围。不得修改runtime、扩大销毁权限或声称正式all-hart drain已完成。文档与注释同步已实施；运行时任务不在本 change 范围内。

## Capabilities

`skip_specs: true`，不增加能力或协议。

## Impact

限于 `crates/hivebase/src/lifecycle.rs` 对应注释。与已完成的 backing 内容初始化修复、散帧、正式D90/D130和M1任务分开。核对细节及历史观察限制见 [本 change 证据](evidence.md) 与 [逐项报告](../poc-to-target-cutover/reviews/20261004-legacy-guest-lifecycle.md)。
