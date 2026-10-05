# B1 M1 signed slot host 预备器：局部收据

2026-10-05。本切片在 `crates/packaging/src/m1_boot_source.rs` 增加 host-only
`prepare_m1_signed_slot`。调用方提供完整 canonical M1 source、M1 policy、物理槽序号与
generation、Ed25519 私钥、key ID 以及受信 roster。函数先用 shared source parser 核
generation、topology、两个 workspace ID、两份局部 BootBundle 的 canonical 字节与摘要、
source 容量；再生成 4096-byte `SOSSLOT2` header，签 `[0,128)`，用调用方 roster
回验签名，并回验 header 与 source。输出 exact header 和指向整个 source 的
`M1SourceIdentity`，供后续 `SOSBCTL2` 状态使用。

负例覆盖未知 key ID、受信 key ID 配错私钥、错误 topology、source 超物理槽上限和
局部 source 篡改。错误在预备阶段返回，不产生可供写盘的部分结果。

该函数不选择真实机器策略、签名 key 或物理设备，不写盘、不提交 boot control，
也不使现有 C4 单 bundle 生产路径切换到 M1。B1 2.2/2.3 仍开放：需要真实 normal
kernel 与 9/4 root artifact、machine manifest 授权、A/B durable producer、HiveBase
source lease、双 kernel 消费和运行验收。

## 验证

`CARGO_TARGET_DIR=/tmp/scriptos-m1-host-sign-parent` 下 `cargo test -p packaging
--lib m1_boot_source --offline --quiet` 为 4/4；完整 packaging lib 为 133 passed、
7 ignored、0 failed。`rustfmt --check`、`git diff --check` 和 `openspec validate
c5-normal-workspace-runtime --strict` 通过。已有 `package_recovery::records` dead-code
warning 与此切片无关。源码 SHA-256：`1888b044e56b6f41c282ab03f720dea51615108713794227dea150cfd0379adf`。
专属 Cargo target 285 MiB 已清理，未动共享 `target/`。
