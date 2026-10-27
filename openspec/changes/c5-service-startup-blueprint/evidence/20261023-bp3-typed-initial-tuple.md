# BP3 ordinary typed initial tuple（2026-10-23）

实现把原 ProcessSelf/Namespace 核心计划硬切为 `CoreInitialPlan revision 2`：13 words（7 core + 至多6个 typed extra slot）。额外项只记录 slot、kind、rights，所有项共用 end/epoch、budget ceiling 1 与 depth 0。此阶段的实际能力放在原 PM Start 的 Move attachments 中，未写入 Namespace 内容或配置；后续 Clock 已改为[原内核 authority 生成](20261023-bp3-ordinary-clock.md)。Factory descriptor 15 words/152 bytes；PM Start descriptor 216..456 bytes，仍在 Native 16-word/8-attachment 和 Control Buffer 480-byte 上限内。

同一个 Invocation reservation 承接 StartPermit、Namespace 与 extras。PM Receive 后保存该 tuple，在原 Prepared target 一次 stage Namespace+extras，ProcessSelf 由原 intrinsic 单独 stage；StartCommit 校验完整 typed slots/grants。已 Receive 后失败先由原 permit abort 恢复 PM Move source，再逐项 Close；未知 Close 保留原 exact call，全部 Close 已知之前不 Reply。未 Receive 的 request terminal 仍走原 lifecycle abort + request reservation release，同一 token 覆盖 extras。

普通 Start 的 Stage、Commit 与 terminal release 采用原 IpcObjectRouter，Byte release 使用同一 WaitCore。ProcessSelf 的可选 CreateByteChannel=8 由 factory plan 明确批准，机械 staged-grant recheck 接受 Snapshot|CreateByteChannel；默认普通 ProcessSelf 仍为 Snapshot=1。

## 有限验证

- `cargo test -p shared --lib namespace::tests --quiet`：15 passed。
- `cargo test -p shared --lib process_service::tests --quiet`：14 passed。
- `cargo test -p scriptos-system-services --bin scriptos-pm --features 'm1-boot c4-memory-import' --quiet`：原29 tests passed。
- 新 `failed_initial_tuple_keeps_unknown_extra_close_before_reply`：1 passed，Namespace 已 Close 后，ByteSource extra 的未知 Close 保持原调用，已知成功后才进入 Reply。
- `cargo test -p sos-kernel --features formal-m1 --lib ordinary_start_permit_request_custody --quiet`：2 passed。
- `genuine_ordinary_permit_typed_receive_joins_original_start_commit_and_live_d130`：1 passed。该用例使用真实 retained creator/StartPrepare、原 Assembler/provider tables 和真实 Endpoint 引用，在同一次 Start/Receive 中 Move 第三项 Endpoint，stage ProcessSelf9 + Namespace + Endpoint 到不同 slots，再经 publication-owned StartCommit、原 live execution 和 D130 完成闭环。
- `git diff --check` 通过。

最后一个用例使用 host fixture 的实际 MM actor 作为 provider，验证内核 transfer/lifecycle 机制；它不认证生产 PM machine role，也不是 UART/Terminal guest 证据。

## 当前生产范围

默认机器仍批准原二项 PM Start 附件，使用新13-word核心计划。机器对 UART/Terminal 等具体额外 tuple 的批准形状、普通 child-bound Clock 的原 authority producer、MM 窄 Endpoint 来源和 Device activation producer 继续由对应主链接线。本片没有通过放宽 BootRoot Clock retain/caller binding 来伪造普通 Clock，也没有把这些缺口签收为 BP3、C2、M1 完成。
