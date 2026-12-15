# `oci-erofs` —— 纯 `#![no_std]` 多层 OCI Tar 虚拟拼接、LZ4 + EROFS v1 前置头与 Lore CAS 稀疏加载引擎

`oci-erofs` 实现 `docs/research/linux-workspace-oci.md`（Phase 3 **E3** 第一步）定义的容器镜像落盘与按需稀疏检出管线。全 crate 严格保持 `#![no_std] + alloc`、**零外部压缩或归档库依赖**，直接将标准多层 OCI `tar` 层无拷贝编译为前置 **EROFS v1（`0xE0F5_E1E2`）只读元数据头 + `Lore CAS` 簇级去重对象图**。

## 模块职责

| 模块 | 核心职责与安全边界 |
|---|---|
| `src/lz4.rs` | 纯 Rust 零依赖标准 LZ4 原始块编解码器（`compress_block` / `decompress_into`）。16 KiB 哈希表驻留堆上（零栈膨胀），解码器对零偏移（`offset == 0`）、越界回指与输出溢出均按 `OciError::CorruptLz4` 失败关闭。 |
| `src/tar.rs` | 单遍流式 POSIX USTAR / PAX（`x`/`g`） / GNU LongName（`L`/`K`）解析器与确定性 `TarBuilder`。流式持续执行 `IngestQuota` 配额防线（单文件字节上限、累计层字节上限、最大 Inode 数、路径与软链长度上限），原位拦截 NUL 字节与 `..` 路径穿越。 |
| `src/stitch.rs` | 元数据前置多层虚拟拼接器 `OciStitcher`。按底至顶顺序原位消解单条目白障（`.wh.<name>`）与不透明目录白障（`.wh..wh..opq`，严格遵守 OCI Image Spec v1.1 仅遮蔽下层条目）、追踪 `usrmerge` 目录软链（如 `bin -> usr/bin`，限制 `MAX_SYMLINK_HOPS = 8`）、支持合成期无侵入虚拟文件注入（`inject_virtual_file`）与 Distroless `skip_existing = true` `/bin/sh` 兜底垫片；普通文件按 4 KiB 明文块或最高 64 KiB（`16 × 4 KiB`）LZ4 `BIG_PCLUSTER` 直接写入 `CasClusterStore`（`Lore CAS` `KIND_CHUNK`），实现跨层与跨镜像 BLAKE3 簇级去重。 |
| `src/erofs.rs` | 生成符合 Linux `erofs_fs.h` 规范的前置 EROFS v1 元数据区（块 0 偏移 `1024` 处 `erofs_super_block`，`magic = 0xE0F5_E1E2`，32 字节紧凑 `erofs_inode_compact`，12 字节有序 `erofs_dirent` 块支持 $O(\log N)$ 目录二分检索），封装带整包 BLAKE3 自校验的 `SOSOCI\0\x01`（`.ocim`）清单，并提供按需单簇稀疏读取器 `ErofsReader::{read_file_at, read_file_sparse}`（冷启动仅拉取实际命中的虚拟块簇）。 |

## 与 `lore-store` / `service-vfs` / `/bin/lore` 的协同

- **GC、离线归档与跨机增量同步根可达性**：`lore-store` 在 `gc.rs`、`archive.rs` 与 `sync_proto.rs` 中原生识别 `SOSOCI\0\x01` 清单并递归标记其引用的全部 `KIND_CHUNK` 数据簇；只要 `.ocim` 清单文件存活于任意分支、`/trash` 或 `/shadow`，`lore gc` 双区乒乓压缩、`lore archive export` 与 `lore sync`（跨工作区信箱或跨 QEMU UDP L2）均自动保持数据簇完整可达；删除 `.ocim` 并提交后，`lore gc` 自动回收无主孤儿簇。
- **用户态 CLI（`/bin/lore oci`）**：
  - `lore oci pack-tar <src_dir> <dst.tar> [--symlink <link>=<target>]... [--whiteout <rel>]... [--opaque <rel_dir>]...`
  - `lore oci ingest <dst.ocim> <layer1.tar> [layer2.tar ...] [--raw] [--inject-etc] [--fallback-sh]`
  - `lore oci inspect <src.ocim> [inner_path] [-l|--list]`
  - `lore oci cat <src.ocim> <inner_path>`
