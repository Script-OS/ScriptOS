# DTB 在 Discovered 前完成结构与 reservation-map 准入

## Why

审计 I03–I06 确认 P2：parse loop 在首个 FDT_END 直接退出，不要求结束位置等于 size_dt_struct；depth 回到零后仍能创建第二个 root，且未检查 root 名字、node/property 的零 padding。reservation-map 也未检查自身条目之间的重叠。

未修改的 platform.rs 真实 host rlib 接受了两根、非空根名、END 后隐藏 RAM、重复 END、两种非零 padding 和重叠 memreserve。两根 fixture 将 RAM 与 hart 分别放在不同 root，最终仍返回完整 Discovered。正常最小树及实际 QEMU 导出 DTB 均通过。

证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-platform-inventory.md)与其冻结输入/原始观察。此项 **PROPOSED，未实施**。

## What Changes

在原 bounded parser 内验证唯一空名 root、完整结构结束、零 alignment padding 及 reservation-map 内部非重叠；任一错误在发布 Discovered 前返回既有 structured error。合法 block 重排与外层 free space 继续按格式处理。

## Capabilities

`skip_specs: true`。恢复已确认 D121 及现有 parser 的语义，不发明新的平台机制。

## Impact

仅 platform.rs 的格式准入及 host 回归；不扩展 DTB 方言、不引入通用 FDT crate、第二个拓扑服务或兼容 fallback。外部规范依据为 [DTSpec §5.3–5.4](https://devicetree-specification.readthedocs.io/en/stable/flattened-format.html) 与 [§2.2.1](https://devicetree-specification.readthedocs.io/en/stable/devicetree-basics.html)。
