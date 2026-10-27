# B3 源端无附件请求与终态检查点（2026-10-23）

本片只贯通 NORMAL 初始导入 Endpoint 上的首跳、无附件调用。原签名 InitialHandleIntent 和当前 HandleTable/Endpoint grant 由 `BootGenerationLedger::preflight_local_workspace_peer_source` 重核；原 protected binding 给出当前 peer export 观察，业务角色与 operation 仍经原 C4 服务规则准入。未使用本地代理 Process，也不把远端广告当作签名 import 授权。

`IpcAuthority::submit_peer_source_invocation` 在原 Invocation/WaitCore 内先建不可见对象并预检源句柄槽，从该对象的原 context 投影完整 Request。HS 同步拒绝时原对象、计费与 Audit 预留回滚；确认接收后同一 caller HandleTable 发布 InvocationHandle，原 Audit 进入 Dispatched。源端单帧序号及原无输入字节 Request 留在 boot generation owner；不用再从远端终态重建 caller/CallId。源侧四维预算来自本地已准入调用期限：CPU ticks 为本次准入的剩余期限，其余维度为零；目的端仍独立依其原 provider policy 扣账。当前仅允许 `BorrowCopy::None`。

正式 NORMAL Start trap 在已认证 peer import 上进入上述事务，本地 Endpoint/Namespace Start 保留原入口。resumable idle 从原 protected terminal RX 取回结果，以原源 Invocation 的 Endpoint/call 和终态 one-winner 规则提交；HS 最终 ACK 后释放 transport continuation，caller 句柄仍可 WaitOne/TakeResult。peer 句柄的观察只重核本地 caller/原 Invocation/HandleTable，不构造虚假的本地 provider 或 ReplyHandle。源调用方 Close 沿原 Invocation 关闭事务。

验证：

- `RUST_MIN_STACK=8388608 cargo test -q -p sos-kernel --features formal-m1 --lib peer_source_submit_rolls_back_before_acceptance_and_publishes_one_original_handle`：1/1；错 peer 代在发送前拒绝、确定提交失败后 table/Audit 无副作用，成功帧可解码，回来的 terminal 落在同一 Invocation 并由原句柄 TakeResult。
- 同配置 `ipc_core::tests`：97/97；`formal_runtime::tests`：102/102。
- `cargo check -q -p sos-kernel --lib`：成功；formal M1 `riscv64gc-unknown-none-elf` lib check：成功。
- `git diff --check`、`openspec validate c5-normal-workspace-runtime --strict`：成功。

这些是原 owner 的机制与 Native 编译证据，没有真实双 guest RPC 轨迹。附件 Borrow Buffer 的有界 copy/本地重铸、取消传播、peer death/D90、两侧实际 Audit/预算观测和完整 M1 启动/资源对账仍开放；B3 与 M1 不关闭。

## 2026-10-25：B3 source-submit 夹具校正

旧版 `peer_source_submit_rolls_back_before_acceptance_and_publishes_one_original_handle` 使用 `start_live` 构造 User caller。该测试到 transport callback 前会对 Request metadata 返回 `InvalidDescriptor`：protected local-workspace Request 仅接受符合协议身份约束的 BootRoot 或 System caller。冻结的 gen226 checkout 同一旧夹具也在此处失败；这不是生产准入失败。

本轮只校正测试夹具：caller 现在通过真实 Assembler-issued System lifecycle start 构造，并为 `InvocationBinding` 提供有效 CallerSource metadata；layout 的 charge owner subject/package instance 同步为该 System 身份，由 fixture helper 重算 mapping digest。未改产品路径或任何 gate。测试继续验证错误 peer 在 transport 前拒绝、WouldBlock 回滚、Table/Audit 无副作用，以及成功传输只发布一个原始 source InvocationHandle。测试再对同一原 source Invocation 分别提交 Success 和 OperationDenied terminal；两种结果都沿原对象完成，无假 target Invocation。原有 table、Audit、ACK、reference count 和 TakeResult/close 断言均保留。

验证记录：`/tmp/scriptos-m1-b3-peer-fixture-final.log` 中三个 peer 定向测试全部通过（3 passed，0 failed）：`peer_caller_delivers_through_the_original_endpoint_and_reply_owner`、`peer_source_submit_rolls_back_before_acceptance_and_publishes_one_original_handle`、`peer_receive_buffer_uses_bounded_receive_without_local_bulk_loan`。该结果只校正 B3 测试夹具，不关闭 B3/M1。
