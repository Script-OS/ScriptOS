# ScriptOS 原生文件系统架构：虚拟 Inode 契约 + lorefs Dual + virtio FAT32

> **历史实现快照，已被取代。** 本文只用于理解旧 well-known PID/FAT32/lorefs POC，
> 不再定义目标 namespace、VFS ABI、symlink、容量或 M1 范围。当前权威为
> `docs/ARCHITECTURE.md` §2.13、D108/D111 与 `docs/PLAN.md` VFS-1..4；禁止按本文的
> `/disk`、路径 IPC 或旧 PLAN task 状态继续扩展生产实现。

| 字段 | 值 |
|---|---|
| 文档标题 | ScriptOS Native Filesystem Architecture (v2.2) |
| 作者 | 与用户协同（2026-08-19 四条决策） |
| 日期 | 2026-08-19 |
| 状态 | Historical / Superseded（仅保留 POC 机制证据） |
| 权威关系 | `ARCHITECTURE.md` + 当前 `PLAN.md` 是唯一活权威；下文状态和 PLAN fold 不再更新。 |
| 决策定位 | **D51 方案 C 不改写**：`/` = lorefs，`/tmp` = 易失内存 FS（挂载名 `tmpfs`），`/disk` = FAT。本文是 D51 的实现拆解。**不抢 D66+ 号**（ARCHITECTURE 表现至 D65）。内部编号 = `FS-ARCH-0`。 |
| 相对 v1 | 主抽象从路径型 `VfsBackend` 改为 Asterinas 形 `FileSystem` + `Inode`。`/disk` 从 RAM disk FAT16 改为宿主可见 **virtio-blk FAT32 ≥64MiB**。 |

---

## Overview

ScriptOS 已有用户态 VFS 服务（`service_vfs`，well-known pid 13）和两套内联后端：`/` 上的 lorefs（`lore-store::FsBackend`，内容寻址整树 CoW，快照 = lore 分支）和 `/tmp` 上的有界 tmpfs（64 节点 + 8KiB `mem::Heap`）。`/disk` 只存在于注释。`dispatch` 用 `comps.first() == Some("tmp")` 硬分两路，没有可替换的 FS 契约。

本设计把可替换边界定为 **Linux 哲学的虚拟 Inode**：每个注册文件系统向 VFS 暴露 `FileSystem` + `Inode`（Asterinas `fs_apis` 形）。第一消费者是 `service_vfs`——路径 IPC 门面通过 `root_inode` + `lookup` 走路。`sos-kernel` 本波零改动；同一特质面是内核日后要消费的缝，本波不把 VFS 搬进内核。

三个后端的组织不同，契约相同：

1. **lorefs（原生，Dual）**：底层仍是 lore 对象（`TREE_MAGIC`、整树 serialize CoW、文件 = 内容 commit、STAT 不 checkout）。适配器 **合成虚拟 Inode**。内部没有磁盘 inode 表。
2. **ramfs**：真实 inode 树（目录 inode 持有子节点）。crate 名 `ramfs`，挂载名仍 `tmpfs`。从今日 `TmpNode[64]` 抽出。
3. **FAT32**：真实目录项/簇身份的 inode 视图。经 **virtio-blk** 读宿主可见 ≥64MiB raw 镜像（FAT32 簇数 ≥ 65525 + LFN）。RAM disk blk pid 11 仍只服务 blktest / vfs stash / D50。FAT 是 **第二块源**。

快照/回滚仍只是 lore 分支操作，不进通用 `Inode`。FAT 写登记为 `FS-FAT-W`，本波只做只读。ZFS 式加深（目录 Merkle / tx / BlkBackend 池 / dataset）只留缝。

---

## Background & Motivation

### 当前状态（已读代码）

| 层 | 位置 | 事实 |
|---|---|---|
| 协议 | `crates/sos-services/src/lib.rs` `vfs_protocol` | `CMD_LS=1` … `CMD_SHUTDOWN=10`；`MOUNT_ROOT="lorefs"`，`MOUNT_TMP="tmpfs"`；`FS_CONTENT_MAX=15872` |
| 路由 | `service_vfs.rs` `dispatch` | `/tmp` → tmpfs，其余 → lorefs；`CMD_SNAPSHOT`/`ROLLBACK` 在 `split_path` 前短路 |
| `ls /` | `service_vfs.rs` `fs_ls` | **合成** `tmp/`（lorefs 树无此名） |
| lorefs | `crates/lore-store/src/fs.rs` | `FsBackend`/`FsStore`；整树 CoW；`stat_meta` 读树上 size/mtime，**禁止 checkout**（AD-3）；`TREE_MAGIC=0x5453_464C`；Dir `object=ZERO`；CLOCK-2 `reserved=1` |
| tmpfs | `service_vfs.rs` `.bss` | 64 节点，8KiB `mem::Heap`；锚 `tmpfs write ENOSPC: arena`；写 12000B → `ERR_NOSPC` |
| RAM disk blk | pid 11，`blk_protocol` | `0x8A000000..0x8C000000`，512B × 65536。映像 cache `0x89A00000` R\|X，**零 .bss**；可写块 `0x40400000` 2MiB |
| virtio MMIO | Task H / `crates/net/src/virtio.rs` | `0x10001000` 起 8 槽 × `0x1000`；hivebase + 内核已 U=1 RW 映射 `0x10000000..0x10200000`。**无 virtio-blk**。net DeviceID=1 实测落槽 7 = `0x10008000`，legacy Version=1 |
| cache 槽 | 8 × 2MiB @ `0x89000000` | 已满（exec/wasm/shell/hello/blk/net/net-test…）。新服务映像不能再占 cache 槽 |
| 镜像预算 | `VFS_IMAGE_LEN=256KiB` | 交叉 vfs ≈ 82KiB |
| 资源账 | NORMAL 6/8 | store 3 + blk 1 + vfs 1 + shell 1。vfs 不占独立 MM 可写块 |
| 用户面锚 | `run.sh` | `lore status -> / = lorefs, /tmp = tmpfs` **子串**；`find /tmp -> 3 matches` 恰 1 |

D51 已定三挂载语义。缺口是：**没有可替换 FS 契约、没有 inode、没有第三后端、没有宿主可见磁盘**。v1 用路径型 `VfsBackend` + RAM disk FAT16 填这个缺口，已被用户否决。

### 痛点

1. `dispatch` 的 `(cmd, is_tmp)` 矩阵每加命令或后端就翻倍。
2. 没有 inode 面，内核日后无法消费同一契约；lorefs 内容寻址与 ramfs/FAT 的节点组织也无法在同一走路器下互换。
3. 32MiB RAM disk 做不成合法 FAT32（`FatType::from_clusters`：≥65525 簇才是 FAT32；65525 × 512B ≈ 32MiB **纯数据区**，还要加保留扇区与双 FAT）。v1 的 16MiB FAT16 也无法与 Windows/macOS 按 FAT32+LFN 互通。
4. cache 槽已满 + blk 零 .bss：第二块源必须扩 `service-blk`，不能再开一个 cache 映像服务。

---

## Goals & Non-Goals

### Goals

1. 定义 Asterinas 形 `FileSystem` + `Inode`（+ `FileOps` + `FsType` 注册表）。lorefs / ramfs / FAT 都向 VFS 交虚拟或真实 inode。
2. `service_vfs` 用 `root_inode` + `lookup` 走路径；CMD 1–10 与载荷不变。
3. lorefs Dual：底层对象语义零变化；顶层虚拟 inode + 稳定 `ino` 方案。
4. 抽出 inode 组织的 `ramfs` crate；VERIFY `/tmp` 锚零漂移。
5. 扩展 `service-blk`：virtio-blk 第二盘 + 宿主 ≥64MiB FAT32 raw 镜像。RAM disk 盘 0 行为不变。
6. FAT 适配器只读先行；写登记 `FS-FAT-W` 不实现。
7. 给 lorefs 加深留缝，本波不实现。
8. PLAN 批次：`FS-ARCH-0` / `FS-VFS` / `FS-RAM` / `FS-LORE` / `FS-BLK` / `FS-FAT` / `FS-FAT-W`。

### Non-Goals

- **不**把 VFS 搬进 `sos-kernel`；**不**新增 syscall 0–12。
- **不**做内核 dentry cache、MountNs、`FileLike`/fd 表、page-cache VMO。
- **不**做 uid/gid/mode/xattr（协议只有 kind/size/mtime + 新的虚拟 `ino`）。
- **不**端口 OpenZFS；**不**做目录 Merkle / tx / BlkBackend 池 / dataset。
- **不**把 FAT 放进 RAM disk；**不**覆盖 `VFS_RAMDISK_VA=0x8A200000` / `ECHO=0x8A400000` / blktest LBA 42。
- **不**在本波实现 FAT 写（只登记 `FS-FAT-W`）。
- **不**vendor rust-fatfs 整树；**不用** crates.io 0.3.x。
- **不**改 store 协议；**不**让 `stat_meta` checkout；**不**改 `TREE_MAGIC` / CLOCK-2 `reserved=1`。
- **不**重启暂停的 M8；**不**开 E4-②；**不**发明新 M8 命令。
- **不**做动态 mount；**不**把 `/tmp` 并进 1MiB 通用堆；**不**改 `MOUNT_TMP="tmpfs"`。

---

## Proposed Design

### 分层

```mermaid
flowchart TB
  subgraph clients [VU 客户端 — 路径 IPC 不变]
    Shell["/bin/shell + coreutils"]
    LoreCmd["/bin/lore"]
  end

  subgraph vfs_svc ["service_vfs pid 13 — 第一消费者"]
    Cap["pm cap_query"]
    Proto["vfs_protocol CMD 1-10"]
    Walk["path walk: root_inode + lookup"]
    Snap["SNAPSHOT/ROLLBACK 不进 Inode"]
  end

  subgraph contract ["crates/fs vfs/"]
    FS["FileSystem"]
    IN["Inode : FileOps"]
    REG["FsType 注册表 NEED_DISK / memory"]
  end

  subgraph backends [实现]
    Lore["LoreFs Dual<br/>虚拟 Inode 适配器"]
    Ram["RamFs 真实 inode 树"]
    Fat["FatFs RO inode 视图"]
  end

  subgraph disks [块源 — 同一 service-blk pid 11]
    Ramd["disk_id=0 RAM disk 32MiB"]
    Vblk["disk_id=1 virtio-blk ≥64MiB"]
  end

  Store["service-store pid 6<br/>lore 对象唯一所有者"]
  Host["宿主 disk.img<br/>可 mount FAT32+LFN"]

  Shell --> Proto
  LoreCmd --> Proto
  Proto --> Cap
  Cap --> Walk
  Cap --> Snap
  Walk --> FS
  FS --> IN
  REG --> FS
  Snap --> Lore
  Lore --> Store
  Fat --> Vblk
  Vblk --> Host
  Ramd -.->|"blktest / stash"| Ramd
```

**内核不在图里。** 特质面的日后缝：`sos-kernel` 若引入 open/fstat，消费的是同一 `FileSystem`/`Inode`，不是另一套路径 IPC。本波内核零改、零新 syscall。

### 从 Asterinas 偷什么

参考 `/Users/lordcasser/workspace/testzone/asterinas/kernel/core/src/fs/vfs/fs_apis/{file_system,inode,registry}.rs` 与 `fs_impls/ramfs/fs.rs`（`RamFs` + `inode_allocator` + `type TmpFs = RamFs`）。

| 偷 | ScriptOS 落点 |
|---|---|
| `FileSystem::name / root_inode / sync / flags` | `crates/vfs::FileSystem`；`FsFlags::RDONLY` |
| `Inode: FileOps` | `lookup/create/unlink/rmdir/rename` 默认 `ENOTDIR`；`read_at/write_at/readdir_at`；`metadata` / `size` / `type_` / `mtime` / **`ino`** |
| `FsType` + `FsProperties::NEED_DISK` | 注册表：lorefs/ramfs = memory，fatfs = `NEED_DISK` |
| ramfs 目录 inode 持有子节点 | `crates/ramfs` |

| 不偷 | 理由 |
|---|---|
| 内核 dentry cache / `RevalidationPolicy` | 无 fd、每请求 walk；POC 树几十条目 |
| `MountNs` | 静态三挂载 |
| `FileLike` / `PerOpenFileOps` / 文件表 | 无 open/close syscall |
| `Inode::page_cache() -> Vmo` | 无页缓存 |
| uid/gid/mode/xattr/`SuperBlock` 全字段 | 协议没有对应载荷 |
| in-kernel 实现位置 | `sos-kernel` 零改动红线 |

v1 的路径型 `VfsBackend` **降为便利函数**（`walk(fs, rel) -> InodeRef`），不再是换 FS 的边界。

### 所有权

| crate | 职责 |
|---|---|
| **`crates/fs`** | Asterinas 形单 crate：`vfs/`（契约）+ `fs_impls/{ramfs,lorefs,fatfs}`。`file/`/`pipe/` 不预留。`no_std+alloc`，本波零外部依赖 |
| **`crates/lore-store`** | **不**依赖 `fs`。`FsBackend` 仍是 lore 语义权威 |
| **`sos-services`** | `service_vfs` 是路径 IPC 门面；`vfs_protocol` 仍是 IPC owner |
| **`crates/virtio-blk`** | 块设备（对标 Asterinas block），**不**放进 `fs/` |
| **`service-blk`** | 盘 0 = RAM disk（不动）；盘 1 = virtio-blk |

不把 trait 放进 `lore-store`（ramfs/FAT 会拖 blake3）。不把 trait 放进 `sos-services`（host 测不应链全部 bin）。

`InodeRef`：本波 `alloc::rc::Rc<dyn Inode>`（单 hart，不要求 `Send+Sync`）。内核日后缝：同一 trait 加 `Send+Sync`，`Rc` → `Arc`。实现禁止依赖「非 Sync」以外的单 hart 假设之外的东西（interior mutability 用 `RefCell`/`UnsafeCell` 即可，与今日 vfs 一致）。

---

### 契约面（换 FS 的边界）

```rust
// crates/fs/src/vfs/ —— 示意
#![no_std]
extern crate alloc;

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

pub type InodeRef = Rc<dyn Inode>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind { File = 1, Dir = 2 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeMeta {
    pub ino: u64,
    pub kind: NodeKind,
    pub size: u64,   // 目录 = 0
    pub mtime: u64,  // rdtime；0 = 未知
}

/// 手工位。`crates/vfs` **零外部依赖**——禁止引入 `bitflags` crate。
/// rust-fatfs 自己会链 `bitflags`/`log`，那是 `fatfs-blk` 的传递依赖，不是本 crate。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsFlags(u32);
impl FsFlags {
    pub const RDONLY: u32 = 1 << 0;
    pub const fn empty() -> Self { Self(0) }
    pub const fn rdonly() -> Self { Self(Self::RDONLY) }
    pub const fn contains(self, bit: u32) -> bool { self.0 & bit != 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsProperties(u32);
impl FsProperties {
    pub const NEED_DISK: u32 = 1 << 1;
    pub const fn empty() -> Self { Self(0) }
    pub const fn need_disk() -> Self { Self(Self::NEED_DISK) }
    pub const fn contains(self, bit: u32) -> bool { self.0 & bit != 0 }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfsError {
    NotFound, NotADirectory, IsADirectory, AlreadyExists,
    NoSpace, BadPath, NameTooLong, ReadOnly, NotSupported, Backend,
}

/// 基本文件操作（Asterinas FileOps，缓冲改成 &[u8]——无 VmWriter）。
pub trait FileOps {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError>;
    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize, VfsError>;
    /// 本波：`offset == 0` 从头枚举。`offset != 0` = 跳过前 `offset` 条
    /// （cookie = 条目下标，不是 FAT dirent 字节）。FAT 不透明 cookie Deferred。
    fn readdir_at(&self, offset: u64, vis: &mut dyn DirentVisitor) -> Result<u64, VfsError> {
        let _ = (offset, vis);
        Err(VfsError::NotADirectory)
    }
}

pub trait DirentVisitor {
    fn visit(&mut self, name: &str, kind: NodeKind, ino: u64) -> bool; // false = 停
}

pub trait Inode: FileOps {
    fn ino(&self) -> u64;
    fn type_(&self) -> NodeKind;
    fn size(&self) -> u64;
    fn mtime(&self) -> u64;
    fn metadata(&self) -> Result<NodeMeta, VfsError>;

    fn lookup(&self, _name: &str) -> Result<InodeRef, VfsError> { Err(VfsError::NotADirectory) }
    fn create(&self, _name: &str, _kind: NodeKind, _mtime: u64) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotADirectory)
    }
    fn unlink(&self, _name: &str) -> Result<(), VfsError> { Err(VfsError::NotADirectory) }
    fn rmdir(&self, _name: &str) -> Result<(), VfsError> { Err(VfsError::NotADirectory) }
    fn rename(&self, _old: &str, _dst: &dyn Inode, _new: &str) -> Result<(), VfsError> {
        Err(VfsError::NotSupported)
    }
    fn resize(&self, _new_size: u64) -> Result<(), VfsError> { Err(VfsError::NotSupported) }
}

pub trait FileSystem {
    fn name(&self) -> &'static str;
    fn root_inode(&self) -> InodeRef;
    fn sync(&self) -> Result<(), VfsError> { Ok(()) }
    fn flags(&self) -> FsFlags { FsFlags::empty() }
    fn source(&self) -> Option<&str> { None }
}

pub struct FsCreateCtx<'a> {
    pub source: Option<&'a str>,
    pub flags: FsFlags,
    /// NEED_DISK 时由注册表注入：blk disk_id。
    pub disk_id: Option<u32>,
}

pub trait FsType {
    fn name(&self) -> &'static str;
    fn properties(&self) -> FsProperties;
    fn create(&self, ctx: &FsCreateCtx) -> Result<Rc<dyn FileSystem>, VfsError>;
}

/// 最长前缀剥挂载。`/tmp` → `"/"`；`/tmp/a` → `"/a"`（保留前导 `/`）。
/// `/tmpfoo` 不是 `/tmp` 的孩子。`"/"` 前缀必须放最后。
pub fn strip_mount<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if path == prefix {
        return Some("/");
    }
    if prefix != "/"
        && path.starts_with(prefix)
        && path.as_bytes().get(prefix.len()) == Some(&b'/')
    {
        return Some(&path[prefix.len()..]);
    }
    if prefix == "/" {
        return Some(path);
    }
    None
}

/// 便利：不是换 FS 边界。`rel` 为挂载内绝对路径。
/// `""` 或 `"/"` → `root_inode`。否则必须以 `/` 起、无尾 `/`、无 `.`/`..`/空分量。
pub fn walk(fs: &dyn FileSystem, rel: &str) -> Result<InodeRef, VfsError> {
    if rel.is_empty() || rel == "/" {
        return Ok(fs.root_inode());
    }
    if !rel.starts_with('/') || rel.ends_with('/') {
        return Err(VfsError::BadPath);
    }
    let mut node = fs.root_inode();
    for comp in rel[1..].split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err(VfsError::BadPath);
        }
        node = node.lookup(comp)?;
    }
    Ok(node)
}
```

服务层在 `handle_fs` 里仍先跑今日 `split_path`（拒非法绝对路径），再 `strip_mount` + `walk`。`crates/vfs` host 测必须覆盖：`""`/`"/"`、`/a/b`、拒 `..`、拒尾 `/`、`strip_mount("/tmp/a","/tmp")=="/a"`、`strip_mount("/tmpfoo","/tmp)==None`。

**快照/回滚不在 `Inode` / `FileSystem` 上。** 参数是分支名。放进 trait 再回 `NotSupported` 是多余分发。服务层：

```
CMD_SNAPSHOT / CMD_ROLLBACK → FsBackend::{snapshot,rollback}
其它路径命令 → route 到 FileSystem → walk → Inode::{readdir_at,metadata,read_at,…}
```

`mtime` 由服务在 `create`/`write_at` 注入 `syscall::time()`。FAT `RDONLY` 忽略写时钟。FAT STAT `mtime=0`（DOS 日期不是 rdtime；0 = 未知，CLOCK-2 已有此语义）。

---

### IPC 命令 → inode 走路

| CMD | cap | 门面 |
|---|---|---|
| `CMD_LS` | FS_READ | `walk` → `readdir_at(0, vis)`。**线格式由服务门面编码**（不是 `Inode`）：每条 `name` + 若 Dir 则 `'/'` + `'\n'`（与今日 `fs_ls`/`tmp_ls` 逐字相同；`find`/`parse_ls_entry` 依赖）。`ls /` **额外合成** `tmp/`、`disk/`（均为 Dir）后再编码 |
| `CMD_STAT` | FS_READ | `walk` → `metadata`（值 0=kind，值 1=size，`[24..32]`=mtime）。`ino` **暂不进协议**（无空闲载荷槽；避免改 CMD）。内部 `ino()` 供 walk/硬链后路/host 测 |
| `CMD_READ` | FS_READ | `walk` → `read_at`；协议仍可用 `read_slice`。允许后端按 offset 只读（FAT），lorefs 仍可整对象 checkout 再切 |
| `CMD_WRITE` | FS_WRITE | 见下方 **create-on-write 算法**。`RDONLY` → `ERR_ROFS`，**先于** create |
| `CMD_MKDIR` | FS_WRITE | 父 `walk` → 父 `create(name, Dir, time)`。父缺 → `ENOENT` |
| `CMD_RM` | FS_WRITE | 父 `unlink`（文件）。目录 → `EISDIR`（与今日 `FsBackend::rm` 同） |
| `CMD_SNAPSHOT` / `ROLLBACK` | FS_WRITE | **不进 Inode** |
| `CMD_MOUNTS` | 无 | 静态表 |
| `CMD_SHUTDOWN` | pm | 退出协议 |

cap 拦截仍在 `handle_fs`，**先于** walk。D40③ 位置不变。

#### CMD_WRITE create-on-write（必须与今日 lore/tmpfs 字节等价）

今日：`FsBackend::write` 路径不存在则插入树条目；tmpfs `existing.or_else(|| 空闲槽)`；协议注释「ENOENT 当 offset≠0 视为空文件再写（创建）」。`walk` 缺路径会 `NotFound`——门面必须在 lookup miss 时 `create`，否则 `touch` / `write` / M2 `/bin` 填充全碎。

```
fn vfs_write(fs, rel, offset, data, mtime):
    if fs.flags().contains(RDONLY): return ERR_ROFS          // FAT：不 create
    let (parent_rel, name) = split_last(rel)                  // "/a/b" → ("/a","b")；"/b" → ("/","b")
    let parent = walk(fs, parent_rel)?                        // 缺父 → ENOENT
    if parent.type_() != Dir: return ENOTDIR
    let file = match parent.lookup(name) {
        Ok(n) if n.type_() == Dir => return EISDIR,
        Ok(n) => n,                                           // 已有文件
        Err(NotFound) => parent.create(name, File, mtime)?,   // 缺则创建（offset=0 / APPEND / N 一视同仁）
        Err(e) => return e,
    };
    let mut old = vec![0u8; file.size() as usize];
    if !old.is_empty() { file.read_at(0, &mut old)?; }
    let new_len = write_apply(&old, offset, data, out).ok_or(InvalidArg)?;
    file.resize(new_len as u64)?;
    file.write_at(0, &out[..new_len])?;
    // 值 0 = data.len()（本次写入字节，与 FS-3 同）
```

`split_last("/")` 非法（不能写根）。lore/tmpfs shim 的 `create(File)` 必须落到今日 `write(path, [], mtime)` / 空槽分配，使 VERIFY write 行逐字。

`ino` 不进 STAT 载荷：今日值 0/1 与 `[24..32]` 已占满常用字段。把 `ino` 塞进值 1 会破坏 `ls -l` size。后继若要 POSIX `stat.st_ino`，另开协议字段（本波不做，避免 CMD 变形）。

### 静态挂载 + 注册表

```rust
pub struct MountSpec {
    pub prefix: &'static str,
    pub name: &'static str,
    pub fs_type: &'static str, // "lorefs" / "tmpfs" / "fatfs"
}

pub const MOUNTS: &[MountSpec] = &[
    MountSpec { prefix: "/tmp",  name: "tmpfs",  fs_type: "tmpfs" },
    MountSpec { prefix: "/disk", name: "fatfs",  fs_type: "fatfs" },
    MountSpec { prefix: "/",     name: "lorefs", fs_type: "lorefs" },
];
```

`FsType::properties`：`tmpfs`/`lorefs` = empty（memory）；`fatfs` = `NEED_DISK`，`create` 时 `disk_id=1`。

最长前缀；`/tmpfoo` 不是 `/tmp`。先 `split_path`。动态 mount Deferred。

`CMD_MOUNTS` 值 0：今日 2，FS-FAT 后 3。`run.sh` lore 锚是子串 `lore status -> / = lorefs, /tmp = tmpfs`。FS-FAT **必须**改 `/bin/lore` 名字列表（今日硬编码两挂载、只用值 0 当计数——不改则变成 `(3 mounts)` 却不提 `/disk`）。改后整行：

```
lore status -> / = lorefs, /tmp = tmpfs, /disk = fatfs (3 mounts)
```

子串前缀仍命中。禁止只改计数不改名字。

---

## lorefs Dual 与虚拟 `ino`

```mermaid
flowchart LR
  subgraph posix [顶层 POSIX 门面]
    VI["虚拟 Inode<br/>lookup / read_at / metadata"]
    Ino["ino 方案见下"]
  end
  subgraph lore [底层 lore 对象 — 不变]
    Tree["整树字节 + TREE_MAGIC"]
    FileObj["文件 = 内容 commit Hash"]
    Br["snapshot/rollback = 分支"]
  end
  VI --> Tree
  VI -->|"read_at 才 checkout"| FileObj
  Ino --> FileObj
  Ino --> Tree
```

底层不变量（本波零变化）：

- 根树 = 当前分支最新 `TREE_MAGIC` 提交；bootstrap/rollback 跳过非树提交。
- 整树 serialize CoW（块级去重，**不是** per-dir Merkle）。
- 文件 = 内容 commit；`stat_meta` / `Inode::metadata` **不 checkout**。
- Dir `object = Hash::ZERO`。
- `reserved=1` + mtime；v0 `reserved=0` 仍可 parse。
- 对象只经 store 既有 IPC。`FsStore` 仍是最小接入面。

顶层：`LoreFs` 持 `Rc<RefCell<FsBackend<StoreIpc>>>`。每个 `LoreInode` 持该 Rc + **规范绝对路径**（根为 `"/"`，其余无尾 `/`）。`lookup("bin")` 在树上找直接子路径。`read_at` 才 `checkout_content`。`create`/`unlink` 转发 `mkdir`/`write`/`rm` 并推进树 tip。`ino()` 调用下面的纯函数，适配器不再复制公式。

### `ino` 方案（具体，带已知偏差）

计算放在 **`lore-store` 导出的纯函数**（`crates/vfs` 依赖被 Key Decision 6 禁止，`fs_semantics` 也不能调 `Inode::ino()`）。适配器一行转发。

```rust
// crates/lore-store/src/fs.rs —— 公开；不依赖 vfs
/// `path` 必须是规范绝对路径：UTF-8，以 `/` 起；除根外无尾 `/`。
/// 根 `"/"` 短路为 1，不参与 blake3。
pub fn virtual_ino(path: &str, kind: EntryKind, object: &Hash) -> u64 {
    if path == "/" { return 1; }
    match kind {
        EntryKind::Dir => {
            // path_bytes = b"/bin"（绝对，含前导斜杠），不是 b"bin"
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"LFDI");
            hasher.update(path.as_bytes());
            let d = hasher.finalize();
            let mut b = [0u8; 8];
            b.copy_from_slice(&d.as_bytes()[..8]);
            0x8000_0000_0000_0000 | u64::from_le_bytes(b)
        }
        EntryKind::File => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&object.as_bytes()[..8]);
            let mut ino = u64::from_le_bytes(b);
            if ino == 0 || ino == 1 { ino ^= 2; }
            ino
        }
    }
}
```

| 节点 | 算法 | 稳定范围 |
|---|---|---|
| 根 `/` | **`ino = 1`** | 恒定 |
| 目录 | `0x8000_0000_0000_0000 \| u64_le(blake3(b"LFDI" \|\| path.as_bytes())[0..8])`，`path` = `"/bin"` | 同路径跨 snapshot/rollback 稳定。**不改树格式** |
| 文件 | `u64_le(content_commit.as_bytes()[0..8])`，若结果为 0 或 1 则 `^= 2` | **同内容对象同 ino**（日后硬链前提）。覆盖写 → 新 commit → **ino 变** |

目录不用内容哈希：Dir object 恒为 ZERO，无法区分。路径 blake3 高位置 1，与文件 ino 名空间分开（文件哈希偶发高位为 1 的碰撞在 POC 规模可忽略；host 测可扫树断言无碰撞）。host 测写在 `tests/fs_semantics.rs`，**只调 `virtual_ino`**，不断言 `Inode`。

**已知 POSIX 偏差（待完善，不假装没有）：**

1. 文件覆盖写后 `ino` 变。真要路径稳定 `ino`，需在树条目里持久化 inode 号（类似 CLOCK-2 加字段）——**改树格式，本波禁止**。硬链落地时再立项。
2. 两份同内容文件共享 `ino`，但协议不暴露 `nlink`。符合「同对象可硬链」的方向，不是完整 POSIX。
3. 目录 rename（今日 lorefs 无 rename）会改路径哈希 ino。`Inode::rename` 对 lore 回 `NotSupported`。

`LoreAdapter` 把 `FsError` 映射到 `VfsError`（今日 `fs_err_code` 原样）。

### 后路缝（不实现）

```mermaid
flowchart LR
  Now["整树字节 + FastCDC"] -.->|"trigger = 大树整树提交成瓶颈"| Merkle["per-dir tree / 目录 Merkle"]
  Now -.-> Tx["提交事务组"]
  StoreB["StoreBackend over blk"] -.-> Tx
  Branch["分支 = snapshot"] -.-> Ds["dataset"]
```

加深走 `FsBackend`/`FsStore`/`StoreBackend`，不改 `Inode` 方法表、不改 CMD 号。

---

## ramfs：真实 inode 树

从 `service_vfs.rs` 抽出，对标 Asterinas `type TmpFs = RamFs`：

| 项 | 值 |
|---|---|
| crate | `ramfs` |
| 挂载名 | `tmpfs`（`MOUNT_TMP`） |
| 节点 | 64（含根），**ino = 槽号 + 1**（根 = 1） |
| 内容 | 8KiB 独立 `mem::Heap` |
| 组织 | 目录 inode 持有子槽列表（可由 `parent` 反转，或 mkdir 时写入）。`lookup` O(children) |
| ENOSPC | 服务层打印 `tmpfs write ENOSPC: arena` 逐字 |
| 时钟 | 调用方注入 `mtime` |
| `FsProperties` | empty（memory） |

`find /tmp -> 3 matches`、HIST-2 `/tmp/.history`、CLOCK-1 tmpfs mtime 非 0：抽出后路径与节点语义必须同构。

---

## 块层：RAM disk 保留 + virtio-blk 第二盘

### 为什么扩 `service-blk` 而不是新服务

- well-known pid / cache 8 槽已满；vfs 已靠 RAM disk stash 才挤进去。
- `service-blk` 映像 R\|X、零 .bss，但 **W 块是 2MiB**，栈只用 16KiB——环与驱动状态进 W 块，**不加 MM 块**，NORMAL 6/8 不动。
- 块设备语义已在 pid 11；FAT 不应再开一套 read/write/size。

hivebase / 内核 **已映射** virtio MMIO 窗口。再插一个 `-device virtio-blk-device` 落在空槽（0–6），**无需改 `sos-kernel`、无需改 hivebase 页表**。

### 协议扩展（blk，不是 vfs CMD）

今日：

```
CMD_READ/WRITE: [4..12]=lba u64, [12..20]=HPA u64, [20..24]=offset u32
CMD_SIZE: 无参 → 块数 + 块大小（RAM disk）
```

追加 **disk_id**（旧客户端 `Message::new` 清零 = 盘 0）：

```
CMD_READ/WRITE: [24..28]=disk_id u32   // 0=RAM disk, 1=virtio-blk
CMD_SIZE:       [4..8]=disk_id u32     // 回复该盘几何
```

未知 disk_id → `ERR_INVALID_ARG`。盘 0 几何与越界（≥65536）逐字不变——blktest 零回归。

GO 今日只有 magic。扩展：

```
[0..4]=GO_MAGIC, [4..12]=W_GPA u64
```

pm 本就知道 blk W 块 GPA（`map_block` a2，D65/PT-5）。**A 恒等窗下数值 = 旧 HPA**；QueuePFN 必须用 GPA，禁止写宿主物理地址（散帧后 HPA≠GPA）。`service-blk` QueuePFN = `(w_gpa + BLK_VIRTIO_OFF) >> 12`。旧 GO 未写 GPA 时 virtio 初始化跳过，盘 1 SIZE/READ → `ERR_INVALID_ARG`。

vfs GO 同样扩 `[4..12]=VFS_HPA`（FS-FAT 落地）。**`VFS_HPA` = `j_mm_alloc` / `vfs_materialize` 的运行期 MM 池块**（`process_create` 源，映射在 `0x40000000`，`.bss`/`FAT_BOUNCE` 住在这里）。**禁止**填 `VFS_RAMDISK_VA` / `0x8A200000`（loader stash：flat ≤ `VFS_IMAGE_LEN`，无活 `.bss`）。两个 GO 点都要发非零池 GPA：`normal_boot` 与 VERIFY `fs_scenario`。见 bounce 方案 (a)。

### virtio-blk 驱动（`crates/virtio-blk`）

对标 `crates/net/src/virtio.rs` 的 **QEMU 11 virt 机 legacy 事实**（Version=1，GuestPageSize + QueueAlign + QueuePFN，无 FEATURES_OK）。crate **零 `.bss`/`.data`**：无 `static mut`；全部驱动状态由调用方提供的 W 块字节（`service-blk` 映像 R|X，`blk_entry.S` 不清 bss）。

**legacy init（QueueSel=0 单队列，QUEUE_CAP=16）：**

1. 扫描 `0x10001000` 起 8 槽 × `0x1000`，`magic==0x74726976 && device_id==2`。Version 必须 =1，否则 DeviceError。**不硬编码槽号**。
2. `Status=0`（reset）→ `ACKNOWLEDGE` → `ACKNOWLEDGE|DRIVER`。
3. `DeviceFeaturesSel=0` 读 HostFeatures；`DriverFeaturesSel=0` **写 0**（无 FEATURES_OK 位）。
4. `GuestPageSize=4096`。
5. `QueueSel=0`；读 `QueueNumMax`，须 ≥ 16；`QueueNum=16`。
6. **`QueueAlign=4`**（QEMU `virtio_queue_update_rings` 以 align 非零为环就绪；写 0 → avail/used 恒 NULL，net 已实测）。
7. `QueuePFN = (w_gpa + DESC_OFF) >> 12`（环基 4KiB 对齐，W 块 `BLK_VIRTIO_OFF=0x10000`）。
8. 清 avail/used idx。
9. `Status = ACK|DRIVER|DRIVER_OK`。读回 DRIVER_OK 位，失败则 DeviceError。
10. **读 config+0 的 u64 LE = 扇区数**（virtio-blk `capacity`）。`CMD_SIZE(disk_id=1)` 的 `nsectors` **只来自该寄存器**，不猜 64MiB/512。

**请求描述符链（每 I/O 三条，与 virtio-blk 规范一致）：**

```
desc[0] hdr:    virtio_blk_req { type: IN=0 / OUT=1 / FLUSH=4, reserved, sector: u64 }  16B, NEXT
desc[1] data:   512B bounce（设备 WRITE 对 IN、READ 对 OUT）
desc[2] status: 1B
```

盘 1 的 bounce **不是**请求方客户端块（那是 vfs 的 CLIENT_HPA，进程退出即回收）。见 FAT 存储面方案 (a)：vfs 把 **`VFS_HPA`（运行期池块）+ `.bss` bounce 偏移** 填进 blk `CMD_READ` 的 HPA/offset。blk 只负责把 512B 搬到调用方给的 GPA——盘 0 仍是 requester 块，盘 1 来自 vfs 的是 **池块**，不是 stash。

轮询 used 环，无中断。盘 1 `CMD_WRITE` 在 FS-BLK/FS-FAT **直接拒绝**（RO 锁）；驱动仍实现 OUT 入口供 `FS-FAT-W`。

W 块布局：

```
0x40400000  栈 16KiB 向下
0x40404100  recv Message
0x40404128  reply Message
0x40404200  virtio 驱动状态（mmio、queue_ready、capacity、avail_idx）——调用方切片，crate 不持 static
0x40410000  virtio 环 + req hdr/status（4KiB 对齐）
其余保留
```

`service-blk` 仍零映像区写入。

### 宿主镜像（FAT32 + LFN）

| 项 | 值 |
|---|---|
| 路径 | `crates/boot/target/disk.img`（gitignore；不进仓库） |
| 大小 | **64MiB** |
| 格式 | **必须**显式 FAT32 + 512B 簇（见下）。默认 `format_volume` 会做成 FAT16 |
| QEMU | `-drive if=none,file=target/disk.img,format=raw,id=fatdisk` `-device virtio-blk-device,drive=fatdisk`（**写在 virtio-net 之后**） |
| 互通 | 宿主 `mount -o loop,ro`（Linux）或 `hdiutil attach -imagekey diskimage-class=CRawDiskImage`（macOS）应看到同一文件 |
| RO 验收 | **宿主写进镜像 → guest `ls`/`cat`**。不是 guest 写 |

rust-fatfs @ `c4b88477` `boot_sector.rs`：`estimate_fat_type(64MiB)` = **FAT16**（`< 512 * MB_64`）。`fat_type=None && bytes_per_cluster=None` 时 `determine_fs_layout` 选 FAT16 + ~2KiB 簇。只在 512B 簇下 64MiB 的数据簇才 ≥ 65525。host 工具 **禁止** 无参 `FormatVolumeOptions::new()`。

```rust
let opts = fatfs::FormatVolumeOptions::new()
    .fat_type(fatfs::FatType::Fat32)
    .bytes_per_cluster(512);
fatfs::format_volume(&mut file, opts)?;
// 立刻断言，失败则拒绝装配：
let fs = fatfs::FileSystem::new(&mut file, fatfs::FsOptions::new())?;
assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);
assert!(FatType::from_clusters(/* BPB total_clusters */) == FatType::Fat32);
```

然后写 LFN 样本：`README.TXT` + 一个 >8.3 名（`LONGNAME.TXT`）。

不碰 RAM disk 低端 stash。盘 0 与盘 1 地址空间完全分离。

**Workspace 可见性（原文 `docs/archive/原始设计文档.md`；2026-08-19 用户重申）**：

1. **FS 层**：文件可见性靠归属 tag（USER / WORKSPACE 标签；「不属于同一工作区的文件不可见」「USER 对不带其标签的文件不可见」）。不是靠给每个 workspace 藏一套挂载表。
2. **物理层**：设备/盘能不能被这个 guest 碰到，由 hivebase G 阶段指定（映射 = 可见，不映射 = 物理不可达）。
3. **顺序**：hivebase 若未指定物理不可达 → 交给权限层 tag。权限层未齐 → **默认都可见**。
4. **POC**：A/B 内核 guest 都映射 virtio MMIO；`/` `/tmp` `/disk` 同表。F2 探针不加本区（它不是 workspace 内核）。cap/tag 过滤另立，本波不做。

---

## fatfs 适配器（只读）

### 依赖

本地参考树 `/Users/lordcasser/workspace/testzone/rust-fatfs` @ `c4b88477b22ca7e5131fbd8891f62a5deaa88e6e`。`CHANGELOG`：**0.4.0 not released**。crates.io 0.3.x 是 `std::io`，禁用。

```toml
# crates/fatfs-blk/Cargo.toml
[dependencies]
vfs = { path = "../vfs" }
fatfs = { git = "https://github.com/rafalh/rust-fatfs", rev = "c4b88477b22ca7e5131fbd8891f62a5deaa88e6e", default-features = false, features = ["alloc", "lfn"] }
```

- `std` / `chrono` / 全部 `log_level_*`：**关**。`DefaultTimeProvider = NullTimeProvider`。
- `lfn`：**开**（Windows/macOS 互通）。`unicode` 默认关。交叉 `llvm-size`/`wc -c`：**fatfs-blk 链进 vfs 后 flat ≤ 180KiB 才允许开 unicode**；硬顶仍是 `VFS_IMAGE_LEN=256KiB`。fatfs `Cargo.toml` 无条件依赖 `log`+`bitflags`（传递依赖，关 log_level 后宏蒸发）。不实现 `log::Log`。

`fatfs::FileSystem::new(storage, FsOptions::new())`（`update_accessed_date` 默认 false）。`IO: ReadWriteSeek` **即使 RO 也要 `Write`**：`BlkStorage::write` → `BlkIoError::ReadOnly`，`flush` → `Ok(())`。debug 构建下 `new` 要求 `seek(Current(0))==0`——`BlkStorage.cursor` 初值 0；**惰性** `FileSystem::new`（第一次 `/disk` 访问，GO 之后 GPA 已到）。

### 存储面 — bounce 方案 (a)（否决挂载时钉死 requester HPA）

vfs **没有**独立 W 块，GO 今日也不带镜像 GPA。把 `client_hpa` 写进长寿 `FileSystem` 会：① GO 时还没有 requester；② 第一个 `/bin/ls` 的块在进程退出后被 MM 回收，后续 `cat` DMA 打到 stale HPA；③ `0xC000` 并非协议保留洞（`STORE_IO` 只到 `0xC000` 不含；`apps/linker.ld` 只断言 `_stack_top < 0x14000`；VERIFY 服务 shell 历史上栈在 `[0x8000,0xC000)`）。

**选定 (a)：** vfs 自有 512B bounce 在**运行映像** `.bss`，vfs GO `[4..12]=VFS_HPA`。

两个地址不得混用（`service_pm.rs` 里是两套符号）：

| 符号 | 值 | 用途 |
|---|---|---|
| `VFS_RAMDISK_VA` | `0x8A200000` | loader stash。flat ≤ `VFS_IMAGE_LEN`，**无活 `.bss`**。只给 `vfs_materialize` 当拷贝源 |
| **`VFS_HPA`** | `j_mm_alloc` / `vfs_materialize` 结果 | **process_create 源**，映射 `0x40000000`。`FAT_BOUNCE` 住在这块。GO 只许填这个 |

`bounce_off = (&FAT_BOUNCE as usize - 0x4000_0000)` 是**运行中** 2MiB 池块内偏移。GO 填 stash 会让 blk 把 512B DMA 进 `0x8A200000`（甚至靠近 echo `0x8A400000`），进程 `.bss` bounce 仍是零 → `/disk` 挂不上或读垃圾。

```rust
// service_vfs.rs .bss —— 不进 heap；位于 VFS_HPA 映射的映像内
#[repr(align(512))]
struct FatBounce([u8; 512]);
static mut FAT_BOUNCE: FatBounce = FatBounce([0; 512]);

// vfs GO（pm 填；与 blk W_GPA 同款）
// [0..4]=GO_MAGIC
// [4..12]=VFS_HPA u64  —— j_mm_alloc / vfs_materialize 的池块
//                        禁止 VFS_RAMDISK_VA / 0x8A200000
// 两个发送点都要：normal_boot + VERIFY fs_scenario

pub struct BlkStorage {
    cursor: u64,          // FileSystem::new 时必须为 0
    disk_id: u32,         // 1
    nsectors: u64,        // 来自 blk CMD_SIZE(disk_id=1) ← virtio capacity
    vfs_hpa: usize,       // GO 的 VFS_HPA，进程期内稳定
    bounce_off: u32,      // (&FAT_BOUNCE as usize - 0x4000_0000) as u32
}
```

blk `CMD_READ(disk_id=1)`：HPA = `VFS_HPA`，offset = `bounce_off`，长度 512。bounce 在运行期 2MiB 池块内，与 requester `CLIENT_HPA` / stash / `PATH_OFF` / `STORE_IO` 无关。

**否决 (b)**（每请求 `Cell<CLIENT_HPA>` + 客户端 `[0xC000,0xC200)`）：要改 `apps/linker.ld` 收紧到 `0xC000`，且每个 `/disk` 客户端（含日后非 shell）都得让出这个洞。AD-3 增长会再踩一次。

不直映射 RAM disk，不直摸 MMIO。LBA 对盘 1 从 0 起。

### FAT inode 身份与 rust-fatfs 生命周期

rust-fatfs 0.4 的 `File<'a, IO, …>` / `Dir<'a, IO, …>` **借用** `fatfs::FileSystem`。`InodeRef = Rc<dyn Inode>` 是 `'static`。禁止把活 `File`/`Dir` 存进 `FatInode`（那是 lifetime 擦除）。

`fatfs::FileSystem` 内部 `RefCell<IO>`，故 `!Sync`。本波必须 `Rc<RefCell<fatfs::FileSystem<BlkStorage>>>`，不能 `Arc`。

```rust
struct FatInode {
    fs: Rc<RefCell<fatfs::FileSystem<BlkStorage>>>,
    rel: alloc::string::String, // 挂载内绝对路径，"/" 或 "/README.TXT"
    first_cluster: u32,
    dirent_abs_off: u32,
    is_dir: bool,
    ino: u64,
}
```

每次 `read_at` / `readdir_at` / `lookup`：**请求期内** `borrow()`/`borrow_mut()`，`root_dir().open_file` / `open_dir` / `iter()`，用完即 drop。身份靠 `rel`（或 `first_cluster`+`dirent_abs_off`）重开，不持有跨请求借用。

```
root:            ino = 1
其它:            ino = ((first_cluster as u64) << 32) | (dirent_abs_off as u64)
空文件(簇=0):    同上，靠 dirent_abs_off 区分
```

FAT32 根有 `root_dir_first_cluster`。LFN 用 `DirEntry::file_name()`。超 `FS_CONTENT_MAX` 的整文件 READ 仍 `ERR_NAMETOOLONG`；部分读按 offset 只取窗口。`write_at` / `create` / `unlink` / `resize`：`ReadOnly`。

错误映射：fatfs `NotFound`→`NotFound`，`CorruptedFileSystem`/`Io`→`Backend`（协议 `ERR_STORE=9`，语义扩成「下层后端」不改号），只读写 → `ReadOnly` → **`ERR_ROFS=11`**。

---

### `service_vfs` 控制流

```mermaid
sequenceDiagram
  participant C as 客户端
  participant V as service_vfs
  participant P as pm
  participant I as Inode
  participant S as store 或 blk

  C->>V: CMD_READ + HPA + path + offset
  V->>P: cap_query FS_READ
  P-->>V: ok
  V->>V: split_path + 最长前缀
  V->>I: fs.root_inode + lookup × N
  V->>I: read_at(offset, buf)
  I->>S: checkout 或 blk CMD_READ disk_id=1（HPA=VFS_HPA 池块，offset=FAT_BOUNCE）
  S-->>I: 字节
  I-->>V: n
  V->>C: DATA + 值0=n
```

---

## API / Interface Changes

### vfs 协议（对外）

| 项 | 变化 |
|---|---|
| CMD 1–10 | **不变** |
| 载荷 | **不变** |
| `read_slice` / `write_apply` | 仍在 `vfs_protocol` |
| `MOUNT_*` | FS-FAT 增 `MOUNT_DISK="fatfs"` |
| `CMD_MOUNTS` 值 0 | 2 → 3（FS-FAT） |
| `ERR_ROFS` | **11**（FS-FAT）。客户端打印名 **`EROFS`**（POSIX）。必须写入 `apps::client::vfs_err_name` 以及 `apps/src/bin/shell.rs` / `service_shell.rs` 两处本地副本。`'D'` 针 = `EROFS`（`/bin/write /disk/x y` 经 `vfs_err_name`） |
| STAT `ino` | **不进载荷**（本波） |

### blk 协议

`CMD_READ`/`WRITE`/`SIZE` 编号不变；尾部 `disk_id` 零兼容。blk GO 带 **W_GPA**；vfs GO `[4..12]` 带 **`VFS_HPA`**（运行期池块，不是 `VFS_RAMDISK_VA`）。

### 旧客户端

整文件 READ、覆盖 WRITE、blktest 盘 0、`find /tmp`、lore 子串：零回归。

---

## Data Model Changes

### lore 树

**零变化。** 无迁移。虚拟 `ino` 纯计算，不落盘。

### ramfs

`TmpNode` 加显式子列表（或 walk 时按 `parent` 过滤，行为等价）。ino = 槽+1。易失，无迁移。

### 宿主镜像

新产物 `crates/boot/target/disk.img` 64MiB FAT32。不进 git。`run.sh` 缺则生成。

### RAM disk

**不切片给 FAT。** stash / echo / LBA 42 原样。

### 服务 `.bss` / W 块

- vfs：`LoreFs`/`RamFs`/`FatFs` 状态进**运行期池块** `.bss`（`VFS_HPA` 映射，与今日 tmpfs 同）。FAT `FileSystem` 对象 KB 级。**`FAT_BOUNCE: [u8; 512]` 也在这块 `.bss`**（方案 a），不进 1MiB heap，不在 stash。
- blk：virtio 状态进 **W 块**；`crates/virtio-blk` 与 `service-blk` 映像仍无 .bss。

---

## Alternatives Considered

### A1. v1 路径型 `VfsBackend` 作为换 FS 边界 — **否决（用户）**

- v1 理由：IPC 已是路径，inode 无消费者。
- 用户：VFS 必须暴露虚拟 Inode（Linux 哲学）；lorefs 内部可以没有 inode 表，但必须向 VFS **合成**；ramfs/FAT 用 inode 组织。路径只是门面。
- 内核日后要消费同一契约。路径 trait 无法平滑升级到 lookup/hardlink。

### A2. 把 Asterinas VFS 整包搬进 `sos-kernel` — **否决**

- 红线：内核零改动、无新 syscall。本波第一消费者是 `service_vfs`。缝写清楚即可。

### A3. v1 16MiB FAT16 @ `0x8B000000` RAM disk — **否决（用户 + 数学）**

- FAT32 下限 65525 簇，32MiB RAM disk 扣 stash 仍不够。
- 用户要宿主可 `mount` 的 FAT32+LFN 镜像，不是 guest 私有 RAM 切片。
- 会覆盖/邻近 `0x8A200000` / `0x8A400000` / LBA 42 的风险被用户直接禁止。

### A4. 新建 disk 服务进程 — **否决**

- cache 槽满；新 pid 挤 VERIFY 槽位；NORMAL 块账 +1。扩 pid 11 是唯一不破装配图的路。

### A5. vfs 直访问 virtio MMIO — **否决**

- 破坏「块设备服务 = 设备形态」（D50）；与 blktest 数据面分叉；vfs 镜像将链入 DMA 环（`.bss` 纪律与 256KiB 上限双重风险）。

### A6. crates.io fatfs 0.3.6 — **否决**

- API 不是 0.4.0 `IoBase`。

### A7. 本波实现 FAT 写 — **否决（用户）**

- 只读先做；互通测试 = 宿主写、guest 读。写登记 `FS-FAT-W`。

### A8. bounce 方案 (b)：每请求 `Cell<CLIENT_HPA>` + 客户端 `[0xC000,0xC200)` — **否决**

- `0xC000` 不是协议保留洞；`apps/linker.ld` 只护到 `0x14000`。AD-3 / HIST / ENV 再涨会再踩。每个 `/disk` 客户端都得让洞。方案 (a) 把 bounce 放进 **`VFS_HPA` 池块** `.bss`，GPA 随 vfs 进程稳定；stash `0x8A200000` 只作 materialize 源。

---

## Security & Privacy Considerations

| 威胁 | 严重度 | 缓解 |
|---|---|---|
| 无 cap 读任意挂载 | 高 | `handle_fs` 先于 walk |
| `/disk` 只读被写穿 | 高 | 三闸：`FileSystem::flags` RDONLY → `ERR_ROFS`；`Inode::write_at` ReadOnly；`BlkStorage::write` ReadOnly。FS-FAT 批次 VFS **不发**盘 1 `CMD_WRITE` |
| 路径逃逸 | 中 | `split_path` 拒 `.`/`..` |
| FAT `\` / LFN 怪名 | 中 | walk 分量已是 `/` 切分；非法名 → `BadPath` |
| disk_id 打到错误盘 | 高 | 盘 0 钳制 LBA&lt;65536；盘 1 钳制 LBA&lt;镜像扇区；客户端不可选任意 MMIO |
| bounce 打到已回收的客户端块 | 高 | 方案 (a)：bounce 在运行映像 `.bss`，GPA = `VFS_HPA`（池块），与 requester 无关 |
| bounce DMA 进 stash `0x8A200000` | 高 | GO **禁止** `VFS_RAMDISK_VA`；`normal_boot` 与 `fs_scenario` 都发非零 `VFS_HPA` |
| virtio QueuePFN 指向宿主 HPA | 高 | 仅用 pm GO 下发的 **W_GPA**；A 恒等窗下数值碰巧等于旧 HPA |
| STAT checkout 盖 `/bin/shell` .text | 高 | lore `metadata` 只读树；FAT STAT 只读目录项 |
| 宿主镜像被 guest 写烂（RO 批次） | 中 | 三闸 + QEMU 仍以 RW 打开文件（virtio-blk 需要）——**威胁残留**：恶意改 vfs 可发盘 1 WRITE。缓解 = blk 侧 RO 开关（GO 标志或 `CMD_WRITE disk_id=1` 直接拒）直到 `FS-FAT-W`。**推荐 FS-BLK 就做盘 1 写拒绝，FS-FAT-W 再打开。** |

无新用户数据类别。镜像在宿主文件，guest 崩溃不丢宿主副本。

---

## Observability

`putstr` + `quiet()`/`clean()`。不引入 `log`。

| 信号 | 门控 |
|---|---|
| 既有 vfs boot / register / lorefs bootstrap | 不变 |
| `tmpfs write ENOSPC: arena` | **逐字**，N1 例外 |
| `service-blk: virtio-blk mmio 0x… DeviceID 2 DRIVER_OK` | `!quiet()`；槽号实测入 PLAN |
| `service-blk: disk 1 size N sectors × 512` | `!quiet()` |
| `fatfs open failed` | 非 quiet |
| `ls /disk -> N entries (fatfs)` | `!quiet()` |
| CapDenied | 始终 |

---

## Rollout Plan

```
FS-ARCH-0  文档
    ↓
FS-VFS     crates/vfs + service_vfs walk 门面
           （lore/tmp 先用薄 inode shim 包住今日实现）
    ↓
    ├─ FS-RAM    抽出真实 inode ramfs
    ├─ FS-LORE   Dual 虚拟 inode + ino 方案
    └─ FS-BLK    virtio-blk + disk_id + disk.img 装配
         ↓
       FS-FAT    RO FatFs + /disk 挂上
         ↓
       FS-FAT-W  仅登记，不实现
```

FS-RAM / FS-LORE / FS-BLK 在 FS-VFS 后可并行。`service_vfs.rs` 会合串行。

**回滚：** 单 PR revert。FS-FAT revert → 两挂载；FS-BLK revert → 盘 1 消失、QEMU 去掉 virtio-blk-device（net 槽位可能回到 7，H 判定需注意——**FS-BLK 必须让 net 继续扫描 DeviceID=1，禁止写死 0x10008000 以外的新硬编码**；H 的 grep `0x10008000` 是 net 设备地址。若 QEMU 把 blk 插到槽 7、net 挤到别槽，**H 判定会碎**）。

**QEMU 槽位风险（R8）= PR 5 merge blocker：** 现 `-device virtio-net-device` 单独存在时 net=槽 7。加 `virtio-blk-device` 后槽分配依赖命令行顺序。**约束：virtio-blk 写在 net 之后**。PR 5 **不得合入**除非 VERIFY 1/1 仍含逐字 `service-net: virtio mmio 0x0000000010008000 magic 0x74726976`，**或**同一 PR 把该 grep 迁成「DeviceID=1 scanned」并写入 PLAN 实现补充事实。禁止「先合再修 H」。

**VERIFY `-smp 1`：** 每批 1/1。FS-VFS/FS-RAM/FS-LORE 不得改 `/tmp` 锚。FS-FAT 只追加 `/disk`。

**体积：** vfs flat 硬顶 `VFS_IMAGE_LEN=256KiB`。FS-FAT 交叉先印 `llvm-size`/`wc -c`；**≤180KiB 才允许开 unicode**，否则保持 LFN-only。blk cache 映像仍须适合 2MiB 槽且无 .bss。

---

## Open Questions

v1 已决（FAT16 vs FAT32、路径 vs inode、RO vs 写、RAM disk vs virtio）**不再列出**。残留：

1. **正式 D 号**：本文用 `FS-ARCH-0`，不抢 D66。
2. **virtio-mmio 实测槽（FS-BLK 2026-08-19）**：blk DeviceID=2 = **槽 6 / `0x10007000`**。net 仍槽 7 / `0x10008000`（H 门禁未迁）。QEMU 两设备从槽尾分配：先 net、后 blk。
3. **FAT 测试面（2026-08-19）**：宿主 `fat-test/` + `fat-root/bin/*` 经 fatimg `--from-dir` 打进 64MiB FAT32 raw（vvfat 直挂 virtio 楔死 VERIFY，不用）。用户数据权威副本改走 raw（STORE-DISK），不再为文件划 guest RAM。
4. **`unicode` feature**：默认关。互通样本若含非 ASCII，FS-FAT 在 flat ≤180KiB 前提下可开。不另立任务。
5. **盘 1 RO 锁开关**：FS-BLK 用「`CMD_WRITE disk_id=1` 直接拒」。`FS-FAT-W` 再打开。不再用 GO 标志位（GO 已占用 `[4..12]`=W_GPA）。
6. **B workspace `/disk`**：MMIO 只给 A。不阻塞本波。

已决、不再列为问题：bounce 方案 (a)；`format_volume` 必须 `fat_type(Fat32)+bytes_per_cluster(512)`；`virtual_ino` 导出 + host 测断言覆盖后 ino 变；`lore.rs` 名字列表必改；`'D'` 针 `EROFS`；`readdir_at` 本波 offset==0 / 非零=跳过 N 条。

---

## References

- ScriptOS `docs/PLAN.md` FS-1..4 / CLOCK-2 / FIND-1 / MEM-4；`docs/ARCHITECTURE.md` D50 / D51 指针 / Task H
- `crates/sos-services/src/lib.rs` `vfs_protocol` / `blk_protocol`
- `crates/sos-services/src/bin/service_vfs.rs`、`service_blk.rs`
- `crates/lore-store/src/fs.rs`、`hash.rs`
- `crates/net/src/virtio.rs`（legacy MMIO 平台事实）
- `crates/boot/run.sh` QEMU 行（`-device virtio-net-device`）
- 参考（只读）：`/Users/lordcasser/workspace/testzone/rust-fatfs` @ `c4b88477…`（`io.rs`、`FileSystem::new`、`format_volume`、LFN `Dir`）
- 参考（只读）：`/Users/lordcasser/workspace/testzone/asterinas/kernel/core/src/fs/vfs/fs_apis/{file_system,inode,registry}.rs`，`fs_impls/ramfs/fs.rs`，`fs_impls/tmpfs/fs.rs`，`fs_impls/ext2/fs_type.rs`（`NEED_DISK`）
- virtio spec：DeviceID blk=2；`virtio_blk_req`
- https://github.com/rafalh/rust-fatfs/issues/81（0.4.0 未发布）

---

## Risks

| ID | 严重度 | 风险 | 缓解 |
|---|---|---|---|
| R1 | 高 | fatfs 0.4.0 git SHA 漂移 | pin `c4b88477…` |
| R2 | 高 | vfs+LFN 超 256KiB | 默认关 unicode；交叉 ≤180KiB 才开 unicode；硬顶 256KiB |
| R3 | 高 | VERIFY / `'D'` `/tmp` 文案漂移 | FS-VFS/RAM/LORE 禁改锚 |
| R4 | 高 | 加 virtio-blk 打乱 net 槽 7，H 判定碎 | 设备顺序；**PR 5 merge blocker = VERIFY 含 0x10008000 或同 PR 迁判定** |
| R5 | 中 | （已否决的 0xC000 洞） | bounce 方案 (a)：vfs `.bss` + GO **`VFS_HPA`**（池块，非 stash） |
| R6 | 中 | `/disk` LS 每扇区 IPC 拖垮串口注入 | 先测；扇区缓存 Deferred |
| R7 | 中 | QEMU 仍 RW 打开 img，guest 可绕过 VFS 写盘 1 | FS-BLK 盘 1 `CMD_WRITE` 拒绝直到 FAT-W |
| R8 | 中 | 见上槽位 | 同 R4 |
| R9 | 低 | 文件 ino 覆盖后变化被当成 bug | 文档 + host 测钉死偏差 |

---

## Key Decisions

1. **D51 方案 C 保持。** `/`=lorefs，`/tmp`=易失 ramfs（挂载名 `tmpfs`），`/disk`=FAT。不抢与 D51 冲突的 D 号。
2. **换 FS 边界 = `FileSystem` + `Inode`（Linux / Asterinas 形）。** v1 路径型 `VfsBackend` 降为 `walk` 便利函数。
3. **lorefs Dual。** 底层内容寻址对象不变；适配器合成虚拟 Inode。ramfs/FAT 用真实 inode 组织。
4. **第一消费者是 `service_vfs`。** `sos-kernel` 本波零改。特质面是内核日后要消费的缝，不在本波搬进内核。
5. **快照/回滚不进 `Inode`。** lore 分支 only。
6. **trait 在 `crates/fs`（`vfs/`）。** `lore-store` 不依赖它。`vfs_protocol` 仍是 IPC owner。后端在 `fs_impls/`，不另开 crate。
7. **`ino` 必做。** 根=1；lore 目录=`blake3(b"LFDI" \|\| b"/bin")` 高位（绝对路径，UTF-8，无尾 `/`）；lore 文件=内容 commit 前 8 字节（覆盖后变化，硬链后路）；ramfs=槽+1；FAT=簇<<32\|dirent 偏移。公式在 `lore_store::virtual_ino`，适配器不复制。STAT 载荷本波不带 `ino`。
8. **不偷 dentry / MountNs / FileLike / VMO / uid-gid-mode。** `crates/vfs` 手工 `FsFlags`，不引 `bitflags`。
9. **FAT = 宿主可见 FAT32 virtio 镜像 ≥64MiB + LFN。** 不是 RAM disk FAT16。`format_volume` **必须** `.fat_type(Fat32).bytes_per_cluster(512)` + host `assert_eq!(fs.fat_type(), Fat32)`。
10. **第二块源扩 `service-blk`（disk_id=1）。** 不新 pid。盘 0 RAM disk 不动。virtio 环进既有 2MiB W 块。QueuePFN 用 **W_GPA**。crate 零 `.bss`。
11. **`/disk` 只读先做。** rust-fatfs 仍 impl `Write`，回 ReadOnly。**`FS-FAT-W` 登记不实现。** 互通 = 宿主写、guest `ls`/`cat`。
12. **fatfs git pin `c4b88477…`，`alloc+lfn`，std/chrono/log_level 关。** unicode 仅当交叉 flat ≤180KiB。
13. **CMD 1–10 不变；`ERR_ROFS=11`，客户端名 `EROFS`。** blk 命令号不变，只加零兼容 `disk_id`。
14. **store 仍是 lore 对象唯一所有者。** STAT 不 checkout。`TREE_MAGIC` / CLOCK-2 不动。
15. **Merkle/tx/池/dataset 只留缝。** 不端口 OpenZFS。不重启 M8，不开 E4-②。
16. **VERIFY `-smp 1` 每批回归；`find /tmp -> 3 matches`；ENOSPC 12000B 文案逐字。**
17. **FAT bounce = 方案 (a)：** vfs 运行映像 `.bss` 512B + vfs GO `[4..12]=VFS_HPA`（`j_mm_alloc` / `vfs_materialize` 池块）。**禁止** `VFS_RAMDISK_VA` / `0x8A200000`。`normal_boot` 与 VERIFY `fs_scenario` 两处 GO 都发非零池 GPA。不钉 requester HPA，不占用客户端 `0xC000`。`fatfs::File`/`Dir` 只在请求内借用；`FatInode` 持路径并重开。
18. **CMD_WRITE 缺路径则 create**（offset=0/APPEND/N 一视同仁），与今日 lore/tmpfs 字节等价。RDONLY 先于 create 回 `EROFS`。
19. **PR 5 merge blocker：** VERIFY 1/1 含 net `0x10008000` 行，或同 PR 迁 H 判定并入档。禁止「先合再修」。

---

## PLAN fold

可直接粘贴进 `docs/PLAN.md` §3（本任务 **不** 编辑 PLAN）。

### Task FS-ARCH-0：原生 FS 决策记录（D51 深化；状态=设计完成 2026-08-19，待登记）

**Implementation Goal**：把 D51 方案 C 写成可执行约束：VFS 契约 = 虚拟 Inode；lorefs Dual；`/disk` = 宿主 FAT32 virtio 镜像；ramfs/fatfs 靠依赖；快照仅 lore 分支；不抢与 D51 冲突的 D 号。只改文档。

**Allowed Change Surface**：`docs/PLAN.md`（本节 + 状态表）；`docs/ARCHITECTURE.md` 决策表 **仅当用户批准 D 号**。不得动任何 crate / `run.sh` / 内核。

**Required Invariants**：D51 三挂载语义不变；PLAN 仍是活权威；syscall 0–12 不动；vfs CMD 1–10 不动。

**Authorized Complexity**：一份决策记录。无代码。

**Forbidden Simplifications**：把本文当已改 PLAN；发明 D66 写入 ARCHITECTURE 而不经用户；把路径型 `VfsBackend` 或 RAM disk FAT16 写成已定实现。

**Dependencies And Ownership**：无代码依赖。owner = 架构师 / PLAN。

**Verification Tier**：文档审阅。无 QEMU。

**Deferred Concerns**：正式 D 号；B 的 `/disk`；FAT 写（见 FS-FAT-W）。

**Reject Conditions**：改内核；改 D51 方案 C；把 OpenZFS 列为本轮实现。

---

### Task FS-VFS：`FileSystem` + `Inode` + 注册表 + 路径走路门面（状态=待批准）

**Implementation Goal**：新增 `crates/vfs`（`no_std+alloc`，**零外部依赖**，手工 `FsFlags`/`FsProperties`）。实现上文 `walk`/`strip_mount`（不是 stub）。`FsType` 注册 lorefs/tmpfs（memory）。`service_vfs::dispatch`：`split_path` → `strip_mount` → `walk` → inode 方法。`CMD_LS` 由**服务**把 `readdir_at` 编成 `name` + 可选 `'/'` + `'\n'`。`CMD_WRITE` 走 create-on-write 算法（缺则 `create(File)`）。lorefs 与 tmpfs **仍在本 bin**，各包一层 inode shim。`CMD_SNAPSHOT`/`ROLLBACK` 仍短路到 `FsBackend`。CMD 号、载荷、`read_slice`/`write_apply`、cap 位置不动。两后端对外行为逐字等价。`readdir_at`：`offset==0` 全量；非零 = 跳过 N 条。

**Allowed Change Surface**：根 `Cargo.toml`；新 `crates/vfs/**`；`crates/README.md` 一行；PLAN 本节+状态表；`service_vfs.rs` dispatch/`fs_*`/`tmp_*` 接线；`vfs_protocol` **仅注释**。不得动：syscall、shared、内核、hivebase、CMD 编号、lore-store 树格式、`FsBackend` 签名、tmpfs 64/8KiB、`run.sh` 既有锚、apps。

**Required Invariants**：① syscall 0–12 与 CMD 1–10 不动；② VERIFY FS 段逐字（ENOSPC 文案、lorefs CoW、CapDenied pid）；③ `'D'` `find /tmp -> 3 matches` 恰 1（依赖 LS `name/`+`\n`）；④ lore 子串锚；⑤ `ls /` 仍合成 `tmp/`；⑥ STAT 不 checkout；⑦ NORMAL 6/8；⑧ `touch`/`write` 缺文件仍创建。

**Authorized Complexity**：一个小 crate + shim + if/else 改走路 + 一段 create-on-write。无新 syscall/命令/dentry/dyn 池/`ino` 协议字段/`bitflags` crate。

**Forbidden Simplifications**：把 VFS 搬进内核；把 snapshot 塞进 `Inode`；改挂载名；顺手抽 ramfs / 链 fatfs / 开 virtio-blk；引入 fd 表。

**Dependencies And Ownership**：依赖 FS-ARCH-0。owner = `crates/vfs` + `vfs_protocol`。`service_vfs` 消费。

**Verification Tier**：`cargo test -p vfs`（`walk`/`strip_mount` / 默认 ENOTDIR / 假 FS / 拒 `..`）；lore-store + sos-services lib；riscv 交叉；VERIFY `-smp 1` 1/1；`'D'` `/tmp` 锚。

**Deferred Concerns**：抽出 ramfs；虚拟 inode 深化；`/disk`；动态 mount；STAT 载荷带 `ino`。

**Reject Conditions**：VERIFY 漂移且不能归因 rotate 切行；改内核/syscall/CMD；STAT checkout；ENOSPC 文案变化。

---

### Task FS-RAM：inode 组织的 `crates/ramfs`（状态=待批准）

**Implementation Goal**：把 tmpfs 抽到 `crates/ramfs`：真实 inode 表，目录持有子节点，`ino=槽+1`，`impl FileSystem+Inode`。服务只留 ENOSPC 文案与 cap/协议。挂载名 `tmpfs`。

**Allowed Change Surface**：新 `crates/ramfs/**`；根 `Cargo.toml`；`service_vfs.rs` 删内联 tmpfs；`mem/README.md` 一行；PLAN / crates/README。不得动：8KiB、64 节点、ENOSPC 锚、`HEAP_SIZE`、syscall、lorefs、`MOUNT_TMP`、find。

**Required Invariants**：写 12000B → 同一 ENOSPC 行；`/tmp/note.txt` 往返；64 inode；`find /tmp -> 3 matches` 恰 1；HIST-2；tmpfs mtime 非 0。

**Authorized Complexity**：搬迁 + 目录子列表 + `impl Inode`。无新命令、无并堆。

**Forbidden Simplifications**：并进 1MiB 堆；改挂载名为 `ramfs`；放松 64/8KiB；无限 hashmap。

**Dependencies And Ownership**：依赖 FS-VFS。owner = `crates/ramfs`。

**Verification Tier**：`cargo test -p ramfs`（节点满/arena 满/`ino` 稳定）；交叉 vfs；VERIFY 1/1；`'D'` `/tmp`。

**Deferred Concerns**：ramfs 迁出 vfs 镜像块；swap。

**Reject Conditions**：ENOSPC 文案变；`find /tmp -> 3 matches` 漂移；VERIFY 漂移。

---

### Task FS-LORE：虚拟 inode 门面（非 ZFS；状态=待批准）

**Implementation Goal**：`LoreFs`/`LoreInode` 合成虚拟节点：`lookup` 走树，`metadata` 不 checkout，`read_at` 才 checkout。在 **`lore-store` 导出 `pub fn virtual_ino(path, kind, object) -> u64`**（规范绝对路径：`"/"`→1；目录=`b"LFDI"||b"/bin"`；文件=commit[:8]）。适配器一行转发。`fs.rs` 头注释写后路 trigger。树格式、`TREE_MAGIC`、CLOCK-2、store 协议不动。snapshot/rollback 仍只经 `FsBackend`。`lore-store` **不**依赖 `vfs`。

**Allowed Change Surface**：`lore-store/src/fs.rs`（`virtual_ino` + 注释）；`tests/fs_semantics.rs`（只测纯函数：同内容同 ino、覆盖后 ino 变、同路径目录 rollback 后 ino 不变）；`service_vfs.rs` Dual 适配器；PLAN。不得动：序列化布局、store 协议、syscall、ramfs、fatfs、M8、E4-②。

**Required Invariants**：`fs_semantics` 全绿（含 `virtual_ino`）；snapshot/rollback VERIFY；`reserved=1` mtime；v0 可 parse；AD-3。

**Authorized Complexity**：一个纯函数 + 虚拟 inode 包装。零新对象类型、零树字段、零 `vfs` 依赖。

**Forbidden Simplifications**：开始写目录 Merkle；STAT checkout；改 `TREE_MAGIC`；把 `ino` 塞进 STAT 值 1。

**Dependencies And Ownership**：依赖 FS-VFS。owner = `lore-store`（语义）+ `service_vfs`（门面）。store 仍是对象唯一所有者。

**Verification Tier**：lore-store host；VERIFY snapshot/rollback；`'D'` `d 0 bin @[1-9]`。

**Deferred Concerns**：树内持久 ino；硬链 `nlink`；per-dir Merkle；tx；BlkBackend 池；dataset。

**Reject Conditions**：树格式变化；新 store 命令；ZFS 实现；动 M8 / E4-②。

---

### Task FS-BLK：virtio-blk 第二盘 + 镜像装配（状态=待批准）

**Implementation Goal**：`crates/virtio-blk` legacy 驱动（**零 `.bss`/`.data`**，状态全在调用方 W 块切片）。init 按本文 10 步抄 net：reset→ACK→DRIVER、Features 写 0、GuestPageSize=4096、QueueSel=0、QueueNum=16、**QueueAlign=4**、QueuePFN=`(W_GPA+0x10000)>>12`、DRIVER_OK、**config+0 u64 = capacity**。3 描述符链 hdr+data+status。`service-blk`：盘 0 逐字不变；盘 1 = virtio-blk。`disk_id` 零兼容。GO `[4..12]=W_GPA`。盘 1 `CMD_WRITE` **拒绝**。`run.sh`：64MiB 零文件 + `-device virtio-blk-device` **写在 net 之后**。hivebase / 内核 / syscall 零改。

**Allowed Change Surface**：新 `crates/virtio-blk/**`；`service_blk.rs`；`blk_protocol`（disk_id / GO W_GPA / 盘 1 几何）；`service_pm` GO 填 W_GPA；`run.sh` QEMU 行 + 零镜像；`blktest` 不得改语义；PLAN / crates/README。若 H 的 `0x10008000` 碎：**只许在本任务**把 grep 改为扫描语义并写实现补充事实。不得动：syscall、内核、hivebase 页表、vfs CMD、RAM disk 几何、LBA 42、cache 槽、net 驱动源码。

**Required Invariants**：① blktest byte-exact + OutOfRange + size（盘 0）；② NORMAL 6/8；③ blk 映像与 `virtio-blk` crate 仍无 .bss；④ **VERIFY 1/1 含 H `0x10008000` 行，或本任务已迁判定**；⑤ 盘 1 WRITE → 结构化拒绝；⑥ 盘 1 SIZE = config capacity；⑦ 不覆盖 `0x8A200000` / `0x8A400000`。

**Authorized Complexity**：一个无 static 的驱动 crate + blk 分盘 + GO 8 字节 + QEMU 两行。无新 pid、无新 MM 块、无 FAT 解析。

**Forbidden Simplifications**：新 disk 服务；vfs 直摸 MMIO；硬编码槽号；盘 1 复用 RAM disk LBA；打开盘 1 写；QueueAlign=0；用 HPA 而不是 GPA 填 QueuePFN。

**Dependencies And Ownership**：可与 FS-VFS 并行（文件树：blk vs vfs）。owner = `virtio-blk` + `blk_protocol`。

**Verification Tier**：host 环布局测（对标 net）；交叉 blk（`nm`/size 确认无 .bss）；**VERIFY 1/1 含 H 是合入门禁**；`'D'` blktest。盘 1 SIZE 证据行。

**Deferred Concerns**：FAT 超块（FS-FAT）；盘 1 写（FS-FAT-W）；B 的 MMIO。

**Reject Conditions**：blktest 回归失败；**H net 槽判定碎且本 PR 未修**；加了 MM 块导致 6/8 破；改内核；crate 引入 `.bss`。

---

### Task FS-FAT：FAT32+LFN 只读适配 + `/disk`（状态=待批准）

**Implementation Goal**：`crates/fatfs-blk`：`BlkStorage` → blk `disk_id=1`，bounce = vfs `.bss` `FAT_BOUNCE` + vfs GO `[4..12]=VFS_HPA`（`j_mm_alloc`/`vfs_materialize` 池块，**禁止** `VFS_RAMDISK_VA`）。`FatInode` 持 `Rc<RefCell<fatfs::FileSystem<BlkStorage>>>` + `rel`，每次 `read_at`/`readdir_at` 重开（不存 `File`/`Dir`）。`flags=RDONLY`。host `fatimg`：**`FormatVolumeOptions::new().fat_type(Fat32).bytes_per_cluster(512)`** + `assert_eq!(fs.fat_type(), Fat32)`，再写 `README.TXT` + LFN 名。静态表加 `/disk`。`CMD_MOUNTS`=3。`ls /` 合成 `disk/`。WRITE/MKDIR/RM → `ERR_ROFS=11`，客户端打印 **`EROFS`**。mtime=0。`/bin/lore` **必须**打印 `, /disk = fatfs`。互通：宿主写 → guest `ls`/`cat`。

**Allowed Change Surface**：新 `crates/fatfs-blk/**`（含 host bin `fatimg`）；根 `Cargo.toml`/`Cargo.lock`；`vfs_protocol` `MOUNT_DISK`/`ERR_ROFS`；`service_vfs.rs` 挂表 + 只读闸 + `ls /` 合成 + `FAT_BOUNCE` + 惰性 `FileSystem::new`；`service_pm` **两处** vfs GO（`normal_boot` + VERIFY `fs_scenario`）填 **`VFS_HPA`**（非 stash）；`apps/src/lib.rs` `vfs_err_name` + `apps/src/bin/shell.rs` + `service_shell.rs` 加 `EROFS`；**`lore.rs` 名字列表必改**；`run.sh` 格式化 + **追加**判定（针 `EROFS`、`cat /disk/README.TXT`、`llvm-size`/`wc -c`）；`normal_retry.sh` 可选；PLAN。不得动：syscall、内核、store、lore 树、tmpfs 契约、CMD 号、`VFS_IMAGE_LEN` 上限、盘 0、`apps/linker.ld` 的 `0x14000` 断言（不收紧到 `0xC000`）。

**Required Invariants**：① VERIFY/`'D'` `/tmp` 锚不动；② lore 子串仍命中且整行含 `/disk = fatfs`；③ guest `cat /disk/README.TXT` 与镜像一致；④ `/disk` WRITE 打印 `EROFS`（码 11）；⑤ bounce 在 **`VFS_HPA` 池块** 内，不碰 requester PATH/DATA、不碰 stash；⑥ vfs flat ≤ 256KiB（开 unicode 前 ≤180KiB）；⑦ NORMAL 6/8；⑧ blktest 不回归；⑨ 镜像 `fat_type()==Fat32`；⑩ **`normal_boot` 与 `fs_scenario` 两处 GO `[4..12]` 均为非零 `VFS_HPA`，且 ≠ `VFS_RAMDISK_VA`**。

**Authorized Complexity**：适配 crate + 预置 FAT32（显式 options）+ 挂表 + 错误码 11 + GO 8 字节。无 guest 写、无新 MM 块、无客户端 0xC000 洞。

**Forbidden Simplifications**：vendor 整树；0.3.6；RAM disk 切片当 FAT；无参 `FormatVolumeOptions::new()`（会得到 FAT16）；钉 requester HPA；**GO 填 `VFS_RAMDISK_VA` / `0x8A200000`**；只改一处 GO；把 `File`/`Dir` 存进 `FatInode`；开 `log_level_*`/`std`/`chrono`；改 ENOSPC 文案；lore.rs 只改计数不改名字。

**Dependencies And Ownership**：依赖 FS-VFS + FS-BLK。owner = `fatfs-blk` + `vfs_protocol` disk 常量。

**Verification Tier**：host：`format_volume` 后 `fat_type()==Fat32` + LFN `readdir`；交叉印 `wc -c` vs 180KiB/256KiB；VERIFY 1/1；`'D'` `cat /disk/README.TXT` + `EROFS` + LFN 名 `ls` 可见 + `lore status` 含 `/disk = fatfs`。

**Deferred Concerns**：guest 写 = FS-FAT-W；unicode（体积门后）；扇区缓存；FAT readdir cookie；B `/disk`；>15872 流式。

**Reject Conditions**：VERIFY/`find /tmp` 漂移；镜像实际是 FAT16；flat 超 256KiB 却偷改上限；stash/LBA 42 被碰；引入 logger；bounce 用 requester HPA；**任一 vfs GO 携带 `VFS_RAMDISK_VA` / `0x8A200000` 或零**。

---

### Task FS-FAT-W：guest FAT 写（**登记，不实现**）

**Implementation Goal**：打开盘 1 写闸：`BlkStorage::write` 真写；`FatInode::write_at/create/unlink/resize` 走 rust-fatfs；blk 去掉盘 1 `CMD_WRITE` 拒绝；脏标志/sync 策略。互通反向：guest 写 → 宿主 `mount` 可见。

**Allowed Change Surface**：待立项时写。本波 **禁止改代码**。

**Required Invariants**：待立项。至少：RO 判定改为可写后的新锚；VERIFY `/tmp` 仍不动。

**Authorized Complexity**：待立项。不得顺手做 Merkle/M8。

**Forbidden Simplifications**：在 FS-FAT 里「顺便」打开写。

**Dependencies And Ownership**：依赖 FS-FAT。未批准前无 owner 施工权。

**Verification Tier**：待立项（宿主 mount 往返）。

**Deferred Concerns**：fdisk 多分区；FAT12/16 混挂。

**Reject Conditions**：未经独立批准在本波实现。

---

## PR Plan

每条独立可审、可合。

### PR 1 — `docs: FS-ARCH-0 inode VFS + virtio FAT32 decisions`

- **Files**：`docs/PLAN.md`（fold + 状态表）；可选 `ARCHITECTURE.md`（用户批 D 号后）
- **Dependencies**：无
- **Description**：登记本文 fold。无代码。

### PR 2 — `vfs: FileSystem + Inode + FsType + path-walk facade`

- **Files**：`Cargo.toml`；`crates/vfs/**`（含真实 `walk`/`strip_mount` + host 测）；`service_vfs.rs`（shim + create-on-write + LS `name/`+`\n`）；`vfs_protocol` 注释；`crates/README.md`
- **Dependencies**：PR 1
- **Description**：FS-VFS。行为与今日两后端等价（含缺文件 WRITE 创建）。`cargo test -p vfs` + VERIFY 1/1。

### PR 3 — `ramfs: real inode tree extract`

- **Files**：`crates/ramfs/**`；`service_vfs.rs`；`mem/README.md`
- **Dependencies**：PR 2
- **Description**：FS-RAM。ENOSPC / `find /tmp -> 3 matches` / HIST-2 零漂移。

### PR 4 — `lorefs: virtual_ino + Dual facade`

- **Files**：`lore-store/src/fs.rs`（`pub fn virtual_ino`）；`tests/fs_semantics.rs`（纯函数断言）；`service_vfs.rs` `LoreFs`/`LoreInode`（转发 `virtual_ino`）
- **Dependencies**：PR 2（可与 PR 3 并行）
- **Description**：FS-LORE。无树格式变化。不给 `lore-store` 加 `vfs` 依赖。

### PR 5 — `blk: virtio-blk disk_id=1 + W-block rings`

- **Files**：`crates/virtio-blk/**`（无 static；init/QueueAlign=4/capacity/3-desc）；`service_blk.rs`；`blk_protocol`；`service_pm` GO W_GPA；`run.sh` QEMU 设备行（零文件即可）
- **Dependencies**：无 vfs 依赖；与 PR 2–4 并行
- **Description**：FS-BLK。盘 0 逐字；盘 1 SIZE=capacity；盘 1 WRITE 拒绝。**Merge blocker：VERIFY 1/1 含 `0x10008000` 行，或本 PR 迁 H 判定并入档。禁止后补。**

### PR 6 — `fatfs: FAT32 format options + RO /disk + vfs bounce`

- **Files**：`crates/fatfs-blk/**`；host `fatimg`（`.fat_type(Fat32).bytes_per_cluster(512)` + assert）；`run.sh` format + `wc -c` + 判定；`vfs_protocol` `MOUNT_DISK`/`ERR_ROFS`；`service_vfs.rs` 挂表 + `FAT_BOUNCE` + 惰性 mount；`service_pm` **两处** vfs GO 填 `VFS_HPA`（禁止 stash）；`apps` `vfs_err_name`/`shell.rs`/`service_shell.rs`；**`lore.rs` 必改名字列表**
- **Dependencies**：PR 2 + PR 5
- **Description**：FS-FAT。宿主写、guest 读。`EROFS` 针。vfs ≤256KiB（unicode 前 ≤180KiB）。镜像必须测出 FAT32。

### PR 7 — `docs: register FS-FAT-W only`

- **Files**：`docs/PLAN.md` FS-FAT-W 节（若 PR 1 已含则可省略）
- **Dependencies**：PR 1
- **Description**：写路径只登记。无实现代码。
