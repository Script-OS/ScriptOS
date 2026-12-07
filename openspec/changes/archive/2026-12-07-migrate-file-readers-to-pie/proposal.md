## Why

cat、head 和 tail 使用旧平铺启动与工作块。cat 的管道没有数据，VFS 忽略文件读窗口的真实起点，导致大 FAT 文件的尾部读取失真。

## What Changes

将三个命令安装为 W^X PIE，保留前台预览与诊断，支持捕获原始字节。按当前目录解析文件操作数，用既有 READ/STAT 协议读取字节窗口。

## Capabilities

### Modified Capabilities

- `dual-track-app-sdk`：以分页系统命令读取和筛选文件。

## Impact

涉及 Shell、命令执行验收和架构文档。同时涉及 VFS 读取和系统镜像打包。
