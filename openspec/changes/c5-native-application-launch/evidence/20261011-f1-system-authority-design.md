# F1 SYSTEM authority 内部机制设计交接

## 完成范围

本项完成task 1.4的设计及对抗复核，下一内部实施片为2.1u。原
[F1设计](../design.md#f1-machine-system-authority-接点草案)明确machine独立批准的
workspace SYSTEM issuer只在原LA表收窄到exact System；原Start事务、11槽预算、原
permit/D90结算和唯一assembler名字owner继续复用。

审查确认三个必须补实的边界，修订稿已纳入：

- AssemblyRevision与related PackageInstance关联分开；跨record的声明对应、完整
  related输入和sharing拓扑未变时，经原current授权/对象/lease门复用instance；新
  LoadPlan仍绑定新source。静态correspondence不是运行时授权。
- 父draft是aggregate outstanding quota，直到target D90才退款；child LA槽回收后
  原permit仍保存exact父generation的debit。Commit/Abort只退staged。
- 当前generic LA Close只删观察，published D90尚拒绝LA；新增producer的typed
  terminal必须与真实wire/初始表交付联合实施。closing后准入拒绝，迟到清理不重要求
  owner Live或grant/deadline有效，epochMAX也保留原结算状态。

独立review chat「Review 实现并按 OpenSpec 立项」完整读取17754-byte修订稿，
SHA-256为`935262d689d00961506554e95816bda50baad50a1bd05b743697f78bafe4a656`，
并批准原内部状态机先实施的拆分。其v211初稿审查receipt
保存在`target/evidence/root-f1-system-authority-design-review-v211/receipt.json`；该
receipt针对10249-byte初稿，不代签最终修订字节。最后修订的状态说明和实施片边界
没有宣称生产交付。

精确修订验收为同目录`design-followup.json`，2973 bytes，完整SHA-256为
`0a3190da3da290fb4b01972bea550cf5b582b92ac9d0eef683f8a57ee14c92e8`；结果为
`CURRENT_DESIGN_ACCEPTED_FOR_BOUNDED_INTERNAL_MECHANISM`。两个原JSON metadata
原样保留于外部`/Users/lordcasser/workspace/scriptos-evidence/c5-native-system-authority-20261011-v1/design-review`，
完整读取后逐字比较，不保存设计/Rust/工具或Raw payload正文副本。

## 验收与开放边界

OpenSpec strict及限定diff检查通过。本片没有修改Rust、当前ABI14、profile、签名
工件或实际初始capability表，没有执行Cargo/Native producer/Guest。

2.1u内部机制必须验证真实原状态转换的A/B串接、父子stage/commit/abort/D90、失败
零修改、旧generation及owner先finalize的迟到结算，并核实际RV64产物与原预算。
ABI15/operation 2、machine source/整代reservation/materializer delivery/actual
formal dispatcher/Runtime及签名工件保持后续联合门。runtime名字关联、跨record生产
reconciliation、普通MM Prepared、首次ordinary VU/pager/Exit/Completion及完整F1/F2/
BP1/BP2/M1均保持开放。
