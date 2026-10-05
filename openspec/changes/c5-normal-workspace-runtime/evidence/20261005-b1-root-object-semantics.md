# B1 local bundle 根对象语义对账（2026-10-05）

## 本次闭环

以 `b649abb5` 为输入，`encode_approved_m1_boot_source` 在原有两份 bundle 的 exact kind/bytes/digest 与 topology 对账后，对每个 root 使用原 shared decoder 解析 `RootImagePlan`、`ExecutionContext` 和 `InitialHandlePlan`。它验证 plan 的 image object 与 StartupData，比较已批准的 ABI、PackageRevision、EntryContract、root/workspace/identity/charge 与 grant revision/count，并按 SoS 现有 `allows_handle_plan` 的分类规则比较每项 handle source 与机器 publication 类型。任何失败均在编码 source 前返回 `ApprovalMismatch`。

测试中原 1-byte 根占位被可解析的 root plan/context/handle/image 字节取代；这些仍是 host 合成对象，不是从生产 root ELF、provenance 或独立 machine manifest 派生的工件。负例包括：即使修改批准画像以配合对象摘要，畸形 plan 仍被拒绝；对象摘要不变但 PackageRevision、EntryContract、identity/grant revision 不一致也被拒绝；合法 Device intent 与 `None` publication 不匹配时拒绝。

## 验证和剩余边界

- `CARGO_TARGET_DIR=/tmp/scriptos-b1-root-semantics-target cargo test -p packaging --lib --offline --quiet`：141 通过、7 忽略；其中 `m1_boot_source` 11 项通过。
- `rustfmt --edition 2021 --check crates/packaging/src/m1_boot_source.rs`、`git diff --check`、`openspec validate c5-normal-workspace-runtime --strict`：通过。
- 本次没有 cross/ELF、签名 raw、guest/QEMU 或启动消费者结果；专属 Cargo target 在验证后清理。

此处仅收紧 host bundle 对账。真实 SYSTEM/normal root producer、每侧 grant/Ready 与 provenance、完整 machine manifest、九个 raw caller 的生产授权、HiveBase/SoS 私有 handoff 和物理 source lease 仍属于未完成的 B1 2.2/2.3。当前合成对象不能证明运行授权或资源预算。
