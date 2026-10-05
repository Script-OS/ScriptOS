# B1 九个 raw caller 的机器画像值层：局部收据

2026-10-05。此切片只在 `shared::boot_policy` 固定 D139 的九个逻辑 caller，并将每项
caller/domain/允许的 operation mask 纳入 M1 topology policy 摘要。它不分配生产
domain 号，不签名新 manifest，不铸造普通服务主体或 raw handle。

## 合同

- canonical 摘要顺序为 SYSTEM Package、Identity、Credential、assembler、Audit，
  normal assembler、Audit、VFS、Environment；这是值层编码顺序，不是运行时 role 索引。
- `M1RawStorePolicyProfile::new` 要求恰有九项、caller 逐项匹配、合法非零 caller
  domain 全局互异、operation mask 非零且仅含现有 raw-store 十个 operation 位。
  domain 号与业务 operation 子集仍须由具体机器画像选择。
- `M1BootTopologyPolicyProfile` 显式持有该值；摘要域硬切为
  `ScriptOS M1BootTopologyPolicy v2\0`，在两 VM 原画像字段后，编码九项数量
  `u32-le` 和每项 `caller:u8 || domain:u64-le || mask:u16-le`。更改任意一项 domain
  或 mask 都改变摘要。完整线级描述见[M1 source 规格](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md)。
- 现有 `authorize_raw_store_boot_request` 仍只接受 C4 BootRoot/BootServiceSet 的真实
  Receive 身份。本值不能用作 M1 普通 SYSTEM 服务 selector；F1 须先闭合 sealed
  subject、scoped issuer/grant、pager、Receive/Audit 身份投影，再由 B1/A2/B3 的
  生产 consumer 绑定该值。不能以同值字段冒充当前调用权威。

## 验证

主代理在独立 `/tmp/scriptos-b1-raw-domain-parent` 下运行：

```text
CARGO_TARGET_DIR=/tmp/scriptos-b1-raw-domain-parent cargo test -p shared --lib boot_policy --offline
  12 passed, 0 failed
CARGO_TARGET_DIR=/tmp/scriptos-b1-raw-domain-parent cargo test -p shared --lib boot_policy --features boot-handoff --offline
  13 passed, 0 failed
```

负例覆盖重复 domain、caller 错序/重复、零及未知 operation mask；摘要测试逐项修改
九个 domain 与 mask。首次默认构建有既存 dead-code warnings，`boot-handoff` 构建亦仅
报既存 `bootstrap_preparation` warnings。随后清理独立 target：1014 文件、189.4 MiB，
未触碰共享 target。

最终源码 SHA-256：`boot_policy.rs` 为
`cda5a155aa5e29bc540a99e9948c73a0a989cfa9201a0ed017346e73c71180ac`，
`raw_store_service.rs` 为
`d7836623bc25406d8c9b10c1bd4d6f5f5bc89a8a3f1497d1865307cba1bf3cfc`。
`openspec validate c5-normal-workspace-runtime --strict` 与限定 diff check 通过。
`rustfmt --check` 在 `boot_policy.rs` 的两处既存测试排版上仍报差异，本切片未扩大纯排版修改。

B1 2.2/2.3 仍开放：新 machine-policy preimage、签名 slot/control v2、真实 normal
工件、HiveBase 两个本地 source loan、kernel Foundation/seed 消费、九个 domain 的生产
主体/授权及资源和 guest 验收均未完成。
