# workspace 文件系统形态

> 状态：**专题导航页**。本页不复制系统语义；相关内容分散于：
> - 原生 namespace 布局 → [`namespace-layout.md`](namespace-layout.md) §2.13.2
> - data/safe/tmp/mnt → [`workspace/app-deps-safe-data.md`](../workspace/app-deps-safe-data.md) §2.13.3
> - bootfs 与启动交接 → [`lifecycle/boot-and-initialization.md`](../lifecycle/boot-and-initialization.md) §2.13.1
> - 当前 POC 后端结构（`FileSystem`+`Inode`、lorefs Dual、ramfs、virtio FAT32）→ [`../../../crates/fs/README.md`](../../../crates/fs/README.md)；它只描述实现事实，目标 namespace 与授权仍由本手册定义。
