# ScriptOS (SOS)

ScriptOS 是一个面向 RISC-V 虚拟化与异构分布式场景、从零构建的全 Rust 实验性操作系统。它不复刻 POSIX 宏内核传统，而是围绕 **Workspace 统一抽象**、**HiveBase 硬件虚拟化底座**、**极简微内核** 与 **声明式包装配 / 轻量级写时分层存储** 重新组织系统结构。

## 核心设计理念与已落地能力

1. **Workspace 为第一公民**：Workspace 是隔离、资源配额、命名空间与状态演进的统一边界。隔离强度只是 Workspace 的属性——既可以是由 `hgatp`（G 阶段页表）硬件隔离的完整 VS 级虚拟机（`ws 0`、`ws 1`），也可以是在副核（Hart 1）上并发运行的动态计算 Workspace（`ws 2..7`），并支持经 HS 层受控邮箱通道（`ws send / recv / chan`）按性能指标跨界交换数据。
2. **四特权级硬件分层（M / HS / VS / VU）**：
   - **M 态（RustSBI）**：固件引导、时钟与系统复位；
   - **HS 态（`hivebase`）**：物理内存发现、G 阶段地址隔离、跨 Workspace 只读包缓存共享、主从双核并行 Workspace 调度与跨 Workspace 受控指标通道；
   - **VS 态（`sos-kernel`）**：保持“最小 CPU 驱动”定位，仅提供 Sv39 地址空间（2MiB 大页 + 4KiB 细粒度 W^X 页与未映射 Guard Page）、时间片抢占、防 ABA 轻量能力句柄 IPC 与进程异常监视（Death Watcher）；
   - **VU 态（`sos-services` + `apps`）**：进程管理、动态 4KiB Slab 页池、类型化服务指令注册表、声明式装配（Cordis 模型）、分层文件系统、块/网络驱动与交互式 `/bin/shell` 全部运行在用户态。
3. **LayerFS 式轻量存储**。A、B 各有独立的 Lore 卷，卷内的文件、修订和分支复用相同的 FastCDC/BLAKE3 对象。重启后，`service-vfs` 从上次选中的分支挂载已提交的树。未提交的修改、`/tmp` 和 `/safe` 租约随运行实例结束。Shell 支持 `lore commit`、`lore discard` 和 `.lww` 分支合并。[存储架构](docs/architecture/storage.md) · [LayerFS](https://github.com/Ephemeral-AI-Lab/layerfs)
4. **极简分层安全**：依靠硬件特权级隔离、代数绑定的防 ABA 能力句柄与带时限的轻量级权限集（`CAP = 用户配置 + UserID + 时间期限`），坚持 `SYSTEM` 仅在启动期进入、运行期绝不提供 `sudo`/`su` 提权通道；内部组件之间拒绝自哈希验签、线性收据链等过度防御噪音。
5. **透明双轨执行与指标化网络渠道**：`service-pm` 根据 VFS 文件魔数透明派发标准 RISC-V 64 位位置无关可执行文件（`ET_DYN` PIE ELF，`R_RISCV_RELATIVE` 重定位 + 4KiB W^X + 栈底 Guard Page）与任意 `.wasm` 模块；网络层向上只暴露吞吐量与延迟等性能指标（`Channel`），向应用隐藏底层物理链路协议差异。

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

进入 Shell 后可执行 `call blk size 0` 查询 RAM 盘容量，或用 `alias blocks blk size` 保存短名称，再执行 `blocks 0`。结果可送入管道，命令状态可用于脚本的 `&&` 和 `||`。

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
│   ├── apps/                  # VU 态交互式 /bin/shell、35 个原生命令与 PIE ELF 示例载荷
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
- [演进路线图](docs/roadmap.md)
