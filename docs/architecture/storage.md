# 存储架构：Lore 持久卷与 WorkspaceOverlay

## 1. 一个工作区的两层存储

A、B 两个交互 Workspace 各有自己的 Lore 卷。`service-store` 用 FastCDC 分块，用 BLAKE3 对块、清单和提交寻址。同一卷里的不同文件、版本和分支可引用同一份对象。两个卷各自保存对象和索引。跨 Workspace 共用的物理字节来自启动时映射一次的只读包镜像。[Cordis 预装包](security-and-ipc.md#3-cordis-预装包)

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
2. **三态增量表与 Whiteout 墓碑**
   每个增量条目属于 `File { data, mtime }`、`Dir { mtime }` 或 `Whiteout`。读取与 `stat_ino_hash` 遵循严格的上层优先短路；`rm` / `rm -r` 通过写入 `Whiteout` 墓碑遮蔽基线文件或子树。
3. **显式提交（`lore commit`）与瞬时丢弃（`lore discard`）**
   - `lore status`：实时查看当前分支名、未提交脏条目计数（`dirty`）与基线根哈希前缀；
   - `lore commit`：将当前增量自底向上重建受影响目录树并提交至 `service-store`；
   - `lore discard` 清空未提交修改，恢复当前基线。
4. **递归 Fork 与 `.lww` 分支冲突收敛（`lore merge <branch>`）**
   - `fork()`：支持从含未提交增量的 `WorkspaceOverlay` 直接派生隔离副本；
   - `merge_snapshot` / `merge_overlay`：对比目标分支树与基线快照提取语义变更集，冲突路径按 `(mtime, blake3(entry))` 执行 `.lww`（Last-Write-Wins）无锁确定性裁决。

## 3. Workspace 命名空间与三类空间隔离（`/data` / `/safe` / `/tmp`）

每个 Workspace 对内提供语义清晰的空间分层，不再向应用暴露底层块号或分区细节：

| 空间路径 | 底层载体 | 访问控制与持久性语义 |
|---|---|---|
| **`/bin`（系统工具）** | 本次启动的共享只读命令镜像 | A、B 从同一份镜像读取系统命令。切换用户分支时继续使用本次发行的版本。旧 Lore 树中的同名目录由挂载覆盖，原提交保持可检出。 |
| **`/pkg`（活动应用包）** | 只读启动目录中的 ELF / WASM 载体 | `pkg apply` 保存本 Workspace 选择的清单修订。包选择独立于用户文件分支。 |
| **`/data`（常规持久工作空间）** | `/`（LoreFS + `WorkspaceOverlay`） | 受 `CAP_FS_READ` / `CAP_FS_WRITE` 管控，支持增量草稿、`lore commit / discard / merge` 与快照回滚 |
| **`/safe`（受保护高敏空间）** | `/` 受控高敏子树 | 默认对普通进程及 Shell 拒绝访问（`CapDenied`）；须经 `caps grant-safe [ms]` 授予带单调时钟截止期的 `CAP_SAFE_ACCESS` 租约后方可访问，子进程仅继承剩余截止时间且绝不延期，支持 `caps revoke-safe` 即时吊销 |
| **`/tmp`（纯瞬态草稿空间）** | `ramfs` 有界内存树 | 临时文件与中间草稿；不进入 `WorkspaceOverlay` 快照，随 Workspace 销毁自然清零 |
| **`/disk`（宿主交换盘）** | `fatfs` FAT32（`virtio-blk`） | 保存宿主交换文件及可执行的 ELF、WASM 和脚本。以前发行留下的 `/disk/bin` 仍可作为普通目录访问。 |

通过 `/pkg` 启动的应用共用本 Workspace 的 `/data`，并看到按包身份划分的 `/safe/<包名>` 和 `/tmp/<包名>`。前者受包专属时限租约保护，后者在同名包的最后一个活动实例退出时回收。普通工具的同名路径有独立内容。[包的文件空间与授权](security-and-ipc.md#包的文件空间与授权)

## 4. 存储服务数据面纪律

`service-vfs`（PID 6）、`service-store`（PID 4）与 `service-blk`（PID 5）严格遵循**控制面与数据面分离**：

- 40 字节定长 IPC `Message` 仅传递操作码、路径偏移、字节长度、分支名与错误码；
- VFS 与文件客户端通过共享内存窗口传输正文。读写 Lore 卷时，存储服务与块服务通过专用共享页交换一个 512 字节扇区，块驱动在该页与自己的 DMA 缓冲区之间搬运数据。

## 5. QEMU 介质与冷启动恢复

普通构建和交互启动保留 `crates/boot/target/` 中已有磁盘，仅创建缺失的镜像。每个文件对应一个独立的 virtio-blk 设备及请求队列。工作区切换时，驱动继续使用本工作区的 MMIO 页和 DMA 缓冲区。[镜像创建](../../crates/boot/provision-media.py)

| Workspace | FAT32 交换盘 | Lore 卷 |
|---|---|---|
| A | `disk.img`，MMIO 槽 3 | `lore-a.img`，槽 4，32 MiB |
| B | `disk-b.img`，MMIO 槽 5 | `lore-b.img`，槽 6，32 MiB |

Lore 卷按 512 字节扇区追加对象、分支记录和包修订选择。前两个扇区交替保存带校验值的日志结束位置。服务先写完整记录，再发布新的结束位置。重挂载时，它选择有效的最新位置，校验已发布记录并重建内存索引。中断留下的未发布尾部不会进入恢复的分支历史。卷满时写入返回错误，已有根仍可读取。当前没有卷内压缩或跨卷回收。[扇区后端](../../crates/lore-store/src/segment.rs)

`run.sh test` 在临时目录创建四张新盘。第一台模拟器退出后，脚本用同一组磁盘启动第二台模拟器，比较 A、B 各自的活动分支、基线根、两个分支的提交序号及实际文件内容，并检查包选择、临时文件和租约。
