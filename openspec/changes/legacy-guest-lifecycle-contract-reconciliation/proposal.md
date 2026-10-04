# 旧 guest 生命周期说明与当前容量、状态守卫对账

## Why

`lifecycle.rs` 模块头仍称8个guest槽“与页表池组数一致”，而原PT-4分配器为64组；destroy说明仍称“仅Dead/Done”，实际守卫只拒绝Running，也允许Ready回收。审计已用原allocator/lifecycle观察Ready回收和耗尽回滚，说明不能替代当前守卫。

## What Changes

只同步该旧模块的容量说明和销毁允许状态，保留Running拒绝与当前单决策owner边界。不得借说明修正修改runtime、扩大销毁权限或声称正式all-hart drain已完成。PROPOSED，任务未实施。

## Capabilities

`skip_specs: true`，不增加能力或协议。

## Impact

限于 `crates/hivebase/src/lifecycle.rs` 对应注释。与 backing 内容初始化、散帧、正式D90/D130和M1任务分开。证据见 [逐项报告](../poc-to-target-cutover/reviews/20261004-legacy-guest-lifecycle.md)。
