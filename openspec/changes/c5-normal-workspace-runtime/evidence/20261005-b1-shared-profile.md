# B1 shared 启动画像合同：局部实施收据

2026-10-05。本收据只覆盖 `crates/shared/src/boot_policy.rs` 中 authority-free 的 M1 画像结构、验证与摘要；**B1 签名来源和生产启动均未完成**。

## 已固定的合同

- 两个本地 root set 分别经过现有 `BootServiceSetPolicyProfile` 的 exact root/初始 handle/Ready/内存上限验证，M1 外层再要求不同 WorkspaceId。SYSTEM 仅允许 PM、MM、Audit 三个 Foundation 和 block、rng、raw、Entropy、Package、assembler 六个固定 seed；normal 仅允许前三个 Foundation 和一个 assembler seed。Identity/Credential 不再是 M1 boot seed。
- `M1BootEntryRole` 的 `u8` 值只属于新 M1 摘要 preimage，不是旧 `RootRoleId`、kernel handle tag、opcode 或可由普通包选择的角色。前三个 Foundation 与后续 seed 在合同层分型，实际失败路由待生产 consumer 接入。每个 root 的 entry、初始 handles、Ready digest 和本 VM 身份沿既有 root profile；StartAfter 使用该 VM 内的既有依赖 mask，新增 Audit 先于 seed、block→raw、rng→Entropy、raw→Package→assembler 的最低边。
- 每 VM 画像只增加稳定的 `kernel_revision_digest`；root 的 exact plan/image/entry/初始句柄/Ready 等机器批准事实仍由原 root profile 摘要覆盖。`boot_bundle_digest` 和 `kernel_bootstrap_binding_digest` 随 signed generation/slot 变化，不进入静态 machine-policy 摘要；后续 producer/consumer 必须对真实 bundle 核 exact 绑定并为两个实例持独立 source lease。这保持同一 machine policy 下 LastGood/Candidate 的 A/B 选择合同。normal root 不允许任何 Device publication 或 driver DMA window；SYSTEM 的 block/rng seed 各须有一个对应 Block/Entropy class 的 Device publication，其他 SYSTEM 条目不得持 Device。
- 最初外层摘要域为 `ScriptOS M1BootTopologyPolicy v1\0`，按 SYSTEM、normal 顺序分别纳入显式 VM kind byte、稳定 kernel revision digest、既有 root-set policy digest、角色长度及角色 byte。后续九 raw caller 值层切片已将域硬切为 v2，并纳入九个 domain/operation binding，见[独立收据](20261005-b1-raw-domain-policy.md)。旧 C4 v6/v7 root-set 摘要不包含该分类，不能被解释成 M1 启动批准。

## 验证

在独立 `target/b1-profile` 下执行，均 exit 0：

```text
CARGO_TARGET_DIR=target/b1-profile cargo test -p shared --lib boot_policy --offline
  11 passed
CARGO_TARGET_DIR=target/b1-profile cargo test -p shared --lib boot_policy --features boot-handoff --offline
  12 passed
```

冻结源码 SHA256：`73c63b8e74641cf3710f7724004c3f27db3802a0f0ba111c44b3ba9f11f65bfb`。原始 host 日志 `/tmp/scriptos-b1-default.log` SHA256 `f1aa87369d2e68df99546e183964dce4f292e1bb2d4d9d0baf76b1e64576396b`；`/tmp/scriptos-b1-boot-handoff.log` SHA256 `002736a158c892b509aa4b6490225deca8794b78e555e58f3455563016405b48`。
测试后 `cargo clean --target-dir target/b1-profile` 清理了 2834 个文件、403.9 MiB；未动共享的 `target/` 其他产物。

负向夹具覆盖错误 VM roster 长度、零 kernel revision digest、同 WorkspaceId、缺 Audit 依赖、normal Device 授予；正向夹具确认摘要绑定 kernel revision 变化。原有五条 `boot-handoff` 构建的 shared dead-code 警告未由本切片引入。

## 尚未交付

当前 `MachineGenerationManifest`/packaging/HiveBase/kernel 仍使用 C4 十一 root 的旧画像和签名 header。本初始切片没有把新摘要放进任何正式签名、没有 normal kernel/root/seed 的真实机器批准 producer、没有独立 source lease/owner 验证、没有九个 raw caller domain、SYSTEM 普通服务 issuer、生产 Ready/失败路由或资源实测。九 caller 的 authority-free 值层合同现已另行实现，生产签名与授权仍待 B1/F1。host 测试不代签 parser、T2/ELF、guest、T3/T4；这些保留在 B1 后续任务和 B2/B4。

当前复用的 `MachineBootRootProfile.system_workspace_id` 是 C4 命名；M1 shared 层暂只把它作为局部 workspace identity 数值验证。生产硬切时必须由新签名 schema/consumer 明确统一为每 VM workspace identity，不能让旧 C4 header 在相同字段上同时接受两种解释。

## Device 存在性补验

原值层校验只限制已有 Device 的 class，允许 block/rng seed 完全没有 Device；这与 D139 §2.3 的启动输入不符。本次仅收紧 `M1WorkspaceBootPolicyProfile::new`：SYSTEM block/rng 必须各有 Device publication，其他条目必须没有 Device。现有 `MachineBootRootProfile::is_well_formed` 已将单 root 的 Device publication 上限限定为一个。正向 fixture 现在为两种 driver 提供对应 class；负向 fixture 分别删除 block 和 rng 的 Device，仍要求 normal Device 拒绝。此校验只审查机器画像值，尚未验证签名 InitialHandleIntent 或生产 handle 铸造。

修订后源码 SHA-256：`8e940fca5ca11fc975617810d2e171711963dc51b14a9eed13af4bb345451c92`。在独立 `target/b1-presence-review` 下重新运行上述两条命令：default 11/11、`boot-handoff` 12/12，均 exit 0；日志位于 `/tmp/scriptos-b1-presence-default.log`（SHA-256 `561b7591044fddbfbc7f38437fc6c40bcec626ee9534c6b0b41b9f9ed4fea0e6`）和 `/tmp/scriptos-b1-presence-boot-handoff.log`（SHA-256 `8c05f3b867747cdff48de10d2e60a1babaa2d410a14c94b912496aa1c31d41a9`）。OpenSpec strict 与限定 diff check 通过；`cargo clean --target-dir target/b1-presence-review` 清理 1006 个文件、187.5 MiB。B1 2.2/2.3 仍开放。
