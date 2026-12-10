# `crates/` —— Cargo Workspace 成员说明

ScriptOS 的 Rust crate 按硬件特权级（HS / VS / VU）、应用 SDK 与纯算法库划分。核心算法与数据结构可在宿主端用 `cargo test` 验证。

## 成员总览

| Crate | 运行特权级 | 环境边界 | 核心职责 |
|---|---|---|---|
| `boot` | HS | `riscv64` `no_std` | HS 态汇编入口（`0x8020_0000`），完成栈初始化、主从核分流并移交 `hivebase`；附带 `run.sh` 构建与双核 QEMU 验收脚本 |
| `hivebase` | HS | `no_std`（宿主可单测） | 虚拟化资源底座：DTB 物理内存发现、`hgatp` Sv39x4 G 阶段隔离、共享只读包缓存、主核交互轮转 + 副核（Hart 1）动态计算 Workspace 并行执行，以及受控跨 Workspace 指标邮箱通道（`channel`） |
| `sos-kernel` | VS | `riscv64` `no_std` | 极简微内核（`0x8500_0000`）：Sv39 2MiB/4KiB 分页（强制硬件 W^X、K2 弹性栈缺页上调与 Guard Page）、16 槽带代数的 VU 进程表、`Suspended -> Ready` 原子装载启动与失败中止回收、防 ABA 轻量能力句柄 IPC、40B 弹性消息队列、S3 零分配进程遥测与 Death Watcher（共 22 个最小机制系统调用） |
| `shared` | VS / VU | `no_std`（宿主可单测） | 内核、底座与用户态之间的最小 ABI 契约：系统调用号、页权限位、能力句柄权限位、`Error` 错误码、40B `Message` 布局与 Workspace 操作码 |
| `sos-app` | VU / WASM | `no_std` | 同源 PIE ELF 与 WASM 的入口、参数、环境、标准流、VFS 文件操作、单调时钟、主动让出与 Workspace 邮箱 |
| `sos-services` | VU | `no_std`（库可宿主单测） | 用户态系统服务栈（`pm`、`mm` 动态 4KiB Slab、`ipc-reg` 类型指令注册表、`store`、`blk`、`vfs` `WorkspaceOverlay`、`assembler`、`exec`（原生 `env` + 可选 WASI Preview 1）、`net`）与 `elf`（RISC-V PIE 重定位装载器）、`wasm`、`wasm_wasi`、`ansi_fb`、`cordis`、`cap_policy`、`schema` 纯逻辑模块 |
| `apps` | VU | RISC-V `no_std` / 宿主测试 | 全部 36/36 个 `/bin` 系统工具（含交互式 `shell`、ANSI/VT100 监控面板 `ui` 及全部 34 个命令行工具）均使用 `sos-app` 构建为 4KiB W^X PIE（0 个平铺 `/bin` 命令；`shell` 采用 4KiB W^X 代码/栈 + 独立 2MiB 非可执行 `PERM_RW` 共享数据面 `0x4040_0000` 分离模型）。另有原生位置无关示例 `examples/pie_demo.rs` 与纯标准 WASI Preview 1 示例 `examples/wasi_demo.rs` |
| `lore-store` | VU / 库 | `no_std` + `alloc`（宿主可单测） | 内容寻址存储核心：FastCDC 分块、BLAKE3 哈希、不可变提交链/分支，以及 LayerFS 风格的 `WorkspaceOverlay` 轻量可写层与 `.lww` 冲突合并器 |
| `fs` | VU / 工具 | `no_std` + `alloc`（可选 `std` `fatimg`） | 用户态 VFS trait 抽象、`ramfs` 内存树、`fatfs`（FAT32 读写适配）及宿主端 FAT32 镜像打包工具 `fatimg` |
| `mem` | VU / 库 | `no_std`（宿主可单测） | 面向用户态服务与运行时的分级（size-class）内存分配器，采用带外页描述符、延迟回收链表与按需提交位图 |
| `net` | VU / 库 | `no_std`（宿主可单测） | 统一指标化网络渠道 `Channel` 抽象、`virtio-net` legacy MMIO 驱动与带延迟/令牌桶限速的 `SimulatedChannel` |
| `virtio-blk` | VU / 库 | `no_std`（宿主可单测） | 零静态变量（`.bss`/`.data` 为空）的 `virtio-blk` legacy MMIO 扇区读写驱动，支持多 Workspace G 阶段偏移 DMA |

## 依赖方向纪律

```text
apps ──► sos-services ──► shared
              │
              ├──► lore-store
              ├──► fs
              ├──► mem
              ├──► net
              └──► virtio-blk

boot ──► hivebase ──► shared
sos-kernel ──► shared
```

- **微内核不依赖任何高层库**：`sos-kernel` 只依赖 `shared`，不引入 ELF/WASM 解析器、文件系统、块驱动、对象存储或分配器策略。
- **应用不直触底层设备或存储引擎**：`apps` 仅通过防 ABA 能力句柄、IPC 协议与共享数据页访问 VFS、块设备、PM、IPC-Reg 与网络服务。
- **纯逻辑优先下沉宿主单测**：RISC-V PIE ELF 规划与重定位（`sos-services::elf`）、类型化指令契约编解码（`sos-services::schema`）、Cordis 装配求差（`sos-services::cordis`）、LayerFS 增量层与 `.lww` 合并（`lore-store::overlay`）、跨 Workspace 指标邮箱环（`hivebase::channel`）及堆状态机（`mem`）均在宿主端直接运行单元测试。
