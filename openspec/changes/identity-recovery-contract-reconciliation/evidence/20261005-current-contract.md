# Identity recovery 当前合同与证据（2026-10-05）

本项只同步[只读恢复协议](../../../../docs/interfaces/service-protocols/identity-recovery-v1.0.md)与[身份架构](../../../../docs/architecture/system-services/identity-and-credentials.md)中过期的当前状态。原 wire revision、授权、预算和 C5 apply 均未改变。

## 唯一定量输入

- [`system_boot.rs`](../../../../crates/shared/src/system_boot.rs)固定 `IDENTITY_READY_CONTRACT_DOMAIN` 为 `ScriptOS Identity Recovery ReadyContract v2\0`，Receive/raw/call 分别为 `100_000_000_000` / `100_000_000_000` / `250_000_000_000` ticks，CPU reservation仍为 `500_000` ticks。前两窗口沿 §422/§438 仿真缩放；不能连带改写其它预算。
- 同一 shared `identity_invocation_rule` 对 Borrow RW attachment 固定 `operation_budget_ceiling=1`，与一次 `DescribeLocalWindow` 消费相符。MM 的 Ordinary `WriteTransferred` bulk operation budget 也为 1，是另一笔授权，不由协议正文新造。
- [正式 runtime](../../../../crates/system-services/src/identity_runtime.rs)在本地数组完成编码，Success 时调用 `DescribeLocalWindow` 核当前 window，随后无其它 trap 地有界复制到 provider mapping 再 ReplyCommit。拒绝/错误分支不把 mapped output 当历史存储。

## 运行与未完成范围

- [Identity 审计](../../poc-to-target-cutover/reviews/20261003-identity-recovery.md) I10–I23 核对完整创建历史、来源、原 raw/Endpoint/MM、正式 Entry/Ready 和两个消费者的只读路径；该次 76 项不同的既有 host tests 通过，formal ELF 一项 ignored，不算通过。Host corpus 的非空历史不证明真实用户创建或设备持久性。
- [原 C4 出口](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)是独立签名/QEMU 证据，只证明无用户空库控制面、新盘/同盘重启与故障回收。它不完成 trusted enrollment、Credential KDF、当前账户/membership 修改、认证、admission、shell或普通应用。
- 当前协议查询只能从本代正式 Receive/初始Endpoint得到可认证来源；copy 出来的历史 bytes 或静态角色表不能单独授权调用。本轮未新增 host、cross、ELF 或 QEMU 测试，也未修改 Rust、record、wire、机器预算或原 phase/task 状态。
