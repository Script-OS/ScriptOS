# B1 双 VM source 格式与无权威 parser：局部收据

2026-10-05。本切片新增 [M1 boot source v2.0](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md)
规格和 `shared::m1_boot_source` 纯解析器，**不签发 slot、source lease、VM 或启动权威**。
`boot-handoff` feature 下 parser 接受由调用方提供的机器批准 topology/两个 workspace ID、
generation sequence、protected slot 容量和预期 source digest；核 canonical envelope、
两份 BootBundle v1、两级 digest、两份序号与物理范围后返回只读本地视图。

后续 host `packaging::m1_boot_source::encode_m1_boot_source` 接受两份**已编码**本地
BootBundle bytes，按同一布局写零填充与摘要，并立即用 shared parser 回读。它只实现
可复用的编码机制，不选择 machine policy、构建 normal ELF、核 M1 9/4 roster 或签 slot。

新 slot/control v2 的 shared codec 已由[后续局部收据](20261005-b1-slot-control-codec.md)覆盖；machine-policy preimage 的生产签名、九个 raw caller domain 的生产授权、真实 normal
kernel/roots、packaging 签名 producer、HiveBase 来源及本地 Frozen terminal、两个 kernel
的 Foundation/seed 消费、资源预检和 guest 验收均未实现；B1 2.2/2.3 仍开放。现有 C4
slot/control、单 source lease 与原 kernel/PM 健康语义仍在生产代码中，不接受本新格式。

## 验证

- 代理以独立 Cargo target 运行 `cargo test -p shared --features boot-handoff --lib`：
  256 passed、0 failed；专属 target 已清理。随后新增 normal inner magic/sequence
  两项负例并用独立 target 跑 `m1_boot_source::tests`：1 个综合测试通过、255 个过滤；
  该 target 已清理。
- 主代理在最终源码上运行
  `CARGO_TARGET_DIR=target/m1-source-parent-review cargo test -p shared --features boot-handoff --lib m1_boot_source::tests --offline`：
  RC 0、1 passed；日志 `/tmp/scriptos-m1-source-parent-review.log` SHA-256
  `fa33d5fe98fe51f49764cb5f694ef539aa7b9020c263cc2d77cdbcdf5c5ee01d`。
  `cargo clean --target-dir target/m1-source-parent-review` 清理 573 文件、105.5 MiB，
  未触碰共享的 `target/`。仅有原 `bootstrap_preparation` dead-code warnings。
- 该 source-codec 切片提交时 parser SHA-256 `577d5262be524e34af3966e9dbb380a54bd8a363774726666e979761b43d4593`；后续 slot/control 切片将最大 source 长度公式收敛为共用常量，当前源码 SHA 见上述新收据。
  修订后的格式规格 SHA-256 `a7234df48f3c4c238d77bb6e87a58d5d00a67f23fadebab0278c8aa07982b633`。
  `openspec validate c5-normal-workspace-runtime --strict`、限定 diff check 及受影响
  Markdown 的本地链接检查均通过。
- host encoder 的两个定向测试以独立 target 执行
  `cargo test -p packaging --lib m1_boot_source`，2 passed、0 failed；该 target 已清理。
  `rustfmt --check --edition 2021 crates/packaging/src/m1_boot_source.rs` 与 diff check 通过。
  encoder SHA-256 `3c0916d0a1cb53f488f1732e69eeea5ab6bcd03a2a7d05c362ba7972fb0bb894`。

一轮独立设计审查指出原 C4 `CommitMaterialized` 会物理关闭整份 source；若让 SYSTEM
本地 Frozen 等待 normal 延后启动后的父 source 释放，将形成前置环。规格与 D123/
启动事务已明确 M1 **成功 resident** 的 local loan/aperture closure + 本地 Frozen 联合
terminal；失败 rollback 走分型 Failed，未借用 normal 仅作父 source unused abort。父
immutable backing 由 HiveBase 等两 VM 合法终态后再释放。此合同尚待 B1 2.3
production private handoff 与故障语料验证。
