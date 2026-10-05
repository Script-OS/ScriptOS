# B1 两侧 kernel pair 批准值层（2026-10-05）

## 改动

`M1WorkspaceBootPolicyProfile` 在已有完整 ELF revision 之外，分别保存本地 `KernelBootstrapPlan` 与 `KernelImageBytes` 的 `BootObject` 摘要。`M1BootTopologyPolicyProfile::policy_digest()` 按 SYSTEM、normal 顺序将每侧 revision、固定 plan 索引/摘要、固定 image 索引/摘要、root-set 摘要和角色写入 preimage；域升级为 `ScriptOS M1BootTopologyPolicy v3\0`。三个 kernel 摘要任一为零均拒绝。source/slot/control 的 v2 字节布局未改变；早期 v2 topology 摘要的证据仅保留历史含义。

这使后续完整 machine manifest 能批准 HiveBase 实际可见的 load-ready pair，避免只比较 plan 内自报的原始 ELF revision。固定本地对象索引由 root 数量和 canonical `4 × root_count` 布局派生并参与摘要：SYSTEM plan/image 为 36/37，normal 为 16/17；本次值层未读取真实 bundle，不将实际对象索引核对或 pair 真实性冒充为已完成。Candidate/LastGood 只改 source generation sequence 时可复用同一批准 pair；换 ELF 或 pair 必须另造 machine generation。

## 验证

- `CARGO_TARGET_DIR=/tmp/scriptos-m1-kernel-pair-target cargo test -p shared --features boot-handoff m1_boot_topology_validates_stages_and_kernel_revisions --offline`：RC 0，聚焦 1/1。测试涵盖任一零摘要拒绝及 SYSTEM/normal 四个 plan/image 摘要逐一变化引起 topology digest 改变。
- `CARGO_TARGET_DIR=/tmp/scriptos-m1-kernel-pair-target cargo test -p shared --features boot-handoff --lib --offline --quiet`：固定索引与 v3 摘要向量 `b438828b79a34ab8e87a772a86d3eef6d23c45fd2a65ec2dc5944421b18295a4` 加入后复跑，RC 0，265/265。
- `git diff --check`：RC 0。`rustfmt --edition 2021 --check crates/shared/src/boot_policy.rs` 仍因原文件 `ENTROPY_DEVICE_HANDLES` 的既有格式差异返回 1；本次修改行无格式差异。未修改相邻旧 fixture 以免扩大范围。
- 专属 `/tmp/scriptos-m1-kernel-pair-target`（清理前约 246 MiB）已删除。

## 未完成的生产门

本项仅是无权威批准值。B1 2.2/2.3 仍须沿[无环构建合同](../../../../docs/interfaces/storage-formats/m1-boot-source-v2.0.md#11-无环构建与局部批准输入)，由真实双 VM artifact producer 导出 exact ELF revision 与 pair 摘要，并由后置 machine manifest、签名 raw 和 HiveBase/两 SoS 私有 handoff 在物化前逐项核对实际字节、对象索引、VM 身份及 source lease。没有运行时批准、Ready 或 guest 验收。
