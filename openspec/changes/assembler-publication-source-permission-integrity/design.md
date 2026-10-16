## Context

AcquireSource 只接收 revision 和 object_index，不接收 caller 权限。Package 从已完整校验的对象 kind 派生 immutable ceiling，回复 `[length, maximum_permissions]`；Assembler 必须全等比较，不能把错误预期转为宽松接受。

原 [3a 设计](../c5-native-application-launch/design.md)要求 MM 独立从完整 manifest 重建对象与角色：code subset 核 checked LoadPlan，publication-only subset 核完整对象字节并保持零 mapping。权限上限本身不构成 code membership 或启动权。

## Goals / Non-Goals

使合法 Native-first coverage 与真实 Package binding 一致，保留对象顺序、尺寸、identity、trust、完整观察与 bytes 重验。不改变选取策略、Source wire、MM 账本、授权或失败 custody；不以 Host fixture 关闭完整 3a。

## Decisions

1. 原 `complete_publication_sources` 按 checked manifest object kind 派生与原 `source_content_binding` 一致的 ceiling。NativeElf 为 Read|Execute，其余为 Read。
2. 保持原 AcquireSource inline、Source observation 与 exact ContentBinding 比较。不得从 caller role、ordinal 或返回值反向补足可信预期。
3. code membership 仍来自独立 checked LoadPlan。coverage 的 RX ceiling 只描述所选 immutable object，不增加 target mapping。
4. 红/绿控制使用同一完整 self/profile/provenance 合法的 Native-first 输入，实际调用 Package binding 函数与 Assembler acquisition 函数。合成 publication、Source handle 和 IPC adapter 的层级明确保留。

## Risks / Trade-offs

首片 helper 输入具有完整 upstream 校验前置，定向测试不能替代实际 winner/Ref、kernel Source transfer 或 Guest。独立测试注入只在 target/evidence 冻结副本中，正式回归由 coding 落入原测试模块；代码修正与正式回归在共享工作区尚未提交。
