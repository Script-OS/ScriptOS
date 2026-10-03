## Context

`prepare_close_current` 对全部页预留 unmap/retire，失败逆序归还 exact prefix。`commit_close` 清全部 PTE、完成 closure、整窗 open bit 关闭，再把全部 resident transport 标记 Detached。之后外部 scrub 可得到显式 Uncertain；已回收前缀与未回收尾部同属原 Closing journal，不能重建可读窗口。

## Decisions

1. 拟保留整窗 PTE close 的 effect-free barrier和不可失败提交。禁止改为每页 prepare 后立即清 PTE，否则后页失败会留下未进入 canonical Closing 的半窗。
2. Closing 中拟明确每页 exact `(resident generation, backing operation, attachment, closed-page fact, scrub receipt)` 联合预检/消费；成功页可推进 generation，失败页保留原 token，已 Recycled 页不再次上 wire。单页回收不授予 MM Ready 或新一代 authority。
3. 全部页 Recycled 才 Closed，Closed 后复核 ledger/Wait admission，然后在同一 mutation gate 完成 registry ownership、清 boot shadow、handoff consumed、control Active 和 Ready。scrub/Closed 进度不允许回滚为 Armed；成功回复丢失只观察已提交 handoff/control/ledger，不能重入 Retired materializer。
4. 在文档同步时把语义别名 `WindowClosedAwaitingScrub` 明确映射到既有 Closing，避免制造第二状态。禁止为“整窗统一”措辞添加最大 receipt staging、复制 authority 或缩小 codec 能力；若实际选择改动提交语义，应另作实现设计，不在此文档项顺带修改。

## Validation

已有两页 window host fixture真实准备/abort/unmap/回收，closure counter 是 host 机制证据；MM 长 fixture覆盖 import Retry、scrub Retry、NotReady 与最终一次移交。它没有在首个成功回收页后注入后页 Uncertain，也没有实测硬件 fence。后续对账应以这一限制说明 proof 范围，必要时在原 fixture补定向失败观察，不把声明或反向阅读当执行证据。严格 OpenSpec/限定 diff后再按原门处理；不触碰 C5 durable Audit。
