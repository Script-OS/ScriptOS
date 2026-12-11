# ScriptOS (SOS)

ScriptOS 是一个面向 RISC-V 虚拟化与异构分布式场景、从零构建的全 Rust 实验性操作系统。它不复刻 POSIX 宏内核传统，而是围绕 **Workspace 统一抽象**、**HiveBase 硬件虚拟化底座**、**极简微内核** 与 **声明式包装配 / 轻量级写时分层存储** 重新组织系统结构。

## 核心设计理念与已落地能力

1. **Workspace 为第一公民**：Workspace 是隔离、资源配额、命名空间与状态演进的统一边界。默认 512 MiB 物理池支持通过 `ws create [name]` 动态创建多个带完整内核、服务、独立 Lore 卷与 Shell 的命名交互式 Workspace（`ws 0`、`ws 1` 及动态 `ws 2+`，支持 `ws rename <id|name> <new>` 与按名切换/管理，以及 HiveBase 全局 `Ctrl-]` + `0..7` / `l` 瞬时热键），并支持显式 `ws create --compute [name]` 在副核（Hart 1）拉起轻量并行计算 worker；非 daemon 后台工作区自动冻结且零 CPU 调度（配合 HS/VS 态 `wfi` 休眠将空闲功耗降至 ~2% CPU），并配备每工作区 4 KiB 虚拟控制台环缓冲（`ws logs`）、切屏代际重绘与跨界 32B 受控邮箱通道（`ws send / recv / chan`）。
2. **四特权级硬件分层（M / HS / VS / VU）**：
   - **M 态（RustSBI）**：跨镜像源可复现固件引导、时钟与系统复位；
   - **HS 态（`hivebase`）**：物理内存发现、G 阶段地址隔离、共享只读包缓存、主从双核 `wfi`/IPI 节能调度、每工作区 ASCII 命名（`WS_OP_SET_NAME`/`WS_OP_GET_NAME`）、全局 `Ctrl-]` (`0x1D`) 前缀切屏/摘要热键、每工作区 4 KiB 虚拟控制台（`vcon`）、每工作区 16 KiB `dmesg` 环形日志缓冲（`klog`）与跨 Workspace 受控邮箱通道；
   - **VS 态（`sos-kernel`）**：保持“最小 CPU 驱动”定位（23 个机制系统调用），仅提供 Sv39 地址空间（2MiB 大页 + 4KiB 细粒度 W^X 页、按需弹性用户栈与永久 Guard Page、设备与包目录硬件隔离）、防 ABA 轻量能力句柄 IPC、系统服务日志通道（`SYSCALL_KLOG(23)`）、全局 `Ctrl-C` 转发、零分配进程遥测（S3）与 Death Watcher；
   - **VU 态（`sos-services` + `apps`）**：进程管理、动态 4KiB Slab 页池、带通道治理的类型化服务指令注册表（K4）、声明式多版本包装配（Cordis P2/P4）、分层文件系统、块/网络驱动、Linux 风格实时监控台（`/bin/top`）、`/bin/dmesg` 与交互式 `/bin/shell` 全部运行在用户态。
3. **LayerFS 式轻量存储与跨 VM 增量同步**。A、B 各自拥有持久 32 MiB VirtIO Lore 卷（动态 `ws 2+` 拥有独立 24 MiB RAMDISK Lore 卷），复用 FastCDC/BLAKE3 CAS 对象，完整支持三模式模板初始化（W2）、父子 `fork()` 与零拷贝 CAS 文件移交（W3）、只读 `/trash` 回收站（W5）、路径级同步标记与 `SOSARC\0\x01` 离线归档（D2）、以及基于 32B 跨工作区信箱的实时增量 BLAKE3 CAS 同步与只读 `/shadow` 视图（D3，`lore sync serve-ws / pull-ws`）。[存储架构](docs/architecture/storage.md) · [LayerFS](https://github.com/Ephemeral-AI-Lab/layerfs)
4. **极简分层安全与策略持久化**：依靠硬件特权级隔离（`kernel_caps` + Sv39 设备/目录隔离）、代数绑定的防 ABA 能力句柄、声明式 `CAP` 模板（`minimal`/`readonly`/`standard` + `.cap`）与单次限时白名单受控 `SYSTEM` 配置凭证（无 `sudo`/`su` 提权，变更与自定义模板经 Lore `POLICY = 6` 冷重启持久化）；内部组件之间拒绝自哈希验签、线性收据链等过度防御噪音。
5. **透明双轨执行、可选 WASI 与指标化网络渠道**：`service-pm` 根据文件魔数透明派发 RISC-V 64 位 4KiB W^X PIE ELF（全部 44 个 `/bin` 工具，含 `/bin/shell`、`/bin/top`、`/bin/edit`、`/bin/more`、`/bin/dmesg` 与日常系统命令 `df`/`which`/`free`/`uptime`/`uname`）与 `.wasm` 模块（`service-exec` 同时支持原生 `env` 与可选沙箱化 WASI Preview 1 `wasi_snapshot_preview1` 适配层）；网络层向上只暴露吞吐量与延迟等性能指标（`Channel`），向应用隐藏底层物理链路协议差异。

## 快速开始

### 环境依赖

- Rust `stable` 工具链。构建系统镜像和预装应用需要 `rustup target add riscv64gc-unknown-none-elf wasm32v1-none`。
- `qemu-system-riscv64`（需支持 RISC-V H 扩展与 `virt` 平台）
- Python 3（用于自动化测试脚本向串口按节奏注入命令）

### 编译与启动

进入 `crates/boot` 目录运行构建与启动脚本：

```bash
cd crates/boot

# 编译全部 RISC-V 组件并在当前终端启动交互式 ScriptOS Shell
./run.sh

# 构建系统组件，首次创建 A、B 的 FAT32 与 Lore 镜像，保留已有磁盘
./run.sh build

# 用临时磁盘执行双核 QEMU 端到端验收，再用同一组磁盘冷启动验证恢复
./run.sh test
```

可选的 Workspace 初始化脚本位于宿主目录。将 A 的脚本保存为 `0.sos`，B 的保存为 `1.sos`，再用 `SOS_WORKSPACE_INIT_DIR=/path/to/templates ./run.sh` 启动。两个文件均可省略。脚本在对应 Shell 的首次前台提示符前运行，可用 `export`、`cd` 和普通命令配置会话。

进入 Shell（彩色工作区提示符 `[ws0] / > ` 或自定义名 `[dev] /data > `，非零退出码自动显示红色 `[N] > `）后可执行 `help`、`dmesg [-c]`、`df`、`which`、`free`、`uptime`、`uname [-a|-s|-r|-m]`、`more [path]`（交互分页器，管道自动透传）、`edit <path>`（80×24 备用屏幕全屏编辑器，`Ctrl-S`/`Ctrl-Q`）或任意命令的 `--help` 查看 80 列分组帮助；启动时仅输出简洁 2 行欢迎横幅并将底座/内核/服务日志静默收拢至 16 KiB `dmesg` 环形缓冲；支持 `ws create [name]` / `ws rename <id|name> <new>` 与 HiveBase 全局 `Ctrl-]` + `0..7`/`l` 热键即时切换/列出工作区、标准静默成功与可读错误输出、80 列彩色多列 `ls [-l|-1]`（管道/重定向自动降级为无转义纯文本）、`cd`（无参至 `/data`）与 `cd -`（`OLDPWD` 往返）、`$?`/`$VAR` 展开、单/双引号参数、最多 4 级管道（16 KiB 捕获缓冲）、`>`/`>>` 重定向、`;`/`&&`/`||` 链式执行、`Ctrl-C` 前台中断、`Ctrl-A/E/U/K/W/L` 行编辑、智能命令/子命令/`/pkg`/路径 Tab 补全、`history [-w|-c]` 内建（持久化于 FAT32 `/disk/.history` 跨冷重启保留，零 Lore `/data` 脏页污染）、`top`（`top -b`/`-n`/`-d`）实时监视台，以及 `call blk size 0` / `alias` / `unalias` 类型化服务调用。

### 运行宿主端单元测试

```bash
cargo test -p shared -p hivebase -p lore-store -p mem -p net -p virtio-blk -p apps -p sos-app --features apps/sos-app
cargo test -p sos-services --features pkgimg --lib --bin pkgimg
cargo test -p fs --features fatimg
```

## 仓库目录结构

```text
ScriptOS/
├── Cargo.toml                 # Cargo Workspace 定义
├── README.md                  # 项目概览与快速上手
├── crates/                    # 内核、虚拟化底座、系统服务、基础库与应用源码
│   ├── README.md              # 各 crate 职责、特权级与测试边界说明
│   ├── boot/                  # HS 态引导入口与 QEMU 启动/测试脚本 run.sh
│   ├── sos-app/               # PIE ELF 与 WASM 同源应用 SDK
│   ├── hivebase/              # HS 态虚拟化资源底座（G 阶段隔离、双核并行调度、跨 Workspace 通道）
│   ├── sos-kernel/            # VS 态极简微内核（4KiB W^X 分页、调度、防 ABA 句柄 IPC、Death Watcher）
│   ├── shared/                # 内核与用户态共享的系统调用与消息 ABI 契约
│   ├── sos-services/          # VU 态核心系统服务与 PIE ELF / WASM / Cordis / 类型指令表组件
│   ├── apps/                  # VU 态全部 44 个 4KiB W^X PIE 系统命令（含 shell、top、edit、more、dmesg、df/which/free/uptime/uname）及 ELF/WASI 示例载荷
│   ├── lore-store/            # 内容寻址存储引擎（FastCDC + BLAKE3 + WorkspaceOverlay + .lww 合并）
│   ├── fs/                    # 用户态 VFS 抽象、ramfs、FAT32 适配与宿主镜像工具 fatimg
│   ├── mem/                   # 无标准库分级页堆分配器（带独立页描述符与提交位图）
│   ├── net/                   # 指标驱动的网络渠道抽象、virtio-net 与模拟限速渠道
│   └── virtio-blk/            # 零静态状态的 virtio-blk MMIO 块驱动
└── docs/                      # 架构设计与演进路线图
    ├── index.md               # 文档导航与工程准则
    ├── roadmap.md             # 渐进式演进路线图（Gall 定律）
    └── architecture/          # 分主题架构设计文档
```

## 文档阅读入口

- [文档导航与工程准则](docs/index.md)
- [整体分层与 Workspace 架构](docs/architecture/overview.md)
- [存储架构：CAS 对象库与 LayerFS 式 WorkspaceOverlay](docs/architecture/storage.md)
- [安全模型、能力句柄 IPC 与声明式包装配](docs/architecture/security-and-ipc.md)
- [双轨执行模型、4KiB W^X 分页与指标网络渠道](docs/architecture/execution-and-networking.md)
- [驱动接口契约与通道治理](docs/architecture/driver-interface.md)
- [演进路线图](docs/roadmap.md)
