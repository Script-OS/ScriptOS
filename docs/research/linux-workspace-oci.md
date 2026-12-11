# Linux Workspace 与 OCI 只读构件稀疏加载研究笔记

> **状态**：Phase 3（E3 异构 Guest 演进线）架构研究笔记，**尚未进入主线实现**。当前主线已验收能力以 [`docs/roadmap.md`](../roadmap.md) 与 [`docs/architecture/`](../architecture/) 为准。
>
> **参考输入**：[`taeold/unoci`](https://github.com/taeold/unoci)（零依赖纯 Rust 流式 `OCI Tar -> EROFS v1 (LZ4)` 虚拟拼接与按需加载）及 [`pithings/unkernel`](https://github.com/pithings/unkernel)（真实 Linux 内核 + 只读根镜像分层思路）。

## 1. 研究动机与核心指导原则

ScriptOS 从顶层架构设计起就确立了两条并行的长期边界：

1. **微内核不演变为 POSIX/Linux 模拟器**：`sos-kernel`（VS 态）永久保持“最小 CPU 驱动”定位（当前仅 25 个机制系统调用），绝不在微内核内部堆砌数百个 Linux 系统调用兼容层。
2. **虚拟机级 Workspace 可承载异构 Guest（SoS 或 Linux）**：`hivebase`（HS 态）本身是 RISC-V H 扩展（`hgatp` Sv39x4）虚拟化底座，所有 Workspace 属于同一抽象，隔离级别与客体内核类型都是 Workspace 的属性。

引入 Linux 生态的最大工程痛点在于**软件分发与加载形态**：全球现成的 Linux 软件生态高度集中在 OCI（Docker / GHCR）容器镜像中，但标准容器运行时（`containerd` / `runc` + 全量解包多级 `tar.gz` + 混写 `overlayfs` + 容器内 `root` 自治）与 ScriptOS 的哲学严重冲突。

`taeold/unoci` 提供了一条极具启发性的技术路径：**无需容器守护进程、无需全量解包落盘，单遍流式将 OCI 镜像解构为“紧凑前置 EROFS 元数据头 + 全局共享 4 KiB/LZ4 只读数据块”，并在启动时仅按需拉取实际读取的数据块**。

**本研究的核心准则（以 ScriptOS 为纲，拒绝容器反客为主）**：
不把 Linux Workspace 做成“在 ScriptOS 里套壳跑一个自治 Docker 容器”，而是将 `unoci` 的 OCI 解构与按需块加载降维收编为一种**外部只读构件摄取与稀疏物化机制**，全面服从 ScriptOS 既有的 **Cordis 声明式装配、`/data` `/safe` `/tmp` 三空间纪律、时限 `CAP` 权限裁决、指标化 `Channel` 网络抽象与 `Lore CAS` 统一存储底座**。

## 2. 主次边界对照：容器心智 vs. ScriptOS 统领模式

| 架构维度 | 传统容器 / `unoci` 原生心智（不照搬） | ScriptOS 主导的吸收设计（以我为主） |
|---|---|---|
| **内核与执行位置** | Wasm 编译 Linux + 软件模拟 `arm64` 用户态 | `hivebase`（HS）直接引导裁剪版原生 `riscv64` Linux Guest，与 `sos-kernel` 工作区同级硬件隔离（零模拟损耗） |
| **OCI 镜像的定位** | 镜像即封闭黑盒系统（含系统、配置与匿名读写层） | OCI 只是构成只读软件环境的一种**外部构件载体**（与原生 PIE ELF、WASM 并列） |
| **环境装配权威** | `docker run <image:tag>` 单镜像隐式拉起 | **Cordis 装配图统管**：显式锁定 `(kernel 构件修订 + OCI 环境层修订)`，纳入工作区确定性快照 |
| **存储与去重底座** | 按层存放外部大文件 `layer-data/<sha256>.bin` | 直接拆入 **`Lore CAS`（4 KiB / 64 KiB LZ4 簇级 BLAKE3 去重）**，软件包与用户数据共用同一套 `Lore` 原语 |
| **可写状态归属** | 任意路径混写进匿名 `ext4 overlay upperdir` | **严守三空间纪律**：根环境 `/` 严格只读，持久写归 `/data`，高敏归 `/safe`，瞬态归 `/tmp` |
| **安全与网络权威** | 容器内 `uid=0 (root)` 自治 + 独立网络策略 | **Guest 内 `root` 无外部特权**：`/safe` 时限租约、内存配额与指标化 `Channel` 100% 由 ScriptOS 侧 PEP 裁决 |

## 3. `unoci` 值得直接吸收的三项底层机制

拆解 `unoci` 的零依赖 Rust 核心（`tar.rs` + `lz4.rs` + `erofs.rs`），以下三项纯机制设计可以直接转化为 ScriptOS 的 `no_std + alloc` 基础组件：

1. **单遍流式 `Tar -> EROFS v1 (LZ4 BIG_PCLUSTER)` 提取与索引分离**
   - 每个 OCI Layer `tar.gz` 仅流式扫描一遍：常规文件按 4 KiB 块及最高 64 KiB（16 块）的 EROFS `BIG_PCLUSTER` LZ4 压缩簇对齐输出，同时生成极紧凑的二进制目录项索引（类似 `UOLX v3`，每段压缩簇映射仅占 1 字节 `(l_blks - 1) << 4 | (p_blks - 1)`）。
   - 全程受严格流式配额保护（最大解压字节数、最大 Inode 数、单文件上限、符号链接嵌套深度上限），在流式阶段即可阻断解压炸弹（zip bomb）与恶意循环软链。
2. **元数据前置虚拟拼接（Metadata-First Virtual Stitching）**
   - 多层合并成像时**零文件数据拷贝**：仅在内存中按层序叠加轻量目录项索引，原位消解 OCI Whiteout（`.wh.<name>` 单项删除墓碑与 `.wh..wh..opq` 不透明目录清空），同时正确保留现代发行版 `usrmerge`（如 `/bin -> usr/bin`、`/lib -> usr/lib`）的目录符号链接语义。
   - 将 EROFS `Block 0 (Superblock)`、符号链接块、按无符号字节序排列（支持内核 O(log N) 二分查找）的 4 KiB 目录块与扩展 Inode 表连续排布在虚拟卷最前端 `0..meta_end_blk`；文件数据块无需物理拼接，仅通过虚拟块区间表（Extent / Block Map）映射到底层共享只读块。
3. **合成期无侵入文件注入与 Distroless 自动兜底**
   - 在封装前置 EROFS 元数据的收尾阶段，无需解包或修改上游层数据，直接向内存目录树注入虚拟文件（如环境变量脚本与极简 `PID 1` 初始化程序）。
   - 通过 `has_path("bin/sh")` 检测合并后的目录树：若上游镜像属于 `FROM scratch` 或 Distroless（缺失 `/bin/sh`），自动以 `skip_existing = true` 在底层垫入一层静态链接的 `riscv64-musl` BusyBox 兜底层（不覆盖镜像原有任何文件与软链），保证所有瘦应用镜像都具备统一的初始化与受控调试能力。

## 4. ScriptOS 统领下的四层融合架构

```mermaid
flowchart TD
    OCI["外部 OCI 构件源 (linux/riscv64 tar.gz 各层 + Manifest Config)"]
    INGEST["流式摄取器 (单遍提取目录索引 + 4KiB/64KiB LZ4 数据簇)"]
    LORE["统一 Lore CAS 存储底座 (跨镜像簇级 BLAKE3 去重 | 双区 GC | 增量 CAS 同步)"]
    META["不可变装配清单对象 (Kernel 包修订 + 前置 EROFS 元数据头 + VirtualBlk->ObjectId 映射)"]
    HIVE["HiveBase HS 底座 (hgatp G 阶段隔离 | 4 核注意力 vtime SMP | VCon | Ctrl-] | 0-CPU 冻结)"]
    GUEST["Linux Workspace (裁剪版 riscv64 Linux 内核 | / 只读 EROFS | /data /safe /tmp 宿主桥接)"]

    OCI --> INGEST
    INGEST --> LORE
    LORE --> META
    META --> HIVE
    LORE --> GUEST
    HIVE --> GUEST
```

### 4.1 存储融合：用 `Lore CAS` 替代独立层文件缓存

完全践行 ScriptOS **“软件包仓库与 Workspace 数据同步共用同一套 `Lore` 存储原语”** 的设计初衷：

- **簇级全局 BLAKE3 内容寻址去重**：OCI 层提取出的 4 KiB 明文块或 LZ4 压缩簇直接存入 `Lore` 对象库，以 `BLAKE3 ObjectId` 寻址。相比 `unoci` 按整层 `sha256` 复用，簇级 CAS 去重能跨不同镜像、不同构建历史自动消除重复二进制与动态库（例如多个独立构建的 Python / Rust 工具镜像共享相同的底层库簇）。
- **前置元数据头即不可变 `Lore` 对象**：合并生成的几百 KiB EROFS 前置元数据头连同 `VirtualBlk -> ObjectId` 映射表一并作为不可变清单对象写入 `Lore`。切换或克隆 Linux Workspace 环境时只需引用该头对象哈希，真正做到“只读环境按图装配、不占额外磁盘”。

### 4.2 加载与内存融合：稀疏按需物化 + 可丢弃内存（`DropAndReload`）

将 `unoci` 的“HTTP 206 Range 懒加载（冷启动读取 `< 5%`）”转化为 ScriptOS 原生的**跨机稀疏同步**与**内存分级回收**：

- **先拉元数据头秒级开机，缺块经 `Channel` 按需物化**：跨节点同步或拉起一个远端 Linux Workspace 时，只需通过 `lore sync` 先传输几百 KiB 的 EROFS 前置元数据头对象与内核对象即可立即引导 Linux Guest 启动；当 Guest 访问某个尚未在本地物化的虚拟块 `vblk` 时，宿主侧虚拟块后端按 `ObjectId` 经 ScriptOS **统一指标化网络渠道（`Channel`，按实时 `throughput_bps` 自适应调节 2 KiB / 8 KiB / 32 KiB 预取窗口）** 从对端按需拉取并写入本地 `Lore CAS`。
- **对齐 `DropAndReload` vs. `Preserve` 内存分级**：由于整个 EROFS 根环境 100% 不可变且有 `Lore CAS` 持久背书，承载其文件缓存的物理页天然属于**可丢弃内存（`DropAndReload`）**——当工作区退居后台触发 `ws freeze` 或执行在线 `ws shrink` 缩容时，底座可优先回收这部分只读缓存页，唤醒时按需从 CAS 重载，把高价值的 `Preserve` 物理内存保留给活跃进程堆栈与未提交数据。

### 4.3 空间与安全融合：Kernel as Package + 三空间强制对齐 + 外部 `CAP` 门控

彻底杜绝容器式“全盘混写”与“容器 root 越权”：

- **Kernel as Package（按工作区锁定内核版本）**：裁剪版 `riscv64` Linux 内核（仅保留 `VIRTIO_MMIO`、`EROFS_FS`、`EROFS_FS_ZIP_LZ4`、`TMPFS`、虚拟文件系统挂载与 SBI/8250 控制台，剥离无关驱动与模块加载）本身作为 Cordis 只读目录中的一个 `kernel` 构件发布。一个 Linux Workspace 的完整确定性快照由 `(kernel_rev, erofs_env_rev, data_rev, safe_rev)` 唯一决定，`snapshot` 与 `rollback` 可同时回滚软件环境、客体内核与用户数据。
- **根文件系统 `/` 严格只读**：遵循 ScriptOS“不可变系统区，可变区域由用户持有与维护”原则，EROFS 根卷以只读方式挂载；仅针对传统 Linux 工具硬编码写入的 `/run`、`/var/lock` 等极小目录挂载纯内存 `tmpfs`（关机即焚，永不进入 `Lore` 提交历史）。
- **`/data`、`/safe`、`/tmp` 由 ScriptOS 宿主侧统一赋能**：
  - `/data` 直接桥接至本 Workspace 的 `WorkspaceOverlay`：Linux Workspace 内编译或处理生成的数据与原生 SoS Workspace 无缝互通，统一享受 `lore commit / discard / fork / handoff / .lww merge` 以及 `SyncClass::LocalOnly` 隐私同步过滤；
  - `/safe` **由 ScriptOS 侧 PEP 强制校验时限 `CAP_SAFE_ACCESS`**：绝不信任 Linux Guest 内部的 `uid == 0`（`root`）。只有在 ScriptOS 侧对该 Workspace 授予了未过期的时限 `CAP_SAFE_ACCESS` 租约，宿主桥接层才放行 `/safe` 读写；一旦租约超时或执行 `caps revoke-safe`，即使 Linux 内部进程拥有 `root` 权限也立即收到 `EACCES`；
  - `/tmp` 映射为有界瞬态内存空间，不落盘、不进入快照与跨机同步，Workspace 销毁或重启时彻底清零。

### 4.4 调度与交互融合：零改造复用 `HiveBase` 基建并接入「一切皆指令」

- **100% 复用 `HiveBase` 既有工作区基建**：Linux Workspace 在 HS 层只是一个标准 `GuestContext`，无需修改 Linux 内核调度器即可直接获得 **4 核对称无绑定注意力 `vtime` SMP 调度、`ws attention` 在线调权、`Ctrl-] 0..7` 全局瞬时切屏、非 `daemon` 后台 `ws freeze` 零 CPU 切片冻结、4 KiB `vcon` 后台日志隔离（`ws logs`）与 PLIC UART0 硬件中断唤醒**。
- **指令化协同（`/sbin/sos-init` 微代理）**：在合成 EROFS 元数据头时自动注入几十 KiB 的全静态 `riscv64` Rust 初始化代理 `/sbin/sos-init`——既负责按 OCI `Config`（`ENV`、`WORKDIR`、`ENTRYPOINT`/`CMD`）引导环境，又通过受控 `hivebase::channel`（32B 邮箱 + 共享数据窗口）对接 ScriptOS 指令模型，使原生 SoS Shell 可以把 Linux Workspace 中的编译器、脚本解释器或推理程序当作一条受控外部指令接入流式管道协同工作。

## 5. 关键取舍与架构红线

1. **坚持原生 `linux/riscv64` 构件，不向底座塞入异构指令集模拟器**：主流发行版（Alpine、Debian、Ubuntu）均已提供官方 `linux/riscv64` OCI 镜像，在 `hivebase` 下可直接以硬件 VS/VU 全速运行；绝不为兼容 `arm64/amd64` 而在 `hivebase` 或 `sos-kernel` 中引入软件 CPU 模拟器（若个别场景确需运行异构二进制，仅允许作为用户态可选层在 EROFS 合成时注入静态 `qemu-user-static`，保持底座零膨胀）。
2. **严守故障与许可证隔离边界**：Linux 内核（GPL-2.0）仅作为独立外部客体镜像运行于指定 VM 槽位，绝不与 `hivebase` 或 `sos-kernel` 静态链接；一旦某个 Linux Workspace 内部发生 Kernel Panic，`hivebase` 仅将该槽位标记为 `Dead` 并支持 `ws restart / destroy` 干净回收物理帧，对 `ws 0` 与其余原生 ScriptOS 工作区零影响。
3. **触发演进的前置条件（遵循 Gall 定律）**：在启动该实验线之前，主线保持纯原生 ScriptOS 微内核 + 54 个 4 KiB W^X PIE + 双轨 WASM 架构稳定演进；待后续正式开启 Phase 3 E3 时，优先从**宿主/纯库侧零依赖 `oci-erofs`（`Tar -> Lore CAS + EROFS 元数据头`）单测原型**起步，再逐步对接 `hivebase` 异构 Guest 引导与三空间桥接。
