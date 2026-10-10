# B1 approved source 的完整 root provenance 门

## 范围与提交点

本片属于原 B1 2.2。`encode_approved_m1_boot_source` 原先已核对两份 local bundle、实际 kernel ELF 与同一完整 Manifest，但没有消费 root 的 detached build attestations；旧 C3/C4 整组装配已消费该信任门。本片在既有 M1 encoder 内补齐，不新增 root/source owner。

host API 硬切为必需 SYSTEM/normal 两套证明，分别按同一 Manifest 的 canonical 九/四根排序且数量全等。先保留原实际 bundle/kernel 批准门，再将每根已核对的 PackageRevision 交给该 Manifest 的 `provenance_policy().verify`；expected revision、epoch、trusted roster 均不由证明另选。错误保留本地 VM/index 和原 `BuildProvenanceError`。

PackageRevision 与证明不绑定 workspace；相同 package 在两 VM 中可复用同一有效证明，实际 workspace/context 仍由原 bundle 门核对。证明不加入 source 字节，未改 source/slot/control v2、Manifest v6/tag2 或 topology v3 preimage。authority-free canonical encoder 与签名 header 字节预备器仍不产生运行授权。

## 固定输入与验证

测试基线 HEAD 为 `fd64aec8e0e5654efd5bb823b7ccae3b2fa2c916` 加本片源码 WIP；随后 `c864491b97adbc0d919a22b95816ca424ba7135e` 只加入 reviewer 三路径审计，编译源码未变。编译及归档读回的 `m1_boot_source.rs` SHA-256 为 `928b9b56a0ab70957e3634aaa8e51575a0e2227675ea0306803f1c188354dd0f`。

使用 stable aarch64-apple-darwin 1.98.1，匹配 RUSTC/RUSTDOC，`CARGO_INCREMENTAL=0`、jobs=2、`RUST_MIN_STACK=67108864` 和独占 `/tmp/scriptos-m1-provenance-target-20261006`。完整命令为 `cargo test --locked -p packaging --lib`，首次运行 RC=0：**154 passed / 0 failed / 10 ignored**。其中 M1 source 18 项通过；10 项实际 ELF 测试未运行，不能计作通过。原 system-services `records` unused warning 保留。

公共 approved encoder 的新端到端用例覆盖两 VM 全部 13 根，每根 6 类拒绝，共 78 个矩阵断言：另一 key 有效签署的未知 signer、受信 key 有效签署的错误 epoch/PackageRevision、签名篡改、长度错误、reserved 非零。两侧各有 empty/short/long 和 reverse 拒绝，另 8 个断言；这些是测试内断言，不计为额外测试执行数。正例包括完整两侧、相同 PackageRevision 证明跨 VM 复用，以及同一 policy 下序号 7/8 使 source digest 改变。root、kernel ELF 与 build records 为原 host 合成 fixture，Ed25519 验签真实执行；本片未构建新交付 RV64 工件。

scoped rustfmt check、两 change 的 OpenSpec strict、`git diff --check` 均 RC=0。Luna 独立只读 QA 核对实际批准→证明→编码顺序、全部 root 位置与上述 oracle，未发现实质问题。

## 持久证据与磁盘

[归档](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/c5-normal-workspace-runtime/evidence/20261006-b1-source-provenance.tar.xz) 为 627380 bytes，SHA-256 `8ae2f78abb16135207635ffe027ab08caabca8128c32df9f9c791ff67c20921c`。221 个成员，其中 220 个 payload 逐项 size/hash 读回通过；159 个实际 host depfile 仓库输入及 build metadata 的 5076011 bytes 与归档逐项一致。保留完整 argv/env/toolchain/RC、原日志、depfiles、输入 manifest 与测试结果；363 个外部编译输入只保留 hash，版本由 Cargo.lock/toolchain 记录固定。测试 binary 只保留 hash/size，未归档 Cargo target、raw 或私钥。

完成归档及源码核对后已清理本轮独占 Cargo target：543 文件、177708823 逻辑 bytes、179249152 分配 bytes；未触碰 reviewer/shared target。临时证据重复副本在固定 Git 读回后清理。

## 仍开放

这只闭合 host source 输入的完整 root 信任门。真实九/四根 artifact orchestration、唯一 provisioning 到两份 kernel 的完整构建、九 raw caller 实际 grants、boot 签名/物理发布、HiveBase 父 source lease、两侧 local handoff、分类与 seed failure、资源/guest 仍开放。未重跑 formal 或 guest；原 c096 formal PID/裸地址失败证据不变。B1 2.2/2.3/2.5 以及 F1/F2/BP3 不勾选。
