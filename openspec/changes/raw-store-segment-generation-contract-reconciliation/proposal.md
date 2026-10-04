# RawStore segment generation 递增时机合同同步

## Why

`persistent-raw-store.md` §8 末段要求 cleaning 提交后旧 segment 变 Free 并递增 generation；线级格式 `raw-store-v1.1.md` §8 则明确 `Free(g) -> Active(g+1) -> Sealed(g+1) -> Cleaning(g+1) -> Free(g+1)`，且只有 Free→Active 写新 generation header。两处对同一个计数的递增边界冲突，可能使后续 cleaner 提前递增或再激活时重复递增。

当前共享 authoring 在 `raw_store_proposed_segment_fact` 中仅当原 Free segment 被本次新页激活时 checked 递增，非激活保持原 generation/header。这不是 cleaning/reclaim 的执行证明。

## What Changes

按线级格式的既有 immutable generation header 与 write-once 合同，限定同步架构 §8 末段的递增时机：Cleaning→Free 保持同 generation；之后 Free→Active 才生成下一代 header，并在受控持久提交后允许复用 offset。保留完整引用迁移、双 Flush/anchor 与防 ABA 条件。

本项只同步已有格式合同在架构正文中的副本，不实施或授权 GC；不替代并行本地 `c5-raw-store-space-reclamation` 设计提案，该 PROPOSED/M1 后置输入不作为本项实现权威。

## Capabilities

`skip_specs: true`；修正已有合同副本冲突，沿用格式 §8，不增加状态或改变磁盘 wire。

## Impact

拟修改仅限架构 §8 末段的一处 generation 时机措辞。格式、Rust、allocation/header 格式、当前 root 行为及 C5 设计/apply 状态均不变。证据见 [RawStore 审计](../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md) R25 及[本项证据记录](evidence/20261005-segment-generation.md)。
