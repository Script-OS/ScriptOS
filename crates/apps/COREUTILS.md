# ScriptOS Coreutils 与 `/bin/shell` 规范（`crates/apps`）

本 crate 收录 ScriptOS 默认的可重入 `/bin/shell` 与全部 `/bin` 原生命令行工具（当前共 56 个二进制；连同 `crates/sos-services` 的 9 个系统服务，全系统共 **65 个** 4 KiB W^X PIE ELF）。参考 `uutils/coreutils` 的“薄入口 + 共享核心库 + 宿主单测”工程组织，但遵循 ScriptOS 原生进程、1:1 抢占式线程（`ADR-T10`）与 IPC 契约。

## 1. 目录结构与依赖边界

```text
crates/apps/
├── Cargo.toml            # 每个命令对应一个 [[bin]]
├── .cargo/config.toml    # 仅配置 riscv64 链接参数，保持宿主 `cargo test -p apps` 直接可跑
├── entry.S               # 命令通用汇编入口（初始化 gp/sp、清零 .bss、跳转 rust_main）
├── linker.ld             # 统一用户态链接基址 0x4000_0000
├── new-command.sh        # 新命令脚手架生成脚本
├── src/
│   ├── lib.rs            # 共享库：参数解析 (cmd)、行编辑 (line_edit)、服务客户端 (client)
│   ├── mt_logic.rs       # 零堆可宿主单测的多线程 Linux 工具解析器、并行归并排序与 LZ4 块编解码器
│   ├── mt_apps.rs        # 基于 ADR-T10 1:1 线程、Futex 与 IsaTag 的并行 du / lz4 / stress 实现
│   ├── env_ops.rs        # ADR-T1 轻量三层版本化环境变量管理实现（env）
│   ├── net_ops.rs        # 用户态网络与协议工具集实现（ifconfig / ping / dns / curl / netstat）
│   ├── file_readers.rs   # 4KiB PIE 文件读取与分页实现（cat / head / tail / more）
│   ├── edit_ops.rs       # 纯文档模型 EditDoc（host 可测）与 4KiB PIE 全屏编辑器（edit）
│   ├── text_filters.rs   # 4KiB PIE 文本过滤实现（多线程 grep / 多线程 sort / uniq / cut / tr）
│   ├── file_ops.rs       # 4KiB PIE 文件与工具实现（clear / touch / mkdir / write / cp / mv / dd / test / cmp / 多线程 blake3sum / ls / rm / find）
│   ├── sys_ops.rs        # 4KiB PIE 系统与服务命令实现（snapshot / rollback / lore / ps / caps / ws / blktest / run / dmesg / df / which / free / uptime / uname / kill / shutdown / lsdev）
│   ├── top_ops.rs        # 4KiB PIE Linux 风格实时系统与 Workspace 监控器实现（top）
│   ├── fastfetch_logic.rs # 零堆可宿主单测的 ScriptOS 专属双色六边形 Logo、原生架构遥测与 <=80 列排版引擎
│   ├── fastfetch_ops.rs  # 4KiB PIE ScriptOS 专属系统与架构特性遥测卡片实现（fastfetch）
│   └── bin/<name>.rs     # 各独立命令入口（全部 56/56 个 4KiB W^X PIE，含分离数据面的可重入 shell.rs）
└── tests/                # 宿主端单元与集成测试（cmd_tests.rs / line_edit_tests.rs）
```

依赖单向流动：`bin/<name>.rs -> apps::{cmd, mt_logic, fastfetch_logic, client} -> sos_services -> shared`。应用进程只通过 IPC 协议、1:1 线程/Futex 原语与共享数据页访问系统服务，不直接依赖底层存储或驱动 crate。

## 2. 命令运行契约

全部 **56/56 个**系统工具（含可重入 `/bin/shell` 与全部 55 个命令行工具：`echo`、`pwd`、`sleep`、`wc`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`clear`、`touch`、`mkdir`、`blake3sum`、`cp`、`dd`、`mv`、`write`、`test`、`cmp`、`rm`、`ls`、`find`、`netstat`、`snapshot`、`rollback`、`lore`、`ps`、`caps`、`ws`、`blktest`、`run`、`top`、`dmesg`、`df`、`which`、`free`、`uptime`、`uname`、`more`、`edit`、`kill`、`env`、`ifconfig`、`ping`、`dns`、`curl`、`shutdown`、`lsdev`、`du`、`lz4`、`stress`、`fastfetch`）均从 `sos_app::entry!` 进入，以 4KiB W^X PIE 安装并配备 K2 弹性用户栈（初始 2×4KiB = 8KiB，按需扩容至 64KiB，栈底 `0x402E_F000` 为永久硬件 Guard Page；多线程工具子线程在 `0x4140_0000..0x4150_0000` 按需领用 64 KiB 弹性栈槽；0 个平铺 `/bin` 命令）：

1. **普通 `/bin` 工具（55 项）**：PM 映射程序段、初始 8KiB 弹性栈与只读启动页后开始执行。应用从 SDK 读取实参、环境变量、捕获状态（`is_stdout_captured()`）、内核流式管道（`stdin_pipe` / `stdout_pipe`）与标准输入（含 `stdin_is_present()` 标记的 `<stdin>` 回落），文件/快照/Overlay 命令通过线程安全零 HPA `app_vfs::Client`（内置快路径 `FutexLock` 串行化同进程多线程数据面 RPC）访问 VFS，需要 2MiB 共享块数据面的命令（`blktest`、`run`、`lore sync serve-net / pull-net`、`ifconfig`/`ping`/`dns`/`curl`/`netstat`、`fastfetch -a`）经 `client::alloc_block` / `client::free_block` 按需借用并归还临时块，正文/条目写入标准输出，并在入口返回时交付退出状态。
2. **可重入多会话 `/bin/shell`（`ADR-T6`，分离式 4KiB W^X + 2MiB 会话数据面）与统一 256 KiB 可执行镜像契约**：全系统 56 个封存 `/bin` PIE 与未封存 VFS ELF 统一共享 `IMAGE_CAP = 256 KiB` 装载上限（`service-pm` 对未封存 VFS 可执行文件按偏移流式分块读取，与单次 VFS 数据面传输窗口 `FS_CONTENT_MAX = 48,640 B` 彻底正交解耦）。每工作区最多支持 **4 个并发 `ShellSession`**（顶层槽 `0` 默认驻留 `PID 9`，嵌套子 Shell 动态分配槽 `1..3` 与独立 2MiB `SHELL_W_VA` 数据面块，继承父会话 `cwd` 与启动环境快照并隔离 `Session Overlay`）；启动后经 `CMD_SHELL_INIT` 协商会话数据面块 HPA，支持交互式嵌套、`shell -c <cmd>`、`shell <script.sos> [args]` 与管道捕获；子会话 `exit` 仅归还自身 2MiB 块并将退出码回传父会话，顶层会话 `exit` 由 `service-pm` 原地自愈重拉新登录会话，整机有序下线统一通过 `/bin/shutdown`（或内建 `shutdown` / `poweroff`）触发。

## 3. 已内置命令概览（56 项）

- **可重入交互式 Shell（`shell`）**：支持嵌套多会话（`shell` / `shell -c` / `shell <file>`）、三层版本化环境变量（`Workspace Base ⊕ Session Overlay`）、彩色工作区提示符、`cd [path | -]`、`jobs` / `fg [job]` 后台作业管理与尾部 `&` 异步启动（`WEIGHT_PROC_BG = 50`，`fg` 提升至 `WEIGHT_PROC_FG = 400`）、`alias` / `unalias`、引号感知词法与 `$?`/`$VAR`/`$1..$9` 展开、全局 `Ctrl-C` (`0x03`)（精准路由至最内层叶子前台任务/管道，不误杀外层父 Shell 与后台 `&` 作业）、历史（`/mnt/disk/.history`）、Emacs 行编辑与智能 Tab 补全、基于微内核 `SYSCALL_PIPE(25)` 4 KiB 环形缓冲的真正并发 2..=4 级流式管道（`a | b | c | d`，零 16 KiB 截断与零 `/tmp/.pipe` 落盘，自动回落内建/WASM/脚本）、重定向（`<` / `>` / `>>`）、`;`/`&&`/`||` 链及 `pkg list|apply|export|install|verify|uninstall`。
- **统一 CLI 帮助与静默成功契约**：全部 56/56 个内置工具均支持 `-h` / `--help`（退出码 `0`，`du` 使用 `-h` 表示人类可读单位并支持 `--help`）。多子命令/选项工具（`ws`、`lore`、`caps`、`top`、`dmesg`、`ps`、`pkg`、`run`）同时接受 `help` 并输出严格 `<= 78` 列对齐的分段帮助菜单与示例；全部文件、文本与日常系统工具遵循标准 Unix 静默成功/可管道标准输出契约与 `<cmd>: <target>: <reason>` 可读错误信息。
- **Linux 常用多线程并行实用工具集（`ADR-T10` 1:1 线程 + `Futex` + `IsaTag`）**：
  - `grep [-r|-R] [-n] [-c] [-i] [-l] [-j <1..8>] [-e] <pattern> [path...]`（对标 `ripgrep`）：支持单文件/标准输入兼容模式、多路径与 `-r/-R` 目录树递归检索、1-based 行号（`-n`）、按输入统计匹配行数（`-c`）、ASCII 大小写无关（`-i`）、仅输出匹配文件名（`-l`）与 `-j <1..8>` 工作线程池（`FutexMutex` + `FutexCondvar` 共享任务队列 + `GREP_OUT_LOCK` 整文件原子标准输出避免并发交错）；
  - `blake3sum [-r] [-c|--check] [-j <1..8>] [path...]`（并行密码学完整性校验）：支持 `-r` 递归目录树哈希、多路径输入顺序确定性输出，以及 GNU `sha256sum -c` 兼容的 `-c|--check` 并行清单校验（输出 `<path>: OK` / `<path>: FAILED` 与篡改汇总告警 `blake3sum: WARNING: N computed checksum(s) did NOT match`），工作线程标注 `ISA_TAG_RV64V`；
  - `sort [-r] [-n] [-u] [-j <1..8>] [file]`（并行分块归并排序）：支持 `-r` 逆序、`-n` 前导有符号整数排序、`-u` 精确去重以及 `-j <1..8>` 无锁分块并行排序 + 确定性 `k`-路归并（96 KiB / 2,048 行 `.bss` 缓冲）；
  - `du [-s] [-h|-b|-k] [-a] [-j <1..8>] [path...]`（第 53 个 `/bin` PIE，并行磁盘空间统计）：工作线程通过 `FutexMutex` + `FutexCondvar` + `active_workers` 终止检测协同并发扫描目录树，主线程按字典序后序自底向上确定性汇总字节/KiB/人类可读容量（`B`/`K`/`M`）并输出 `<size>\t<path>`；
  - `lz4 [-d] [-t] [-f] [-c] [-j <1..8>] <src> [dst]`（第 54 个 `/bin` PIE，对标 `pz4` 多线程分块压缩/解压/校验）：按 `8 × 8 KiB = 64 KiB` 条带将独立 8 KiB 数据块分发给标注 `ISA_TAG_ACCEL` 的并行编解码线程（零堆 LZ4 哈希表块编解码 + 不可压缩高熵块 `0x8000_0000` 原文直通回退），封装 `SOSLZ4v1` 帧头与 256-bit BLAKE3 帧尾完整性摘要，支持 `-t` 仅测试校验、`-f` 显式覆盖保护与 `-c` 标准输出流式直通；
  - `stress [-c <N>] [-m <N>] [-f <N>] [-i <N>] [-t <ms>] [-s]`（第 55 个 `/bin` PIE，对标 `stress-ng` / `sysbench` 的异构多线程负载与实时观测 Demo 工具）：一键拉起四类异构 1:1 线程——`-c` `ISA_TAG_RV64V` CPU/BLAKE3 计算与 RISC-V `tp` TLS 隔离自检线程、`-m` `ISA_TAG_ACCEL` 20 KiB 子线程弹性栈缺页扩容读写校验线程、`-f` `FutexCondvar::notify_all_on`（`FUTEX_OP_REQUEUE`）高竞争同步压测线程、`-i` `/tmp` 并发 VFS 写读校验与清理线程；既可前台运行输出吞吐指标与 `errors=0` 校验，也可通过 `stress ... &` 后台运行并配合 `ps threads`、`ps stats` 与全屏 `top` 实时演示线程、`IsaTag` 与零内存承诺泄漏。
- **其余文件与文本工具**：`ls [-l|-1] [path]`（交互默认 80 列多列彩色排版，管道/重定向或 `-1` 自动降级为无转义纯文本每行一条，`-l` 对齐长格式）、`cat`、`more [path]`（交互 23 行分页器，`Space`/`Enter`/`b`/`q`/`Ctrl-C`，管道/重定向透明直通）、`edit <path>`（基于 `FrameBuffer<80, 24>` + 备用屏幕 + `diff_render` 的轻量全屏文本编辑器，`Ctrl-S`/`Ctrl-Q` 含未保存警告与只读 `EROFS` 提示、方向键/`Home`/`End`/`PgUp`/`PgDn`）、`echo [-n]`、`mkdir`、`rm [-r]`、`write`、`touch`、`pwd`、`cp`、`mv`、`find`、`wc [-l|-c]`、`cmp`、`head`、`tail`、`test`、`uniq`、`dd`、`tr`、`cut`、`clear`、`sleep`。
- **ScriptOS 系统工具**：
  - `fastfetch [-a] [-l <scriptos|small|none>] [-c <color>] [-p]`（第 56 个 `/bin` PIE，参考 `fastfetch-cli/fastfetch` 并按 ScriptOS 架构特性深度定制的零堆遥测概览工具）：左侧采用逐列 `white_mask` 双色合并引擎渲染 ScriptOS 专属双层六边形棱镜 ASCII 徽标（默认 `scriptos` 融合 `S` + `>_` + `OS`、`HS | VS | VU`、`Hive::Lore` 与 `W^X  PIE`，紧凑模式 `small` 或 `none`，默认青色对齐 `[ws0]` 提示符），右侧实时汇总四级特权栈 `OS (M/HS/VS/VU)`、FDT 拓扑与 PLIC 全设备累计中断 `Host (... IRQs)`、`Hypervisor (HiveBase hgatp)` 多工作区状态分布、当前 `Workspace` 运行态/注意力有效权重/物理 hart/跨核迁移、28 系统调用 `W^X` 微内核 `Kernel`、人性化 `Uptime`、`Shell (56 PIEs, ActionView, @env rN)`、`CPU (Attention SMP)`、工作区配额 `Memory`、`ADR-T7` 零超售物理页承诺账本与 E2 可丢弃页 `Commit`、`Lore CAS` 活跃双区/分支/未提交脏对象、`ADR-T10` 1:1 抢占线程与异构 `IsaTag` 分布 `Threads`、跨 `@realm` 激活的 `Packages (cordis / svc / bin)`（`-a` 追加双区总卷与存活 CAS 对象 `Lore Vol`、E2 命中统计 `Tier Cache`、网络微栈 `Network` 与 `ADR-T5` 能力摘要 `Security`）及底部 `2×8` ANSI 背景调色板色块，管道捕获或 `-p` 时自动降级为无 ANSI 纯文本；
  - `df`：以 78 列对齐表格展示 ScriptOS 全部 8 个空间（`/data`、`/safe`、`/tmp`、`/disk`、`/bin`、`/pkg`、`/trash`、`/shadow`）的挂载类型、访问权限与实时状态（`/data` 显示当前分支、实时 Lore 活跃双区用量、总卷容量与活跃区号 `branch=<br> <used>/<arena> KiB (vol <total> KiB, a<arena>)`，FAT32 容量或在动态 `ws >= 2` 报告 `unavailable`、系统 PIE 数与大小、活动包/归档/影子视图计数），输出经 `sos_app::write` 可管道过滤；
  - `which <cmd...>`：按统一顺序定位 Shell 内建命令（`BUILTINS`）、`/bin/<name>` 系统 PIE（`system_image::boot_image()`）、显式 `/pkg/...` 路径以及 `/pkg/<name>` 官方或限定包（`<source>/<pkg>` / `@<realm>/...`），全部命中返 `0`，存在未找到命令时输出 `which: <name>: not found` 并返 `1`；
  - `free [-c|--commit]`：查询统一页帧/块分配器 `service-mm::CMD_MEM_INFO(10)` 与 `WS_OP_QUOTA(self_ws)`，裸 `free` 保持 4 行紧凑输出对齐展示 2 MiB 区块池、4 KiB 页帧池与当前 Workspace 内存配额（随在线 `ws grow` / `ws shrink` 实时联动）；`free -c`（或 `--commit`）追加展示 `ADR-T7` 全工作区物理承诺账本 `Commit (4K)`（已承诺总页数、物理页总容量、未超售可用余量与 `rsv=<pages>` 未物化预承诺页）；
  - `uptime`：汇总 10 MHz CLINT 单调时钟（`HH:MM:SS`）、`WS_OP_LIST`/`WS_OP_STATUS` 工作区计数及 `PM::CMD_PS` 静默活进程计数，输出 `up HH:MM:SS, <N> workspaces (<M> interactive), <P> procs`；
  - `uname [-a|-s|-r|-m]`：输出系统名（`ScriptOS`）、版本（`0.2`）、架构（`riscv64`）或完整标识（`ScriptOS 0.2 riscv64 HiveBase`）；
  - `dmesg [-c|--clear]`：经 `service-pm::CMD_WS_OP` + `WS_OP_KLOG_DUMP(20)` 转储或清空本工作区 16 KiB 启动与内核/服务环形日志（覆盖 HiveBase 底座、`sos-kernel` 与各根/受监督服务启动及诊断信息）；
  - `ps [threads [pid] | ipc | stats [pid] | maps [pid]]`：查看活动进程列表（`MAX_PROCS = 32`，确定性常驻槽位 `1..=8` 为系统服务、`9` 为 `/bin/shell`、`10..=31` 为用户进程与按需 `service-exec`），`ps threads [pid]`（或 `ps -t [pid]`）经 `service-pm::CMD_THREAD_LIST(0x24)` 分页查询 `ADR-T10` 1:1 内核线程（`MAX_THREADS = 64`、`TID`、`PID`、状态、生效权重与 `IsaTag`），`ps ipc` 经能力句柄查询 `service-ipc-reg` 在线 7 个服务的类型化指令签名表与静态 `DriverContract` 驱动契约摘要，`ps stats [pid]`（或 `ps -s [pid]`）经 `service-pm::CMD_PROC_STATS` 查询零分配内核遥测、能力/弹性栈观测计数、生效注意力权重 `wt=<weight>`（多线程进程自动追加 `thr=<n>`），`ps maps [pid]`（或 `ps -m [pid]`）经 `service-pm::CMD_PROC_MAPS(0x1F)` 展示每进程 `ADR-T7` 随机化 PIE 虚拟装载基址、弹性栈窗口与已物化/预承诺 4 KiB 页（`<mapped>+<reserved>p`）及熵质量模式（`FixedBoot` / `HardwareSeeded` / `DegradedNoEntropy`）；
  - `kill <pid | %job_id>`：第 45 个 `/bin` PIE，经 `service-pm::CMD_KILL_JOB` 终止指定用户进程或后台作业（严禁终止 `0..=SHELL_PID(9)` 系统服务与 Shell，自动触发内核 `on_process_exit` 回收管道与内存）；
  - `top [-b|--batch] [-n <count>] [-d <ms>]`：基于 `sos-services::ansi_fb`（纯 `no_std` 80×24 网格帧缓冲与脏格差分渲染器，防 ESC 序列注入）实现 Linux 风格实时系统与 Workspace 监控器，展示运行时间（`up HH:MM:SS`）、活跃进程数与 `ADR-T10` 活跃线程总数（`| <Y> thr`）、活跃 `SystemPolicy`、实时 Workspace 遥测（`WS_OP_LIST`/`STATUS`/`CHAN_METRICS`/`SCHED_INFO`，含 `TYPE`、`STATE`、注意力权重 `WT`、所在核 `H`、`+SLICE` 增量与活跃度条）及 S3 进程遥测（`CMD_PS`/`CMD_PROC_STATS`，含 `+SYS` 增量与内存条）；裸 `top` 立即进入备用屏幕（`\x1b[?1049h\x1b[?25l`）按 `1000 ms`（可经 `-d 100..=10000` 调整）零闪烁脏格差分刷新，支持快捷键：`q`/`Ctrl-C` 退出并恢复主屏与光标、`s` 循环切换进程排序（`pid -> sys -> ipc -> pages`）、`j`/`k`/`↑`/`↓` 移动工作区选择光标、`f` 冻结或解冻选中后台工作区、`r` 立即全屏刷新、`h`/`?` 切换底栏快捷键说明；`top -b` 输出无转义 24 行纯文本帧至标准输出（默认 1 帧，可管道至 `wc -l` / `grep`），`-n <count>` 指定帧数后干净退出；
  - `caps [pid]` 查询进程权限。`caps grant-safe [ms]` 和 `caps revoke-safe` 管理 Shell 的普通敏感区租约；`caps grant-pkg-safe <[source/]name> <ms>` 和 `caps revoke-pkg-safe <[source/]name>` 经 `service-pm::CMD_PKG_SAFE` 按当前 Workspace 可见性管理包私有敏感目录租约（授权时长为正整数毫秒且受当前 `max_safe_ttl_ms` 上限约束，对不可见租户包返回与不存在包一致的 `NotFound`）。`caps template <list|load <path>|apply <name> [pid]>` 管理内建与 VFS 声明式权限集模板；`caps system <status|set-max-safe-ttl <ms>|set-user-caps <mask>|set-ws-quota <ws_id> <blocks>|set-experimental <on|off>|probe>` 基于单次短时限受控凭证执行白名单系统配置变更（含 K4 实验性接口准入策略，且全部策略与自定义 `.cap` 模板通过 `RecordKind::Policy = 6` 跨冷重启持久保留）与对抗自检。`caps supervise-fault <reg|store|blk|vfs|asm|net>`（仅限封存 `/bin/caps`）触发受监督服务故障注入并验证确定性 PID 原槽重生、零内存泄漏与旧能力句柄防 ABA `InvalidPid` 失效；`caps check-commit` 对抗验证 `ADR-T7` 按进程 4 KiB PIE 随机化基址差异、`DegradedNoEntropy` 标记、超额承诺 `Error::NoSpace` 拒绝与 `COMMIT_OP_ADD/SUB` 账本闭环；`caps check-threads` 实机验证 `ADR-T10` 1:1 抢占式线程派生、异构 `IsaTag`（`rv64v` + `accel`）、RISC-V `tp` TLS、子线程 20 KiB 弹性栈缺页扩容、`FutexMutex`/`FutexCondvar(REQUEUE)`/`Parker` 与并发 VFS 串行化、线程回收后物理承诺零泄漏及 `sos_app::coro` 无栈协程执行器；`caps check-handle`、`caps probe-stack-grow`、`caps probe-stack-overflow`、`caps probe-mmio`、`caps probe-ramdisk`、`caps probe-pkg-cache` 执行能力句柄、微内核根能力边界（含 `SYSCALL_FAULT_REPLY` / `SYSCALL_PROC_METRICS` / `SYSCALL_PROC_ATTENTION` / `SYSCALL_PIPE` / `WS_OP_SET_WEIGHT`）、`service-store` `VFS_PID` 门禁、K2 弹性栈按需扩容及 Sv39 硬件隔离自检。
  - `run <echo|hello|wasm|net|crash|/vfs/path>` 可启动内置包或 VFS 文件。`run echo` 将实参逐词转发给封存的 `/bin/echo` PIE，与显式执行 `run /bin/echo` 使用同一路径。
  - `snapshot <name>` / `rollback <name>` / `lore <status|gc|branches|init|fork|handoff|trash|sync|archive|shadow|commit|discard|merge|checkout|log>`：`WorkspaceOverlay` 增量运维、`lore status` 实时显示当前分支/脏条目/空间与双区卷容量、`lore gc` 执行可达根集 Mark-and-Sweep CAS 垃圾回收与崩溃安全双区乒乓压缩、W2 三模式模板初始化（`full-copy`/`shared-base`/`seed-copy`）、W3 父子 `fork()` 与零拷贝 CAS `handoff`、W5 只读 `/trash` 回收站归档/恢复/持久清除、D2 应用级同步标记（`sync mark|class|list`）与便携离线归档（`archive export|import`）、D3 离线、跨 VM 与跨 QEMU 实时增量 BLAKE3 CAS 同步（`sync export-delta|import-delta`、经 32 字节 `ws_chan` 邮箱运行的 `sync serve-ws <peer-ws> [branch]` / `sync pull-ws <peer-ws> <target-branch>`，以及经本机常驻 `service-net` L2 帧 `ETHERTYPE_LORE_SYNC = 0x88B6` 跨 QEMU UDP 隧道运行的 `sync serve-net [branch]` / `sync pull-net <target-branch>`）、只读 `/shadow` 远端视图（`shadow list|mount|drop`）及 `.lww` 分支合并；
  - `ws <list|create [--compute] [name]|rename <id|name> <new>|attention <id|name> <high|normal|low|1..10000>|switch <id|name>|status <id|name>|logs <id|name> [--clear]|irqs|restart <id|name>|destroy <id|name>|freeze <id|name>|thaw <id|name>|daemon <id|name> <on|off>|quota <id|name>|grow <id|name> <n>|shrink <id|name> <n>|send <id|name> <msg>|recv|chan [id|name]>`：一等交互式工作区（默认 `ws create [name]` 激活 `Standby` `ws 1` 或动态分配 32 MiB RAM + 32 MiB 私有 RAMDISK 创建 `ws 2..7`，支持在线 `ws grow` 扩容至最高 `64 MiB` 及 `service-mm` 协同安全 `ws shrink` 缩容）与显式 `--compute` 并行计算工作区全生命周期（全部运行于 4 核对称无绑定注意力 `vtime` SMP 调度池）、在线注意力权重调节（`ws attention`）、PLIC UART0 RX 硬件中断计数观测（`ws irqs`）、自定义 ASCII 命名与 `NAME`/`WT`/`HART`/`MIG` 对齐表格展示、HiveBase 全局 `Ctrl-]` (`0x1D`) + `0..7`/`l`/`Ctrl-]` 快速切屏与摘要热键、非 Daemon 后台冻融与守护模式控制、每工作区 4 KiB 虚拟控制台日志隔离与 `ws logs` 查询、跨核执行切片与迁移观测及跨 Workspace 受控指标通道通信；
  - `env`（`ADR-T1` 轻量三层版本化环境变量）：裸 `env`（或 `env [-i] [-u K] [K=V...]`）流式输出当前进程只读启动快照，`env status` 对比 `/pkg/@env` `Workspace Base`（`base_rev`）与 `Session Overlay` 差异，`env base` 查看已提交基线，`env get/set/unset/commit` 以单调 `revision` CAS 原子读写分支持久基线；
  - `ifconfig` / `ping` / `dns` / `curl` / `netstat [-a|-i]`：基于 `service-net`（PID 8）40B IPC 控制面 + `0x4060_0000` 2 MiB 共享块数据面的零内核膨胀网络工具集——`ifconfig` 查看或配置 `eth0` 状态、`virtio|simulated` 渠道热切换、IPv4 CIDR、网关、DNS 与 ARP 邻居缓存；`ping [-c] [-W] [-s]` 支持 DNS 解析、ICMPv4 往返 RTT 统计与 `Ctrl-C` 中断；`dns` 支持 RFC 1035 `A`/`CNAME` 查询（含 `@server` 指定）、缓存查看与刷新；`curl [-s] [-i] [-I] [-f] [-m] [-o path]` 支持 HTTP/1.x `GET`/`HEAD`、`Content-Length` 与 `chunked` 解码，既可经 `sos_app::write` 无损接入 4 KiB 流式管道也可零冲突落盘至 VFS；`netstat` 保留精简吞吐单行并在 `-a`/`-i` 下输出完整网卡、协议计数器及 ARP/DNS 表；
  - `poweroff`（Shell 一等内建）与 `shutdown [-P|--poweroff] [now]`（`ADR-T6`）：全机多 Workspace 协同优雅下电入口（亦支持 `Ctrl-] P` 硬件电源热键），先自动刷写各工作区顶层会话脏 `.history`，再解冻并唤醒全部存活交互工作区并发执行 `service-pm::CMD_SYSTEM_SHUTDOWN(0x1D)` 逆依赖停机链（含 VFS 打开句柄同步卸载、VirtIO-blk `VIRTIO_BLK_T_FLUSH` 刷盘及 VirtIO-blk/net DMA `REG_STATUS = 0` 静默复位），汇合后触发 `SBI SRST`；
  - `lsdev [-v]`（`ADR-T9`）：经 `service-pm::CMD_DEV_LIST(0x1E)` 结构化查询 FDT 平台拓扑、外设 MMIO 基址/尺寸、PLIC IRQ 号、归属工作区、绑定的用户态驱动进程及实时硬件中断计数（纯文本表格可接入流式管道，零 `/dev/*` 或 `/proc/*` 伪文件）；
  - `blktest`：块设备共享内存数据面往返自检。

## 4. 新增命令

独立的 RISC-V ELF 或 WASM 应用可直接放入 VFS，按绝对路径运行，也可将所在目录加入 Shell 的 `PATH`。例如 `export PATH=/disk:/bin` 后可执行 `pie_demo.elf hello`。

要随系统镜像发布 4KiB W^X PIE 格式的 `/bin` 工具，执行以下步骤。

1. 新增 `src/bin/<name>.rs`（经 `sos_app::entry!` 注册入口）与 `Cargo.toml` 中带 `required-features = ["sos-app"]` 的 `[[bin]]` 条目，并将其加入 `crates/boot/run.sh` 的 PIE 编译与 W^X 校验列表；
2. 在 `crates/sos-services/src/lib.rs` 的 `bin_protocol::BIN_APPS` 注册命令名与 4 字节标签；
3. 在 Shell 帮助中补充命令用法。构建器按 `BIN_APPS` 顺序将产物写入共享只读命令镜像；
4. 在 `tests/cmd_tests.rs` 补充解析与表一致性单测，运行 `cargo test -p apps` 验证。
