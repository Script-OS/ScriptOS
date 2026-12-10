# 存储架构：Lore 持久卷与 WorkspaceOverlay

## 1. 一个工作区的两层存储

A、B 两个持久交互 Workspace 各有独立的 32 MiB VirtIO Lore 卷；通过 `ws create` 动态创建的交互式 Workspace（`ws 2+`）各自从私有 32 MiB RAMDISK 切出独立 24 MiB Lore 卷（`DISK_STORE`，49,152 扇区）与 8 MiB `DISK_RAM`。`service-store` 用 FastCDC 分块，用 BLAKE3 对块、清单和提交寻址。同一卷里的不同文件、版本和分支可引用同一份对象；跨 Workspace 的同步通过离线 `SOSARC\0\x01` 归档或 32B 信箱实时增量 CAS 同步（`lore sync serve-ws / pull-ws`）完成。跨 Workspace 共用的物理字节来自启动时映射一次的只读包镜像。[Cordis 预装包](security-and-ipc.md#3-cordis-预装包多版本-realm-与包源租户治理)

`service-vfs` 在当前分支的已提交根上挂载 `WorkspaceOverlay`，读取目录索引，按需检出文件内容。文件修改先保存在内存中。`lore commit` 或 `snapshot <branch>` 会把修改写入本卷并推进分支，关机时尚未提交的修改会丢失。

```mermaid
flowchart BT
    CAS["本 Workspace 的 Lore 卷（块、树、提交与分支指针）"]
    SNAP0["基线快照 S0 (ObjectId)"]
    WSA["Workspace Overlay\n(可写 Delta: File / Dir / Whiteout)"]
    BR1["分支快照 B1"]

    SNAP0 --> CAS
    BR1 --> CAS
    WSA -->|"零拷贝只读回退"| SNAP0
    WSA -.->|"lore commit / snapshot 写入脏块"| CAS
    BR1 -.->|"lore merge b1 (.lww 确定性合并)"| WSA
```

## 2. `WorkspaceOverlay` 核心机制与在线运维（`lore` 命令）

`WorkspaceOverlay`（`crates/lore-store/src/overlay.rs`）同时用于宿主测试和 `service-vfs`。

1. **切换分支（`lore checkout <branch>` / `rollback <branch>`）**
   挂载目标分支的目录索引，清空增量表，并在卷上记下活动分支。下一次开机从该分支恢复。
2. **四态增量表（含零拷贝 `PutRef`）与 Whiteout 墓碑**
   每个增量条目属于 `File { data, mtime }`、`PutRef { object, size, mtime }`（零拷贝指向共享 CAS 既有内容修订，读取按需检出、提交 0 新增文件块）、`Dir { mtime }` 或 `Whiteout`。读取与 `stat_ino_hash` 遵循严格的上层优先短路；`rm` / `rm -r` 通过写入 `Whiteout` 墓碑遮蔽基线文件或子树。
3. **显式提交、分支管理与模板初始化（W2）**
   - `lore status` / `lore branches`：查看当前分支、未提交脏条目数、基线根前缀及活动分支清单；
   - `lore commit` / `lore discard`：显式将增量刷入本卷或 O(1) 清空未提交修改；
   - `lore init <full-copy|shared-base|seed-copy> <template> <target> [seed-prefix]`：支持从模板分支零拷贝共享基线（0 新增 CAS 对象）、全量物化独立 `seq = 1` 根提交，或按前缀（默认 `/seed`）仅提取种子文件创建新工作区分支。
4. **父子 Fork、零拷贝文件移交与 `.lww` 合并（W3）**
   - `lore fork <child>`：调用 `WorkspaceOverlay::fork()` 在保留父侧未提交脏增量的同时将子快照发布为独立子分支（不推进父分支 tip）；
   - `lore handoff <src-branch>:<src-path> <dst-path>`：以 `OverlayDelta::PutRef` 零拷贝跨分支移交文件（0 新增内容块，保留 `/safe` 租约与只读挂载防线）；
   - `lore merge <branch>`：对比目标分支树与基线快照提取语义变更集（零拷贝 `PutRef` 暂存），冲突路径按 `(mtime, workspace_id)` 执行 `.lww`（Last-Write-Wins）无锁确定性裁决。
5. **只读 `/trash` 回收站与持久清除（W5）**
   - `lore trash <list|delete <branch>|restore <name> [dst]|purge <name>>`：将非活动、非 `main` 分支按“先写 `trash/<name>`、再删原名”的崩溃安全顺序归档至只读回收站，支持直接经 `/trash/<name>/...` 读取单文件、恢复为活动分支或永久清除。
6. **应用级同步标记、离线归档与增量 CAS 同步（D2 + D3）**
   - `lore sync mark <path> <sync|local-only>` / `class <path>` / `list`（及双轨 SDK `sos_app::fs::{set_sync_class, get_sync_class}`）：按最长前缀匹配管理路径同步分类（子路径可显式覆盖父目录规则），并持久化为 Lore 追加日志中的 `SYNC_MARKER = 5` 记录；`/pkg` 及 `/pkg/@src/...` 私有包安全底层永远排除在同步之外；
   - `lore archive export <dst-path> [branch]` / `import <src-path> <target-branch>`：生成或导入便携 `SOSARC\0\x01` 离线归档包（可直写 FAT32 `/disk/*.sosa`），导出剔除 `LocalOnly` 与 `/pkg*`，导入前逐对象验证域分离 BLAKE3 哈希与树闭环完整性并按 CAS 自动去重；
   - `lore sync export-delta <src> <base> <dst>` / `import-delta <src> <target>`、`lore sync serve-ws <peer-ws> [branch]` / `pull-ws <peer-ws> <target-branch>` 与 `lore shadow <list|mount|drop>`：仅序列化相对基线/对端缺失的 BLAKE3 CAS 对象为 `SOSDLT\0\x01` 增量包，既可经文件介质离线同步，也可直接通过 `hivebase` 32B 跨工作区信箱（`chan_sync` / `chan_frame` 三阶段握手：`MSG_ADVERTISE` → `MSG_WANT` → `MSG_DELTA`）在双 VM 间实时增量同步，导入为只读影子分支 `shadow/<name>`（实时挂载于 `/shadow/<name>`）并配合 `lore merge` 执行 `.lww` 确定性收敛。

## 3. Workspace 命名空间与空间隔离（`/data` / `/safe` / `/trash` / `/shadow` / `/tmp`）

每个 Workspace 对内提供语义清晰的空间分层，不再向应用暴露底层块号或分区细节：

| 空间路径 | 底层载体 | 访问控制与持久性语义 |
|---|---|---|
| **`/bin`（系统工具）** | 本次启动的共享只读命令镜像 | A、B 从同一份镜像读取系统命令。切换用户分支时继续使用本次发行的版本。旧 Lore 树中的同名目录由挂载覆盖，原提交保持可检出。 |
| **`/pkg`（活动应用包）** | 只读启动目录中的 ELF / WASM 载体 | `pkg apply` 保存本 Workspace 选择的清单修订。包选择独立于用户文件分支。 |
| **`/data`（常规持久工作空间）** | `/`（LoreFS + `WorkspaceOverlay`） | 受 `CAP_FS_READ` / `CAP_FS_WRITE` 管控，支持增量草稿、`lore init / fork / handoff / sync / archive / commit / discard / merge` 与快照回滚 |
| **`/safe`（受保护高敏空间）** | `/` 受控高敏子树 | 默认对普通进程及 Shell 拒绝访问（`CapDenied`）；须经 `caps grant-safe [ms]` 授予带单调时钟截止期的 `CAP_SAFE_ACCESS` 租约后方可访问，子进程仅继承剩余截止时间且绝不延期，支持 `caps revoke-safe` 即时吊销 |
| **`/trash`（只读死工作区回收站）** | `trash/<name>` 归档分支只读视图 | 根 `ls /` 可见；与 `/shadow` 共用 `service-vfs` 统一只读分支处理器；受 `CAP_FS_READ` 管控（`/safe` 仍要求 `CAP_SAFE_ACCESS`，`/pkg` 私有子树屏蔽），所有写/建目录/删除操作一律返回 `EROFS`，且禁止直接 `lore checkout trash/...`；经 `lore trash restore` 恢复或 `lore trash purge` 持久清除 |
| **`/shadow`（只读远端影子视图）** | `shadow/<name>` 远端同步分支只读视图 | 根 `ls /` 可见；由 `lore sync import-delta` / `lore shadow mount` 发布并持久化于本卷，支持实时只读浏览与 `lore merge shadow/<name>` 合并，所有写操作返回 `EROFS` 且禁止直接 `lore checkout shadow/...`；经 `lore shadow drop <name>` 移除 |
| **`/tmp`（纯瞬态草稿空间）** | `ramfs` 有界内存树 | 临时文件与中间草稿；不进入 `WorkspaceOverlay` 快照与同步，随 Workspace 销毁自然清零 |
| **`/disk`（宿主交换盘）** | `fatfs` FAT32（`virtio-blk`） | 保存宿主交换文件、离线 `*.sosa` 归档、`*.delta` 增量包及可执行的 ELF、WASM 和脚本。以前发行留下的 `/disk/bin` 仍可作为普通目录访问。 |

通过 `/pkg` 启动的应用共用本 Workspace 的 `/data`，并看到按包身份划分的 `/safe/<包名>` 和 `/tmp/<包名>`。前者受包专属时限租约保护，后者在同名包的最后一个活动实例退出时回收。普通工具的同名路径有独立内容。[包的文件空间与授权](security-and-ipc.md#包的文件空间与授权)

## 4. 存储服务数据面纪律

`service-vfs`（PID 6）、`service-store`（PID 4）与 `service-blk`（PID 5）严格遵循**控制面与数据面分离**：

- 40 字节定长 IPC `Message` 仅传递操作码、路径偏移、字节长度、分支名与错误码；
- VFS 与文件客户端通过共享内存窗口传输正文。读写 Lore 卷时，存储服务与块服务通过专用共享页交换一个 512 字节扇区，块驱动在该页与自己的 DMA 缓冲区之间搬运数据。

## 5. QEMU 介质与冷启动恢复

普通构建和交互启动保留 `crates/boot/target/` 中已有磁盘，仅创建缺失的镜像。每个文件对应一个独立的 virtio-blk 设备及请求队列。工作区切换时，驱动继续使用本工作区的 MMIO 页和 DMA 缓冲区。[镜像创建](../../crates/boot/provision-media.py)

| Workspace | FAT32 交换盘 | Lore 卷 |
|---|---|---|
| A（`ws 0`） | `disk.img`，MMIO 槽 3 | `lore-a.img`，槽 4，32 MiB |
| B（`ws 1`） | `disk-b.img`，MMIO 槽 5 | `lore-b.img`，槽 6，32 MiB |
| 动态交互工作区（`ws 2+`） | 无（`/disk` 不可用） | 私有 RAMDISK 高 24 MiB（49,152 扇区，纯内存 Lore 卷） |

Lore 卷按 512 字节扇区追加对象（`OBJECT = 1`）、分支记录（`BRANCH = 2`）、包修订选择（`PACKAGES = 3`）、分支删除墓碑（`BRANCH_DELETE = 4`）、路径同步分类标记（`SYNC_MARKER = 5`）与系统安全策略/自定义 CAP 模板（`POLICY = 6`）。前两个扇区交替保存带校验值的日志结束位置。服务先写完整记录，再发布新的结束位置。重挂载时，它选择有效的最新位置，校验已发布记录并按日志序重建内存索引（包含已回收分支、已永久清除的 `BRANCH_DELETE` 记录、只读 `shadow/*` 分支、持久化同步标记表以及 `SystemPolicy` 与自定义 CAP 模板）。中断留下的未发布尾部不会进入恢复的分支历史或策略表。卷满时写入返回错误，已有根仍可读取。当前没有卷内压缩或跨卷回收。[扇区后端](../../crates/lore-store/src/segment.rs)

`run.sh test` 在临时目录创建四张新盘。第一台模拟器退出后，脚本用同一组磁盘启动第二台模拟器，比较 A、B 各自的活动分支、基线根、两个分支的提交序号及实际文件内容，并检查包选择、临时文件和租约。
