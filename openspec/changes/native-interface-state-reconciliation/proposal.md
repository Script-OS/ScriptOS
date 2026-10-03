# Native interface state reconciliation

## Why

Native notes offset 72 的接口表和 ordinary semantic profile 正文仍要求 Kernel ABI 7；当前 [Native ABI v10.0](../../../docs/interfaces/kernel-abi/native-abi-v10.0.md)、shared codec、平台 requirement 正文和真实 full/sectionless corpus 已精确要求 10。按旧文档构造的 note 会在内容检查阶段被拒绝。

Boot ELF 补充审计 E21 又确认 `boot-bundle-v1.1.md` §2.6 的当前 RootImagePlan producer 仍写 KernelABIRevision=7；原 producer 的实际输出为10，C3 checked builder和SoS准入也对照同一当前常量。该过期数字沿本change同步，不另建同因项目；formal kernel的ScriptOsKernelImageAbiRevision=1是独立字段，不参与数字替换。

Native symbol/load recipe 的“剩余门”段还把已完成的 C4 task 4.2、完整 self/profile/provenance 与 host closure/identity corpus写成当前未完成。把这些历史 checkpoint 与尚未完成的 MM seal、普通 StartCommit、登录和 `/app`/`/deps` runtime 混写，会误导接下来切片。

## What Changes

立项同步 Native notes/profile 的当前 revision 与权威 v10.0 引用；明确 NativeAbiId v2、Startup ABI 2 和各 profile ID 的既有分工，不引入旧 revision decoder。将 symbol/load recipe 的历史 host 状态改为有日期的证据分层，并列出真实运行期剩余门。

当前只交付审计及修正范围，接口正文和实现尚未修改。此 change 不升版 ABI、不重建 corpus、不修改现有支持集，也不启动 C5 生产实现。

## Capabilities

`skip_specs: true`；同步既有事实，不增加架构机制或重复需求权威。task 4.2 的 host 完成不能转换为 NATIVE-1、C5 或 M1 完成。

## Impact

拟修改 `native-notes-v1.0.md`、`native-semantic-profile-v1.0.md` 与 `boot-bundle-v1.1.md` §2.6 的当前 Native/root revision 文字，以及 `native-symbol-requirements-v1.0.md`、`native-load-recipe-v1.0.md` 的当前证据段。版本链规则修正由 [独立 change](../native-version-chain-contract/proposal.md) 持有。证据见 [Native 审计](../poc-to-target-cutover/reviews/20261003-native-load-path.md)与[Boot ELF补充](../poc-to-target-cutover/reviews/20261003-boot-elf.md)。
