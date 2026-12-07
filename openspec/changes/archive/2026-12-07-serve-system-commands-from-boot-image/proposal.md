## Why

常规构建保留用户的 FAT 和 Lore 镜像。此前系统命令首次从 FAT 装入 Lore，随后启动只补齐缺项。因此更新系统工具后，已有工作区和旧分支仍可能执行前一版本，分页迁移无法随系统构建交付。

## What Changes

- 将 `/bin` 挂载到随本次系统构建加载的只读命令镜像。A、B 的进程通过 VFS 读取同一组字节。
- 将用户文件、提交、活动分支及包选择留在原有持久卷。更换系统工具后可直接从已有卷启动。

## Capabilities

### New Capabilities

### Modified Capabilities

- `shell-command-execution` 约定系统命令的发行来源、只读语义以及更新后的启动行为。

## Impact

涉及宿主镜像构建、QEMU 装载、VFS 挂载表、PM 冷启动和系统命令的端到端验收。
