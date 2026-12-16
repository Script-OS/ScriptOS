# 存储架构：Lore 持久卷与 WorkspaceOverlay

## 1. 一个工作区的两层存储

A、B 两个持久交互 Workspace 各有独立的 VirtIO Lore 卷（初始 32 MiB，支持按需动态扩容至任意容量并自动重平衡双区）；通过 `ws create` 动态创建的交互式 Workspace（`ws 2+`）各自从私有 32 MiB RAMDISK 切出独立 24 MiB Lore 卷（`DISK_STORE`，49,152 扇区）与 8 MiB `DISK_RAM`。`service-store`（PID 4，4 KiB W^X 受监督 PIE）用 FastCDC 分块，用 BLAKE3 对块、清单和提交寻址。同一卷里的不同文件、版本和分支可引用同一份对象；跨 Workspace 或跨物理节点/跨 QEMU 实例的同步通过离线 `SOSARC\0\x01` 归档、同机 32B 信箱实时增量 CAS 同步（`lore sync serve-ws / pull-ws`）或基于常驻 `service-net`（PID 8）的跨机 L2 实时增量 CAS 同步（`lore sync serve-net / pull-net`）完成。跨 Workspace 共用的物理字节来自启动时映射一次的只读包与服务镜像。[Cordis 预装包](security-and-ipc.md#3-cordis-预装包多版本-realm-与包源租户治理)

`service-vfs`（PID 6，4 KiB W^X 受监督 PIE）在当前分支的已提交根上挂载 `WorkspaceOverlay`，读取目录索引，按需检出文件内容。文件修改先保存在内存中。`lore commit` 或 `snapshot <branch>` 会把修改写入本卷并推进分支；关机或 `service-vfs` 发生故障触发服务监督树原槽重生时，尚未提交的 Overlay 内存增量与易失 `/tmp` 草稿会被干净丢弃，已提交的 Lore 分支 tip 与 `/data`、`/safe`、`/trash`、`/shadow` 持久数据 100% 完好重挂载。

```mermaid
flowchart BT
    CAS["本 Workspace 的 Lore 卷（块、树、提交与分支指针）"]
    SNAP0["基线快照 S0 (ObjectId)"]
    WSA["Workspace Overlay\n(可写 Delta: File / PutRef / Dir / Whiteout)"]
    BR1["分支或远端影子快照 B1"]

    SNAP0 --> CAS
    BR1 --> CAS
    WSA -->|"零拷贝只读回退"| SNAP0
    WSA -.->|"lore commit / snapshot 写入脏块"| CAS
    BR1 -.->|"lore merge b1 (.lww 确定性合并)"| WSA
```

## 2. `WorkspaceOverlay` 核心机制与在线运维（`lore` 命令）

`WorkspaceOverlay`（`crates/lore-store/src/overlay.rs`）同时用于宿主测试和 `service-vfs`。

1. **切换分支（`lore checkout <branch>` / `rollback <branch>`）**
   挂载目标分支的目录索引，清空增量表，并在卷上记下活动分支。下一次开机或 VFS 监督重生时从该分支恢复。
2. **四态增量表（含零拷贝 `PutRef`）与 Whiteout 墓碑**
   每个增量条目属于 `File { data, mtime }`、`PutRef { object, size, mtime }`（零拷贝指向共享 CAS 既有内容修订，读取按需检出、提交 0 新增文件块）、`Dir { mtime }` 或 `Whiteout`。读取与 `stat_ino_hash` 遵循严格的上层优先短路；`rm` / `rm -r` 通过写入 `Whiteout` 墓碑遮蔽基线文件或子树。
3. **显式提交、分支管理、GC 双区压缩与模板初始化（W2 + Foundation 2）**
   - `lore status` / `lore branches`：查看当前分支、未提交脏条目数、基线根前缀、实时卷/双区扇区用量（`volume: <used>/<arena> KiB (total <total> KiB, arena <id>, live <n> objs)`）及活动分支清单；
   - `lore gc`：触发可达根集 Mark-and-Sweep CAS 垃圾回收与崩溃安全双区乒乓压缩，回收已删除/清除分支与被覆盖历史版本的死对象并输出回收对象数、字节数、扇区前后对比及翻转后的活跃区号；
   - `lore commit` / `lore discard`：显式将增量刷入本卷或 O(1) 清空未提交修改；
   - `lore init <full-copy|shared-base|seed-copy> <template> <target> [seed-prefix]`：支持从模板分支零拷贝共享基线（0 新增 CAS 对象）、全量物化独立 `seq = 1` 根提交，或按前缀（默认 `/seed`）仅提取种子文件创建新工作区分支。
4. **父子 Fork、零拷贝文件移交与 `.lww` 合并（W3）**
   - `lore fork <child>`：调用 `WorkspaceOverlay::fork()` 在保留父侧未提交脏增量的同时将子快照发布为独立子分支（不推进父分支 tip）；
   - `lore handoff <src-branch>:<src-path> <dst-path>`：以 `OverlayDelta::PutRef` 零拷贝跨分支移交文件（0 新增内容块，保留 `/safe` 租约与只读挂载防线）；
   - `lore merge <branch>`：对比目标分支树与基线快照提取语义变更集（零拷贝 `PutRef` 暂存），冲突路径按 `(mtime, workspace_id)` 执行 `.lww`（Last-Write-Wins）无锁确定性裁决。
5. **只读 `/trash` 回收站与持久清除（W5）**
   - `lore trash <list|delete <branch>|restore <name> [dst]|purge <name>>`：将非活动、非 `main` 分支按“先写 `trash/<name>`、再删原名”的崩溃安全顺序归档至只读回收站，支持直接经 `/trash/<name>/...` 读取单文件、恢复为活动分支或永久清除。
6. **应用级同步标记、离线归档、跨 VM 信箱与跨 QEMU 网络增量 CAS 同步（D2 + D3 + L2 Net Sync）**
   - `lore sync mark <path> <sync|local-only>` / `class <path>` / `list`（及双轨 SDK `sos_app::fs::{set_sync_class, get_sync_class}`）：按最长前缀匹配管理路径同步分类（子路径可显式覆盖父目录规则），并持久化为 Lore 追加日志中的 `SYNC_MARKER = 5` 记录；`/pkg` 及 `/pkg/@src/...` 私有包安全底层永远排除在同步之外；
   - `lore archive export <dst-path> [branch]` / `import <src-path> <target-branch>`：生成或导入便携 `SOSARC\0\x01` 离线归档包（可直写 FAT32 `/mnt/disk/*.sosa`），导出剔除 `LocalOnly` 与 `/pkg*`，导入前逐对象验证域分离 BLAKE3 哈希与树闭环完整性并按 CAS 自动去重；
   - `lore sync export-delta <src> <base> <dst>` / `import-delta <src> <target>`、`lore sync serve-ws <peer-ws> [branch]` / `pull-ws <peer-ws> <target-branch>`、**`lore sync serve-net [branch]` / `pull-net <target-branch>`** 与 `lore shadow <list|mount|drop>`：仅序列化相对基线/对端缺失的 BLAKE3 CAS 对象为 `SOSDLT\0\x01` 增量包。三阶段握手协议（`MSG_ADVERTISE` → `MSG_WANT` → `MSG_DELTA`）既可经同机 `hivebase` 32B 跨工作区信箱（`serve-ws` / `pull-ws`）实时运行，也可经本工作区常驻 `service-net`（`ETHERTYPE_LORE_SYNC = 0x88B6`，带会话 ID、序号确认与超时重传，`crates/boot/test-udp-sync.sh` 双 4 核 QEMU UDP 隧道实测验证）跨独立机器/QEMU 实例增量同步，导入为只读影子分支 `shadow/<name>`（实时挂载于 `/shadow/<name>`）并配合 `lore merge shadow/<name>` 执行 `.lww` 确定性收敛。

## 3. 原生七根命名空间与空间隔离（`ADR-T2`）

每个 Workspace 收束为正交的七类原生根视图（`/bin`、`/app`、`/deps`、`/data`、`/safe`、`/tmp`、`/mnt`）及只读辅助视图（`/pkg`、`/trash`、`/shadow`），彻底移除遗留 `/disk` 根挂载与 Unix FHS 杂糅目录：

| 空间路径 | 底层载体 | 访问控制与持久性语义 |
|---|---|---|
| **`/bin`（命令与动作视图）** | 共享只读命令镜像 + `ActionView` 动态投影 | 各 Workspace 从同一份镜像读取 55 个封存 4 KiB W^X PIE 系统命令，并叠加 `pkg action` 发布的动态动作（指向活跃包或零包装进程的类型化 RPC 描述符 `#!action rpc <iface>.<op>`）。 |
| **`/app`（当前包只读根）** | `appfs`（按调用进程包实例上下文） | 对正在运行的包进程暴露自身只读 `/app/manifest` 与 `/app/payload`（内禀只读）；非包主体（如 Shell）下为空只读目录，写操作恒返 `EROFS`。 |
| **`/deps`（直接依赖投影）** | `depsfs`（经 `CMD_QUERY_PKG_DEPS` 解析） | 仅向运行包暴露其清单显式声明的**直接依赖** `/deps/<alias>/{manifest[,payload]}`，严格隐藏传递依赖与同工作区无关活跃包（访问返回 `ENOENT`）。 |
| **`/data`（常规持久工作空间）** | `/`（LoreFS + `WorkspaceOverlay`） | 受 `CAP_FS_READ` / `CAP_FS_WRITE`（及 `PathPrefix` 作用域）管控，支持增量草稿、`lore init / fork / handoff / sync / archive / commit / discard / merge` 与快照回滚。 |
| **`/safe`（受保护高敏空间）** | `/` 受控高敏子树 | 默认拒绝访问（`CapDenied`）；须经 `caps grant-safe` 或 `caps grant-pkg-safe` 授予时限 `CAP_SAFE_ACCESS` 租约，包实例按 `(source, name)` 严格隔离。 |
| **`/tmp`（纯瞬态草稿空间）** | `ramfs` 有界内存树 | 临时文件与包实例引用计数内存树；不进入 `WorkspaceOverlay` 快照与同步，随实例清空、Workspace 销毁或 `service-vfs` 监督重生自然清零。 |
| **`/mnt`（显式外部卷挂载）** | `mntfs` -> `/mnt/disk`（`fatfs` FAT32） | `/mnt` 根只读列举外部卷 `disk/`；`/mnt/disk` 承载宿主交换文件、Shell 历史 `/mnt/disk/.history`、`*.sosa` 归档及测试脚本。受限包主体（`pkg_id != 0`）必须持有显式 `GrantScope::PathPrefix("/mnt...")` 授权方可访问。 |
| **`/pkg` / `/trash` / `/shadow`** | 只读包目录与只读 Lore 分支视图 | `/pkg` 按 Realm 与包源分层暴露活跃包；`/trash` 与 `/shadow` 分别提供归档分支与远端增量同步影子分支的只读浏览（写操作恒返 `EROFS`）。 |

通过 `/pkg` 启动的应用共用本 Workspace 的 `/data`，并看到按包身份划分的 `/safe/<包名>` 和 `/tmp/<包名>`。前者受包专属时限租约保护，后者在同名包的最后一个活动实例退出时回收。普通工具的同名路径有独立内容。[包的文件空间与授权](security-and-ipc.md#包的文件空间与授权)

## 4. 五对象解耦 VFS 引擎与存储服务数据面纪律

`crates/fs/src/vfs/` 与 `crates/sos-services/src/bin/vfs/` 参考 Linux VFS 与现代 Rust 用户态 OS 实现了五层正交解耦，同时保持 `sos-kernel` 26 个系统调用零改动：

1. **五对象解耦 VFS 核心（`crates/fs/src/vfs/`）**
   - **`SuperBlock` (`FileSystem` + `StatFs` + `FsFlags`)**：统一挂载级属性（`RDONLY`、`VOLATILE`、`SYNTHETIC`、`VERSIONED`）与 `statfs` 容量/对象统计；各后端（`LoreFs`、`LoreBranchViewFs`、`RamFs`、`FatFs`、`ImageFs`、`AppFs`、`DepsFs`、`SubtreeFs`、`SyntheticRootFs`）全部实现同一接口，消除硬编码路径分支路由。
   - **`MountNamespace` & `SubtreeFs`**：按主体动态装配挂载命名空间。普通会话挂载 `/`（`LoreFs`）、`/tmp`（工作区 `RamFs`，`256 KiB`）、`/bin`、`/pkg`、`/app`、`/deps`、`/mnt`、`/mnt/disk`（按需探测缓存 `FatFs`）、`/trash` 与 `/shadow`（`LoreBranchViewFs`）；受限包主体（`pkg_id != 0`）不挂载 `/`、`/bin`、`/pkg`、`/trash`、`/shadow`，仅经 `SubtreeFs`（写时惰性物化父目录）绑定挂载 `/data`、`/safe/<own>` 与包私有 `/tmp/<own>`，越出七根围栏自动返回 `ERR_CAP_DENIED`。`MountNamespace` 统一负责最长前缀匹配、子挂载点目录合成、`EROFS`/`EXDEV` 集中拦截与目录自包含环检测。
   - **`Inode` & `WorkspaceOverlay` 原生原语**：彻底解耦 `write_at` 与 `truncate`，补齐 `unlink`、`rmdir`（非空返 `ERR_NOTEMPTY`）与同挂载原子 `rename`（`LoreFs` 基于 `PutRef` 零拷贝移动文件与目录子树；跨挂载返 `ERR_XDEV`，由 `/bin/mv` 自动回退流式复制删除）。
   - **有状态 `OpenFile`、每进程 `FdTable` 与受控运行时动态 `mount` / `umount`**：支持 `CMD_OPEN` / `CMD_CLOSE` / `CMD_FD_READ` / `CMD_FD_WRITE` / `CMD_FD_SEEK` / `CMD_FD_STAT` / `CMD_FD_TRUNCATE` 及 `CMD_MOUNT(54)` / `CMD_UMOUNT(55)` / `CMD_LIST_MOUNTS(56)`。Shell 内建 `mount` 与 `umount` 支持在 `/mnt/<name>` 动态挂载有界配额 `ramfs` 或 `SubtreeFs` 目录绑定挂载（`ro`/`rw`，严格禁止将 `/`、`/safe`、`/pkg`、`/bin`、`/app`、`/deps`、`/trash`、`/shadow`、`/mnt` 作为绑定源以防环与防越权），并支持 `/mnt/disk` 在线 `ro`/`rw` 重挂与卸载（`/bin/df` 实时呈现）；`FdTable::has_open_under` / `has_open_writable_under` 在存在活跃打开 FD 时以 `ERR_NOTEMPTY` 拦截危险卸载或只读降级。对已打开的 `/safe` 作用域描述符，每次读写/定位/截断均实时向 `service-pm` 重验限时 `CAP_SAFE_ACCESS` 租约；用户进程退出或异常 Fault 时，`service-pm` 发送 `CMD_PROC_EXIT(pid, released_pkg_id)` 确定性回收残留 FD 与受限包私有 `RamFs`。
   - **多层 OCI Tar 无拷贝拼接与 EROFS v1 + Lore CAS 稀疏检出（Phase 3 E3 第一步，`crates/oci-erofs` + `/bin/lore oci`）**：纯 `#![no_std] + alloc` 零外部压缩库依赖引擎将多层 OCI `tar` 层原位消解 `.wh.<name>` / `.wh..wh..opq`、`usrmerge` 目录软链、无侵入虚拟文件注入（`--inject-etc`）与 Distroless `/bin/sh` 兜底（`--fallback-sh`），按 4 KiB 明文块或 64 KiB LZ4 `BIG_PCLUSTER` 直接写入 `Lore CAS`（`KIND_CHUNK` 跨层与跨镜像 BLAKE3 去重），并生成符合 Linux `erofs_fs.h`（`0xE0F5_E1E2`）的前置 EROFS v1 元数据头与自校验 `SOSOCI\0\x01`（`.ocim`）清单，支持 `lore oci <pack-tar|ingest|inspect|cat>` 按需单簇稀疏检出及 GC / 离线归档 / 跨机增量同步根可达保护。
2. **独立 Store DMA 数据面（`VFS_STORE_IO_OFF = 0x17_0000`）**
   - 40 字节定长 IPC `Message` 仅传递操作码、描述符/路径偏移、字节长度、分支名与错误码；
   - 客户端与 `service-vfs` 通过 `BlockLease (gpa == 0)` 共享块窗口按单帧 `48,640 B` 流式传输（`cp`、`dd`、`cat`、`cmp`、`blake3sum` 与 `wasm_wasi` 均基于有状态 FD 流式处理任意多帧文件）；
   - `service-vfs` 与 `service-store` 之间使用 `service-vfs` 自有 `HEAP_ARENA_VA`（`0x5800_0000`）高位的独立 `512 KiB` DMA 窗口（`VFS_STORE_IO_OFF = 0x17_0000`，编译期静态断言与堆池互不重叠），由 `service-store` 直接经 `service-mm` 校验 `VFS_PID` 块归属，彻底根除借用客户端 `.text` 区双拷贝及 `48,640 B` 单文件上限（Lore 卷单文件上限提升至 `384 KiB`，目录树上限 `256 KiB`）。对 `<= 4,096 B` 的不可变 `Lore CAS` 对象检出（`StoreIpc::checkout_content`）与 `oci-erofs` 明文/压缩簇读取（`CasClusterStore::get_cluster`），`service-vfs` 以域分离折叠 BLAKE3 键透明接入 `service-mm` 的 **Phase 3 E2 分级可丢弃 4 KiB 页缓存**（`CMD_MM_CACHE = 14`）：命中时零磁盘 I/O 直拷返回，在物理内存压力、`ws shrink` 或顶层 `free --drop-caches` 驱逐后自动零损回源 `service-store` 重取，并在 `lore gc` 压缩完成后自动调用 `CACHE_DROP_SELF` 清理归属缓存页。存储服务与块服务继续通过专用共享扇区页交换 512 字节扇区，监督重启后自动重新握手衔接。

## 5. QEMU 介质与冷启动恢复

普通构建和交互启动保留 `crates/boot/target/` 中已有磁盘，仅创建缺失的镜像。每个文件对应一个独立的 virtio-blk 设备及请求队列。工作区切换时，驱动继续使用本工作区的 MMIO 页和 DMA 缓冲区。[镜像创建](../../crates/boot/provision-media.py)

| Workspace | FAT32 交换盘 | Lore 卷 |
|---|---|---|
| A（`ws 0`） | `disk.img`，MMIO 槽 3 | `lore-a.img`，槽 4，初始 32 MiB（支持按需扩容至任意容量） |
| B（`ws 1`） | `disk-b.img`，MMIO 槽 5 | `lore-b.img`，槽 6，初始 32 MiB（支持按需扩容至任意容量） |
| 动态交互工作区（`ws 2+`） | 无（`/mnt/disk` 不可用） | 私有 RAMDISK 高 24 MiB（49,152 扇区，纯内存 Lore 卷，支持双区 GC） |

Lore 卷（`LOREseg1` v2）按 512 字节扇区追加对象（`OBJECT = 1`）、分支记录（`BRANCH = 2`）、包修订选择（`PACKAGES = 3`）、分支删除墓碑（`BRANCH_DELETE = 4`）、路径同步分类标记（`SYNC_MARKER = 5`）、系统安全策略/自定义 CAP 模板（`POLICY = 6`）、待生效下次启动蓝图（`BLUEPRINT = 7`，`SBP\x01`，`ADR-T8`）与在线可写动态包表（`DYN_PACKAGES = 8`，`SDPK`）。扇区 `0` 与 `1` 交替保存带 BLAKE3 校验的 `RootHeader`（含单调递增 `generation`、当前活跃区边界 `[arena_start, arena_end)`、日志尾 `next_sector`、`arena_id (0|1)` 及记录链摘要 `tail_digest`），扇区 `2..total_sectors` 在双区容量满足 `>= 2 × MIN_ARENA_SECTORS` 时划分为平衡乒乓双区 `[2, mid)`（Arena 0）与 `[mid, total_sectors)`（Arena 1）。

- **Mark-and-Sweep CAS 垃圾回收与崩溃安全双区压缩（`crates/lore-store/src/gc.rs` + `segment.rs`）**：遍历全部存活分支（`main`、活动分支、`trash/*`、`shadow/*`）的 `revision` / `fs_root` 及持久化包修订对象，将存活对象、最新分支、包选择、同步标记、`SystemPolicy` 与待生效 `NextBootBlueprint` 顺序写入与活跃区严格不相交的对端目标区，落盘完整后再原子提交递增代次的交替根扇区；压缩中途任意时刻断电 100% 恢复压缩前状态，根扇区提交后重挂载即无缝切换至新压缩区。支持用户显式调用 `lore gc`（经 `service-vfs::CMD_GC_COMPACT` → `service-store::CMD_GC_COMPACT`），亦支持活跃区写满时单次透明自动压缩重试。
- **按需动态卷扩容（离线与在线）**：`virtio-blk::capacity_sectors()` 与 `service-blk` 实时查询 VirtIO-blk 配置空间容量（无 32 MiB 硬编码钳制），`service-store` 通过 `Repo::sync_volume_capacity()` 与 `Repo::volume_usage()`（`CMD_VOLUME_USAGE`）动态感知扩大的扇区数；离线扩容（如将 `lore-a.img` 从 32 MiB 扩大至 48 MiB 或更大）后首次挂载即自动吸收新增容量，`lore status` 与 `/bin/df` 实时显示更新后的卷容量，随后执行 `lore gc` 即可按新中点重新平衡双区且全程零丢数。[扇区后端](../../crates/lore-store/src/segment.rs)

`run.sh test` 在临时目录创建四张新盘。第一台 4 核模拟器执行全量回归、F3/F4 流式管道与中断验收、F5 全 6 项受监督服务故障恢复验收、`ADR-T1..T9` 全套架构验收与 `lore gc` 压缩后退出，脚本将 `lore-a.img` 从 32 MiB 扩容至 48 MiB 再启动第二台模拟器，校验 A、B 各自的活动分支、基线根、分支提交序号、包选择、`ADR-T8` 下次启动蓝图原子晋升与清空、`/trash`、`/shadow`、策略模板、`/mnt/disk/.history` 以及扩容后的 `49152 KiB` 容量与双区重平衡压缩零丢数；`test-udp-sync.sh` 则并发启动两台独立 4 核模拟器（UDP `18013 <-> 18014`）校验三轮跨机增量同步、零重复对象重传、`local-only` 排除与 `.lww` 合并落盘。
