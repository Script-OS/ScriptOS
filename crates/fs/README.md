# `crates/fs` —— 解耦式用户态 VFS 核心与文件系统驱动

本 crate 提供 ScriptOS 用户态文件系统服务（`service-vfs`）复用的 `#![no_std]` 五对象解耦 VFS 引擎与具体文件系统驱动实现。所有文件系统抽象边界均收敛于用户态，微内核 `sos-kernel` 保持纯粹的 26 个系统调用不变。

## 目录结构

```text
src/
├── lib.rs                  # 顶层导出；挂载命名空间与 FD 表由调用方（service-vfs）持有
├── vfs/
│   ├── mod.rs              # 五对象 VFS 统一重导出
│   ├── superblock.rs       # FileSystem（超级块实例）、FsFlags、StatFs、FsRef
│   ├── inode.rs            # 无状态 Inode 契约、NodeKind/NodeMeta/DirEntry、POSIX 语义 VfsError
│   ├── dentry.rs           # Dentry、最长前缀剥离、路径规范化与 walk_fs 目录树遍历
│   ├── subtree.rs          # SubtreeFs（类 Linux MS_BIND 子树绑定挂载，支持写时惰性物化）与 SyntheticRootFs
│   ├── namespace.rs        # MountNamespace & VfsMount（每主体挂载表、子挂载点目录合成、EROFS/EXDEV 拦截）
│   └── file.rs             # OpenFile（有状态游标、OpenFlags、/safe 租约标记）与每进程 FdTable
├── fs_impls/
│   ├── ramfs/              # 按 Inode 独立缓冲、零外部碎片的配额内存文件系统（默认 256 KiB / 128 节点，用于 /tmp）
│   └── fatfs/              # FAT32 读写驱动适配（write_at 与 truncate 解耦，支持原生 rename/rmdir/statfs，用于 /mnt/disk）
└── bin/
    └── fatimg.rs           # 宿主端 FAT32 镜像构建与检验工具（--features fatimg）
```

## 职责边界

- **包含在本 crate**：五对象解耦 VFS 核心（`FileSystem` / `MountNamespace` / `Dentry` / `Inode` / `OpenFile & FdTable`）、子树绑定挂载 `SubtreeFs`、无碎片内存文件系统 `ramfs`、基于扇区回调的 `fatfs` 适配，以及宿主创建与检查 FAT32 交换盘的 `fatimg` 工具。
- **不在本 crate**：内容寻址存储与 `WorkspaceOverlay` 位于 `crates/lore-store`；`LoreFs` / `LoreBranchViewFs` / `ImageFs` / `AppFs` / `DepsFs` 与 Store 独立 DMA 数据面位于 `crates/sos-services/src/bin/vfs/`；底层 `virtio-blk` MMIO 驱动位于 `crates/virtio-blk`。
- 整体存储分层设计参见 [`docs/architecture/storage.md`](../../docs/architecture/storage.md)。
