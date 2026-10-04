# lorefs 恢复树校验路径与父目录闭包

## Why

逐项审计 L21 确认 P2：parse_tree 验证字节长度、类型、UTF-8 与路径排序，却不复用编辑面的规范化路径规则，也不检查父目录存在且为 Dir。已完整哈希校验的内容可恢复为 `/a/../hidden` 或缺少 `/ghost` 的 `/ghost/child`。

真实 unchanged rlib 观察：两树 bootstrap 均 Ok、进入 entries，根 ls 都为空；第一条被 read 的 BadPath 拒绝，第二条在父目录不存在时仍能直接 read。强内容哈希不保证 namespace 合法。该观察不证明正式 handle/ResolutionRoot 越权。见[逐项审计](../poc-to-target-cutover/reviews/20261003-lore-store.md)。

## What Changes

候选树发布前，验证全部路径符合既有绝对路径规则、非显式根条目、长度上限及父目录闭包。任何非法条目使整个已选根拒绝，不能只丢弃坏条目或发布一部分树。此项已在保留的 host `lore-store` 路径实施；正式 C5 namespace/ResolutionRoot 验收仍由其 owner 负责。

## Capabilities

`skip_specs: true`。已有 FsBackend 写入/读取路径不变量统一，不新增 symlink、mount 或授权接口。

## Impact

限定 parse_tree/候选根验证及 host 回归。复用现有排序和 path/parent 语义；不建立第二个 namespace manager，不扩展 file payload checksum、硬链、持久 inode 或 per-directory CoW。根用途判断由独立 root provenance 项处理；正式 C5 VFS parser/handle owner 仍需自己的验收。
