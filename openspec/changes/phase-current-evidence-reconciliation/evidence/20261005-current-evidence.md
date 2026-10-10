# 当前 phase 与构建入口证据（2026-10-05）

本记录把当前 phase、当前 CLI 投影、原 C4 出口和 preparation host corpus 分层。它不新建状态 authority，也不重跑 C3/C4 guest 验收。

## 当前 phase 与出口

- [plan §2](../../poc-to-target-cutover/plan.md) 将唯一 ActiveBatch 保持为 `C5-FIRST-USER-ACTIVATION` 设计门；[closed-world §15.2.1](../../poc-to-target-cutover/milestones/closed-world-cutover.md#1521-当前-phase-游标2026-10-03) 记 C3 `EXIT REACHED`、C4 `EXIT REACHED`、C5 `DESIGN HANDOFF READY; APPLY NOT EXECUTED`，并明确 phase exit 不等于长期 VERIFIED、C7/M1 或普通用户闭包。
- [C4 出口复核](../../c4-runtime-acceptance-evidence/post-repair-acceptance.md)记录同链新盘与同盘重启的两次真实消费者、十一根 Ready/CryptoReady、五次 mount 对照、Head sequence 22 重启幂等、故障资源/Audit 闭包及最终 signed raw 输入。报告明确没有创建用户，并保留 C5/M1 与首次用户激活的后续门。
- 旧 C4 十根决策和 build guide 的旧六根叙述属于历史输入。本次只更正无日期当前状态投影，不重写 D125 或带日期 checkpoint。

## 当前 CLI、selector 与对象索引

- `crates/packaging/src/bin/build-c3-profile-source.rs` 调用 `c4_root_profiles` 和 `c4_boot_service_set_policy`，并以“eleven-root projection”错误标记拒绝输入；`build-c3-raw-image.rs` 调用 `assemble_c4_boot_bundle`。两个命令名保留 `build-c3-*`，当前代码路径构造 C4 profile/bundle。
- `crates/shared/src/system_boot.rs` 定义 C3 root count 为 7、C4 为 11、C4 每 root 4 个 object；`C4_KERNEL_PLAN_OBJECT_INDEX` / `C4_KERNEL_IMAGE_OBJECT_INDEX` 分别为 44/45。当前 C4 bundle 有 12 个依赖、46 个对象，见 `crates/packaging/src/c4_profile.rs` 与 `crates/packaging/src/c3_generation.rs` 的现有断言/校验路径。
- [`build-system-root-artifact.rs`](../../../../crates/packaging/src/bin/build-system-root-artifact.rs) 的通用 contract parser 接受五个 selector：`pm-v1.1`、`mm-v4.1`、`block-v1.1`、`rng-v1.1`、`raw-store-v1.1`。Entropy 使用专用 producer；其它 C4 roots 也不因通用 selector 存在而获得运行时 authority。
- [宿主产物逐项审计 AP21–AP26](../../poc-to-target-cutover/reviews/20261004-artifact-publication.md)确认上述当前 CLI 输入、profile/bundle 路径、object indices 和 C3/C4 phase 边界。审计保存的是既有 host 测试与 CLI 观察，不构成本轮新执行。
- 2026-09-30 的一次 formal prefix 记录了当时环境未设置 `SCRIPTOS_C3_BOOT_SIGNING_KEY`，因此停在签名 raw 门；这是有日期的单次执行观察。[原审计记录](https://github.com/Script-OS/ScriptOS/blob/b7dc0d97b4d1fdac2d70646296994a931d2711e6/openspec/changes/poc-to-target-cutover/reviews/evidence/namespace-identity-20261003/plan-state-input.md)不能代表当前环境或覆盖其后独立保全的 C4 签名/QEMU 出口。

## Preparation 状态与证据边界

- [assembler preparation 审计 AR15](../../poc-to-target-cutover/reviews/20261004-assembler-prepare.md)确认格式文档当前验收末段与原 C4 出口直接冲突，建议只替换该末段。原审计记录 39 项既有 host tests，但未在本轮重跑 runtime、RV64 或 guest。
- C4 出口的 preparation 是无用户准备：它不创建 `User` 或 `AssemblyRevision`，也不授予普通 Ready/激活权。原报告的同盘 Head/record 幂等和故障闭包是 C4 guest 验收事实；assembler codec/host raw corpus 是另一层证据。

## 范围

本 change 只改 M1 当前状态句、umbrella C3/C4 摘要、build guide 的当前 selector/构建摘要、BootstrapPreparationRecord 当前验收末段和本记录。没有改格式、代码、预算、phase 游标或其它 task 完成状态。
