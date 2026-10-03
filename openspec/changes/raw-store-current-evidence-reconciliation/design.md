## Context

旧 DiskBackend 于2026-08-23撤回是真实历史，不能删去；当前正式 typed owner 已由另一条受限根链实现。早期 mount admission fact 依然不能独自签发 Ready，和“整个正式 root 仍停在步骤4之前”是两件不同的事实。

`initialize_raw_store` 先 `verify_mount`、`commit_boot_session`、构造唯一 owner；`publish_ready_and_serve` 才发布 Ready。非 formatter mount 经 `observe_selected_transaction`、完整关系与 write-set 验证后消费 ledger。runtime durable executor 两次 Flush 成功后才 promotion。

## Goals / Non-Goals

把当前状态说明接回已有证据 owner，保留各层实际限制；不实施根服务、不另造验收状态 authority，不把 opcode parser 中的 Grow/Close/Clean/Reclaim 当成生产操作。

## Decisions

1. 当前证据段引用原 C3/C4 出口及实际 owner 链，避免复制新的“全 OS 已完成”结论。
2. 两处“八类session transition”改为与 operation 1–9 及其 session 验证相符的表述。operation 范围和 root 可执行路径分开，不宣称九种操作均有 production authoring。
3. dated Progress/Profile hard cut 原样保留；authority-free 核心的局部 fact、未完成整体闭包以前不得 Ready 等条件仍成立。
4. 本轮101个 host tests只记为格式、helper、synthetic authorization 和 host image/seed 证据。没有新 QEMU、签名或 ordinary user 执行。

## Risks / Trade-offs

把旧缺失已接线扩写成 STORE-1 VERIFIED，会遮住持续空间回收、受权 Close、扩容及普通用户门。本项限定四处状态/范围措辞，不处理其它架构债务。
