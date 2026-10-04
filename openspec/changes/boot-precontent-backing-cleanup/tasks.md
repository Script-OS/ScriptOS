## 1. 既有 Boot cleanup 边的闭合

- [x] 1.1 冻结 materializer journal、resident 与 adapter/HS 的 exact 相位对应及 callback 边界；核 source borrow、零 PTE V 和唯一 owner，区分外部成功、本地拒绝及 Uncertain。
- [x] 1.2 在原 adapter cleanup 入口按 exact record 选择 AbortAcquire/Scrub，保留原请求 correlation、同 id retry、terminal replay 与 sticky quarantine；不新增 receipt/owner/wire 或 WrongState 重试旁路。
- [x] 1.3 经正式 trait 入口验证尚未初始化、Initialize 拒绝和 transport BackingLive；materializer 的首个 Initialize 失败、既有后续 backing 冲突与 runtime retry 回归验证逆序 cleanup counts 和源 transaction 保留。host fixture/adapter 分层见证据。
- [x] 1.4 核 content-live/发布后 Scrub 顺序、partial/uncertain/terminal/stale 回归，保存实际 host 结果及自有 Cargo 清理；完成严格 OpenSpec/限定 diff。guest 证据按原 harness 另验，C5 apply 不由本项打开。
