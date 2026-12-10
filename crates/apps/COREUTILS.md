# ScriptOS Coreutils 与 `/bin/shell` 规范（`crates/apps`）

本 crate 收录 ScriptOS 默认的交互式 `/bin/shell` 与全部 `/bin` 原生命令行工具（当前共 36 个二进制）。参考 `uutils/coreutils` 的“薄入口 + 共享核心库 + 宿主单测”工程组织，但遵循 ScriptOS 原生进程与 IPC 契约。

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
│   ├── file_readers.rs   # 4KiB PIE 文件读取实现（cat / head / tail）
│   ├── text_filters.rs   # 4KiB PIE 文本过滤实现（grep / sort / uniq / cut / tr）
│   ├── file_ops.rs       # 4KiB PIE 文件与工具实现（clear / touch / mkdir / write / cp / mv / dd / test / cmp / blake3sum / ls / rm / find）
│   ├── sys_ops.rs        # 4KiB PIE 系统与服务命令实现（netstat / snapshot / rollback / lore / ps / caps / ws / blktest / run）
│   ├── ui_ops.rs         # 4KiB PIE ANSI/VT100 帧缓冲 Workspace & S3 实时监控面板实现（ui）
│   └── bin/<name>.rs     # 各独立命令入口（全部 36/36 个 4KiB W^X PIE，含分离数据面的 shell.rs）
└── tests/                # 宿主端单元与集成测试（cmd_tests.rs / line_edit_tests.rs）
```

依赖单向流动：`bin/<name>.rs -> apps::{cmd, client} -> sos_services -> shared`。应用进程只通过 IPC 协议与共享数据页访问系统服务，不直接依赖底层存储或驱动 crate。

## 2. 命令运行契约

全部 **36/36 个**系统工具（含交互式 `/bin/shell` 与全部 35 个命令行工具：`echo`、`pwd`、`sleep`、`wc`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`clear`、`touch`、`mkdir`、`blake3sum`、`cp`、`dd`、`mv`、`write`、`test`、`cmp`、`rm`、`ls`、`find`、`netstat`、`snapshot`、`rollback`、`lore`、`ps`、`caps`、`ws`、`blktest`、`run`、`ui`）均从 `sos_app::entry!` 进入，以 4KiB W^X PIE 安装并配备 K2 弹性用户栈（初始 2×4KiB = 8KiB，按需扩容至 64KiB，栈底 `0x402E_F000` 为永久硬件 Guard Page；0 个平铺 `/bin` 命令）：

1. **普通 `/bin` 工具（35 项）**：PM 映射程序段、初始 8KiB 弹性栈与只读启动页后开始执行。应用从 SDK 读取实参、环境变量与标准输入（含 `stdin_is_present()` 标记的 `<stdin>` 回落），文件/快照/Overlay 命令通过零 HPA `app_vfs::Client` 访问 VFS，需要 2MiB 共享块数据面的命令（`blktest`、`run`）经 `client::alloc_block` / `client::free_block` 按需借用并归还临时块，正文/条目写入标准输出，并在入口返回时交付退出状态。
2. **交互式 `/bin/shell`（分离式 4KiB W^X + 2MiB 数据面）**：镜像槽上限为 **96 KiB**（`system_image::SHELL_IMAGE_CAP`，其余普通 `/bin` 工具为 `48,640 B`）。代码/只读数据/数据/.bss、初始 8KiB 弹性栈（上限 64KiB + Guard Page）与只读启动页按 4KiB W^X 页映射（大缓冲与四层脚本求值槽驻留 `.bss`），同时由 PM 映射独立 2MiB 非可执行（`PERM_RW`）共享数据面块于 `VA 0x4040_0000`（`SHELL_W_VA`）承载 `PATH_OFF` / `DATA_OFF` / `SHELL_ARGV_OFF` / `ENV_OFF` / `PIPE_BUF_OFF` / 脚本快照与 `stdin` 窗口；启动后以 `client::receive_go()` 接收数据面块 HPA，退出时走 `apps::cmd::exit_protocol()`（PM 批准退出后待内核 `MAGIC_DEATH` 安全回收 4KiB 页与数据面块并触发关机级联）。

## 3. 已内置命令概览（36 项）

- **交互式 Shell（`shell`）**：支持按工作区 ID 动态编号的提示符（`0..7` 对应 `[A]sos:/>`..`[H]sos:/>`）与基于只读 `WS_OP_FG_EPOCH` 的切回即时提示符重绘（冻结与 `daemon on` 均不丢不重）、引号感知词法分析与变量展开（支持双引号 `"..."`、单引号 `'...'`、空引号 `""`、引号内空格与运算符字面保留、`$?`/`${?}`/`$VAR`/`${VAR}`/`$1..$9` 展开、单引号抑制全部展开及未闭合引号结构化报错 `shell: syntax error: unclosed quote`）、全局 `Ctrl-C` (`0x03`)（空/编辑行即时取消并置状态 `130`，运行前台 PIE/WASM 子进程时由微内核+PM 零泄漏中止并返回 `130`）、环境变量与 `$VAR` 展开（默认 `PATH=/bin:/pkg`）、命令历史（`↑`/`↓`/`Ctrl-P`/`Ctrl-N` 与 `history [-c]` 内建命令，支持管道捕获及 `/tmp/.history` 持久读写）、Emacs 风格行编辑（`Ctrl-A`/`E`/`U`/`K`/`W`/`L`、`←`/`→`/`Home`/`End`/`Backspace`/`Delete`）与 Tab 补全、16 KiB（`16,376 B` + 截断告警）最多 4 级管道（`a | b | c | d`，交替复用 `/tmp/.pipe` 与 `/tmp/.pipe1`）、重定向（`<` / `>` / `>>` 追加）、`;` 无条件顺序链与 `&&`/`||` 条件链、80 列分组 `help` 速查表以及多版本包治理内建命令 `pkg list`、`pkg apply <graph-file>`、`pkg export <dest-path>`。
- **统一 CLI 帮助契约**：全部 36/36 个内置工具均支持 `-h` / `--help`（退出码 `0`）。多子命令工具（`ws`、`lore`、`caps`、`ui`、`ps`、`pkg`、`run`）同时接受 `help` 并输出严格 `<= 78` 列对齐的分段帮助菜单与示例（裸调用 `ws`、`lore`、`pkg`、`run` 亦直接打印帮助）；全部文件、文本与工具命令（`ls`、`cat`、`head`、`tail`、`grep`、`sort`、`uniq`、`cut`、`tr`、`wc`、`echo`、`pwd`、`sleep`、`clear`、`touch`、`mkdir`、`write`、`cp`、`mv`、`dd`、`test`、`cmp`、`blake3sum`、`rm`、`find`、`netstat`、`snapshot`、`rollback`、`blktest`）在单参 `-h` / `--help` 时打印简洁用法与示例并保留既有参数错误 `usage:` 输出。
- **文件与文本工具**：`ls`、`cat`、`echo`、`mkdir`、`rm`（支持 `-r`）、`write`、`touch`、`pwd`、`cp`、`mv`、`find`、`wc`、`cmp`、`blake3sum`、`head`、`tail`、`grep`、`test`、`sort`、`uniq`、`dd`、`tr`、`cut`、`clear`、`sleep`。
- **ScriptOS 系统工具**：
  - `ps [ipc | stats [pid]]`：查看活动进程列表，`ps ipc` 经能力句柄查询 `service-ipc-reg` 在线服务的类型化指令签名表（含 `[stable]` / `[depr]` / `[exp]` 通道标签）与静态 `DriverContract` 驱动契约摘要，`ps stats [pid]`（或 `ps -s [pid]`）经 `service-pm::CMD_PROC_STATS` 查询零分配内核遥测与能力/弹性栈观测计数；
  - `ui [snapshot|--plain | render|--ansi | watch [frames]]`：基于 `sos-services::ansi_fb`（纯 `no_std` 80×24 网格帧缓冲与脏格差分渲染器，防 ESC 序列注入）展示实时 Workspace（`WS_OP_LIST`/`STATUS`/`CHAN_METRICS`）、S3 进程遥测（`CMD_PS`/`CMD_PROC_STATS`）与 `SystemPolicy` 面板；`ui snapshot` 输出可管道的 24 行纯文本帧，`ui render` 输出 ANSI/VT100 彩色帧，`ui watch [N]` 仅对脏格区间发射差分更新并支持实时交互快捷键：`q`/`Ctrl-C` 退出、`r` 立即全量重绘、`s` 循环切换进程排序（`pid -> sys -> ipc`）、`j`/`k`/`↑`/`↓` 移动工作区选择光标、`f` 冻结或解冻选中后台工作区；
  - `caps [pid]` 查询进程权限。`caps grant-safe [ms]` 和 `caps revoke-safe` 管理 Shell 的普通敏感区租约；`caps grant-pkg-safe <[source/]name> <ms>` 和 `caps revoke-pkg-safe <[source/]name>` 经 `service-pm::CMD_PKG_SAFE` 按当前 Workspace 可见性管理包私有敏感目录租约（授权时长为正整数毫秒且受当前 `max_safe_ttl_ms` 上限约束，对不可见租户包返回与不存在包一致的 `NotFound`）。`caps template <list|load <path>|apply <name> [pid]>` 管理内建与 VFS 声明式权限集模板；`caps system <status|set-max-safe-ttl <ms>|set-user-caps <mask>|set-ws-quota <ws_id> <blocks>|set-experimental <on|off>|probe>` 基于单次短时限受控凭证执行白名单系统配置变更（含 K4 实验性接口准入策略，且全部策略与自定义 `.cap` 模板通过 `RecordKind::Policy = 6` 跨冷重启持久保留）与对抗自检。`caps check-handle`、`caps probe-stack-grow`、`caps probe-stack-overflow`、`caps probe-mmio`、`caps probe-ramdisk`、`caps probe-pkg-cache` 执行能力句柄、微内核根能力边界（含 `SYSCALL_FAULT_REPLY` / `SYSCALL_PROC_METRICS`）、K2 弹性栈按需扩容及 Sv39 硬件隔离自检。
  - `run <echo|hello|wasm|net|crash|/vfs/path>` 可启动内置包或 VFS 文件。`run echo` 将实参逐词转发给封存的 `/bin/echo` PIE，与显式执行 `run /bin/echo` 使用同一路径。
  - `snapshot <name>` / `rollback <name>` / `lore <status|branches|init|fork|handoff|trash|sync|archive|shadow|commit|discard|merge|checkout|log>`：`WorkspaceOverlay` 增量运维、W2 三模式模板初始化（`full-copy`/`shared-base`/`seed-copy`）、W3 父子 `fork()` 与零拷贝 CAS `handoff`、W5 只读 `/trash` 回收站归档/恢复/持久清除、D2 应用级同步标记（`sync mark|class|list`）与便携离线归档（`archive export|import`）、D3 离线与跨 VM 实时增量 BLAKE3 CAS 同步（`sync export-delta|import-delta` 及经 32 字节 `ws_chan` 邮箱运行的 `sync serve-ws <peer-ws> [branch]` / `sync pull-ws <peer-ws> <target-branch>`）、只读 `/shadow` 远端视图（`shadow list|mount|drop`）及 `.lww` 分支合并；
  - `ws <list|create [--compute]|switch <id>|status <id>|logs <id> [--clear]|restart <id>|destroy <id>|freeze <id>|thaw <id>|daemon <id> <on|off>|quota <id>|grow <id> <n>|shrink <id> <n>|send <id> <msg>|recv|chan [id]>`：一等交互式工作区（默认 `ws create` 激活 `Standby` `ws 1` 或动态分配 32 MiB RAM + 32 MiB 私有 RAMDISK 创建 `ws 2..7`）与显式 `--compute` Hart 1 并行计算工作区全生命周期、对齐表格展示、非 Daemon 后台冻融与守护模式控制、每工作区 4 KiB 虚拟控制台日志隔离与 `ws logs <id> [--clear]` 查询、主/副核执行切片观测及跨 Workspace 受控指标通道通信；
  - `blktest` / `netstat`：块设备数据面自检（按工作区实际 `DISK_RAM` 容量动态校验 65536 或 16384 扇区）与网络渠道指标查询。

## 4. 新增命令

独立的 RISC-V ELF 或 WASM 应用可直接放入 VFS，按绝对路径运行，也可将所在目录加入 Shell 的 `PATH`。例如 `export PATH=/disk:/bin` 后可执行 `pie_demo.elf hello`。

要随系统镜像发布 4KiB W^X PIE 格式的 `/bin` 工具，执行以下步骤。

1. 新增 `src/bin/<name>.rs`（经 `sos_app::entry!` 注册入口）与 `Cargo.toml` 中带 `required-features = ["sos-app"]` 的 `[[bin]]` 条目，并将其加入 `crates/boot/run.sh` 的 PIE 编译与 W^X 校验列表；
2. 在 `crates/sos-services/src/lib.rs` 的 `bin_protocol::BIN_APPS` 注册命令名与 4 字节标签；
3. 在 Shell 帮助中补充命令用法。构建器按 `BIN_APPS` 顺序将产物写入共享只读命令镜像；
4. 在 `tests/cmd_tests.rs` 补充解析与表一致性单测，运行 `cargo test -p apps --features sos-app` 验证。
