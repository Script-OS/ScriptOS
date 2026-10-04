# MappingSet canonical domain 契约同步

## Why

当前 Native ABI10 沿用 v9.1 的启动条款；v9.1 与 v8.1 §4.3 都把 canonical domain 写为 `ScriptOS LayoutMappingSet v7\0`，并称 v7 是唯一实现格式。但 [D125](../../../docs/decisions/D125-machine-generation-manifest.md)、[boot bundle](../../../docs/interfaces/storage-formats/boot-bundle-v1.1.md)、[启动架构](../../../docs/architecture/execution/startup-and-exit.md)与实际 `lifecycle::layout_mapping_digest` 均为 v6，新增 class 字段的原决策明确是 v5→v6。

两份 ABI 表的字段顺序与当前 initial record 编码相符，冲突在 domain 版本。按表计算的 v7 digest 会与内核重算的 v6 不一致，不能作为 InitialLayoutSeal 的 MappingSetDigest。这是规范副本冲突，不是已证明的内核摘要算法缺陷。

## What Changes

依据现有 D125 与实际 canonical 字节链，立项修正 ABI 两份继承基础正文的 domain 及“当前唯一格式”文字为 v6；不创造第三种格式或兼容 decoder。

本 change 的 ABI 正文已按核对结果修正。其它 Native symbol version-chain、Kernel ABI revision 状态同步由既有独立 change 持有。

## Capabilities

`skip_specs: true`；既有契约消歧，不升版 Kernel ABI、MappingSet、InitialLayoutSeal 或 boot bundle，不新增格式需求。

## Impact

修正仅限 Native ABI v8.1/v9.1 §4.3 的 MappingSet domain 副本与相邻当前格式句。ABI10 的引用链、D125、v6 实现及 boot bundle 保持既有定义；不全仓改历史版本字样，也不重生签名镜像或 digest fixture。原冲突见[启动事务审计](../poc-to-target-cutover/reviews/20261003-start-transaction.md)，修正核对见[证据](evidence.md)。
