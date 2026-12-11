# ScriptOS 演进路线图（ROADMAP）

ScriptOS 遵循 **Gall 定律（Gall's Law）**——一切有生命力的复杂系统都必须由一个始终可快速编译、可交互运行、可端到端验证的精简系统原位演进而来。

本路线图以当前已验收的精简核心为基线，将系统与用户空间演进划分为**近期主线（Phase 1，已完成）**、**中期生态（Phase 2，已完成）**与**远期独立实验线（Phase 3）**三个层级，同时明确列出永久拒绝回流的反模式。

---

## 0. 当前已验收基线（Verified Baseline）

以下能力经宿主单测与双核 RISC-V H 扩展 QEMU（`crates/boot/run.sh test`）验收：

- **硬件分层与双核 Workspace（M / HS / VS / VU）**：`hivebase`（HS）管理 512 MiB DTB 物理内存、`hgatp` G 阶段隔离、只读共享包缓存、多 Workspace 生命周期、命名与配额（`create [--compute] [name] / rename <id|name> <new> / list / status / grow / shrink / quota / switch / freeze / thaw / daemon / destroy`，以及无指针翻译的 `WS_OP_SET_NAME(21)` / `WS_OP_GET_NAME(22)`）、全局 `Ctrl-]` (`0x1D`) 前缀热键（`Ctrl-] 0..7` 瞬时切屏、`Ctrl-] l` 紧凑工作区摘要、`Ctrl-] Ctrl-]` 透传字面 `0x1D`）、每工作区 16 KiB `dmesg` 环形日志缓冲（`WS_OP_KLOG_WRITE(19)` / `WS_OP_KLOG_DUMP(20)`，将底座/内核/服务常规启动与诊断日志静默收拢至 `/bin/dmesg [-c]`）与只读前台代次 `WS_OP_FG_EPOCH`；主核（Hart 0）承载全部一等交互式工作区——除 `ws 0` 与按需待命的 `ws 1` 外，默认 `ws create` 从 512 MiB 物理池动态分配 32 MiB 内存 + 32 MiB 私有 RAMDISK（分区为 8 MiB `DISK_RAM` + 24 MiB RAMDISK-backed Lore CAS 卷）实例化 `ws 2..7`（彩色工作区提示符 `[ws0] / >`..`[ws7] / >` 或自定义名称 `[dev] / >`，非零退出码自动显示红色 `[N] >`），切换前台时自动冻结非 daemon 后台工作区（0 CPU 时间片、0 宿主定时器中断，切回或显式 `thaw` 无感恢复并由 `FG_EPOCH` 保障提示符干净重绘）；副核（Hart 1）并行执行显式 `ws create --compute` 创建的无 MMIO 2 MiB 计算工作区并支持 SMP 安全冻融。
- **极简微内核、根能力隔离、弹性栈上调与低开销遥测**：`sos-kernel`（VS）聚焦最小 CPU 驱动职责（23 个正交系统调用，含 `Suspended` 进程回收 `SYSCALL_PROCESS_ABORT`、K2 缺页回复 `SYSCALL_FAULT_REPLY(21)`、S3 进程遥测 `SYSCALL_PROC_METRICS(22)` 与受限系统服务日志通道 `SYSCALL_KLOG(23)`——仅允许 `pid < SHELL_PID` 的引导与系统服务调用，普通应用/包返回 `CapDenied`），为引导期启动的 3 个基础根服务（`PM=1` / `MM=2` / `IP=3`）授予最小 `kernel_caps` 位掩码（`KCAP_PROC` / `KCAP_MAP` / `KCAP_DEV_MAP` / `KCAP_MINT_GRANT`，运行期新建进程恒为 `0`，未授权特权调用恒返 `Error::CapDenied`）；移除全部用户地址空间默认的 `U=1` MMIO 与 RAMDISK 映射，仅允许持有 `KCAP_DEV_MAP` 的 `PM` 为对应驱动私密映射窄设备窗口（QEMU UART `0x1000_0000` 永不以 `U=1` 映射至任何用户进程）；支持 2MiB 大页与 4KiB Sv39 L0 细粒度分页（内核强校验 `!(W && X)`、在弹性栈区 `0x402F_0000..0x4030_0000` 触发未映射页缺页时零分配挂起进程并向 `PM` 投递 `MAGIC_PAGE_FAULT` 上调，栈底 `0x402E_F000` 永久保留为硬件 Guard Page），由 `service-mm` 动态按需切分 512×4KiB Slab（全空自动归还大块池）。
- **防 ABA 能力句柄、驱动契约与通道治理**：内核每进程 16 槽代数绑定能力句柄（`MINT / SEND / GRANT / DROP`，拦截 PID 复用 ABA 并强制转授单调收窄），配合 `service-ipc-reg` 在线维护核心服务与驱动（`blk v1.0` / `net v1.0`）的类型化指令契约与生命周期通道（`Stable` / `Experimental` / `Deprecated`，压缩打包于 8 字节 `OpcodeSpec`，`ps ipc` 实时可查，实验性接口受 S2 `SYSTEM` 审计策略门禁控制）。
- **极简分层安全与冷重启持久化**：`CAP = 用户配置 + UserID + 时间期限`，支持声明式 `CAP` 权限集模板（3 项不可变内建模板 `minimal` / `readonly` / `standard` + VFS `.cap` 导入）与面向显式白名单系统配置变更的单次短时限受控凭证（`SystemTicket`），全程审计且维持运行期零 `sudo`/`su`/`setuid`、零 `kernel_caps` 提权、零密码学仪式不变量；`SystemPolicy`（含 `max_safe_ttl_ms`、`user_caps`、`ws_quota_blocks`、`allow_experimental`）与自定义 `.cap` 模板经 `lore-store` 的 BLAKE3 校验追加记录 `RecordKind::Policy = 6` 跨冷重启持久恢复（开机自动向 `IP_PID` 同步 `allow_experimental`）；`/safe` 受时限 `CAP_SAFE_ACCESS` 租约保护且子进程不延长截止期。
- **LayerFS 式存储引擎、同步标记与跨 VM 实时增量 CAS 同步**。各 Workspace 在自己的 Lore 对象库内用 FastCDC 与 BLAKE3 去重（支持崩溃安全 `BRANCH_DELETE = 4`、`SYNC_MARKER = 5` 与 `POLICY = 6` 追加日志记录）。`service-vfs`（镜像槽上限已提升至 `512 KiB`）在用户文件树上提供 `/data`、`/safe`、只读回收站 `/trash` 与只读远端影子视图 `/shadow`，将 `/tmp` 挂载在内存中，另从共享只读镜像提供 `/bin`（`/bin/shell` 镜像上限 `96 KiB`，其余命令 `48,640 B`）。用户文件支持 `lore status / branches / init / fork / handoff / trash / sync (mark|class|list|export-delta|import-delta|serve-ws|pull-ws) / archive / shadow / commit / discard / checkout / merge / log`，其中 `lore sync serve-ws` / `pull-ws` 可经 32 字节受控跨 Workspace 邮箱（`ws_chan` + 零分配 `chan_frame`）实时完成两台 VM 间的增量 BLAKE3 CAS 同步与 `LocalOnly` 过滤；应用亦可通过双轨 SDK `sos_app::fs::{set_sync_class, get_sync_class}` 标记 `LocalOnly` 路径。
- **交互 Shell、标准终端体验、双轨执行、可选 WASI 兼容、实时系统监控与指标化渠道**：`/bin/shell` 采用简洁 2 行欢迎横幅与彩色工作区提示符（`[<name|ws<id>>] <cwd> > ` / 失败时红色 `[<N>] > `），支持 `cd`（裸命令默认进入 `/data`）/ `cd -`（`OLDPWD` 往返）、`alias` 列表与 `unalias [-a]`、智能命令/`/pkg`/子命令（`ws`/`lore`/`caps`/`pkg`/`ps`/`top`/`dmesg`/`uname`）/路径 Tab 补全、`$?`/`$VAR` 引号感知展开、`Ctrl-A/E/U/K/W/L` 行编辑、`history [-w|-c]` 内建命令（持久化至 FAT32 `/disk/.history` 跨冷重启恢复，零 Lore `/data` 脏页污染）、最多 4 级管道（`a | b | c | d`）、`>>` 追加重定向与 `;`/`&&`/`||` 链式控制（前台子进程被 `Ctrl-C` 中断返回 `130` 时自动恢复光标与主屏）；全部核心文件与文本命令遵循标准 Unix 静默成功与 `<cmd>: <target>: <reason>` 可读错误格式，`ls [-l|-1]` 支持 80 列多列彩色排版并在管道/重定向时自动降级为无转义纯文本每行一条，`/bin/more [path]` 提供交互分页与管道透传，`/bin/edit <path>` 提供基于 `FrameBuffer<80, 24>` + 备用屏幕 + 脏格差分渲染的轻量全屏文本编辑器，`/bin/dmesg [-c]` 提供每工作区 16 KiB 启动与内核/服务日志查询，`/bin/df`、`/bin/which`、`/bin/free`（经 `service-mm::CMD_MEM_INFO`）、`/bin/uptime` 与 `/bin/uname` 提供日常可管道系统检视；`service-pm` 支持标准 RISC-V PIE ELF（`ET_DYN` + `R_RISCV_RELATIVE`）与 VFS `.wasm` 模块透明魔数派发；`service-exec` 同时支持原生 `env.*`（`sos-app`）与可选标准 `wasi_snapshot_preview1` 沙盒适配；`crates/sos-services/src/ansi_fb.rs` + `/bin/top`（`top`、`top -b`、`top -n`、`top -d`）提供纯 `no_std` 80×24 备用屏幕实时脏格差分监控与交互快捷键（`q`/`s`/`j`/`k`/`f`/`r`/`h`）（**44/44** 4KiB W^X PIE `/bin` 系统命令）；`crates/net::Channel` 与 `hivebase::channel` 统一向上暴露吞吐、延迟与丢包性能指标。

---

## 1. Phase 1：用户空间原生化与持久化闭环（已完成 ✅）

**阶段目标**：补齐用户空间与底层架构之间的代差，使 ScriptOS 从“35 个固定平铺命令的命令行原型”演进为真正围绕**指令注册、双轨应用、声明式包装配与持久快照**运转的原生用户态系统。

截至 2026-12-10，Phase 1 已全部闭环（24 项 OpenSpec 变更已归档，全部 `/bin` 系统命令完成 4 KiB W^X PIE 迁移）。最近一次回归通过 280 项宿主测试及两次双核 QEMU 启动，另用上一发行版生成的 Lore 卷验证了系统工具升级。全部 **35/35 个**系统命令（含交互式 `/bin/shell` 及全部 34 个命令行工具）均通过 4 KiB W^X 分页 ELF64 PIE（`sos-app`）装载并配备硬件 Guard Page 栈，彻底消除平铺 `/bin` 命令与 `0x4000_B000` 链接布局天花板（0 个平铺 `/bin` 命令残留）。[系统命令升级验收](../openspec/changes/archive/2026-12-07-serve-system-commands-from-boot-image/tasks.md)

固件源码跨镜像源可复现性已闭环。`crates/boot/build-fw.sh` 现将 `$CARGO_HOME/registry/src/*` 各镜像目录统一重映射至 `/cargo/registry/src/crates`（与 `/rustsbi`、`/cargo`、`/rust-src` 一起消除宿主路径与镜像目录名差异），实测干净重建并锁定规范产物摘要 `0b0feec4d8b2f07ad69086d1e6bea72269deebe3eb489c34828be7650bd8a1b9`；`crates/boot/run.sh` 在启动 QEMU 前直接校验 `target/fw/rustsbi-prototyper.bin` 与 `build-fw.sh` 锁定值一致。[固件构建与校验](../crates/boot/build-fw.sh)

### 1.1 动态执行与「一切皆指令」Shell（A1 + A3）
- **已完成 ELF/WASM 动态命令发现**。Shell 按 `$PATH` 顺序或显式 VFS 路径选择文件，PM 按完整路径启动。新增 ELF/WASM 应用无需登记到 `BIN_APPS`。封存的平铺工具继续沿用已有 ABI。用法见[双轨执行模型](architecture/execution-and-networking.md)。
- **脚本载体**。支持按 PATH 或显式路径运行 `#!sos` / `.sos` 文本，嵌套脚本在各自的文件快照上执行。
- **Shell 直调类型化服务指令**。交互命令与脚本可以用 `call` 和会话别名调用已发布文本签名的服务。首批接口为 `blk.size` 和 `reg.look`，两者通过注册表转授的 SEND 句柄调用，结果可接入管道，错误可由 `||` 处理。用法见[服务调用](architecture/security-and-ipc.md#23-从-shell-调用服务)。
- **`.sos` 脚本化工作流**。支持基于退出码的 `&&` / `||`、环境与位置参数展开、管道组合和脚本返回。两个交互 Workspace 可在镜像构建时分别配置初始化脚本，首次进入前台时执行。

### 1.2 双轨统一应用 SDK（A2）
- **系统工具随启动镜像发布**。A、B 的 `/bin` 共用一份只读命令镜像。重新构建工具后，可以保留已有 FAT 和 Lore 卷直接冷启动。切回旧分支时也使用本次构建的系统工具。[系统命令的执行路径](architecture/execution-and-networking.md)
- **已接入同源入口与控制台输出**。`sos-app` 让同一份 Rust 源码生成 PIE ELF 和 WASM，应用用 `write` 输出字节，从主函数返回即可结束执行。构建方式见[同源 Rust 应用](architecture/execution-and-networking.md#同源-rust-应用)。
- **启动参数与环境**。两种载体均支持按序号读取实参、按名字查询本次启动的导出环境，直接执行和 `run` 转发使用同一套 SDK 接口。
- **标准输出捕获**。SDK 的原生输出和 WASM 宿主打印可进入 Shell 管道，也能通过 `>` 和 `>>` 写入文件，容量与平铺命令一致。
- **标准输入**。同源应用通过 `read` 顺序读取管道或 `<` 重定向的文件，直接执行和 `run` 均支持。文件可读到 VFS 单文件上限，管道沿用上游 2048 字节的捕获上限。
- **工作区文件访问**。`fs::read`、`fs::write` 和 `fs::list` 通过 SEND 句柄访问 VFS。直接执行和 `run` 转发都继承启动者的文件权限，VFS 在每次访问 `/safe` 时检查租约。
- **单调时钟与让出**。应用可通过 `monotonic_ticks()` 读取内核 64 位 tick，通过 `yield_now()` 主动让出执行机会。
- **跨 Workspace 通道**。原生和 WASM 应用通过 `ws_send`、`ws_recv` 交换最多 32 字节的二进制帧，可与已有 `ws` 命令互通。
- **退出状态**。同源入口可以返回 `u32`。Shell 直接启动和 `run` 转发均保留退出码，脚本可据此执行 `&&` 或 `||`。
- **全部 `/bin` 工具（35/35）已迁出 2 MiB 平铺块**。全部 **35 个**系统命令均以 `sos-app` 构建为 4 KiB W^X PIE 并配 16 KiB Guard-Page 栈（0 个平铺 `/bin` 命令）：`echo`、`pwd`、`sleep`、`wc`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`clear`、`touch`、`mkdir`、`blake3sum`、`cp`、`dd`、`mv`、`write`、`test`、`cmp`、`rm`、`ls`、`find` 经 `file_readers`/`text_filters`/`file_ops` 实现；`netstat`、`snapshot`、`rollback`、`lore`、`ps`、`caps`、`ws`、`blktest`、`run` 经 `sys_ops` 实现（`service-vfs` 与 `app_vfs::Client` 补齐零 HPA 的全部 12 项 FS/分支/Overlay 命令，`service-pm` 将 `EXEC_NATIVE` 与 `EXEC_NAME` 解耦以完整保留 `ps`/`caps`/`run` 标签及转发上下文，`blktest`/`run` 按需经 `client::alloc_block`/`free_block` 借用并归还临时 2 MiB 数据面块）；交互式 `/bin/shell` 采用**分离内存模型**——代码/只读数据/数据/.bss 与 16 KiB Guard-Page 栈按 4 KiB W^X 页映射于 `0x4010_0000` 附近（历史 I/O、Tab 补全与 4 层嵌套脚本求值缓冲驻留 `.bss`），独立的 2 MiB 共享数据面块以非可执行 `PERM_RW` 映射于 `0x4040_0000`，`exit` 经 PM 批准后等待内核 `MAGIC_DEATH` 再回收页与数据块并触发有序关机级联。`run echo` 与系统 `echo` 共用一份安装文件。文件读取、文本过滤、`ls` 与 `find` 将正文/条目送入标准输出（支持管道与重定向捕获），`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`wc`、`blake3sum` 支持省略路径时按 `stdin::PRESENT` 回落到 `<stdin>`（含 0 字节重定向）；`head -c`、`tail -c`、`cmp` 与 `blake3sum` 支持分段读取超过整文件上限的 FAT 文件。

### 1.3 Cordis 声明式应用包与包级三空间隔离（P1 + P3 + P5）
- **预装包清单与只读装配已接入 A、B 交互 Workspace**。镜像按内容地址去重 ELF/WASM 载体。每个 assembler 读取同一物理缓存中的清单与代码，按本地注册表解析依赖，通过 `/pkg` 发布活动包。包进程继承清单与启动者共有的能力。构建和运行方法见[预装包](architecture/security-and-ipc.md#3-cordis-预装包)。
- **共享目录内的运行期装配和热更新已接入 Shell**。`pkg list` 列出候选修订，`pkg apply <图文件>` 可在当前 Workspace 安装、切换或卸载包。Cordis 与注册表一起发布整张图，失败保留旧命令与服务绑定。新增载体仍由镜像构建器纳入共享目录。用法见[在线切换装配图](architecture/security-and-ipc.md#在线切换装配图)。
- **包级三空间已接入 PM 和 VFS**。从 `/pkg` 启动的 ELF 和 WASM 应用共用本 Workspace 的 `/data`。`/safe/<pkg>` 要求修订声明 `safe_access`，用户通过 `caps grant-pkg-safe` 按包名限时授权。`/tmp/<pkg>` 在最后一个同名实例退出时回收。包的私有数据与普通工具的同名路径相互独立。[文件空间与授权](architecture/security-and-ipc.md#包的文件空间与授权)

### 1.4 共享 CAS 跨重启持久化（D1 持久化）

- **Lore 卷与分支恢复**。A、B 的 FAT 交换盘和 Lore 卷各有独立的 virtio-blk 队列。存储服务按扇区追加内容对象和分支记录，开机时恢复当前分支及其已提交文件。未提交的草稿、`/tmp` 和时限租约随运行实例结束。[介质与恢复](architecture/storage.md#5-qemu-介质与冷启动恢复)
- **包选择恢复**。`pkg apply` 将整张选择图的修订摘要写入本工作区的 Lore 卷。下一次开机按只读启动目录中的同一修订恢复，显式空图也会保留。不同工作区继续共享一份只读载体镜像。[包选择的持久发布](architecture/security-and-ipc.md#在线切换装配图)
- **验收范围**。宿主扇区测试覆盖重复对象、写入中断、空间不足和重挂载。双核 QEMU 脚本用两次独立启动检查同名分支、文件、包选择与临时状态。跨 Workspace 对象移交与跨节点同步仍属后续阶段。

---

## 2. Phase 2：Workspace 完整生态与跨机协同（已完成 ✅）

**阶段目标**：完善 Workspace 的生命周期体验、多版本软件治理、跨机增量同步以及面向外部生态的兼容边界。

### 2.0 Phase 2 架构裁决与硬件信任根底座（已完成 ✅）
- **跨 VM 持久化策略裁决**：每个 VM 级 Workspace 持有独立的 Lore 对象卷（无跨 VM 共享可写块），跨 VM 及跨节点状态共享统一基于内容寻址增量同步与受控通道协议演进。
- **`sos-kernel` 最小硬件权限与内存隔离底座（S2 / P4 / K4 前置基础，已完成 ✅）**：
  - 在 `sos-kernel` 中引入 4 位 `kernel_caps` 根能力位掩码（`KCAP_PROC` / `KCAP_MAP` / `KCAP_DEV_MAP` / `KCAP_MINT_GRANT`），仅在内核引导期授予 `PM=1`、`MM=2`、`IP=3` 三个基础根服务，所有运行期进程（`pid >= 4`）均保持 `kernel_caps == 0`，不向微内核硬编码上层服务名或 PID；
  - 彻底移除所有用户进程页表根中的默认 `U=1` MMIO（`0x1000_0000..0x1020_0000`）与 RAMDISK（`0x8A00_0000..0x8C00_0000`）映射；由 `service-pm` 将 `RAMDISK_VBASE = 0x4200_0000` 与当前 Workspace 的 2 页 VirtIO-blk MMIO（`BLK_MMIO_VA = 0x40C0_0000`）私密映射给 `service-blk`，将 1 页 VirtIO-net MMIO（`NET_MMIO_VA = 0x40E0_0000`）私密映射给 `service-net`，且硬件层永久禁止将 QEMU 16550 UART（`0x1000_0000`）以 `U=1` 映射入任何用户空间；
  - 全部上层特权调用方收敛至根服务边界（`service-assembler` 经 `service-mm::CMD_MAP` 与 `service-pm` 协作，`/bin/ws` 变更类生命周期操作经 `service-pm::CMD_WS_OP`，`/bin/caps` 经 `service-pm::CMD_CHECK_HANDLE`），并由 `caps check-handle`、`caps probe-mmio`、`caps probe-ramdisk` 在双核 QEMU 中完成端到端硬件 Sv39 页异常与 `Error::CapDenied` 隔离实测。

### 2.1 Workspace 生命周期增强（W2 + W3 + W4 + W5，已完成 ✅）
- **三类模板镜像初始化（W2，已完成 ✅）**：
  - 在 `crates/lore-store/src/overlay.rs` 实现 `InitMode`（`FullCopy = 0` / `SharedBase = 1` / `SeedCopy = 2`）、`InitSummary` 与 `init_branch_from_template`，在 `service-store`（`CMD_INIT_TEMPLATE = 20`）、`service-vfs`（`CMD_INIT_TEMPLATE = 17`）、`app_vfs::Client` 与 `/bin/lore init <full-copy|shared-base|seed-copy> <template> <target> [seed-prefix]` 贯通完整链路；
  - `shared-base` 直接共享模板不可变 `fs_root` 与 CAS 对象（0 新增 CAS 对象）；`full-copy` 校验并物化独立 `seq = 1` 根树提交（修改互不干扰且在模板被回收/清除后仍完整可用）；`seed-copy` 仅保留匹配 `seed_prefix`（默认 `/seed`）的种子条目及其必要父目录，过滤非种子文件。
- **父子 Workspace 与零拷贝 CAS 文件移交（W3，已完成 ✅）**：
  - 在 `OverlayDelta` 引入零拷贝引用变体 `PutRef { object, size, mtime }`，实现 `WorkspaceOverlay::stage_ref`、`handoff_file`（已提交快照零拷贝暂存，0 新增 CAS 块）与 `handoff_from_overlay`（未提交脏文件单次物化并升级源侧为共享 `PutRef`）；
  - 在 `service-store` 新增 `CMD_CREATE_BRANCH_ROOT = 21`（仅限 `VFS_PID`），配合 `service-vfs::CMD_FORK_CHILD = 18` 将 `WorkspaceOverlay::fork()` 派生视图发布为子分支同时保持父侧活动增量完整无损；`service-vfs::CMD_HANDOFF_FILE = 19` 暴露 `/bin/lore handoff <src-branch>:<src-path> <dst-path>` 零拷贝文件移交（维持 `/safe` 时限能力与 `/bin`/`/pkg`/`/trash` 只读防线）。
- **后台非 Daemon 冻结（W4，已完成 ✅）**：
  - 在 `crates/shared/src/lib.rs` 新增 `WS_OP_FREEZE`（13）、`WS_OP_THAW`（14）、`WS_OP_DAEMON`（15）、状态码 `WS_STATE_FROZEN`（3）与守护标志位 `WS_STATUS_FLAG_DAEMON`（`1 << 4`，与低 4 位状态码及高 56 位 `region_start << 8` 正交）；`sos-kernel` 仅在现有 `KCAP_PROC` 门禁下放行上述 3 项操作转发（零调度策略），`service-pm::CMD_WS_OP` 仅向 Shell 与封存 `/bin/ws` 开放；
  - 在 `hivebase`（`context` / `sched` / `workspace` / `trap` / `lib`）为每个 `GuestContext` 追加 `frozen` 与 `daemon` 标志，并在 `QueueSnapshot`、`pick_next`、`apply_starve`、`rotate_to_next`、`claim_next_compute_guest`、`reprogram_host_timer` 与 `inject_expired_timers` 全链路跳过冻结 Workspace（零 CPU 切片、零宿主 `stimecmp` 中断、不累积过期 `HVIP_VSTIP`）；`ws switch` 切离非 daemon 工作区时自动冻结并立即旋转至目标前台，切入已冻结工作区时透明解冻并重装定时器，对 `daemon` 工作区保留后台调度；`ws freeze` 拒绝冻结活跃前台并在 `HS_LOCK` 下等待副核（Hart 1）在途计算微时间片退出后原子静默；主核（Hart 0）与副核（Hart 1）统一经 `WS_OP_CHAN_METRICS(id, 2)` 暴露真实每工作区执行切片计数；
  - `/bin/ws` 扩展 `freeze <id>`、`thaw <id>`、`daemon <id> <on|off>` 及 `status`/`list`/`chan` 展示（剥离后 PIE 大小 18.5 KiB / 8 个 4 KiB 页）；验收覆盖 297 项宿主测试（含 `hivebase::sched` 冻融/饥饿免疫/副核认领/定时器跳过与 `apps` 命令解析新增用例，0 警告）及双核 QEMU 端到端实测（实证冻结态 `ws 1` 与 `ws 2` 的 CPU 切片增量严格为 `0`、冻结邮箱暂存与解冻无损恢复、前台禁冻与 `daemon` 后台保活）。
- **Dead Workspace 只读 `/trash` 回收站（W5，已完成 ✅）**：
  - 在 `crates/lore-store/src/segment.rs` 新增 BLAKE3 校验记录类型 `BRANCH_DELETE = 4` 与 `StoreBackend::delete_branch`，在 `Repo` 实现 `list_branches`、`delete_branch`、`trash_branch`（崩溃安全先发布 `trash/<name>` 再删原分支名）、`restore_trash` 与 `purge_trash`，严格拒绝删除/回收 `main` 或当前活动分支及直接 `checkout` `trash/...`；
  - 在 `service-store`（`CMD_LIST_BRANCHES` / `CMD_DELETE_BRANCH` / `CMD_TRASH_BRANCH` / `CMD_RESTORE_TRASH` / `CMD_PURGE_TRASH`，仅限 `VFS_PID`）与 `service-vfs`（`Space::Trash` 只读 `/trash` 虚拟挂载，支持 `ls`/`stat`/`read` 提取单文件，所有写操作恒返 `ERR_ROFS`，保留 `/safe` 租约与 `/pkg` 隔离）完整接入，`/bin/lore` 新增 `branches` 与 `trash <list|delete|restore|purge>`（剥离后 PIE 大小 15.5 KiB / 7 个 4 KiB 页）；
  - Phase 2.1b 验收覆盖 **301 项**宿主测试（含 `lore-store` W2/W3/W5 与 `SegmentBackend` 断电回放、`spaces::Trash` 及 `apps` 参数解析新增用例，0 警告）与双核 QEMU 两次冷启动端到端实测（`/disk/ws-lifecycle.sos` + `/disk/trash-reboot.sos`，实证 `/trash` 跨冷重启完整可读且已 `purge` 工作区跨重启保持删除）。

### 2.2 多版本构件、环境模板与权限集治理（P2 + P4 + S2，已完成 ✅）
- **多版本 Realm 与自定义预装环境（P2，已完成 ✅）**：
  - 在 `crates/sos-services/src/package_image.rs` 将目录镜像升级为 v3（`SOSPKG\0\x03`）并引入规范紧凑打包的 `ActiveSelection(u64)`（4 槽 16 位 `(realm, slot + 1)`，支持 Realm `@1..=@15`）；`cordis.rs` 与 `service-ipc-reg` 实现按 Realm 隔离的 `p_keys` 注册与依赖解析（系统 `KIND_PROC` 优先 → 同 Realm 图内提供者 → 主 Realm `@1` 回落），允许同 Workspace 内多版本/多来源包同时在线运行（如 `/pkg/sum`、`/pkg/@2/sum`、`/pkg/@3/community/sum` 并存），同时保持同 Realm 冲突拦截与跨 Realm 反向依赖撤出；
  - 持久化层（`store/package_selection.rs`）通过 `revision_for_realm`（`@1` 保持原修订摘要，`@2..=@15` 采用 `sos-realm-v1\0` 域分离 BLAKE3 摘要）在不改变 Lore 段格式的前提下实现多 Realm 选择冷重启精确恢复；
  - 新增 `ASM_PID::CMD_PKG_EXPORT`（`0xB2`）与 Shell 内建命令 `pkg export <dest-path>`，按规范 `(realm, slot)` 顺序导出当前多版本装配图快照并支持 `pkg apply` 确定性完整还原。
- **包源治理与隐私防遍历（P4，已完成 ✅）**：
  - **硬件级包目录隔离**：`sos-kernel::mmu` 将 `PKG_CATALOG_GPA`（`0x8960_0000..0x8980_0000`）在全局内核 L1 页表中降为 `U=0` 只读（`PTE_KERNEL_RO_LEAF`），并在 `gpa_valid`/`gpa_page_valid` 强制仅允许持 `KCAP_DEV_MAP` 的根服务以非可写、非可执行只读方式私密映射；`service-pm` 仅将目录映射至 `CACHE_VA = 0x4100_0000` 给 6 个授权系统服务（`PM` / `IP` / `ST` / `VFS` / `ASM` 及按需运行 `/pkg` WASM 时的瞬态 `service-exec`），绝不映射给 Shell 或任何用户应用（`caps probe-pkg-cache` 在双核 QEMU 实测触发 `scause=13` @ `0x8960_0000`）；
  - **官方源优先与跨源空间隔离**：目录条目携带 `source` 与 `tenant_mask`（均纳入 `revision` 摘要）；装配图与 `caps grant-pkg-safe` 中未限定源的裸包名严格仅解析 `source == "official"`，第三方来源包必须显式写为 `<source>/<name>` 并挂载于 `/pkg/<source>/<name>` 或 `/pkg/@<realm>/<source>/<name>`，默认 `$PATH=/bin:/pkg` 保证 `/bin` 始终优先于 `/pkg` 且第三方包永不遮蔽系统命令或官方包；`stable_name_id` 按 `(source, name)` 区分且 `vfs/spaces.rs` 将第三方私有区隔离于 `/safe/<source>/<name>`（底层 `/pkg/@src/<source>/<name>`）与独立 `/tmp` 内存树；
  - **租户可见性与防枚举**：移除 `/bin/caps` 对目录缓存的直接访问，改为向 `service-pm::CMD_PKG_SAFE` 传递包标识字节并由服务端按当前 `WS_OP_SELF` 过滤；`pkg list`、`/pkg` 目录树、`pkg apply`、`selection_from_revisions` 与 `caps grant-pkg-safe` 对不可见租户包均与不存在包返回完全一致的 `Error::NotFound`（经 `ws 0` / `ws 1` 双向实机验收及 293 项宿主单测 0 警告通过）。
- **权限集模板与受控 `SYSTEM` 管理凭证（S2，已完成 ✅）**：
  - 在 `crates/sos-services/src/cap_policy.rs` 实现纯 `no_std` 声明式 `CAP` 模板解析/校验引擎（`minimal` / `readonly` / `standard` 三项不可变内建模板 + 最多 9 项自定义 VFS `.cap` 模板，强制 `CAP_SAFE_ACCESS` 携带 `[1_000, max_safe_ttl_ms]` 时限，杜绝永久 `/safe` 授权）与受控 `SYSTEM` 门禁状态机（`SystemPolicy` / `SystemTicket` / `SystemGate`）；
  - 在 `service-pm` 接入 `CMD_CAP_TEMPLATE`（`0xC9`）、`CMD_SYSTEM_TICKET`（`0xCA`）、`CMD_SYSTEM_POLICY`（`0xCB`）与受控 `CMD_SYSTEM_REQUEST`（`0xC7`），单次使用 5 秒短时限凭证严格绑定封存 `/bin/caps` 与白名单配置操作（`set-max-safe-ttl`、`set-user-caps`、`set-ws-quota`，其中 `max_safe_ttl_ms` 即时约束全部 `grant-safe` / `grant-pkg-safe` / 模板注册与生效，`ws_quota` 约束 `WS_OP_GROW` 扩容），全程输出 `[service-pm][audit]` 审计行；`sos-kernel` 零改动，维持运行期零 `sudo`/`su`/`setuid` 与零 `kernel_caps` 提权不变量；
  - `/bin/caps` 扩展 `template list|load|apply` 与 `system status|set-max-safe-ttl|set-user-caps|set-ws-quota|probe`（剥离后 PIE 大小 ~28.6 KiB / 11 个 4 KiB 页）；验收覆盖 288 项宿主测试（含 `cap_policy` 与 `cmd_tests` 新增用例，0 警告）及双核 QEMU `caps-s2.sos` 端到端与对抗实测（含 6/6 票据与 `CAP_TARGET_USER` 绕过对抗探针、子进程单调能力收窄实测及未封存 ELF 越权拒绝）。

### 2.3 跨机增量同步与存储标记 API（D2 + D3，已完成 ✅）
- **应用级同步标记 API 与离线归档（D2，已完成 ✅）**：
  - 在 `crates/lore-store/src/sync_meta.rs` 实现 `SyncClass::{Sync, LocalOnly}` 与规范排序前缀表 `SyncMarkerMap`（最长前缀匹配、子路径显式覆盖父目录规则、`/pkg` 与 `/pkg/@src/...` 私有包安全底层恒定排除），并在 `segment.rs` 新增 BLAKE3 校验日志记录 `SYNC_MARKER = 5` 实现崩溃安全持久化与冷重启精确回放；
  - 在 `crates/shared/src/app_fs.rs`、`crates/sos-app/src/fs.rs`（Native PIE ELF / WASM / Host 三端统一）与 `service-exec` WASM `env::vfs` 宿主桥接层暴露 `sos_app::fs::{set_sync_class, get_sync_class}`（严格受包空间边界与 `CAP_FS_READ`/`CAP_FS_WRITE` 约束）；
  - 在 `crates/lore-store/src/archive.rs` 实现便携 `workspace-archive`（`SOSARC\0\x01`）格式导出与导入：导出过滤全部 `LocalOnly` 与 `/pkg*` 私有对象并附带 `BLAKE3("sos-archive-v1\0" || body)` 尾摘要；导入前两阶段逐对象校验域分离哈希与目录树对象图闭环完整性（单比特篡改或残缺包零污染拒绝），写入时按 CAS 地址去重并支持直接读写 FAT32 `/disk/*.sosa`。
- **跨节点增量 BLAKE3 CAS 同步与只读 `/shadow` 视图（D3，已完成 ✅）**：
  - 在 `crates/lore-store/src/sync_proto.rs` 实现按缺失哈希拉取的增量同步协议（`SyncAdvertisement`、`compute_want_list`、`compute_want_list_against_branch`、`encode_delta` `SOSDLT\0\x01` 与原子校验 `apply_delta`），提供由 `crates/net::ChannelMetrics::throughput_bps` 驱动的自适应批窗口 `adaptive_batch_bytes`（2 KiB / 8 KiB / 32 KiB 三档），并实现 3-way + 对称 `(mtime, object)` `.lww` 确定性并发收敛与非 `.lww` 冲突结构化报告；
  - 将全部重型归档、过滤、增量编码与校验留在 `lore-store` 与 `service-store`（新增 `CMD_SET_SYNC_CLASS`..`CMD_SYNC_DELTA_FROM_WANT` 与 `CMD_LOAD_POLICY`/`CMD_SAVE_POLICY`，仅限 `VFS_PID` / `PM_PID`），`service-vfs` 保持极薄透传并将 `/trash` 与只读远端影子挂载 `/shadow` 合一为单个共享只读分支处理器 `dispatch_ro_branch_space`（所有写操作返回 `EROFS`，严禁 `lore checkout shadow/*`，`VFS_IMAGE_LEN` 上限已扩至 `512 KiB`，当前体积 ~238 KiB），`/bin/lore` 完整支持 `sync <mark|class|list|export-delta|import-delta|serve-ws|pull-ws>`、`archive <export|import>` 与 `shadow <list|mount|drop>`；
  - **跨 VM 32B 邮箱实时增量同步 & S2 策略冷重启持久化（Round 2，已完成 ✅）**：在 `lore-store` 新增 `chan_sync.rs`、`policy_store.rs` 与 `RecordKind::Policy = 6`，在 `sos-services` 新增零分配 `chan_frame.rs`（`"SM"` 8B 帧头 + 24B 分片，与 `lore_store::chan_sync` 逐字节互通）并将 `/bin/shell` 镜像槽上限提升至 `96 KiB`（`SHELL_IMAGE_CAP`）、`service-vfs` 提升至 `512 KiB`（`VFS_IMAGE_LEN`）；`/bin/lore sync serve-ws <ws> [branch]` 与 `pull-ws <ws> <target>` 经 `ws_chan` 完成 `ws 1 -> ws 0` 跨 VM 实时增量同步并落盘 `/shadow/ws1`（跨冷重启保持可读且过滤 `LocalOnly`），`service-pm` 跨冷重启自动恢复 `SystemPolicy` 与自定义 `.cap` 模板（含启动期推送 `allow_experimental` 至 `IP_PID`）；同步补齐 Shell 日常用法（`$?`/`$VAR` 引号感知展开、`Ctrl-A/E/U/K/W/L`、`history [-c]`、4 级管道、`>>`、`;` 与 `Ctrl-C` 中断恢复终端主屏）与 Linux 风格交互式 `/bin/top`（`top`、`top -b`、`top -n`、`top -d` 与 `q`/`s`/`j`/`k`/`f`/`r`/`h` 快捷键）；验收覆盖宿主全量测试（0 失败，0 警告）及双核 QEMU 两次冷启动全量实测（含空闲宿主 CPU `< 3%` 复验）。
  - Phase 2.3 验收覆盖 **309 项**宿主测试（含 `lore-store` 基于真实 `crates/net::SimulatedChannel` 的双节点增量同步、低/高速吞吐自适应批大小、并发 `.lww` 收敛、单比特篡改/残缺零污染、冷重启回放，以及 `sos-app`/`wasm`/`spaces`/`apps` 新增用例，0 警告）与双核 QEMU 两次冷启动端到端实测（`/disk/sync-d2d3.sos` + `/disk/sync-reboot.sos`，实证双轨 `fileop.wasm`/`fileop.elf` 同步标记、`LocalOnly` 过滤与归档 100% 去重、`delta=1110B < full=1519B`、只读 `/shadow/peer-b` 与 `.lww` 合并，以及同步标记与 `/shadow` 视图跨冷重启完整持久保留）。

### 2.4 系统打磨、交互应用与外部兼容层（K2 + K4 + S3 + A5 + A4，全部已完成 ✅）
- **运行时底层打磨（Phase 2.4a：K2 + K4 + S3，已完成 ✅）**：
  - **弹性用户栈按需页扩容（K2，已完成 ✅）**：在 `shared` 统一定义弹性栈虚拟地址契约（`USER_STACK_TOP_VA = 0x4030_0000`、`USER_STACK_ELASTIC_MIN_VA = 0x402F_0000` 共 16 页 / 64 KiB、`USER_STACK_GUARD_VA = 0x402E_F000` 永久硬件 Guard Page）、`MAGIC_PAGE_FAULT` (`"PFLT"`) 与 `SYSCALL_FAULT_REPLY(21)`；`sos-kernel` 在零物理内存分配前提下新增 `ProcState::Faulted`、`mmu::is_user_mapped` 与 `ipc::deliver_page_fault`，对弹性栈区未映射页缺页挂起故障进程并上调观察者，对已映射页权限违例或护栏页以下访问保持即刻隔离终止；`service-pm` 将全部 4 KiB PIE 进程（含 `/bin/shell`）初始栈从 4 页降至 **2 页（8 KiB）**，仅响应内核合成（`sender == 0`）的 `MAGIC_PAGE_FAULT` 向 `service-mm` 按需分配并映射 4 KiB RW 页后经 `SYSCALL_FAULT_REPLY` 无损恢复，进程退出/崩溃时经 `CMD_RECLAIM` 全量归还 Slab 页（零泄漏）。
  - **驱动接口规范与通道治理（K4，已完成 ✅）**：在 `schema.rs` 将 `InterfaceChannel`（`Stable` / `Experimental` / `Deprecated`）压缩打包至 `OpcodeSpec.arg_kind` 高 2 位（维持严格 8 字节线协议零膨胀），新增 `blk v1.0` / `net v1.0` 静态 `DriverContract` 描述符、`NET_OPS` 与 `blk.sz0 [depr]` / `blk.xdbg [exp]` 治理示例操作，沉淀规范文档 [驱动接口规范与通道治理](architecture/driver-interface.md)；在 `cap_policy.rs`、`service-pm` 与 `service-ipc-reg` 贯通 S2 × K4 策略联动（`SYS_OP_SET_EXPERIMENTAL = 4` 单次审计凭证 → `CMD_SET_EXPERIMENTAL = 12`，仅限 `PM_PID`），默认拦截 `Experimental` 并返回 `Error::CapDenied`、对 `Deprecated` 记录 `[service-ipc-reg][deprecated]`，并经 `ps ipc` 与 `caps system set-experimental <on|off>` 在线可查可控。
  - **低开销进程粒度观测钩子（S3，已完成 ✅）**：在 `sos-kernel` 进程控制块内嵌零分配 `ProcMetrics`（`ipc_sent` / `ipc_recv` / `ipc_bytes` / `syscalls` / `page_faults`）并经 `KCAP_PROC` 门禁的 `SYSCALL_PROC_METRICS(22)` 暴露，在 `service-pm` 维护固定 16 槽 `ProcObs`（`mapped_pages` / `stack_grows` / `cap_checks` / `cap_denials`）并经仅授权给 Shell、封存 `/bin/ps` 与 `/bin/top` 的 `CMD_PROC_STATS(0x14)` 汇总，`/bin/ps stats [pid]` 与 `/bin/top` 实时输出全系统与单进程遥测。
  - Phase 2.4a 验收覆盖 **313 项**宿主测试（0 失败，0 警告，含 `shared`、`pm_protocol`、`schema` 与 `cap_policy` 新增用例）及双核 QEMU 两次冷启动实测（`/disk/runtime-24a.sos` 实证 `caps probe-stack-grow` 两次 24 KiB 递归按需扩容与回溯逐字节校验、`caps probe-stack-overflow` 在 `0x402e_f000` 触发 `scause=15` 护栏拦截、`caps check-handle` 拒绝非特权直调 `SYSCALL_FAULT_REPLY`/`SYSCALL_PROC_METRICS`、`blk.size`/`blk.sz0`/`blk.xdbg` 三通道策略切换与重锁，以及封存 `/bin/ps stats` 实时遥测与未封存 ELF `CapDenied` 拒绝；`/bin/caps` 27 KiB、`/bin/ps` 10 KiB、`service-vfs` 238 KiB 未改动）。
- **用户层 ANSI/VT100 帧缓冲显示与 Workspace 监控（Phase 2.4b A5，已完成 ✅）**：
  - 在 `crates/sos-services/src/ansi_fb.rs` 实现纯 `no_std` 零堆分配字符网格帧缓冲 `FrameBuffer<W, H>`（默认 `80×24`，4 字节/格 = 7,680 字节）、严格越界裁剪、控制字节净化（阻断 `< 0x20 || >= 0x7f` 与原始 `\x1b` 转义注入）、线框/进度条合成（`draw_box` / `draw_bar`）、纯文本渲染（`render_plain`）、ANSI/VT100 全帧渲染（`render_ansi`）以及仅发送脏格连续区间的差分渲染（`diff_render`，两帧相同返回 `(0, 0)`）；
  - 新增第 36 个 4KiB W^X PIE 系统命令 **`/bin/top`**（`crates/apps/src/top_ops.rs` + `src/bin/top.rs`，双帧缓冲与上一帧快照驻留 `.bss`，**36/36** 系统命令全部通过 4KiB W^X ELF64 校验），在 `service-pm` 仅向封存 `/bin/top` 开放只读遥测（`CMD_PS` 静默汇总、`CMD_PROC_STATS`、`CMD_SYSTEM_POLICY`）与后台工作区冻融（`WS_OP_FREEZE`/`WS_OP_THAW`）；裸 `top` 进入备用屏幕（`\x1b[?1049h\x1b[?25l`）实时自动刷新并展示运行时间、实时增量（`+SLICE`/`+SYS`）与 4 档进程排序（`pid`/`sys`/`ipc`/`pages`），支持 `top -b`（精确 24 行纯文本帧，可管道给 `wc -l`/`grep`）、`top -n <count>` 与 `top -d <ms>`，退出或 `Ctrl-C` 均干净恢复主屏与光标。
- **可选 WASI Preview 1 沙盒兼容适配器（Phase 2.4b A4，已完成 ✅）**：
  - 在 `crates/sos-services/src/wasm_wasi.rs`、`wasm.rs` 与 `service_exec.rs` 实现纯 `no_std` 零堆分配的 **`wasi_snapshot_preview1`** 适配层（完整保留原有 `env.*` 双轨 ABI 向后兼容），支持 14 项标准 WASI 导入（`args_sizes_get` / `args_get` / `environ_sizes_get` / `environ_get` / `fd_write` / `fd_read` / `fd_close` / `fd_fdstat_get` / `fd_prestat_get` / `fd_prestat_dir_name` / `path_open` / `clock_time_get` / `sched_yield` / `proc_exit`）与 `_start` 入口，将 `WasiScratch`（4×4 KiB 文件暂存）与解析后的 `wasm::Module` 置于 `service-exec` 的 MM 可写块 `EXEC_W_VA`（零 `.bss` 写入、零栈膨胀），`sos-kernel`、`hivebase`、`lore-store` 与 `service-vfs` 零改动；
  - 新增纯标准 WASI Preview 1 来宾程序 `crates/apps/examples/wasi_demo.rs`（`wasm32v1-none` 7.6 KiB，零 `sos-app`/`env.*` 依赖），以可选第三方包 `community/wasi-demo 1.0` 登记于 `packages.manifest`（默认不激活，按需装配）并放入 `/disk/wasi_demo.wasm` 实机验收；
  - Phase 2.4b 验收覆盖宿主单测（含 `ansi_fb`、`wasm_wasi`、`wasm` 与 `apps` 新增用例）及双核 QEMU 两次冷启动全量实测（`/disk/top-wasi.sos` 实证 `/bin/top` 批处理 24 行管道、备用屏幕零换行差分刷新与交互快捷键/`Ctrl-C` 终端恢复，以及 `wasi_demo.wasm` 的 `greet`/`stdin`/`write`/`cat`、路径穿越 `../etc/passwd` -> `EACCES(2)`、无租约 `/safe/key.txt` -> `EACCES(2)`、只读 `/trash` 写 -> `EROFS(69)` 与 `proc_exit(7)` 干净返回退出码 7；`service-vfs` 保持 238 KiB 未改动）。**至此 Phase 1 与 Phase 2 全部里程碑 100% 闭环 ✅**。
- **终端体验现代打磨（Batch UX-1，已完成 ✅）**：
  - 移除全部旧测试夹具输出噪声（`echo: argc=...`、`pwd ->`、`clear -> ok`、文件/文本命令尾部汇总、`(structured, not silent)`、`D40-3 interception at vfs` 与 `[sos-services] apps-shell:`），统一 `<cmd>: <target>: <reason>` 可读错误信息与静默成功契约（`echo [-n]`、`pwd`、`clear`、`wc [-l|-c]`、`blake3sum`、`cmp`、`dd`、`test` 及全部文件/文本命令）；
  - 在 `sos-app` 暴露跨目标 `is_stdout_captured()`，`ls [-l|-1] [path]` 在交互终端自动按 80 列多列彩色排版（`trash/`/`shadow/` 青色、普通目录粗体蓝、`/bin` 与 `/pkg` 文件绿色），管道/重定向时零 ANSI 转义降级为每行一条纯文本，`-l` 输出列对齐长格式；
  - `/bin/shell` 升级为彩色工作区编号提示符（`[ws<id>] <cwd> > ` / 失败时红色 `[<N>] > `）与简洁 2 行欢迎横幅；
  - 新增 `SYSCALL_KLOG(23)`（仅限 `pid < SHELL_PID` 的系统服务，普通应用返 `CapDenied`）、`WS_OP_KLOG_WRITE(19)`、`WS_OP_KLOG_DUMP(20)`、每工作区 16 KiB `hivebase::klog` 环形缓冲与第 **37** 个 4KiB W^X PIE 命令 **`/bin/dmesg [-c]`**，底座/内核/服务常规日志静默入环，严重故障与安全审计同时输出 UART 与 `klog`。
- **日常系统工具集与现代 Shell 人机工效（Batch UX-2，已完成 ✅）**：
  - 在 `service-mm` 新增任意调用方可读的内存池遥测命令 `CMD_MEM_INFO(10)`（32B 紧凑编码 `MemInfo`，返回 2 MiB 区块池与 4 KiB Slab 页池容量及使用量）并在 `MM_OPS` 注册；在 `service-pm` 仅向封存 `/bin/free` 开放只读 `WS_OP_QUOTA`、仅向封存 `/bin/uptime` 开放静默只读 `CMD_PS` 进程计数；
  - 新增 5 个日常可管道 4KiB W^X PIE 系统工具（全量 **42/42** 系统命令全部通过 4KiB W^X ELF64 校验，均支持 `-h`/`--help` 并经 `sos_app::write` 输出）：`/bin/df`（78 列对齐展示 ScriptOS 全部 8 空间 `/data`/`/safe`/`/tmp`/`/disk`/`/bin`/`/pkg`/`/trash`/`/shadow` 实时状态，动态 `ws 2+` 上 `/disk` 优雅报告 `unavailable`）、`/bin/which <cmd...>`（统一解析 Shell 内建、`/bin` 系统 PIE、`/pkg` 官方包与 `<source>/<pkg>` / `@<realm>/...` 限定包）、`/bin/free`（展示 2 MiB 块池、4 KiB 页池与当前工作区配额）、`/bin/uptime`（展示 10 MHz CLINT 运行时间、活跃/交互工作区数与活进程数）及 `/bin/uname [-a|-s|-r|-m]`；
  - 升级 `/bin/shell` 日常人机工效：`cd` 无参进入 `/data`（不可用时回退 `/`）、`cd -` 基于 `OLDPWD` 往返切换并打印新目录；`alias` 无参列表展示与 `unalias <name...> | -a`；Tab 补全支持 Token 0（内建 + `/bin` + 活动 `/pkg` 包去重）、Token 1 真实子命令/选项（`ws`/`lore`/`caps`/`pkg`/`ps`/`top`/`dmesg`/`uname`）与完整目录前缀路径补全（目录自动补 `/`）；命令历史迁移至持久 FAT32 `/disk/.history`（启动加载、`history -w` 与 `exit` 落盘、`history -c` 同步清空，动态 `ws 2+` 无 `/disk` 时静默退化为内存环，零 Lore `/data` 脏页污染），经双核 QEMU 两次冷启动全量验证。
- **交互分页器、全屏编辑器、Workspace 命名与全局切屏热键（Batch UX-3，已完成 ✅）**：
  - 在 `shared` 新增零指针翻译寄存器打包操作码 `WS_OP_SET_NAME(21)`（`KCAP_PROC` 门控，经 `service-pm::CMD_WS_OP` 仅授权给 Shell 与封存 `/bin/ws`）与只读 `WS_OP_GET_NAME(22)`（任意用户进程可读），在 `hivebase::workspace` 维护受 `HS_LOCK` 保护的 `1..=16` 字节 ASCII 名称表（校验 `[a-zA-Z0-9_-]`、拒绝纯数字与跨活槽重名、销毁自动清空）；`/bin/ws` 支持 `ws create [--compute] [name]`、`ws rename <id|name> <new>`、`ws list` 的 `NAME` 列及全子命令 `<id|name>` 解析，`/bin/shell` 提示符即时显示 `[<name>] <cwd> > `，`/bin/top` Workspaces 面板同步展示工作区名称；
  - 在 `hivebase::console` 实现 2 状态 `Ctrl-]` (`0x1D`) 全局前缀热键过滤器（严格在释放 `RX_LOCK` 后执行，绝不持锁调用 `ws_switch`）：`Ctrl-] 0..7` 瞬时切换前台交互工作区（触发 `TRAP_ROT_STIP` 立即轮转主核与 `FG_EPOCH` 提示符重绘，命令行运行中或 `top` 期间均即时生效）、`Ctrl-] l` 打印紧凑实时工作区摘要、`Ctrl-] Ctrl-]` 透传字面 `0x1D`；
  - 新增第 43、44 个 4KiB W^X PIE 系统工具（全量 **44/44** 系统命令全部通过 4KiB W^X ELF64 校验）：`/bin/more [path]`（交互终端 23 行分页 + `--More--(XX%)` 提示条，支持 `Space`/`Enter`/`b`/`q`/`Ctrl-C`，管道/重定向时透明直通）与 `/bin/edit <path>`（基于 `FrameBuffer<80, 24>` + `\x1b[?1049h` 备用屏幕 + `diff_render` 脏格差分渲染的轻量全屏编辑器，16 KiB `.bss` 文档缓冲，支持 `Ctrl-S` 保存及 `EROFS` 只读提示、`Ctrl-Q` 未保存保护、方向键/`Home`/`End`/`PgUp`/`PgDn`/`Enter`/`Backspace`/`Delete`），经宿主单测与双核 QEMU 两次冷启动全量验收。

---

## 3. Phase 3：长期独立实验线（远期愿景，不阻塞主线）

以下方向具有较高探索不确定性或强硬件依赖，按需作为独立模块孵化，仅在触发条件成熟时接入主线：

- **E1 去中心化自组网（N3）**：基于 WireGuard/TUN 的跨异构链路自动中继与无服务器拓扑发现、无互联网设备的物理 PIN 双向认证就近入网、网关能力播报以及同账号多设备“注意力机制”路由。
- **E2 异构算力调度与统一内存（N4 + K3）**：面向 CPU / GPU / DPU 的算子能力队列与负载权重调度、内存可丢弃/不可丢弃分级与热插拔（Multics-like），以及跨机高速互联下的网络内存分层模型。
- **E3 异构 Guest 与高阶安全实验（W6 + S4）**：在虚拟机级 Workspace 中直接引导 Linux 等非 SoS 内核、Docker 式按包指定内核版本、可嵌套 `SYSTEM` 反病毒沙箱以及分布式平行投票安全层。

---

## 4. 明确拒绝回流的反模式（Permanent Non-Goals）

无论演进到哪个阶段，以下复杂度一律禁止引入核心路径：

1. **禁止内部服务间零信任密码学仪式**：不在进程创建、页映射或常规 IPC 路径上重算全镜像自哈希，不构造线性见证人/收据（Witness/Receipt）链。
2. **禁止在内核与服务中内嵌测试剧本**：不引入 `VERIFY` 模式分支或进程槽占位傀儡进程，所有验收由宿主单测与外部 QEMU 自动化脚本驱动。
3. **禁止破坏微内核最小化定位**：文件系统、包管理、ELF/WASM 解析、网络协议与兼容层一律留在用户态服务中演进，`sos-kernel` 始终保持最小 CPU 驱动规模。

---

## 5. 演进验收门禁

任意子阶段合入前必须同时满足：
1. **宿主全量单测全绿**（0 失败，0 编译警告）；
2. **双核 QEMU 端到端验收通过**（`cd crates/boot && ./run.sh test`，退出码 `0`，日志零 `PANIC`）；
3. **架构文档与本路线图状态同步更新**，确保文档永远描述真实可运行的系统。
