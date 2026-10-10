# Restart 合同注释同步证据

## 核对结果

- `crates/hivebase/src/workspace.rs::next_dynamic_slot` 从 ws id 2 到 7 选择首个空槽；`ws_create` 先选该 id，再调用 `lifecycle::create`。
- `crates/hivebase/src/alloc.rs::region_alloc` 按记录数组顺序选择首个足够大的空闲区域；`region_free` 按起点释放并执行 `coalesce_free`。ws id 与 HPA 区域是两套独立 first-fit。
- `ws_restart` 对在位目标先执行 `ws_destroy_impl`，随后调用通用 `ws_create`，返回它的 `(err, new_id)`。目标不在位时跳过 destroy，直接 create。它没有原 id 或原 HPA 的 reservation；destroy 成功后 create 失败会将错误返回，原目标不会被恢复。
- `/bin/ws` 的 `ws_restart_cmd` 以 syscall 回复的 `new_id` 调用 `ws_status_raw(new_id)`。
- 固定 NORMAL fixture 的 run.sh 判定仍验证 ws 2 在当前无低位空洞布局下的同地址观察，原断言与值未改。该观察不推广为通用 restart 合同。

## 反例与边界

既有同源观察 `restart-lower-hole` 先创建 ws 2/3，再 destroy ws 2，最后 restart ws 3。结果为成功、返回 ws id 2，HPA 从 `0x8e400000` 变为 `0x8e200000`，`same_hpa=false`。结构化结果见[审计 observations](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/workspace-focus-membership-20261003/observations.json)；验证器明确要求此低空洞反例返回 id 2 且 HPA 不同，见[观察验证器](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/workspace-focus-membership-20261003/verify.py)。该观察嵌入原 workspace/allocator 控制流，但 lifecycle、MMU、frame accounting 等接缝为 host 模型，不能作为真实 guest/MMU 重启证明。

## 验证

- `openspec validate legacy-workspace-restart-contract-reconciliation --strict --no-interactive`：通过。
- `rustfmt --edition 2021 --check crates/shared/src/lib.rs crates/hivebase/src/workspace.rs`：通过；仅检查注释改动没有破坏 Rust 源格式。
- `git diff --check`（本 change 授权路径）：通过。
- 本 change 未新增或运行测试。`crates/boot/run.sh` 仅调整判定旁注释，Shell 判定代码、字符串和值未改。
