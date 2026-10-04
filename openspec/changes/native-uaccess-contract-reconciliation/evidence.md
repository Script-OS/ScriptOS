# Native uaccess 范围与消费者说明同步：证据

## 事实核对

- `crates/sos-kernel/src/lifecycle.rs` 的 `prepare_current_user_range` 保留通用 480-byte 上限；`prepare_current_audit_record_write` 仍只铸造既定 656-byte Audit 写入 permit。两者沿原 current identity、最多两页的 MappingRecord、U/perms、resident 与类型检查；本项未改常量或逻辑。
- `crates/sos-kernel/src/production_runtime.rs` 的正式 AuditDrain 路径调用 `copy_to_current_user` 完整写入 656-byte 记录，成功后才 `commit_terminal_audit_drain` 消费 source。`formal_runtime.rs` 的 Receive/TakeResult 使用 `copy_to_current_user_part` 先写 revision=0 和 body，内核 commit 后发布最终 revision；FaultReceive 在写入最终 revision 成功后才标记 delivered。`proc.rs` 的 Receive sink 也使用分段 helper。
- [Native ABI v9.1](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md) 的 AuditStream 条款已固定 656-byte typed Write 例外并声明不扩大 ProcessSelf/descriptor 480-byte 上限。本次架构正文只投影该既定边界，源码只修正 helper 注释和已不需要的 `allow(dead_code)`。

## 验证与边界

- [原审计](../poc-to-target-cutover/reviews/20261003-native-uaccess.md) 的 14 项既有 host tests 全部通过，其中 13 项是 lifecycle/VM/IPC fixture，1 项是源码字符串断言；它们没有执行真实 RISC-V leaf copy、fault 注入、普通多线程或 SMP。本次为文档和注释同步，不重复运行无行为变化的测试，也不把原 host 结果升级为 guest 验收。
- `openspec validate native-uaccess-contract-reconciliation --strict --no-interactive`、本地链接和限定 diff 检查通过。暂存区仅纳入本项的 `ipc.md` 单一范围 hunk、`uaccess.rs` 注释/属性及 OpenSpec 文档；`ipc.md` 的并行 M1 设计 hunk 保留在工作区。
- 未修改 ABI、上限常量、预算、phase/apply、C4 出口、函数签名或执行逻辑；不签署完整 Native 用户访存安全验收。
