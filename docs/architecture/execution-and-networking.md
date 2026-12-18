# 双轨执行模型、4KiB W^X 分页与指标网络渠道

## 1. Native PIE ELF 与 WASM 透明双轨执行

Shell 默认以 `PATH=/bin:/pkg` 查找裸命令（`/bin` 始终优先于 `/pkg`，且 `/pkg/<cmd>` 仅解析默认主 Realm 官方包，第三方包挂载于 `/pkg/<source>/<name>` 永不遮蔽系统命令或官方包）。执行 `export PATH=/mnt/disk:/bin` 后，输入 `pie_demo.elf hello` 会启动 `/mnt/disk/pie_demo.elf`，并把 `hello` 作为第一个参数。带斜线的命令直接按 VFS 路径查找，例如 `/mnt/disk/demo.wasm`、`/pkg/@2/sum`、`/pkg/@3/community/sum`，或在 `cd /mnt/disk` 后执行 `./demo.wasm`。相对路径支持前导 `./`，其余分量沿用 VFS 的路径规则。

Shell 将选中的完整路径交给 `service-pm`，VFS 根据发起进程的权限读取目标文件。只读 `/bin` 从本次启动的命令镜像提供 **56 个**系统工具，只读 `system-services.bin`（`0x89A0_0000`）与引导包 `boot-services.bin` 提供 **9 个**系统服务。**全系统全部 65/65 个用户态二进制**（9 个系统服务 `service-pm`、`service-mm`、`service-ipc-reg`、`service-store`、`service-blk`、`service-vfs`、`service-assembler`、`service-net`、`service-exec` + 56 个 `/bin` 工具 `shell`、`echo`、`pwd`、`sleep`、`wc`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`clear`、`touch`、`mkdir`、`blake3sum`、`cp`、`dd`、`mv`、`write`、`test`、`cmp`、`rm`、`ls`、`find`、`netstat`、`snapshot`、`rollback`、`lore`、`ps`、`caps`、`ws`、`blktest`、`run`、`top`、`dmesg`、`df`、`which`、`free`、`uptime`、`uname`、`more`、`edit`、`kill`、`env`、`ifconfig`、`ping`、`dns`、`curl`、`shutdown`、`lsdev`、`du`、`lz4`、`stress`、`fastfetch`）均以 **4 KiB W^X PIE（`ET_DYN`）** 装载并配备 K2 弹性用户栈（初始 2×4 KiB = 8 KiB，按需扩容至 64 KiB，栈底 `0x402E_F000` 为永久未映射硬件 Guard Page；0 个平铺服务或 `/bin` 命令）。其中 `/bin/shell` 按 **ADR-T6** 实现为**无特权可重入多会话应用**（`MAX_SHELL_SESSIONS = 4`：1 个顶层会话 `SHELL_PID = 9` + 最多 3 层并发嵌套子会话 `shell [-i]` / `shell -c <cmd>` / `shell <script.sos>`）：每个会话启动时通过 `CMD_SHELL_INIT` 从 `service-pm` 获配各自独立的 2 MiB 非可执行（`PERM_RW`）工作块映射于 `0x4040_0000`，子会话自动继承父会话 `cwd` 与环境快照至隔离的 `Session Overlay`，支持标准流式管道捕获输出；子会话 `exit` 仅销毁自身并释放 2 MiB 工作块，顶层会话 `exit` 先将历史刷盘至 `/mnt/disk/.history` 后由 `service-pm` 自动自愈重拉新顶层会话，而整机有序关机由第 51 个独立工具 `/bin/shutdown`（`CMD_SYSTEM_SHUTDOWN`）显式触发。

### 内核流式环形管道与进程级注意力后台作业（F3）

- **真正并发的多级内核流式管道（`SYSCALL_PIPE = 25`）**：`sos-kernel` 内置 8 槽 × 4 KiB 环形流式管道（`MAX_PIPES = 8`），支持 `PIPE_OP_CREATE / READ / WRITE / CLOSE` 与标准 `Error::BrokenPipe(11)` 传播（任意进程退出/崩溃时内核 `on_process_exit` 自动关闭其持有的全部管道读写端并唤醒对端）。当 Shell 执行 2..=4 级全原生 PIE 管道（如 `cat /mnt/disk/input.bin | tr aA Aa | tr aA Aa | /mnt/disk/checksum.elf` 或 `cat | head -c 32 | wc -c`）时，所有阶段并发启动并通过 `sos-app` 流式管道句柄直接传递任意大小数据流（**零 16 KiB 截断、零 `/tmp/.pipe` 临时文件落盘**）；包含 Shell 内建、WASM 或脚本阶段的管道及单级输出捕获则透明回落至 16 KiB 共享捕获区（超 `16,376` 字节时输出 `[shell] warning: pipe output truncated at 16376 bytes`）。
- **进程/线程解耦注意力 `vtime` 调度、GPA `Futex`、同步 IPC 权重继承与后台作业控制（F3 + ADR-T10）**：`sos-kernel` 将 `MAX_PROCS = 32` 进程资源容器与 `MAX_THREADS = 64`（每进程上限 `MAX_THREADS_PER_PROC = 16`）1:1 线程执行流解耦，以线程为粒度运行注意力加权 `vtime` 调度器（前台 `WEIGHT_PROC_FG = 400`、系统服务与常态 `WEIGHT_PROC_NORMAL = 100`、后台作业 `WEIGHT_PROC_BG = 50`，携带 `IsaTag::{Rv64Gc, Rv64V, Wasm32, Accel}` 算力亲和标签），提供 `SYSCALL_THREAD(27)` 与 GPA 索引 `SYSCALL_FUTEX(28)`（`WAIT / WAKE / REQUEUE`），并在同步阻塞 IPC 发送期间自动将高权重客户端线程的注意力临时捐赠给目标系统服务（`donate_ipc_weight`），防止后台批处理拖慢前台交互 I/O。Shell 支持尾部 `&` 启动最多 8 个并发后台作业（`MAX_JOBS = 8`；带 `< file` 输入重定向的后台作业独占 4 KiB 私有只读 `stdin` 页，与后续前台 `< file` 互不覆盖），内置 `jobs` 与 `fg [%job]`（经 `SYSCALL_PROC_ATTENTION(24)` 将作业权重从 `50` 提升至 `400`），并提供第 45 个 `/bin` PIE **`/bin/kill <pid | %job_id>`**（严格保护 `0..=SHELL_PID(9)` 系统服务与 Shell）。

`echo [-n] [text...]`、`pwd`、`sleep <secs>`、`clear`、`wc [-l|-c] [path]`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`find`、`ls`、`df`、`which`、`free`、`uptime`、`uname`、`du`、`lz4` 与 `stress` 遵循标准 Unix 静默成功与可管道标准输出契约，错误统一以 `<cmd>: <target>: <reason>` 输出至控制台；其中 `grep`（`-r/-n/-c/-i/-l/-e/-j`）、`blake3sum`（`-r/-c/-j`，`ISA_TAG_RV64V`）、`sort`（`-r/-n/-u/-j` 并行分块归并）、`du`（`-s/-h/-b/-k/-a/-j` 并行目录统计）、`lz4`（`-d/-t/-f/-c/-j` `8 × 8 KiB` 条带并行 LZ4 + BLAKE3 帧校验，`ISA_TAG_ACCEL`）与 `stress`（`-c/-m/-f/-i/-t/-s` 异构多线程负载演示）直接构筑在 `sos_app::{thread, sync}` 1:1 线程池与 `Futex` 之上。`ls [-l|-1] [path]` 在交互终端默认按 80 列多列彩色排版，管道/重定向或 `-1` 自动降级为无 ANSI 转义纯文本；`blktest`、`run` 与 `lore sync serve-net / pull-net` 在需要共享块数据面时经 `client::alloc_block` / `client::free_block` 显式借用并归还临时 2 MiB 块。

| 维度 | RISC-V Native PIE ELF 轨道（`\x7fELF`） | WASM IR 轨道（`\0asm`） |
|---|---|---|
| **典型负载** | 全部 9 个系统服务、全部 56 个 `/bin` 系统工具、独立编译的原生位置无关程序 | 跨架构可移植脚本、轻量插件、确定性沙盒函数 |
| **装载与重定位** | `sos-services::elf::ElfPlan` 解析 `ET_EXEC`/`ET_DYN`、校验段级与页级 W^X；运行期 PIE 进程由 `sos-services::aslr::AslrRng` 在 `0x4400_0000..0x4FE0_0000`（`48,513` 个 4 KiB 页槽）按进程随机化基址并应用 `R_RISCV_RELATIVE`（引导包 `PM`/`MM` 固定于 `0x4010_0000` `FixedBoot`） | 将任意 VFS `.wasm` 模块载入按需 4 KiB W^X PIE `service-exec` 模块窗口，经 `no_std` MVP 解释器校验并执行 |
| **硬件隔离保护** | 4KiB 独立叶页表：代码段 `PAGE_PERM_RX`、只读数据与 `ARGV` 页 `PAGE_PERM_R`、数据/弹性栈页 `PAGE_PERM_RW`（初始 8KiB `0x402F_E000..0x4030_0000`，准入期预承诺 14 页懒加载配额按需扩容至 64KiB `0x402F_0000..0x4030_0000`）+ 永久未映射硬件 Guard Page (`0x402E_F000`) | 64KiB 线性内存显式边界检查 + 受控宿主系统调用桥接（原生 `env.*` 与可选 `wasi_snapshot_preview1.*` 适配器） |

### 可选 WASI Preview 1 沙盒兼容层（A4）

`service-exec`（4 KiB W^X PIE）在完整保留原生 `env.*` 双轨 ABI 的同时，经 `crates/sos-services/src/wasm_wasi.rs` 提供纯 `no_std` 零堆分配的 **`wasi_snapshot_preview1`** 适配层，作为可选用户态兼容能力（不向 `sos-kernel`、`hivebase`、`lore-store` 或 `service-vfs` 引入 POSIX 语义）：

- **标准入口与导入**：自动识别 `_start`（`() -> ()`）与 **17 项** WASI Preview 1 导入（`args_sizes_get` / `args_get` / `environ_sizes_get` / `environ_get` / `fd_write` / `fd_read` / `fd_seek` / `fd_tell` / `fd_filestat_get` / `fd_close` / `fd_fdstat_get` / `fd_prestat_get` / `fd_prestat_dir_name` / `path_open` / `clock_time_get` / `sched_yield` / `proc_exit`，完整支持 `WASI_FDFLAGS_APPEND` 及标准流 `fd_seek/fd_tell -> WASI_ESPIPE`）。其中 `proc_exit(code)` 在确定性关闭全部活跃 VFS 文件描述符后以正常退出状态码 `code` 终止解释器循环（不视为执行陷阱）。
- **直连 VFS 有状态 `OpenFile` FD 流式架构（零 4 KiB 缓冲上限）**：`WasiScratch`（8 个轻量级描述符槽位，驻留于 `EXEC_WASI_SCRATCH_VA`）通过 `WasiFdOps` 直接桥接 `service-vfs` 的有状态 `OpenFile` / `FdTable`（`CMD_OPEN`、`CMD_FD_READ`、`CMD_FD_WRITE`、`CMD_FD_SEEK`、`CMD_FD_STAT`、`CMD_CLOSE`），彻底解除单文件 4 KiB 暂存上限，支持任意尺寸（实测 `40,960 B` 多轮随机 `seek/tell/stat`）流式文件读写；每次 FD 读写/定位/状态查询均由 `service-vfs` 实时重验限时 `/safe` 租约，且无论正常返回、`proc_exit` 或 WASM 陷阱均无条件触发 `close_all` 与 `CMD_PROC_EXIT` 双重确定性回收。
- **能力与路径沙盒**：所有文件操作严格限定在预打开根目录句柄 `fd = 3`（`"/"`）之下；`normalize_wasi_path` 拒绝空路径、NUL 字节、超长路径、前导 `/` 与任意 `..` 目录穿越（返回 `WASI_EACCES` / `WASI_EINVAL`），所有 VFS 权限、七根命名空间围栏与只读挂载拦截无损映射为标准 WASI errno（如 `ERR_CAP_DENIED -> EACCES(2)`、`ERR_ROFS -> EROFS(69)`、`ERR_NOENT -> ENOENT(44)`）。
- **按需装配与在线动态安装示例**：`crates/apps/examples/wasi_demo.rs` 为零 `sos-app` 依赖的纯标准 WASI Preview 1 来宾（含 `stream40k` 40 KiB 流式校验模式），既以 `community/wasi-demo 1.0` 可选包形式登记于 `packages.manifest`，亦支持经 `pkg install` 在线安装至持久 `Lore CAS` 动态包槽并激活执行。

### ANSI/VT100 帧缓冲、`/bin/top`、`/bin/more` 与 `/bin/edit`（A5 + UX-3）

`crates/sos-services/src/ansi_fb.rs` 实现纯 `no_std` 字符网格帧缓冲 `FrameBuffer<80, 24>`（4 字节/格，共 7,680 字节）：所有写入与渲染均执行严格边界裁剪及控制字节净化（将 `< 0x20 || >= 0x7f` 替换为 `' '` 以杜绝未受信任文本向终端注入原始 ESC 序列），支持 `render_plain`（无转义 24 行纯文本）、`render_ansi` / `render_ansi_fullscreen`（全屏逐行定位零换行 VT100 SGR）与 `diff_render`（仅对相邻脏格连续区间发射光标定位与 SGR 增量）。

- **`/bin/top`**：将双帧缓冲与上一帧采样快照置于 `.bss`，汇总 `WS_OP_LIST`/`STATUS`/`GET_NAME`/`CHAN_METRICS`/`SCHED_INFO`、`PM::CMD_PS`/`CMD_PROC_STATS`/`CMD_PROC_MAPS`/`CMD_SYSTEM_POLICY` 输出运行时间、工作区名称、总活跃线程数（`| <N> thr`）、后台作业真实命令名（如 `stress &`）、实时注意力权重（`WT`）、所在核（`H`）、实时增量（`+SLICE`/`+SYS`）与三栏监控；裸 `top` 进入备用屏幕（`\x1b[?1049h\x1b[?25l`）持续差分刷新，支持 `top -b`（可管道至 `wc -l` / `grep`）、`top -n <count>`、`top -d <ms>` 与 `q`/`s`/`j`/`k`/`f`/`r`/`h` 交互键，退出及 `Ctrl-C` 均恢复主屏与光标。
- **`/bin/more [path]`**：交互终端按 23 行分页并显示反白 `--More--(XX%)` 提示条（`Space` 翻页、`Enter` 单行、`b` 回翻、`q`/`Ctrl-C` 退出）；当 `sos_app::is_stdout_captured()` 为真（管道或重定向）时直接透传全部正文并退出 `0`。
- **`/bin/edit <path>`**：复用 `FrameBuffer<80, 24>` + 备用屏幕（`\x1b[?1049h`）+ 脏格 `diff_render` 实现零闪烁全屏编辑器（16 KiB `.bss` 文档缓冲与纯逻辑 `EditDoc`），支持 `Ctrl-S` 保存（含只读空间 `EROFS` 友好提示不丢失编辑）、`Ctrl-Q` 退出（未保存二次确认保护）、`Ctrl-L` 强刷、方向键/`Home`/`End`/`PgUp`/`PgDn`/`Enter`/`Backspace`/`Delete`，退出恒恢复主屏与光标。

### 同源 Rust 应用

应用依赖 `sos-app`，用 `sos_app::entry!(main)` 声明入口，用 `sos_app::write(bytes)` 输出原始字节。`main` 返回时，原生端自动关闭流式管道写端并调用退出系统调用，WASM 端从导出的 `run` 返回。普通运行时，输出显示在控制台。示例源码见 [hello.rs](../../crates/sos-app/examples/hello.rs)。

从仓库根目录执行以下命令可单独构建两种文件。原生输出为 `target/riscv64gc-unknown-none-elf/release/examples/hello`，WASM 输出为 `target/wasm32v1-none/release/examples/hello.wasm`。WASM 示例的 4 KiB 链接栈与静态数据共用执行器的一页线性内存。

```sh
RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
  cargo rustc -p sos-app --example hello --release --target riscv64gc-unknown-none-elf -- \
  -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
RUSTFLAGS="-C panic=abort -C opt-level=s" \
  cargo rustc -p sos-app --example hello --release --target wasm32v1-none -- \
  -C link-arg=-zstack-size=4096 -C link-arg=--strip-all
```

4 核（`-smp 4`）验收将示例放入测试盘的 `/mnt/disk/sdk.elf` 和 `/mnt/disk/sdk.wasm`，分别从 Shell 启动，并检查应用返回后下一条命令的执行结果。

应用用 `sos_app::arg(0)` 读取命令名后的第一个参数，用 `sos_app::var(b"SDK_CONTEXT")` 查询导出变量；用 `sos_app::read(&mut buf)` 分次读取标准输入（透明适配内核流式环形管道、`<` 文件重定向页或上游捕获页）；通过 `sos_app::fs::{read, write, list, set_sync_class, get_sync_class}` 访问 VFS 与同步分类标记（内部由零系统调用快路径 `FutexLock` 自动串行化同进程多线程 RPC，且进程级 2 MiB `WORK_VA` 工作块单次按需初始化）；通过 `sos_app::monotonic_ticks()` 与 `yield_now()` 访问时钟与调度；通过 `sos_app::ws_send` / `ws_recv` 交换 1..=32 字节跨 Workspace 邮箱帧。按 **ADR-T10**，`sos-app` 同时提供双层并发 SDK：`sos_app::sync`（Drepper 三态 `FutexMutex`、带 `FUTEX_OP_REQUEUE` 防惊群的 `FutexCondvar`、`Parker`）、`sos_app::thread`（`spawn` / `spawn_tagged`、`tp` TLS、`IsaTag` 与 `JoinHandle`，原生 PIE 1:1 抢占式线程）以及 `sos_app::coro`（`LocalExecutor`、`block_on`、`yield_now`、`sleep_ticks`、`join2`/`join3`、有界 `Channel`，零堆分配单线程无栈协程，在 `riscv64` 原生 PIE 与 `wasm32v1-none` 双轨同源运行，示例见 [coro_demo.rs](../../crates/sos-app/examples/coro_demo.rs)）。

### 进程装配态启动与故障隔离闭环

- **两阶段无竞态启动、按进程 PIE ASLR 与预承诺准入（ADR-T7）**：装载运行期 4KiB PIE ELF 时，`service-pm` 先从 `AslrRng` 抽取 `0x4400_0000..0x4FE0_0000` 内的 4KiB 对齐随机装载基址（无硬件 TRNG 时显式标记 `EntropyQuality::DegradedNoEntropy`），调用 `process_create(0, 0, entry_va)` 创建处于 `Suspended` 装配态的空地址空间进程，并通过 `MM::CMD_MM_COMMIT(COMMIT_OP_SET, pid, 14)` 预先锁定 K2 弹性栈懒加载物理承诺页（配额不足立即拒绝准入并回滚）；完成全部 4KiB W^X 页重定位映射、流式管道绑定、注意力权重设置与 `watch` 注册后，再调用 `process_start(pid, entry_va, STACK_TOP_VA)` 原子切换至 `Ready`。若任一装配或预承诺步骤失败，`service-pm` 调用 `MM::CMD_RECLAIM` 回收已映射页与承诺配额，并经 `process_abort(pid)`（`SYSCALL_PROCESS_ABORT`）静默释放进程槽位。
- **K2 主线程与 ADR-T10 子线程弹性用户栈按需物化（微内核零分配上调 + 零无担保 Overcommit）**：全部运行期 4KiB PIE 主线程初始映射顶部 2 页 RW 栈（`0x402F_E000..0x4030_0000`，8 KiB）并持有 14 页未物化弹性栈承诺；子线程派生前通过 `service-mm::CMD_THREAD_STACK(15)` 在 `0x4140_0000..0x4150_0000` 领用 64 KiB 栈槽（底端 4 KiB 永久 Guard Page + 顶部 2 页初始 RW + 13 页未物化弹性栈承诺）。当主线程或子线程栈访问落入各自未映射弹性窗口时，`sos-kernel` 保留该线程 `TrapFrame` 并将其置为 `ThreadState::Faulted`（同进程其余线程不受干扰），向 `service-pm` 投递携带 `(fault_pid, fault_tid)` 的 `MAGIC_PAGE_FAULT` 消息；`service-pm` 以 `ALLOC_PAGE_CONSUME_COMMIT` 标志向 `service-mm` 申请 1 页清零 4KiB 物理页（扣减预承诺余量，保持全工作区总承诺页 `pinned + reserved` 恒定不变），映射为 RW 后经 `SYSCALL_FAULT_REPLY(21, fault_pid | (fault_tid << 16), FAULT_ACTION_RESUME)` 精准唤醒故障线程；子线程退出 `join` 时经 `CMD_THREAD_STACK(FREE)` 归还该槽全部已物化页与剩余承诺，进程退出或受监督服务崩溃重生时随 `service-mm::CMD_RECLAIM` 一并清零回收。
- **硬件异常遏制、前台精准 `Ctrl-C` 中断与自动回收**：若进程尝试改写自身 `RX` 代码页或下溢触碰 Guard Page（`0x402E_F000`），微内核不触发上调，立即销毁故障进程并通知 `service-pm`（用户进程自动回收槽位，受监督系统服务触发确定性原槽自愈重启）。运行前台任务或管道期间按下 `Ctrl-C` (`0x03`) 时，`service-pm` 仅精准中止前台进程/管道组并以退出码 `130` 恢复 Shell（后台 `&` 作业不受干扰，Shell 自动发射 `\x1b[?25h\x1b[?1049l\x1b[0m` 恢复光标与主屏）。

### Shell 脚本与 Workspace 初始化

同一命令入口接受 `.sos` 文本文件和首行为 `#!sos` 的无扩展名文件（支持四层嵌套、`$1..$9`、`&&`/`||`/`;`、流式管道与 `exit <code>`）。构建脚本从宿主的 `SOS_WORKSPACE_INIT_DIR` 读取可选的 `0.sos` 和 `1.sos`，在对应交互 Workspace 首次进入前台时自动执行。

## 2. 内存管理：微内核 4KiB 机制与用户态统一页帧/块分配器解耦

内存子系统严格划分为三层，职责互不越界：

1. **HS 态物理配额与动态交互扩容层（`hivebase`）**
   通过解析设备树（DTB）发现物理内存，以 2MiB 帧为单位管理各 Workspace（含交互式 `ws 0..7` 与计算工作区）的物理容量上限，支持在线动态扩容（`ws grow`，交互式最高扩至 `64 MiB`，映射 GPA `0x8700_0000..0x8900_0000` 并通过 `WS_OP_GPA_TO_HPA(25)` 向客户机暴露真实 HPA）、配额查询（`ws quota`）与安全收缩归还（`ws shrink`）。
2. **VS 态页表原语与硬件隔离层（`sos-kernel::mmu`）**
   同时支持服务大块零拷贝数据面所需的 2MiB 大页原语（`map_block` / `unmap_block`）与全系统服务/应用细粒度隔离所需的 **4KiB L0 页表原语**（`map_page` / `unmap_page`，`L0_POOL_CAP = 192`）。内核在系统调用入口校验 `kernel_caps`、强制 `!(W && X)`、保护共享缓存区只读，并永久禁止将 QEMU 16550 UART `0x1000_0000` 以 `U=1` 映射给任何用户进程。
3. **VU 态统一 4 KiB 页帧 / 2 MiB 块分配策略与监督编排层（`service-mm` + `service-pm` + `crates/mem`）**
   - **`service-mm`（PID 2，4 KiB W^X PIE，持 `KCAP_MAP | KCAP_MINT_GRANT`）**：基于 `TieredFramePool`（`crates/sos-services/src/mm_tier.rs`）实现覆盖 `0x8520_0000..0x8900_0000` 的**统一 4 KiB 页帧、2 MiB 区块分配器、ADR-T7 显式物理内存承诺账本与 Phase 3 E2 分级可丢弃内存页池**（默认 `32 MiB` 配额下管理 `15 × 2 MiB = 30 MiB / 7,680 × 4 KiB` 页，在线 `ws grow` 至 `64 MiB` 时无损扩展至 `31 × 2 MiB = 62 MiB / 15,872 × 4 KiB` 页）。物理页严格划分为 **Pinned（不可丢弃承诺页，自底向上聚拢分配）** 与 **Discardable（可随时无损丢弃的只读内容寻址缓存页 `CMD_MM_CACHE(14)`，256 槽 = 1 MiB 窗口，自顶向下聚拢分配且不扣减匿名可写承诺配额）** 两级：当 4 KiB Pinned 页分配遭遇池满时自动执行 Second-Chance Clock 页面驱逐；当 2 MiB 大块分配（`CMD_ALLOC`）无空闲整帧时自动整帧聚拢回收纯可丢弃帧；当交互式工作区执行 `ws shrink`（`CMD_MM_SHRINK(11)`）时自动无损驱逐顶部扩展窗口内的纯可丢弃帧（若含 Pinned 页则原子回滚拒绝）。在全路径上强制校验 `pinned_pages + reserved_pages <= capacity_pages`，并通过 `CMD_MEM_INFO(10)` 与 `CMD_MM_CACHE(CACHE_OP_STATS)` 向 `/bin/free [-c|-t|-d]` 实时暴露承诺账本与分级缓存命中/驱逐遥测。
   - **`service-pm`（PID 1，4 KiB W^X PIE，持 `KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`）**：作为特权进程/设备/Workspace 变更原语与常驻服务监督树（`PID 3..=8`）的唯一用户态编排者。
   - **`crates/mem`**：为服务内部堆提供带外 `Page` 描述符与分级（Size-Class）分配器，杜绝块头越界写破坏堆元数据。

## 3. 常驻受监督指标化网络渠道与跨 QEMU L2 增量同步

ScriptOS 在节点内与节点间贯穿统一的**性能指标化通道（Metric-Driven Channel）**思想：

- **常驻受监督中断驱动 `service-net`（`NET_PID = 8`）、零堆微协议栈与跨 QEMU UDP L2 增量同步**：
  `service-net` 作为常驻受监督 4 KiB W^X PIE 服务运行于 `PID 8`（按 FDT 分配结果私密映射 1×4 KiB VirtIO-net MMIO 页、绑定 PLIC IRQ 并经 `SYSCALL_IRQ(26)` 驱动中断唤醒的 `VirtioChannel`，无物理网卡工作区默认激活内置 `VirtualPeer` 的 `SimulatedChannel`，支持 `ifconfig chan <virtio|simulated>` 运行期热切换），内建零堆确定性微协议栈（Ethernet II、ARP 缓存学习、IPv4/ICMPv4 Echo、带压缩指针防环与 TTL 缓存的 UDP DNS 客户端、单流式非阻塞 TCP/HTTP 1.x 状态机），配套 `/bin/{ifconfig,ping,dns,curl,netstat}` 五大网络工具。在此之上，`/bin/lore sync serve-net [branch]` 与 `/bin/lore sync pull-net <target-branch>` 通过自定义以太网类型 `ETHERTYPE_LORE_SYNC = 0x88B6` 在两台独立 QEMU 实例之间传输 `chan_frame` 三阶段 BLAKE3 CAS 增量同步协议，实现跨机器零重复对象传输与 `.lww` 合并收敛。
- **跨 Workspace 受控交换通道（`hivebase::channel`）**：
  HS 层为每个 Workspace 维护独立的有界邮箱环与同构指标账本（收发帧数、字节数、投递时延 ticks 与丢包计数），使 4 核对称无绑定 SMP 调度池中的全部交互 Workspace（`ws 0`、`ws 1`、`ws 2..7`）与并行计算 Workspace 能够在零共享可写内存的前提下高效安全协同。
