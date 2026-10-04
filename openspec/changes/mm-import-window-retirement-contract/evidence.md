# MM import window 关闭与回收提交点对账证据

## 现行机制

- `crates/sos-kernel/src/boot_import_window.rs` 的`prepare_close`在首个effect前预检并预留整窗所有page-unmap/retirement，失败逆序归还已初始化前缀；`commit_close`一次清除所有PTE并完成exact fence，再使resident transport单调进入Detached，window进入不可重开的`Closing`。`WindowClosedAwaitingScrub`只是旧正文语义别名，不是代码状态。
- `crates/sos-kernel/src/boot_materializer.rs` 的MM Ready progress在`Closing`中逐页请求scrub；`prepare_recycle_page`联合检查原retirement、closed-page fact与`ScrubbedResidentReceipt`，`commit_recycle_page`消费该页token并推进resident generation。显式Retry/Uncertain保留原请求和已回收前缀，未完成页继续`Closing`；只有全部页`Recycled`才到`Closed`。
- `Closed`后才复核ledger/Wait admission并进入原不可失败的registry移交、materializer retirement、handoff/control和Ready尾段。本次未改这些函数或状态、未新增receipt数组、owner或wire。

## 既有验证与限制

- [MM handoff逐项审计](../poc-to-target-cutover/reviews/20261003-mm-handoff.md)保全两页window fixture、Ready Retry、scrub Retry、NotReady及丢回复后的同请求观察；closure counter属于host机制证据。未在首个回收页成功后注入后页Uncertain，也未实测硬件fence；本次文档同步不把这些空白写成已验收。
- 本次只修改D113的D115补充、`startup-and-exit.md`和`memory-service.md`的当前提交点表述；物理/codec格式由独立的`boot-memory-import-profile-contract`处理，内容前BackingLive清理由原P1处理。OpenSpec strict、本地链接和限定diff检查通过。未运行新Rust/guest测试、未改ABI、预算、phase、C5 apply或正式工件；D113及`memory-service.md`其他并行M1设计hunk未纳入本项提交。
