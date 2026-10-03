# Formal ELF producer 与入口使用同一组对齐边界

## Why

Boot ELF 审计 E14 确认 P2：formal entry 在首读RELA前要求 RELA/GOT/data 的起止边界全部8-byte aligned；离线 producer 校验section/symbol相等及loadability，却未完整校验这些值的对齐。四个小样本（GOT start、GOT end、data end、RELA start/end）均由未修改 producer 生成并通过 shared decoder 回读，但各自至少一个边界不满足入口的 exact `&7==0` 条件。

例如 `.data` 保留完整8-byte target、长度改为15、对应end改为0x600f，producer仍输出32KiB image；入口对s5的alignment检查会拒绝这个值。这是host输出与启动契约不一致，runtime仍失败关闭；本轮没有运行guest。证据见[逐项审计](../poc-to-target-cutover/reviews/20261003-boot-elf.md)。此项 **PROPOSED，未实施**。

## What Changes

在现有 formal bounds admission 完整检查 runtime实际使用的image/RELA/GOT/data起止值、必要对齐和range语义；保留empty RELA合法特例。把真实入口的既有定量要求补到权威接口的离线规则，使producer不能输出入口必拒绝的边界。

## Capabilities

`skip_specs: true`。同步并兑现当前kernel-only loader契约，不新增ABI、relocation表、proof字段或runtime fallback。

## Impact

仅 formal kernel policy、权威接口的现有规则和限定host回归。普通root仍NoRelocations；`.got[0]`继续为inert `_DYNAMIC` metadata。不得通过放宽入口检查接受这些样本，也不以本轮观察替代正式ELF/boot验收。
