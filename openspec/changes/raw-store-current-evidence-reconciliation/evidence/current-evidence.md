# RawStore 当前状态证据

本文将旧阶段、当前正式接线、受限 C4 guest 出口与本轮 host 审计分开记录；不把局部核心 fact 当作 mount Ready authority，也不扩大 STORE-1 验收范围。

- 架构 §7 的 2026-08-28 mount admission 段是当时早期切片记录。当前正式入口在 `initialize_raw_store` 中依次执行 `verify_mount`、`commit_boot_session` 并构造唯一 owner；mount closure 覆盖 selected transaction、current/base trees、allocation/object/ref/receipt关系及write-set。Ready只由owner的 `publish_ready_and_serve` 在初始化与启动session durable commit之后发布。[正式入口](../../../../crates/system-services/src/bin/raw-store.rs)
- 原 C4 出口在最终 signed profile 上完成官方 gate、新盘、同盘重启、Package/assembler两个真实consumer及其指定根退出与Block Read/Flush终态故障验收。证据范围和未完成门见[出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)；本轮101项host tests未被当作C4 guest重跑或新执行证据。[本轮审计 R12/R24/R27](../../poc-to-target-cutover/reviews/20261003-persistent-raw-store.md)
- C4只开放Package、Identity、Credential、bootstrap assembler四个domain；它不证明普通用户调用、Grow、受权Close、持续cleaning/物理回收或真实硬件掉电持久性。STORE-1仍为ACTIVE，C5 apply未开。[STORE-1状态与2026-08-30 hard cut](../../poc-to-target-cutover/plan.md)
- 事务 parser 的八类 session transition 是session状态范围；operation kind的编码范围是1–9，其中ObjectRelease为9。两者分开表述，不声称1–9都是session transition或均已由production authoring闭合。[RawStore v1.1格式 §6.2](../../../../docs/interfaces/storage-formats/raw-store-v1.1.md)
