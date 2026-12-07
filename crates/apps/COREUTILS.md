# ScriptOS Coreutils 与 `/bin/shell` 规范（`crates/apps`）

本 crate 收录 ScriptOS 默认的交互式 `/bin/shell` 与全部 `/bin` 原生命令行工具（当前共 35 个二进制）。参考 `uutils/coreutils` 的“薄入口 + 共享核心库 + 宿主单测”工程组织，但遵循 ScriptOS 原生进程与 IPC 契约。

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
│   └── bin/<name>.rs     # 各独立命令实现（含 shell.rs）
└── tests/                # 宿主端单元与集成测试（cmd_tests.rs / line_edit_tests.rs）
```

依赖单向流动：`bin/<name>.rs -> apps::{cmd, client} -> sos_services -> shared`。应用进程只通过 IPC 协议与共享数据页访问系统服务，不直接依赖底层存储或驱动 crate。

## 2. 命令运行契约

`echo`、`pwd`、`sleep` 和 `wc` 从 `sos_app::entry!` 进入，以标准 PIE 安装。PM 映射程序、栈与只读启动页后开始执行。应用从 SDK 读取实参，并在入口返回时交付退出状态。

其余平铺工具使用下列约定。

1. **双目标编译形态**：`riscv64` 下为 `#![no_std]` + `#![no_main]` 原生平铺镜像；宿主端提供空 `main` 桩以便直接运行库与测试套件。
2. **启动与参数接收**：命令由 `service-pm` 从 `/bin/<name>` 装载至独立地址空间并映射可写数据块，`rust_main` 以 `client::wait_go()` 握手起步，通过 `apps::cmd::{argc, arg}` 读取参数区（`ARGV_OFF = 0x1F000`）与环境变量区（`ENV_OFF`）。
3. **标准退出协议**：正常结束统一调用 `apps::cmd::exit_protocol_status(code)`，经 `service-pm` 完成资源回收后再执行内核 `process_exit`。
4. **控制面与数据面分离**：文件读写、目录列举与扇区测试数据统一经可写块偏移窗口（`PATH_OFF` / `DATA_OFF`）传递。

## 3. 已内置命令概览（35 项）

- **交互式 Shell（`shell`）**：支持 cwd 提示符（如 `[A]sos:/>`）、环境变量与 `$VAR` 展开、命令历史（`↑`/`↓`）、Emacs 风格行编辑与 Tab 补全、管道（`|`）以及输入输出重定向（`<` / `>` / `>>`）。
- **文件与文本工具**：`ls`、`cat`、`echo`、`mkdir`、`rm`（支持 `-r`）、`write`、`touch`、`pwd`、`cp`、`mv`、`find`、`wc`、`cmp`、`blake3sum`、`head`、`tail`、`grep`、`test`、`sort`、`uniq`、`dd`、`tr`、`cut`、`clear`、`sleep`。
- **ScriptOS 系统工具**：
  - `ps [ipc]`：查看活动进程列表，或经能力句柄查询 `service-ipc-reg` 在线服务的类型化指令签名表；
  - `caps [pid]` 查询进程权限。`caps grant-safe [ms]` 和 `caps revoke-safe` 管理 Shell 的普通敏感区租约。`caps grant-pkg-safe <包名> <ms>` 和 `caps revoke-pkg-safe <包名>` 管理当前 Workspace 中该包私有敏感目录的租约，授权时长为正整数毫秒。`caps check-handle` 执行能力句柄自检。
  - `run <echo|hello|wasm|net|crash|/vfs/path>` 可启动内置包或 VFS 文件。`run echo` 将实参逐词转发给封存的 `/bin/echo` PIE，与显式执行 `run /bin/echo` 使用同一路径。
  - `snapshot <name>` / `rollback <name>` / `lore <status|commit|discard|merge|checkout|log>`：`WorkspaceOverlay` 增量运维、快照回滚与 `.lww` 分支合并；
  - `ws <list|status|create|destroy|restart|switch|grow|quota|shrink|send|recv|chan>`：多 Workspace 生命周期、副核并行状态观测与跨 Workspace 受控指标通道通信；
  - `blktest` / `netstat`：块设备数据面自检与网络渠道指标查询。

## 4. 新增命令

独立的 RISC-V ELF 或 WASM 应用可直接放入 VFS，按绝对路径运行，也可将所在目录加入 Shell 的 `PATH`。例如 `export PATH=/disk:/bin` 后可执行 `pie_demo.elf hello`。

要随系统镜像发布平铺格式的 `/bin` 工具，执行以下步骤。

1. 运行 `./new-command.sh <name>` 生成 `src/bin/<name>.rs` 与 `Cargo.toml` 条目；
2. 在 `crates/sos-services/src/lib.rs` 的 `bin_protocol::BIN_APPS` 注册命令名与 4 字节标签；
3. 在 Shell 帮助中补充命令用法。构建器按 `BIN_APPS` 顺序将产物写入共享只读命令镜像；
4. 在 `tests/cmd_tests.rs` 补充解析与表一致性单测，运行 `cargo test -p apps` 验证。
