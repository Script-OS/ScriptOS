# `crates/fs` —— 用户态 VFS 抽象与文件系统后端

本 crate 提供 ScriptOS 用户态文件系统服务（`service-vfs`）复用的 VFS 抽象与具体后端实现。切换或新增文件系统后端的边界在本 crate，不在 `sos-kernel`。

## 目录结构

```text
src/
├── lib.rs              # 顶层导出；后端实例由调用方（如 service-vfs）持有
├── vfs/                # FileSystem / Inode / FsType 抽象与路径解析
├── fs_impls/
│   ├── ramfs/          # 有界内存 inode 树（用于 /tmp 等瞬态空间）
│   └── fatfs/          # FAT32 可读写适配（用于 /disk 宿主交换盘）
└── bin/
    └── fatimg.rs       # 宿主端 FAT32 镜像构建与检验工具（--features fatimg）
```

## 职责边界

- **包含在本 crate**：通用目录树遍历、内存文件系统 `ramfs`、基于扇区回调的 `fatfs` 适配，以及宿主创建和检查 FAT 交换盘的 `fatimg` 工具。
- **不在本 crate**：内容寻址存储与 `WorkspaceOverlay` 位于 `crates/lore-store`；底层 `virtio-blk` MMIO 驱动位于 `crates/virtio-blk`。
- 整体存储分层设计参见 [`docs/architecture/storage.md`](../../docs/architecture/storage.md)。
