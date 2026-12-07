## Why

当前 Lore 在内存中保存对象、分支根与活动分支。QEMU 关机后即使保留 FAT 交换盘，已提交的文件和运行期选择的包版本仍会丢失。

## What Changes

- 通过 virtio-blk 在持久卷上追加内容对象和已发布的索引，冷启动时恢复 Repo 与 VFS。
- 保留各工作区的分支及当前分支、历史、包选择。普通构建保留已有卷，验收使用独立临时镜像。

## Capabilities

### New Capabilities

- `persistent-lore` 规定磁盘提交、恢复以及 Workspace 的持久状态边界。

### Modified Capabilities

- `cordis-packages` 增加活动图的持久发布和冷启动恢复。

## Impact

涉及 Lore 后端、用户态块服务和存储服务、引导装配、注册表及 QEMU 启动器。
