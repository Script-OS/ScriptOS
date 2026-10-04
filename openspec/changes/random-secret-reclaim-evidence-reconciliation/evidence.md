# 实施证据（2026-10-04）

本项只同步 RandomInterface v1.1 §9 的无日期当前证据段。规范中的 SystemSecret 分类、隔离、exact scrub receipt、失败 quarantine 与不可复用要求保持原文。

## 证据对照

- `crates/sos-kernel/src/lifecycle.rs:9035` 按 `DetachedAwaitingScrub` 状态及原 Process/Exit/AddressSpace 生成下一项 detached resident scrub request；`:9098` 校验并消费 receipt，失败前不推进回收。完整 detached closure 与计数关系在同一 lifecycle owner 中预检。
- `crates/sos-kernel/src/production_runtime.rs:5502` 处理 `DetachedAwaitingScrub`，`:5536` 调用 `boot.scrub_resident_backing(request)` 并将完成 receipt 交回 `commit_resident_scrub`。该路径是 generic generation owner，不是 Entropy 私有入口。
- [Entropy/RNG E19](../poc-to-target-cutover/reviews/20261003-entropy-rng.md) 对上述源码作逐项引用；其本轮执行没有 guest、真实 source/IRQ 或物理 scrub。该审计的其他测试不能扩大 E19 的证据边界。
- [D90 completion 审计](../poc-to-target-cutover/reviews/20261003-d90-completion.md) 的 D05/D06 是调用原 D130/终态回收并消费六个 host fixture scrub receipts 的观察；它明确没有执行物理 HiveBase 清零或 remote hart fence。
- [原 C4 出口记录](../c4-runtime-acceptance-evidence/post-repair-acceptance.md)记录十一根真实消费者/故障闭包与原有验收层级。引用它不意味着本项重跑 C4，也不将其外推到 ordinary user、所有 pager replacement、SMP 或真实硬件持久性。

## 验证

- `openspec validate random-secret-reclaim-evidence-reconciliation --strict`：通过。
- 文档链接以相对路径解析；源码行号对照当前工作树核对。
- 本项没有 Rust、wire、预算、phase 或长期 task 状态变更；没有运行 Cargo 测试或签名/QEMU。
