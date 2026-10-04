# 实施与证据记录

## 状态区分

- **历史 codec 阶段**：umbrella tasks 2.7c 记录了固定 656-byte record codec，并明确该切片不启用 Native ABI v5 的保留 tag。该段是有日期的历史交付边界，不描述当前 ABI。
- **当前 ABI 与接线**：Native ABI v9.1 的 AuditStream v1 条款固定 `AuditStream=33`、Drain 与 Wait wire；Native ABI v10.0 明确继承 v9.1 对 AuditStream 的条款，并将运行要求替换为 exact revision 10。formal runtime 的 `formal_handle_audit_drain` 调用 `dispatch_formal_audit_drain`；Wait 路由调用 `preflight_formal_audit_wait` 和 `commit_formal_audit_wait`。Drain 在 typed current-user Write permit 后 copyout，随后才提交 source 消费。
- **既有验收**：umbrella tasks 2.7、2.8 有完成记录。2026-10-03 Audit collection 审计记载当次 32 条 host 命令通过 42 项；该审计也明确区分未执行的 6 项 overlap、空 host main 与未运行的 signer/QEMU。C4 出口报告保留五类 root 故障及独立 Read/Flush reply-loss guest runs 中 issued Audit 与 drained/retained 的逐代闭包，以及原 C4 的 signed input/QEMU 证据。本次文档同步没有重跑上述验收。
- **C5 未完成边界**：D136/D139 已固定 durable Audit/self-accounting 语义，但持久 checkpoint 和运行交付仍待实施；C5 首次登录、shell、普通 Native 装配及 `/app`/`/deps` 运行闭包未完成。C4 出口报告和 umbrella 当前 tasks 对此有明确限制。

## 引用来源

- [Native ABI v9.1](../../../docs/interfaces/kernel-abi/native-abi-v9.1.md#auditstream-v1d131)
- [Native ABI v10.0](../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)
- [formal dispatcher](../../../crates/sos-kernel/src/formal_runtime.rs)：Drain wrapper 与 Wait preflight/commit 调用点。
- [formal audit implementation](../../../crates/sos-kernel/src/production_runtime.rs)：`dispatch_formal_audit_drain`、`preflight_formal_audit_wait`、`commit_formal_audit_wait`。
- [umbrella tasks](../poc-to-target-cutover/tasks.md)：2.7c codec 历史、2.7/2.8 完成记录及 C5 当前状态。
- [2026-10-03 Audit collection 审计](../poc-to-target-cutover/reviews/20261003-audit-collection.md)：当次 host 命令选择、限制与源码审计。
- [C4 出口复核](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)：C4 原始 guest 故障闭包与 C5 后续边界。

## 本次验证

本次为文档同步，只静态复核以上 ABI、实现和历史验收引用。没有运行 host 测试、signer、QEMU 或 guest copyout。修改只涉及 record 的开头状态说明和交付验收末段；唯一字段布局与其规范条款保持原文。

验证命令结果：

- `openspec validate audit-record-current-evidence-reconciliation --strict`：通过。
- `openspec validate poc-to-target-cutover --strict`：通过。
- 本 change 修改文件及其引用的相对 Markdown 链接检查：通过。
- `git diff --check`（仅限本 change 获准文件）：通过。
