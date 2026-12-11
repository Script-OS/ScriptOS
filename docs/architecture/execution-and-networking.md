# 双轨执行模型、4KiB W^X 分页与指标网络渠道

## 1. Native PIE ELF 与 WASM 透明双轨执行

Shell 默认以 `PATH=/bin:/pkg` 查找裸命令（`/bin` 始终优先于 `/pkg`，且 `/pkg/<cmd>` 仅解析默认主 Realm 官方包，第三方包挂载于 `/pkg/<source>/<name>` 永不遮蔽系统命令或官方包）。执行 `export PATH=/disk:/bin` 后，输入 `pie_demo.elf hello` 会启动 `/disk/pie_demo.elf`，并把 `hello` 作为第一个参数。带斜线的命令直接按 VFS 路径查找，例如 `/disk/demo.wasm`、`/pkg/@2/sum`、`/pkg/@3/community/sum`，或在 `cd /disk` 后执行 `./demo.wasm`。相对路径支持前导 `./`，其余分量沿用 VFS 的路径规则。

Shell 将选中的完整路径交给 `service-pm`，VFS 根据发起进程的权限读取目标文件。只读 `/bin` 从本次启动的命令镜像提供 44 个系统工具。构建新镜像后，使用已有磁盘启动也会得到新工具。全部 **44/44 个**系统命令（包括交互式 `/bin/shell` 与全部 43 个命令行工具：`echo`、`pwd`、`sleep`、`wc`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`clear`、`touch`、`mkdir`、`blake3sum`、`cp`、`dd`、`mv`、`write`、`test`、`cmp`、`rm`、`ls`、`find`、`netstat`、`snapshot`、`rollback`、`lore`、`ps`、`caps`、`ws`、`blktest`、`run`、`top`、`dmesg`、`df`、`which`、`free`、`uptime`、`uname`、`more`、`edit`）均以 4 KiB W^X PIE（`sos-app`）装载并配备 K2 弹性用户栈（初始 2×4 KiB = 8 KiB，按需扩容至 64 KiB，栈底 `0x402E_F000` 为永久未映射硬件 Guard Page；0 个平铺 `/bin` 命令）。其中交互式 `/bin/shell` 采用**分离内存模型**：代码/只读数据/数据/.bss、初始 2×4 KiB 弹性栈（上限 64 KiB + Guard Page）与 1×4 KiB 只读启动页按 4 KiB W^X 粒度映射（代码基址 `0x4010_0000`），另由 PM 映射独立 2 MiB 非可执行（`PERM_RW`）共享数据面块于 `0x4040_0000` 承载路径、文件缓冲、环境变量、管道与四层脚本快照；退出时先将命令历史刷新至 FAT32 `/disk/.history`（无 `/disk` 时静默跳过），随后 PM 先批准 `CMD_EXIT_REQUEST` 并保持 `watch` 生效，待内核销毁 `SHELL_PID` 投递 `MAGIC_DEATH` 后再回收 4 KiB 页与 2 MiB 数据面块并触发关机级联。普通子命令在开始执行前即归还暂存块，PM 将 `EXEC_NATIVE` 与 `EXEC_NAME` 解耦以保留 `ps`、`caps`、`run`、`top`、`dmesg`、`free`、`uptime` 等系统命令标签与授权上下文。若所选文件无法执行，Shell 报告对应路径的错误。

`echo [-n] [text...]` 按单空格分隔直接输出参数内容并附带尾换行（`-n` 抑制尾换行，0 参数输出空行），例如 `echo "hello world" > /tmp/f` 写入精确 12 字节，`echo -n abc | wc -c` 输出 `3`。`run echo` 通过同一份 `/bin/echo` 运行，不受 PATH 同名遮蔽。

执行 `cd /tmp` 后，`pwd` 和 `/bin/pwd` 均输出 `/tmp`。Shell 只为系统路径传入工作目录，其他目录中名为 `pwd` 的应用接收用户输入的参数。`sleep <secs>` 等待指定秒数后静默成功退出（参数非法时返回退出码 1）；`clear` 仅向终端发送 `\x1b[2J\x1b[H` 清屏。

`wc [-l|-c] [path]` 经 `sos_app::write` 输出标准计数：`-l` 仅输出 `<lines>`，`-c` 仅输出 `<bytes>`，默认输出 `<lines> <bytes> <source>`（单文件上限 48,640 字节，参数或文件读取错误向控制台输出 `<cmd>: <target>: <reason>` 并返回 1）。

`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`find`、`ls`、`df`、`which`、`free`、`uptime` 与 `uname` 遵循标准 Unix 静默成功与可管道标准输出契约，仅向标准输出写入实际正文、表格或条目（无尾随 `-> N bytes` / `-> N matches` / `-> ok` 汇总噪声；16 KiB / 4 页共享捕获区 `0x4003_0000..0x4003_4000`，有效载荷上限 `16,376` 字节，超限时置位 `truncated` 标志并由 Shell 输出 `[shell] warning: pipe output truncated at 16376 bytes`；`/tmp` `ramfs` 容量 64 KiB），错误统一以 `<cmd>: <target>: <reason>` 输出至控制台。其中 `ls [-l|-1] [path]` 在交互终端（`!sos_app::is_stdout_captured()`）默认按 80 列多列彩色排版（`trash/` 与 `shadow/` 青色、其余目录粗体蓝、`/bin` 与 `/pkg` 文件绿色），管道/重定向或 `-1` 自动降级为无 ANSI 转义的每行一条纯文本，`-l` 输出列对齐长格式；`mkdir`、`touch`、`rm`、`cp`、`mv`、`write`、`test` 及一致的 `cmp` 成功时均静默返回 `0`，`dd` 输出简洁 `<N> bytes copied`，`blake3sum` 输出标准 `<64-hex>  <source>`，`/bin/dmesg [-c]` 经 `WS_OP_KLOG_DUMP(20)` 转储或清空本工作区 16 KiB 启动与内核/服务环形日志，`df` / `which` / `free` / `uptime` / `uname` 分别展示 8 空间实时状态、内建/`/bin`/`/pkg` 命令来源、MM 2 MiB/4 KiB 池与配额、系统运行时间及系统标识。上述文件/文本 PIE 工具及 `blake3sum` 在省略路径参数且启动页标记 `stdin::PRESENT` 时自动从 `<stdin>` 读取。`clear`、`touch`、`mkdir`、`write`、`cp`、`mv`、`dd`、`test`、`cmp`、`rm`、`ls`、`find`、`blake3sum` 以及 `snapshot`、`rollback`、`lore`、`df`、`which` 均经零 HPA `app_vfs::Client` 与 `service-vfs` 通信，大缓冲与递归每层数组驻留函数局部 `.bss`；`blktest` 与 `run` 在需要共享块数据面时经 `client::alloc_block` / `client::free_block` 显式借用并归还临时 2 MiB 块，`ps`、`caps`、`ws`、`netstat`、`dmesg`、`free`、`uptime`、`uname` 直接使用系统调用与服务 IPC。

| 维度 | RISC-V Native PIE ELF 轨道（`\x7fELF`） | WASM IR 轨道（`\0asm`） |
|---|---|---|
| **典型负载** | 系统工具、计算密集型任务、独立编译的原生位置无关程序 | 跨架构可移植脚本、轻量插件、确定性沙盒函数 |
| **装载与重定位** | `sos-services::elf::ElfPlan` 解析 `ET_EXEC`/`ET_DYN`、校验段级与页级 W^X、按 `PIE_DEFAULT_BASE` (`0x4010_0000`) 应用 `R_RISCV_RELATIVE` 动态重定位 | 将任意 VFS `.wasm` 模块载入 `service-exec` 模块窗口，经 `no_std` MVP 解释器校验并执行 |
| **硬件隔离保护** | 4KiB 独立叶页表：代码段 `PAGE_PERM_RX`、只读数据与 `ARGV` 页 `PAGE_PERM_R`、数据/弹性栈页 `PAGE_PERM_RW`（初始 8KiB `0x402F_E000..0x4030_0000`，按需扩容至 64KiB `0x402F_0000..0x4030_0000`）+ 永久未映射硬件 Guard Page (`0x402E_F000`) | 64KiB 线性内存显式边界检查 + 受控宿主系统调用桥接（原生 `env.*` 与可选 `wasi_snapshot_preview1.*` 适配器） |

### 可选 WASI Preview 1 沙盒兼容层（A4）

`service-exec` 在完整保留原生 `env.*` 双轨 ABI 的同时，经 `crates/sos-services/src/wasm_wasi.rs` 提供纯 `no_std` 零堆分配的 **`wasi_snapshot_preview1`** 适配层，作为可选用户态兼容能力（不向 `sos-kernel`、`hivebase`、`lore-store` 或 `service-vfs` 引入 POSIX 语义）：

- **标准入口与导入**：自动识别 `_start`（`() -> ()`）与 14 项 WASI Preview 1 导入（`args_sizes_get` / `args_get` / `environ_sizes_get` / `environ_get` / `fd_write` / `fd_read` / `fd_close` / `fd_fdstat_get` / `fd_prestat_get` / `fd_prestat_dir_name` / `path_open` / `clock_time_get` / `sched_yield` / `proc_exit`）。其中 `proc_exit(code)` 在刷新所有脏可写句柄后以正常退出状态码 `code` 终止解释器循环（不视为执行陷阱）。
- **零栈膨胀内存布局**：WASI 打开文件暂存区 `WasiScratch`（4 槽 × 4 KiB = ~17 KiB）与解析后的 `wasm::Module` 均驻留于 `service-exec` 的 2 MiB MM 可写区块（`EXEC_WASI_SCRATCH_VA` / `EXEC_PARSED_MODULE_VA`），维持只读缓存映像零 `.bss` 写入与 16 KiB 执行器栈安全余量。
- **能力与路径沙盒**：所有文件操作严格限定在预打开根目录句柄 `fd = 3`（`"/"`）之下；`normalize_wasi_path` 拒绝空路径、NUL 字节、超长路径、前导 `/` 与任意 `..` 目录穿越（返回 `WASI_EACCES` / `WASI_EINVAL`），所有 VFS 权限与只读挂载拦截无损映射为标准 WASI errno（如 `ERR_CAP_DENIED -> EACCES(2)`、`ERR_ROFS -> EROFS(69)`、`ERR_NOENT -> ENOENT(44)`）。
- **按需装配示例**：`crates/apps/examples/wasi_demo.rs` 为零 `sos-app` 依赖的纯标准 WASI Preview 1 来宾，以 `community/wasi-demo 1.0` 可选包形式登记于 `packages.manifest`（默认不激活），亦置于测试盘 `/disk/wasi_demo.wasm`。

### ANSI/VT100 帧缓冲、`/bin/top`、`/bin/more` 与 `/bin/edit`（A5 + UX-3）

`crates/sos-services/src/ansi_fb.rs` 实现纯 `no_std` 字符网格帧缓冲 `FrameBuffer<80, 24>`（4 字节/格，共 7,680 字节）：所有写入与渲染均执行严格边界裁剪及控制字节净化（将 `< 0x20 || >= 0x7f` 替换为 `' '` 以杜绝未受信任文本向终端注入原始 ESC 序列），支持 `render_plain`（无转义 24 行纯文本）、`render_ansi` / `render_ansi_fullscreen`（全屏逐行定位零换行 VT100 SGR）与 `diff_render`（仅对相邻脏格连续区间发射光标定位与 SGR 增量）。

- **`/bin/top`**：将双帧缓冲与上一帧采样快照置于 `.bss`，汇总 `WS_OP_LIST`/`STATUS`/`GET_NAME`/`CHAN_METRICS`、`PM::CMD_PS`/`CMD_PROC_STATS`/`CMD_SYSTEM_POLICY` 输出运行时间、工作区名称、实时增量（`+SLICE`/`+SYS`）与三栏监控；裸 `top` 进入备用屏幕（`\x1b[?1049h\x1b[?25l`）持续差分刷新，支持 `top -b`（可管道至 `wc -l` / `grep`）、`top -n <count>`、`top -d <ms>` 与 `q`/`s`/`j`/`k`/`f`/`r`/`h` 交互键，退出及 `Ctrl-C` 均恢复主屏与光标。
- **`/bin/more [path]`**：交互终端按 23 行分页并显示反白 `--More--(XX%)` 提示条（`Space` 翻页、`Enter` 单行、`b` 回翻、`q`/`Ctrl-C` 退出）；当 `sos_app::is_stdout_captured()` 为真（管道或重定向）时直接透传全部正文并退出 `0`。
- **`/bin/edit <path>`**：复用 `FrameBuffer<80, 24>` + 备用屏幕（`\x1b[?1049h`）+ 脏格 `diff_render` 实现零闪烁全屏编辑器（16 KiB `.bss` 文档缓冲与纯逻辑 `EditDoc`），支持 `Ctrl-S` 保存（含只读空间 `EROFS` 友好提示不丢失编辑）、`Ctrl-Q` 退出（未保存二次确认保护）、`Ctrl-L` 强刷、方向键/`Home`/`End`/`PgUp`/`PgDn`/`Enter`/`Backspace`/`Delete`，退出恒恢复主屏与光标。

### 同源 Rust 应用

应用依赖 `sos-app`，用 `sos_app::entry!(main)` 声明入口，用 `sos_app::write(bytes)` 输出原始字节。`main` 返回时，原生端调用退出系统调用，WASM 端从导出的 `run` 返回。普通运行时，输出显示在控制台。示例源码见 [hello.rs](../../crates/sos-app/examples/hello.rs)。

从仓库根目录执行以下命令可单独构建两种文件。原生输出为 `target/riscv64gc-unknown-none-elf/release/examples/hello`，WASM 输出为 `target/wasm32v1-none/release/examples/hello.wasm`。WASM 示例的 4 KiB 链接栈与静态数据共用执行器的一页线性内存。

```sh
RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
  cargo rustc -p sos-app --example hello --release --target riscv64gc-unknown-none-elf -- \
  -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
RUSTFLAGS="-C panic=abort -C opt-level=s" \
  cargo rustc -p sos-app --example hello --release --target wasm32v1-none -- \
  -C link-arg=-zstack-size=4096 -C link-arg=--strip-all
```

双核验收将示例放入测试盘的 `/disk/sdk.elf` 和 `/disk/sdk.wasm`，分别从 Shell 启动，并检查应用返回后下一条命令的执行结果。

应用用 `sos_app::arg(0)` 读取命令名后的第一个参数，用 `sos_app::var(b"SDK_CONTEXT")` 查询导出变量。两者都返回本次运行期间有效的字节切片。缺失值返回 `None`，显式导出的空值返回 `Some(b"")`。直接执行 VFS 文件和通过 `run` 启动采用同一约定。[参数示例](../../crates/sos-app/examples/context.rs)

PM 在启动前写入 2 KiB 快照。前 1 KiB 保存原生参数指针表和以 NUL 结尾的参数，后 1 KiB 保存 Shell 导出的环境。原生程序直接读取已有的只读启动页；WASM 首次查询时通过 `env.startup` 将同一快照复制到本实例的线性内存。执行器按模块名、函数名和签名绑定导入。

在 Shell 中运行 `/disk/sdk.elf | wc -c` 可读到 19 字节；`/disk/sdk.wasm > /tmp/hello` 会把同样的字节写入文件。`run` 转发启动时也继承捕获目的地。与原生系统工具相同，双轨应用共享 16 KiB（4 页）标准输出捕获区，每次保存输出的前 `16,376` 字节并在发生截断时由 Shell 发出显式告警。原生程序直接使用底层控制台系统调用打印的诊断仍显示在控制台。

应用用 `sos_app::read(&mut buf)` 分次读取标准输入，返回本次读到的字节数。无输入、缓冲区为空或已到文件尾时返回 `0`。例如 `/disk/checksum.elf < /disk/input.bin` 读取文件，`/disk/checksum.elf /disk/input.bin` 只收到路径实参。`/disk/sdk.elf | run /disk/checksum.wasm` 则让 WASM 应用读取上游捕获的字节。[分片读取示例](../../crates/sos-app/examples/checksum.rs)

Shell 按当前目录解析重定向路径，以自身的 VFS 读权限取得输入快照。重定向文件的上限为 48,640 字节。找不到文件或读权限不足时，Shell 在启动应用和写输出文件之前返回失败。PM 为前台 ELF 映射只读输入页，WASM 通过 `env.read` 把有效字节复制到本实例的线性内存。

`sos_app::fs::read(path, out)` 读取完整文件，`fs::write(path, bytes)` 创建或替换文件，`fs::list(path, out)` 逐行返回目录条目，目录名附 `/`。路径使用绝对 UTF-8 字节串。三个函数返回 `Result<usize, u32>`，成功值是字节数。读取和列目录时，缓冲区不足返回 VFS 错误码 `5`，调用方缓冲区保留原内容。写入空切片会把文件截断为零字节。此外，`sos_app::fs::set_sync_class(path, local_only)` 与 `fs::get_sync_class(path)` 提供应用级同步分类标记接口（Native PIE ELF 直连 `app_vfs::Client`，WASM 经 `env.vfs` 宿主桥接转发，同样受包空间隔离与 `CAP_FS_READ` / `CAP_FS_WRITE` 权限管控），用于区分需跨机同步的状态与 `LocalOnly` 本地缓存/草稿。[文件操作示例](../../crates/sos-app/examples/fileop.rs)

原生应用和 WASM 执行器共用 VFS 客户端。首次文件操作时，客户端取得仅含 SEND 权限的 VFS 句柄，并向 MM 申请一个独立工作块。VFS 用内核填写的发送者 PID 查找该块，每次操作均检查该进程的文件权限。PM 按启动者当前权限派生应用权限，`/safe` 租约沿用原截止时刻。工作块在进程退出后回到原池。

`sos_app::monotonic_ticks()` 返回 Workspace 的 64 位单调时钟计数，当前 QEMU virt 每秒一千万 tick。计算耗时可取两次读数之差。`sos_app::yield_now()` 主动让出当前进程，调度器再次选中它时，程序从调用处继续。WASM 的两个同名导入调用相同的内核接口。

`sos_app::ws_send(dst, bytes)` 向目标 Workspace 的邮箱投递 1 至 32 字节。`sos_app::ws_recv(&mut frame)` 接受一个 `[u8; 32]`，返回 `(来源 Workspace, 有效长度)`，只有有效前缀会被改写。空邮箱返回 `WorkspaceError::NoData`，邮箱已满时发送返回 `QueueFull`。零字节和高位字节均作为普通负载传递。

SDK 和 `ws` 命令都在一次用户态系统调用中通过寄存器交付整帧。VS 在该调用返回前完成与 HS 的分片交换，同工作区的用户进程无法在帧中途抢占。不同工作区之间的数据仍经过同一个有界 FIFO 邮箱，来源由 HS 填写。

### 进程装配态启动与故障隔离闭环

- **两阶段无竞态启动与失败回收**：装载 4KiB ELF 时，`service-pm` 先调用 `process_create(0, 0, entry_va)` 创建处于 `Suspended` 装配态的空地址空间进程（此时定时器抢占不会调度该半成品进程），完成全部 4KiB W^X 页映射与 `watch` 注册后，再调用 `process_start(pid, entry_va, STACK_TOP_VA)` 原子切换至 `Ready`。若任一装配或启动步骤失败，`service-pm` 回收权限、4KiB 页与 `watch` 并调用 `process_abort(pid)`（`SYSCALL_PROCESS_ABORT`）静默释放进程槽位（保留代数防 ABA，不投递死亡通知）。
- **K2 弹性用户栈按需扩容（微内核零分配上调）**：全部 4KiB PIE 进程初始仅映射顶部 2 页 RW 栈（`0x402F_E000..0x4030_0000`，8 KiB）。当进程栈访问落入未映射弹性窗口 `0x402F_0000..0x4030_0000`（`scause = 13 | 15` 且 `mmu::is_user_mapped == false`）时，`sos-kernel` 完整保留 `sepc` 与全部寄存器并将进程挂起为 `ProcState::Faulted`，向其观察者 `service-pm` 投递 `sender = 0` 的 `MAGIC_PAGE_FAULT` 消息；`service-pm` 校验 `sender == 0`、`is_pie` 与页配额后向 `service-mm` 申请 1 页清零 4KiB 物理页并经 `SYSCALL_MAP_PAGE` 映射为 RW，再通过 `SYSCALL_FAULT_REPLY(21, FAULT_ACTION_RESUME)` 恢复执行。若发生分配/校验失败则回复 `FAULT_ACTION_KILL` 触发标准死亡回收；进程退出或崩溃时所有动态扩容栈页随 `service-mm::CMD_RECLAIM` 自动归还 Slab 池。
- **硬件异常遏制、前台 `Ctrl-C` 中断与自动回收**：若进程尝试改写自身 `RX` 代码页（已映射页 W^X 违规）或下溢触碰弹性栈底永久未映射 Guard Page（`0x402E_F000`），微内核不触发上调，立即销毁故障进程并通知 `service-pm`，随后 `service-mm` `CMD_RECLAIM` 自动解映射并归还该进程名下全部 4KiB 页与空置 Slab 块。运行任意前台子进程（如 `sleep 30`、`top`、PIE ELF 或 WASM `service-exec`）期间按下 `Ctrl-C` (`0x03`) 时，HS 层 UART RX 环置位当前工作区中断标志，VS 微内核经 `WS_OP_TAKE_INTR(18)` 消费并投递 `sender = 0` 的 `MAGIC_INTERRUPT("INTR")` 至 `service-pm`，由 PM 打印 `^C`、经 `SYSCALL_PROCESS_ABORT` 与 `release_process_resources` 零泄漏中止并回收全部 4KiB 页/2MiB 块与 PID 槽，并以退出码 `130` 立即恢复前台 Shell（Shell 在子进程以 `130` 退出后自动发射 `\x1b[?25h\x1b[?1049l\x1b[0m` 恢复光标与主屏）。

### Shell 脚本

同一命令入口还接受 `.sos` 文本文件和首行为 `#!sos` 的无扩展名文件。ELF 和 WASM 魔数优先。PM 用发起方的权限读取整个文件，在回复前把脚本快照写入 Shell 共享块。每层脚本有独立的内容窗口，支持四层嵌套。单文件上限为 48,640 字节，单条命令沿用交互输入的 255 字节上限。Shell 处理完整阶段中的所有词与重定向。每次启动最多传 16 个编码后的实参，超限会返回失败并保留重定向目标文件。选中管道的任何一级缺少重定向目标时，该管道整段不会启动。

例如，将下列内容保存为 `/data/check.sos`，执行 `/data/check.sos build` 即可让脚本以 `build` 作为第一个参数运行。

```sh
#!sos
export JOB=$1
test -f /data/result || exit 1
cat /data/result | wc -l && echo done-$JOB
```

脚本在当前 Shell 会话中运行，`cd` 和 `export` 对后续命令生效。位置参数 `$1` 至 `$9` 属于当前脚本。每行先按 `&&` 和 `||` 从左往右选择管道，再为实际执行的命令展开变量。空行和整行注释保留当前状态。`exit 7` 只结束当前脚本，并把状态 7 返回给调用方。脚本内部可以管道连接或重定向支持捕获的工具，脚本本身的前台输出写到控制台。

SDK 入口返回 `()` 表示成功，返回 `u32` 可向调用方交付具体退出码。原生退出系统调用用 a0 传值，内核将它写入死亡通知。WASM 从导出的 `run` 取得 i32 返回值，无返回值时取零。直接执行与 `run /路径` 都将应用完成状态交给 Shell。例如，`run /disk/status.wasm fail || echo recovered` 会在应用返回 37 后运行 `echo`。应用执行故障和文件启动失败也会触发失败分支。

### Workspace 初始化

构建脚本从宿主的 `SOS_WORKSPACE_INIT_DIR` 读取可选的 `0.sos` 和 `1.sos`，依次对应 Workspace A 和 B。启动缓存的首槽保存两个小端 `u32` 长度和脚本原文。每份模板对两个工作区都可读，客体运行时无法改写。

Shell 首次进入前台时按 `WS_OP_SELF` 的 ID 选择模板，使用同一脚本解释器和当前 Shell 的权限执行。模板返回非零时，Shell 显示状态并继续接受输入。再次切回该工作区会保留用户此后设置的环境和当前目录。

`ws switch` 成功后，目标 Shell 的提示符显示当前工作区和目录。Shell 在启动模板或前台命令结束后重新确认控制台归属，随后才打印提示符并读取按键。

## 2. 内存管理：微内核 4KiB 机制与用户态 Slab 策略分离

内存子系统严格划分为三层，职责互不越界：

1. **HS 态物理配额层（`hivebase`）**
   通过解析设备树（DTB）发现物理内存，以 2MiB 帧为单位管理各 Workspace 的物理容量上限，支持运行期动态扩容（`ws grow`）、配额查询（`ws quota`）与收缩归还（`ws shrink`）。
2. **VS 态页表原语与硬件隔离层（`sos-kernel::mmu`）**
   同时支持服务大块零拷贝数据面所需的 2MiB 大页原语（`map_block` / `unmap_block`）与应用细粒度隔离所需的 **4KiB L0 页表原语**（`map_page` / `unmap_page`）。内核在系统调用入口校验 `kernel_caps`（`KCAP_MAP` 限制跨进程映射与解映射，`KCAP_DEV_MAP` 限制非可执行 RAMDISK/MMIO 设备及只读包目录槽 `0x8960_0000` 映射，且 QEMU 16550 UART `0x1000_0000` 硬件禁止以 `U=1` 映射给任何用户进程），在 `map_page` 入口强校验 `!(W && X)`，在 `map_block` 入口禁止可写映射共享缓存区 `CACHE_VBASE`，并在 L0 页表全空或进程退出时自动回收页表槽。默认用户地址空间不包含全局 MMIO、RAMDISK 与包目录槽 `0x8960_0000` 的 `U=1` 映射：普通进程直接访问 `0x1000_0000`、`0x8A00_0000` 或 `0x8960_0000` 会立即触发硬件 Sv39 载入页异常（`scause=13`）。
3. **VU 态分配策略与根服务代理层（`service-mm` + `service-pm` + `crates/mem`）**
   - `service-mm`（PID 2，持 `KCAP_MAP | KCAP_MINT_GRANT`）在管理 9 × 2MiB 区块池的同时，按需将空闲 2MiB 块动态切分为 **512 × 4KiB 清零物理页 Slab**（`CMD_ALLOC_PAGE` / `CMD_FREE_PAGE` / `CMD_MM_STATS` / 只读遥测 `CMD_MEM_INFO(10)`，向任意调用方返回 32B 紧凑 `MemInfo` 供 `/bin/free` 展示），由常驻 `/bin/shell` 与短生命周期 PIE 子命令共享同一 Slab 池；当 Slab 内 4KiB 页全部释放时，底层 2MiB 块自动归还大块池；同时向授权服务（`service-vfs` / `service-store` / `service-blk` / `service-assembler`）提供零拷贝 `CMD_MAP` 共享块映射。
   - `service-pm`（PID 1，持 `KCAP_PROC | KCAP_MAP | KCAP_DEV_MAP | KCAP_MINT_GRANT`）作为全部特权进程/设备/Workspace 变更原语的唯一用户态编排者：将 `RAMDISK_VBASE = 0x4200_0000` 与 `BLK_MMIO_VA = 0x40C0_0000` 私密映射至 `service-blk`，将 `NET_MMIO_VA = 0x40E0_0000` 私密映射至按需拉起的 `service-net`，接管 `service-assembler` 检出包后的 `process_create + watch` 启动闭环，并分别经 `CMD_WS_OP`（授权给 Shell 与 `/bin/ws`）和 `CMD_CHECK_HANDLE`（授权给 Shell 与 `/bin/caps`）受控代理变更类 Workspace 生命周期操作与特权能力句柄自检。
   - `crates/mem` 为服务内部堆提供带外 `Page` 描述符与分级（Size-Class）分配器，杜绝块头越界写破坏堆元数据。

## 3. 统一指标化网络渠道与跨 Workspace 通道

ScriptOS 在节点内与节点间贯穿统一的**性能指标化通道（Metric-Driven Channel）**思想：

- **外部与模拟网络渠道（`crates/net` + `service-net`）与指标驱动增量同步（D3）**：
  统一 `Channel` 接口（`VirtioNetChannel` 真实网卡驱动与 `SimulatedChannel` 延迟/令牌桶限速渠道），实时统计并向应用暴露吞吐率（`throughput_bps`）、收发帧/字节数与时延，支持运行期无感切换底层渠道。`crates/lore-store/src/sync_proto.rs` 基于 `ChannelMetrics::throughput_bps` 通过 `adaptive_batch_bytes` 动态调节批传输上限（2 KiB / 8 KiB / 32 KiB），仅按缺失 BLAKE3 哈希拉取增量 CAS 对象并经 `SimulatedChannel` 完成双节点端到端验证。按需拉起 `service-net` 时，由 `service-pm` 通过 `KCAP_DEV_MAP` 仅将 1×4KiB VirtIO-net MMIO 页映射至其私有 `NET_MMIO_VA = 0x40E0_0000`，其余进程均无权访问网络 MMIO 寄存器。
- **跨 Workspace 受控交换通道（`hivebase::channel`）**：
  HS 层为每个 Workspace 维护独立的有界邮箱环与同构指标账本（收发帧数、字节数、投递时延 ticks 与丢包计数），使主核交互 Workspace（`ws 0`、`ws 1`）与副核并行计算 Workspace（`ws 2..7`）能够在零共享可写内存的前提下高效安全协同。
