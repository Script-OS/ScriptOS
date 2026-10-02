## Why

2026-10-02 对 raw ObjectPut commit-time 容量负例的复核发现一个错误分类：当 Receipt COW 恰好耗尽 committed capacity 时，其 `next_allocation_cursor` 合法等于 capacity；Object record allocator 随后把该 cursor 无可分配页面与非法 `page_count` 一并报告为 `InvalidObjectPayload`。Native raw-store caller 只把 `InvalidAllocationCursor` 映射为 `ResourceExhausted`，其它 layout 错误按完整性损坏处理并 fail-stop。因此普通持久空间耗尽会被误判为存储损坏，可能在 Ready 后杀死 generation。

该结论是当前源码行为判断，不宣称已在签名盘或 QEMU 运行时观察到触发。正向测试 `object_put_new_commit_succeeds_with_one_record_fitting_committed_capacity` 已证明 record 恰好写满容量时 `next_allocation_cursor == committed_capacity` 是合法事实；相邻负向测试 `object_put_new_commit_rejects_exhausted_committed_capacity` 用同样有效的 zero-byte intent/payload、只将可用 committed page 耗尽，当前明确期待 `InvalidObjectPayload`。Raw-store v1.1 §1 规定 cursor 等于 committed capacity 表示无下一页，§6 的 ObjectPut placement 要求无可用目标时在 I/O 前失败；Native caller 的 provider/integrity 分流决定该失败是普通资源不足还是 fail-stop。实施范围只校正分类，不改变格式、布局、容量或事务语义。

## What Changes

- 将“容量边界上没有可分配 record 起始页”从非法 payload 分类中分离，并沿既有 `InvalidAllocationCursor` → `ResourceExhausted` 路径返回。
- 保持非法 record page count 与其他 layout/ledger 闭包错误为完整性失败；不把损坏降级成可重试资源不足。
- 通过容量边界正反对照证明 record 恰好填满可成功，而后续无法分配的 commit 返回普通容量错误。

本 change 仅立项，不改生产代码或测试。

## Capabilities

既有 raw-store v1.1 语义的实现分类修复，`skip_specs: true`。无新 capability、持久格式、容量策略或 ADR；权威仍是 raw-store v1.1 和 Native raw-store caller 的现有错误处理契约。

## Impact

预计只涉及 `crates/shared/src/raw_store.rs` 的 placement error 分类及容量边界回归，以及必要的 `crates/system-services/src/bin/raw-store.rs` 路径验证。不得修改容量常量、对象长度限制、receipt/index 分配策略、磁盘布局或失败后的事务原语义。该项作为 C4 审计修复，单独实施并记录，不并入其他容量策略。
