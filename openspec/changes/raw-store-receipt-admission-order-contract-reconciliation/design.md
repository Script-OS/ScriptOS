## Context

`RawStoreAdmittedGeneration` 持有完整 physical ledger 和 authenticated tree closure，没有缓存全部业务 Receipt entries。非空 Receipt root 由 shared verifier 的 `next_request/consume/finish` 下降；provider 用原 deadline 完成 terminal block Read 并返回 exact Buffer custody，才消费 page。

## Goals / Non-Goals

明确准入读取与准入后的业务效果顺序，不建立 RAM receipt database，不增加 pre-admission business lookup，不重写运行期 I/O executor。

## Decisions

1. current Receipt root/页面读取是 admission 的组成部分。只能使用原 mounted owner、exact root/kind/digest、provider-owned read window 和原 absolute deadline。
2. 准入前禁止的 Buffer 是 caller payload 消费；禁止的 block 效果是 mutation Write/Flush，不是准入必需的 authenticated metadata Read。
3. Fresh 后才保留相应路径并读 business trees/构造计划；Replay 验证原 typed terminal 后回复，Stale 不写盘。完整性损坏仍 fail-stop，不降成普通 caller failure。
4. 采用 §5.2 已有严格流程，不把读允许范围扩为任意盘位置或 caller-controlled tree。

## Risks / Trade-offs

若只把“block I/O”替换为“write”而不保留 business tree/caller payload 的前置限制，会扩大准入前效果。修正文句须同时说明允许的 metadata Read 和仍禁止的业务消费。
