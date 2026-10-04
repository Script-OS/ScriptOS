# 实施证据（2026-10-04）

本项同步范围限于启动正文中 Startup ABI revision 和 LIFE-1 当前接线说明，以及 `proc.rs` 的两段 production publication 注释。没有修改可执行 Rust、ABI、预算或长期 task 状态。

## 证据对照

- `crates/shared/src/startup_abi.rs` 将 `STARTUP_ABI_REVISION` 定义为 2；Native ABI v10.0 对 v9.1 的继承规则规定当前 Native revision 取代旧 revision，启动正文 entry 与 boot-root seal 说明均同步为 2。
- [2026-10-03 启动事务审计](../poc-to-target-cutover/reviews/20261003-start-transaction.md)确认原正文的 ABI 1 与 shared 常量/实际 publication 的 2 冲突；也明确区分受限 C4 十一根/整代 D90-D130、普通 User producer 缺口，以及原 host tests 未证明真实首次 VU entry。
- [C4 出口记录](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)记录十一根正常消费者与五类 root 故障的既有 guest/QEMU 闭包。本项引用该历史验收，不重新运行或扩大其支持集。
- `crates/sos-kernel/src/proc.rs` 注释现在标明同一 publication authority 已服务受限 BootRoot 输入；普通 User/assembler 仍需各自的 trusted `LaunchAuthority` exact 输入，不能借 legacy PID/镜像建立 authority。

## 验证

- 两处当前 Startup ABI 文本均为 revision 2；文档其它带切片语境的历史记录未改。
- 相关 Markdown 相对链接可达。
- `openspec validate startup-current-evidence-reconciliation --strict` 与 `openspec validate poc-to-target-cutover --strict` 通过。
- `git diff --check` 通过。本项没有重跑 Rust/Cargo 测试；2026-10-03 审计保存的 48 个唯一既有 host tests 与其 fixture/guest 限制按原范围引用。
