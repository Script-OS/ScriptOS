## 1. 既有 Boot cleanup 边的闭合

- [ ] 1.1 冻结 materializer journal、resident 与 adapter/HS 的 exact 相位对应及 callback 边界；核 source borrow、零 PTE V 和唯一 owner，区分外部成功、本地拒绝及 Uncertain。
- [ ] 1.2 在原 adapter cleanup 入口按 exact record 选择 AbortAcquire/Scrub，保留原请求 correlation、同 id retry、terminal replay 与 sticky quarantine；不新增 receipt/owner/wire 或 WrongState 重试旁路。
- [ ] 1.3 在原测试模块经正式 trait 入口补尚未初始化与 Initialize 拒绝回归，并在既有 materializer/runtime seam 验后续 Acquire 失败、未发布 VM binding、逆序归还和实际 cleanup counts；同时核transport backing已移入resident后的building-tail失败，不以rejected-receipt abort代签；观察现状测试不能勾成修复完成。
- [ ] 1.4 核 content-live/发布后 Scrub 顺序、partial/uncertain/terminal/stale 回归，保存实际 host 结果及自有 Cargo 清理；完成严格 OpenSpec/限定 diff，guest 证据按原 harness 另验，C5 apply 不由本项打开。
