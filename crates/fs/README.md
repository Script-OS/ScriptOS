# `crates/fs` — ScriptOS filesystem crate

Asterinas `kernel/core/src/fs` 的用户态对应物。换 FS 的边界在本 crate，不在 `sos-kernel`。

```
src/
├── lib.rs              init = vfs::init + fs_impls::init
├── vfs/                FileSystem + Inode + FsType + walk   (Asterinas vfs/)
└── fs_impls/           concrete backends                   (Asterinas fs_impls/)
    ├── ramfs/          真实 inode 树；挂载名仍 tmpfs
    ├── tmpfs.rs        ramfs 别名（Asterinas: type TmpFs = RamFs）
    ├── lorefs/         Dual：虚拟 inode 盖 lore 对象
    └── fatfs/          rust-fatfs 适配（FAT32 可写 `/disk`；host `fatimg`）
```

`file/` / `pipe/` 不预留，需要时再建。

| 这里 | Asterinas |
|---|---|
| `vfs/` | `kernel/core/src/fs/vfs/` |
| `fs_impls/` | `kernel/core/src/fs/fs_impls/` |
| `service_vfs` | 内核 syscall 门面；ScriptOS 里是 VU 服务 |

**不在本 crate：** `lore-store`（对象存储权威）、`virtio-blk`（块设备，对标 Asterinas 的 block，不是 FS）。

批次：FS-VFS 填 `vfs/`；FS-RAM / FS-LORE / FS-FAT 填对应 `fs_impls/`。

本文件只记录 crate 当前结构。目标 namespace、symlink、容量与启动交接分别由
`docs/architecture/storage/namespace-layout.md`、
`docs/architecture/system-services/filesystem-and-namespace.md`、
`docs/architecture/storage/capacity-accounting.md` 和
`docs/architecture/lifecycle/boot-and-initialization.md` 定义。
`docs/archive/fs-arch-2026-08-19.md` 只是旧 POC 机制快照，不具当前权威性。
