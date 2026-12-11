# 整体分层与 Workspace 架构

## 1. 四特权级硬件分层

ScriptOS 利用 RISC-V H 扩展将系统拆分为职责严格的四层：

```mermaid
flowchart TD
    subgraph VU["VU 态：用户态服务与应用"]
        APPS["/bin/shell、44 个原生命令（含 /bin/top、/bin/edit、/bin/more、/bin/dmesg、df/which/free/uptime/uname）、PIE ELF 与 .wasm（含可选 WASI Preview 1）载荷"]
        SVCS["系统服务栈：PM / MM(4KiB Slab) / IPC-Reg(Schema) / Store / Blk / VFS(Overlay) / Assembler / Exec(env+WASI) / Net"]
    end
    subgraph VS["VS 态：sos-kernel（极简微内核）"]
        KRN["Sv39 2MiB+4KiB W^X 页表 | 抢占调度 | 防 ABA 能力句柄 IPC | Death Watcher"]
    end
    subgraph HS["HS 态：hivebase（虚拟化资源底座）"]
        HB["DTB 内存发现 | hgatp G 阶段隔离 | 共享只读包缓存 | 双核并行调度 | 跨 Workspace 受控通道"]
    end
    subgraph M["M 态：RustSBI 固件"]
        SBI["硬件引导 | 时钟源 | 系统复位 (SRST)"]
    end

    APPS --> SVCS
    APPS --> KRN
    SVCS --> KRN
    KRN --> HB
    HB --> SBI
```

### 各层边界不变量

- **M 态（RustSBI）**：仅负责硬件上电初始化、定时器中断投递与 `SRST` 关机，不包含任何 OS 策略。
- **HS 态（`hivebase`）**：管理整机物理内存（2MiB 帧/区域池）、`hgatp` Sv39x4 两级地址转换、跨 Workspace 只读包缓存共享、主核（Hart 0）交互/MMIO 工作区轮转与副核（Hart 1）无 MMIO 计算工作区并发执行、每 Workspace 自定义 ASCII 名称（`1..=16` 字节 `[a-zA-Z0-9_-]`，`WS_OP_SET_NAME(21)` / `WS_OP_GET_NAME(22)` 寄存器打包零指针翻译）、每 Workspace 4 KiB 虚拟控制台环形缓冲（`vcon`，隔离后台 `daemon on` 输出，支持 `WS_OP_VCON_DUMP(17)` 转储与前台切回自动刷出）、每 Workspace 16 KiB `dmesg` 环形日志缓冲（`klog`，支持 `WS_OP_KLOG_WRITE(19)` 零指针翻译 8B 打包写入与 `WS_OP_KLOG_DUMP(20)` 转储/清空，静默承载底座/内核/服务常规日志）、64 B 前台 UART RX 环、每工作区 `Ctrl-C` (`0x03`) 原子中断标志（`WS_OP_TAKE_INTR(18)`）与全局 `Ctrl-]` (`0x1D`) 前缀热键（`Ctrl-] 0..7` 锁外瞬时切屏、`Ctrl-] l` 工作区摘要、`Ctrl-] Ctrl-]` 字面 `0x1D`），以及受控的跨 Workspace 指标邮箱通道。
- **VS 态（`sos-kernel`）**：定位为**最小 CPU 驱动**。代码保持在千行级规模，仅提供 23 个正交机制系统调用（控制台 I/O、让出 CPU、40B IPC 与防 ABA 能力句柄铸造/发送/单调收窄转授/销毁、进程创建/原子启动/中止回收/退出、2MiB 块与 4KiB W^X 页映射/解映射、Death Watcher、单调时钟、Workspace 转发、K2 缺页挂起回复 `SYSCALL_FAULT_REPLY(21)`、S3 零分配进程遥测 `SYSCALL_PROC_METRICS(22)` 与受限系统服务日志通道 `SYSCALL_KLOG(23)`——仅允许 `pid < SHELL_PID` 的引导与系统服务写入，普通应用返回 `CapDenied`），不解析 ELF/WASM、不分配物理页、不认识文件系统或网络协议，也不硬编码任何上层服务名或 `pid >= 4`。当存在受监控的前台用户子进程（`pid >= 9`）时，微内核在时钟中断、`idle_wfi` 唤醒与子进程输入路径经内部 `WS_OP_TAKE_INTR(18)` 消费前台 `Ctrl-C` 并向观察者投递 `sender = 0` 的 `MAGIC_INTERRUPT("INTR")` 消息，同时 `SYSCALL_PROCESS_ABORT(20)` 支持持 `KCAP_PROC` 的根服务中止非运行态用户进程（`Suspended`/`Ready`/`WaitingIpc`/`Faulted`，禁止中止根服务）以零泄漏回收槽位与页表。
  - **最小根能力位掩码（`kernel_caps`）**：仅引导期创建的 3 个基础根服务持有明确内核权限——`PM(1)` 持有 `KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`，`MM(2)` 持有 `KCAP_MAP | KCAP_MINT_GRANT`，`IP(3)` 持有 `KCAP_MINT_GRANT`；所有运行期创建的进程（`pid >= 4`）`kernel_caps == 0`。进程生命周期原语、`watch`、缺页恢复/进程遥测、跨进程映射/解映射、带 `HANDLE_RIGHT_GRANT` 的句柄铸造以及变更类 `SYSCALL_WORKSPACE` 操作均由内核强制校验，越权一律返回 `Error::CapDenied`。
  - **硬件设备、块内存与包目录私密隔离**：所有用户进程页表根均不链接 MMIO L1 表（`root[0] = 0`），共享内核 L1 表（`root[2]`）仅包含内核自身（`U=0`）、包目录槽 `0x8960_0000`（`U=0` 只读）与其余共享只读包缓存（`U=1` 只读），彻底取消默认的全局 `U=1` MMIO（`0x1000_0000..0x1020_0000`）、RAMDISK（`0x8A00_0000..0x8C00_0000`）与包目录暴露。仅持有 `KCAP_DEV_MAP` 的 `PM` 可向对应系统服务私有虚拟地址空间映射非可执行窗口：`service-blk` 独享 `RAMDISK_VBASE = 0x4200_0000`（32 MiB）与 `BLK_MMIO_VA = 0x40C0_0000`（当前 Workspace 的 2×4 KiB VirtIO-blk 页），`service-net` 独享 `NET_MMIO_VA = 0x40E0_0000`（1×4 KiB VirtIO-net 页），`PM`/`IP`/`ST`/`VFS`/`ASM` 及运行 `/pkg` WASM 时的瞬态 `service-exec` 独享包目录只读映射 `CACHE_VA = 0x4100_0000`（`0x8960_0000`）；QEMU 16550 UART 页（`0x1000_0000`）永不允许以 `U=1` 映射入任何用户进程。详见[驱动接口规范与通道治理](driver-interface.md)。
- **VU 态（`sos-services` + `apps`）**：每个系统服务与用户命令都运行在各自独立的 Sv39 用户地址空间中；全部 44/44 个 `/bin` 系统命令（含交互式 `/bin/shell`——镜像槽上限 `96 KiB`、`SHELL_IMAGE_CAP`、支持备用屏幕实时差分刷新的 `/bin/top` 与 `/bin/edit`、交互分页器 `/bin/more`、启动/内核日志工具 `/bin/dmesg` 以及日常系统检视命令 `df`/`which`/`free`/`uptime`/`uname`）及独立原生 PIE ELF 应用均按 4KiB 粒度分离映射 `R|X` 代码页、`R` 只读数据/启动页、`R|W` 数据页与初始 2 页（8 KiB）弹性栈（按需经内核 `MAGIC_PAGE_FAULT` 上调 `service-pm` + `service-mm` 向下扩容至 64 KiB `0x402F_0000..0x4030_0000`，栈底 `0x402E_F000` 保留为永久未映射硬件 Guard Page；`/bin/shell` 另以非可执行 `PERM_RW` 映射独立 2MiB 共享数据面块于 `0x4040_0000`）；`service-vfs` 镜像运行期复制上限为 `512 KiB`（`VFS_IMAGE_LEN = 0x8_0000`），`service-pm` 将 S2 `SystemPolicy` 与自定义 `.cap` 模板经 `service-store`（`RecordKind::Policy = 6`）冷重启持久化；`service-exec` 在同一隔离沙盒内同时支持原生 `env.*` 与可选标准 `wasi_snapshot_preview1` 适配层，故障进程由微内核转化为结构化死亡消息交由 `service-pm` 与 `service-mm` 回收。

## 2. Workspace 核心抽象与双核并行模型

在 ScriptOS 中，**Workspace 是计算、存储视图、权限边界与资源配额的第一抽象**，传统的“虚拟机”与“轻量计算沙盒”统一在同一组契约之下：

- **隔离级别与多核亲和是 Workspace 的内生属性**：
  - **一等交互式 Workspace（`ws 0`、`ws 1` 及默认 `ws create [name]` 动态创建的 `ws 2..7`）**：拥有独立 `hgatp` 根页表、独立 `sos-kernel` 实例、完整服务栈与独立 32 MiB 块设备 RAMDISK，支持自定义 ASCII 名称（`ws rename <id|name> <new>`，全 `ws` 子命令接受 `<id|name>`）以及 HiveBase 全局 `Ctrl-]` (`0x1D`) 热键（`Ctrl-] 0..7` 瞬时切屏、`Ctrl-] l` 紧凑摘要、`Ctrl-] Ctrl-]` 透传字面 `0x1D`）。启动期 `hivebase` 在 `0x8200_0000..0x82E0_0000` 备份 14 MiB 纯净内核与根服务模板镜像；`ws 1`（`ws-b`）默认处于 `Standby` 态，`ws create` 优先激活 `ws 1`（初始 `Frozen`，避免刷屏），其后动态为 `ws 2..7` 分配 32 MiB Guest RAM + 32 MiB 私有 RAMDISK（由 `service-blk` 划分为 8 MiB `DISK_RAM` 与 24 MiB Lore CAS `DISK_STORE`，不映射 VirtIO-blk MMIO），并在主核（Hart 0）上按 `is_interactive(id)` 统一轮转。切换前台时，切离的非 `daemon` 工作区自动进入 `Frozen` 状态（0 CPU 时间片、0 宿主 `stimecmp` 中断），切入或显式 `ws thaw` 时透明恢复并递增只读 `WS_OP_FG_EPOCH(16)`，保障 `/bin/shell`（彩色提示符 `[<name|ws<id>>] <cwd> > `，非零状态显示红色 `[N] >`）在冻结与 `daemon on` 两种模式下均立即重绘提示符；后台 `daemon on` 工作区的控制台输出写入各自独占的 4 KiB 虚拟控制台环形缓冲（绝不污染前台终端），可通过 `ws logs <id|name> [--clear]` 随时查看/清空，并在切入时自动带分隔头刷出；`ws destroy <id|name>` 完整回收 64 MiB 区域、G 阶段页表、自定义名称与虚拟控制台缓冲。
  - **并行计算 Worker（`ws create --compute`）**：显式以 `WS_CREATE_COMPUTE(1)` 创建的 2 MiB 无 MMIO 轻量计算工作区，支持弹性扩缩容（`grow` / `shrink` / `quota`）与显式冻融（`freeze` / `thaw` / `daemon`）；在多核环境下由副核（Hart 1）原子认领并以 VS 模式真正并行执行（`ws switch` 对计算工作区给出明确提示拒绝切入，不影响前台）。
- **受控跨 Workspace 指标通道与 32B 实时增量同步（`hivebase::channel` + `chan_frame`）**：
  不同 Workspace 之间不存在任何共享可写物理页；跨界通信统一经 HS 层有界邮箱环（`ws send <dst> <msg>`、`ws recv`、`ws chan [id]`，每帧 `1..=32` 字节）以寄存器值拷贝完成，同时记录收发帧数、字节数、单向投递延迟（ticks）与满环丢包指标。在此之上，`/bin/lore sync serve-ws <peer-ws> [branch]` 与 `lore sync pull-ws <peer-ws> <target-branch>` 经零分配 `sos_services::chan_frame`（`"SM"` 8B 帧头 + 24B 载荷分片）与 `service-store`/`service-vfs` 的 `adv -> want -> delta` 握手协议实现跨 VM 实时增量 BLAKE3 CAS 同步（自动排除 `LocalOnly` 与私有 `/pkg` 对象）。
- **零冗余只读包共享**：所有 Workspace 在 G 阶段共享同一段只读物理包缓存区（`0x8900_0000..0x8A00_0000`，权限 `R|X` 无 `W`），只读软件包代码在整机物理内存中仅驻留一份。

## 3. 物理内存布局（QEMU `virt` 512 MiB 基线）

| 物理地址区间（HPA） | 大小 | 归属与用途 |
|---|---|---|
| `0x8000_0000..0x8020_0000` | 2 MiB | M 态 RustSBI 固件区 |
| `0x8020_0000..0x8140_0000` | 18 MiB | HS 态 `boot` + `hivebase` 代码、每核栈与 G 阶段页表池（`0x8120_0000` 起 64 组 × 32 KiB） |
| `0x8200_0000..0x82E0_0000` | 14 MiB | 交互式工作区内核与 5 个根服务纯净模板镜像（HS 启动期冷拷贝，供动态创建 `ws 2..7` 与重建 `ws 1`） |
| `0x8400_0000..0x8500_0000` | 16 MiB | 动态 Workspace 物理内存池（低段，优先承接 2 MiB `--compute` 计算工作区） |
| `0x8500_0000..0x8700_0000` | 32 MiB | **Workspace A (`ws 0`)**（`0x8500_0000` 内核 + 核心服务初始镜像 + `0x85E0_0000..0x8700_0000` 共 9 个 2MiB `service-mm` 池块，按需切分 512×4KiB Slab） |
| `0x8700_0000..0x8900_0000` | 32 MiB | **Workspace B (`ws 1`)**（G 阶段将 GPA `0x8500_0000..0x8700_0000` 偏移映射至此，默认 `Standby` 按需实例化） |
| `0x8900_0000..0x8A00_0000` | 16 MiB | **跨 Workspace 共享只读区**。首槽容纳 Shell 初始化脚本和从 `0x8902_0000` 开始的系统命令镜像，后续槽容纳包目录、示例载体和按需启动的服务。 |
| `0x8A00_0000..0x8C00_0000` | 32 MiB | Workspace A 独立块设备 RAM 区 |
| `0x8C00_0000..0x8E00_0000` | 32 MiB | Workspace B 独立块设备 RAM 区 |
| `0x8E00_0000..0x9FE0_0000` | 286 MiB | 动态 Workspace 物理内存池（高段，供多个动态 32 MiB 交互式工作区 + 32 MiB 私有 RAMDISK 及计算工作区分配与回收） |
| `0x9FE0_0000..0xA000_0000` | 2 MiB | QEMU 512 MiB 末端 DTB 保护帧 |

## 4. 确定性服务启动与有序关机

系统启动不依赖任何槽位填充进程，PID 分配清晰固定：

1. **内核引导创建**：`0 = idle`，`1 = service-pm`，`2 = service-mm`，`3 = service-ipc-reg`（自举加载 `"reg "` 指令契约表）。
2. **PM 顺序编排（握手驱动、无竞态）**：
   - 创建 `4 = service-store`，启动 `5 = service-blk`，经 `KCAP_DEV_MAP` 将本 Workspace 的 RAMDISK（`RAMDISK_VBASE = 0x4200_0000`）与 2×4KiB VirtIO-blk MMIO 页（`BLK_MMIO_VA = 0x40C0_0000`）私密映射进 `service-blk`，并等待块服务注册完成；
   - 将扇区交换页映射给存储服务，通知其打开本工作区的 Lore 卷并等待 `MAGIC_STORE_READY`，随后经瞬时隔离块从存储服务加载冷重启持久化的 S2 `SystemPolicy` 与自定义 `.cap` 模板（若 `allow_experimental` 已开启则立即同步至 `service-ipc-reg`）；
   - 启动 `6 = service-vfs`（运行期复制上限 `512 KiB`）并发布 `"vfs "`。VFS 在 `/` 使用当前分支的文件树，在 `/bin` 挂载随系统交付的只读工具；
   - 创建缺少的 `/data`、`/safe` 并提交初始用户目录。已有完整根的提交序号保持不变；
   - 启动 `7 = service-assembler` 完成初始 Cordis 包装配；
   - 发布 `"pm  "` 指令契约并以 4KiB W^X PIE（分离 2MiB 非可执行 `PERM_RW` 共享数据面于 `0x4040_0000`）启动 `8 = /bin/shell`，打印简洁 2 行欢迎横幅并进入彩色交互式提示符 `[ws0] / > `（底座、内核与各根服务常规启动日志静默写入 16 KiB `klog` 环，可随时运行 `dmesg` 查阅）。
3. **有序关机级联**：用户在 Shell 执行 `exit` 后，`service-pm` 批准退出并待内核投递 `SHELL_PID` 死亡通知安全回收 4KiB 页与数据面块，随后按逆依赖顺序通知各核心服务走完退出协议并释放内存块/页，最后由内核通过 `SRST` 请求 `hivebase` 安全停靠副核并关闭整机。
