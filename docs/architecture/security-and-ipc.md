# 安全模型、能力句柄 IPC 与声明式包装配

## 1. 极简分层安全模型

ScriptOS 的安全设计建立在**硬件强制隔离**、**内核防 ABA 轻量能力句柄**与**时限能力租约（Timeboxed Capability）**之上，坚决摒弃将系统内部做成“零信任密码学迷宫”的过度防御做法。

### 1.1 硬件隔离底线

- **跨 Workspace 边界（HS 态 `hgatp`）**。G 阶段页表隔离私有内存，为共享包缓存设置 `R|X` 权限。A、B 各自只能访问分配给自己的 FAT 和 Lore 块设备 MMIO 页。块驱动使用本 Workspace 的 DMA 缓冲区，Lore 扇区接口仅接受本地 `service-store` 的请求。[设备与持久卷](storage.md#5-qemu-介质与冷启动恢复)
- **同 Workspace 进程边界（VS 态 `satp` W^X）**：每个 VU 服务与应用运行在独立 Sv39 页表中，4KiB 页表层强制执行硬件 **W^X**（禁止同时具备 `W` 与 `X` 权限）并在栈底保留未映射 Guard Page。

### 1.2 `CAP = 用户配置 + UserID + 时间期限`

应用与普通服务的敏感资源权限由 `service-pm` 集中维护，模型扁平直接：

- **快照继承与槽位清扫**：新进程创建时继承用户基准权限快照（`CAP_STORE_READ | CAP_IPC_USE`）；进程退出或故障崩溃时立即清扫该 PID 名下的全部动态授权，杜绝槽位复用残留。
- **时限租约（Timeboxed Grant）**：`CAP_FS_READ`、`CAP_FS_WRITE` 及 `/safe` 专属门禁 `CAP_SAFE_ACCESS` 均绑定单调时钟截止期（`rdtime` ticks）。`service-store` 与 `service-vfs` 作为策略执行点（PEP）在访问入口向 `service-pm` 校验证书：未授权返回 `Error::CapDenied`，超时返回 `Error::CapExpired`。

### 1.3 `SYSTEM` 特权不变量与反膨胀红线

- **无运行期提权通道**：`SYSTEM` 权限仅在冷启动引导阶段存在；运行期不存在任何 `sudo`、`su` 或 `setuid`，向 `service-pm` 发起 `CMD_SYSTEM_REQUEST` 恒返回 `Error::CapDenied`。
- **拒绝内部密码学仪式**：禁止运行期内部自哈希互证，禁止线性收据/见证人（Witness/Receipt）链。

## 2. 防 ABA 能力句柄 IPC 与类型化指令注册表

### 2.1 内核轻量级能力句柄表（`sos-kernel::proc::CapHandle`）

为解决快速短生命周期进程复用 PID 槽位引发的 **ABA 误投递问题**，并支持最小权限委托，`sos-kernel` 在每个进程控制块内维护 16 槽紧凑能力句柄表（每槽仅 4 字节：`target_pid: u8, rights: u8, generation: u16`）：

- **代数绑定防 ABA**：每次进程槽分配都会递增 16 位非零 `generation`；通过 `SYSCALL_HANDLE_MINT(16)` 铸造句柄后，若目标进程退出且同一 PID 被新进程复用，`SYSCALL_HANDLE_SEND(17)` 检测到代数失配会立即作废旧句柄并返回 `Error::InvalidPid`。
- **单调权限收窄转授**：`SYSCALL_HANDLE_GRANT(18)` 要求源句柄显式具备 `HANDLE_RIGHT_GRANT` 位，且派生权限必须满足 `new_rights ⊆ src.rights`，任何权限放大尝试均返回 `Error::CapDenied`（可通过 `caps check-handle` 实机自检）。
- **零消息队列污染探活**：`handle_send(slot, null)` 直接在内核校验目标同代存活状态，无需向子进程队列注入空探针消息。

### 2.2 类型化服务指令注册表（`sos-services::schema` + `service-ipc-reg`）

围绕“一切皆指令”的组合式理念，`service-ipc-reg`（PID 3）不仅维护服务名与依赖图，还索引每个核心服务在启动期发布的**类型化指令契约（`OpcodeSpec`，8 字节/条）**：

- 每条指令显式声明：`opcode`、4 字符助记符（如 `read`、`cmit`、`merg`、`al4k`）、请求数据面类型（`u64` / `blk` 共享块 / `page` 页规格 / `cap` 租约规格）、返回类型（`st` / `u64` / `hash`）以及所需 PEP 权限门禁（`[SR]`、`[FR]`、`[FW]`）。
- 用户与代理可随时通过 `ps ipc` 经能力句柄实时查询全系统在线服务的类型化指令签名表；服务进程退出或崩溃时，其名下指令表随 provider 条目自动原子注销。

### 2.3 从 Shell 调用服务

`call blk size 0` 返回 RAM 盘的块数和块大小，`call reg look vfs` 返回 VFS 提供者的 PID 和种类。两列结果用空格分隔，可进入管道或重定向到文件。参数错误、未发布可调用签名和服务返回错误都会产生非零状态，脚本可以用 `||` 处理。

服务在签名中声明可由命令文本编码的参数。目前支持消息偏移 4 的小端 `u32` 或右补空格的四字节标签，回复包含状态和两个整数字段。注册表在同一次具名查询中返回签名并向调用者转授仅含 SEND 权限的提供者句柄，内核在发送时检查进程代数。现有的共享块、页映射等接口继续通过各自的客户端使用。

`alias blocks blk size` 在当前 Shell 中保存两个名字。交互命令与脚本都可执行 `blocks 0`，每次调用都会重新查询签名。重复定义会更新绑定。

## 3. Cordis 预装包

构建镜像时，`pkgimg` 读取 [packages.manifest](../../crates/boot/packages.manifest)。每一行声明一个候选修订，名称和版本共同标识该修订。载体可以是 RISC-V ELF 或 WASM，服务键沿用注册表的四字节名称，`-` 表示空列表。payload 路径相对于清单所在目录。每个共享目录最多容纳 32 个候选修订，每个 Workspace 同时装配最多四个包。每个包最多提供四个键、依赖四个键。

```text
name version carrier provides deps caps payload
sum 1.0 wasm sum cnt - ../../target/wasm32v1-none/release/examples/checksum.wasm
count 1.0 elf cnt vfs fs_read ../../target/riscv64gc-unknown-none-elf/release/wc
sum 2.0 elf sum cnt - ../../target/riscv64gc-unknown-none-elf/release/examples/checksum
```

工作区尚未保存过包选择时，按启动镜像的初始图装配，默认选择 `sum 1.0` 和 `count 1.0`。构建器按载体字节计算 Lore 块域的 BLAKE3 地址。引用同一地址的清单共用一段代码，清单修订还包含名称、版本、服务声明和能力。运行 `target/release/pkgimg --inspect crates/boot/target/packages.bin` 可以查看每条记录的修订、内容地址和物理镜像内的字节偏移。[初始图](../../crates/boot/packages.graph)

QEMU 将包镜像一次性装入 `0x8960_0000` 的 2 MiB 只读共享槽。A、B 的 assembler 分别验证镜像并在本地服务注册表上装配。上例中 `count` 先绑定系统 VFS，再提供 `cnt`，随后 `sum` 才能绑定它。缺依赖或注册失败的条目会撤回已取得的绑定与提供键。活动条目在 `/pkg` 可见。源码分别见 [装配器](../../crates/sos-services/src/bin/service_assembler.rs) 和 [Cordis](../../crates/sos-services/src/cordis.rs)。

Shell 中可以执行 `ls /pkg`、`/pkg/count -c /disk/README.TXT` 和 `run /pkg/sum < /disk/README.TXT`。执行 `export PATH=/pkg:/bin` 后也可按包名启动。PM 检查发起方的读取权限和本 Workspace 的装配状态。一般能力取父进程与清单的交集，时限授权保留原截止时间。私有敏感目录还需要用户给包单独授权。ELF 装载器从共享字节建立进程页，WASM 解释器直接读取共享模块。标准流、进程栈和 WASM 线性内存归各自的运行实例所有。

### 在线切换装配图

`pkg list` 逐行显示包名、版本、载体和状态。`active` 表示本 Workspace 正在发布该修订，`available` 表示共享目录中可以选择的其他修订。输出可重定向或接到管道，捕获沿用 Shell 的 2,048 字节上限。

`pkg apply <路径>` 从 VFS 读取完整目标图。每行写一个包名和版本，空行和以 `#` 开头的注释行可用于说明。以下两行会把 `sum` 从 WASM 版更新为同源的原生 ELF 版，并保留其依赖 `count`。

```text
sum 2.0
count 1.0
```

把这份图保存为当前目录的 `native.graph` 后执行 `pkg apply native.graph`。成功后再启动 `/pkg/sum` 就会运行 ELF。应用空文件可卸载全部活动包，执行 `pkg apply /disk/packages.graph` 可恢复出厂选择。其他 Workspace 的活动图独立。

assembler 只接收受信任 Shell 的图变更。注册表先准备目标图的 Cordis 条目、服务键和依赖订阅。整图有效后，由注册表请求存储服务将清单修订摘要保存到本 Workspace 的 Lore 卷，存储确认后再发布新绑定。依赖缺失、键冲突或持久写入失败时，原活动图和已保存的选择继续有效。

包选择独立于用户文件分支。开机时，assembler 验证只读启动目录，然后按已保存的完整修订摘要匹配本次镜像的候选。目录重新排序不会改变选择，显式保存的空图仍为空。若已保存的修订缺失或该图无法重新绑定，控制台报告 `cannot restore package selection`，该次启动的活动包图为空。用户可在目录有效时用 `pkg apply` 显式选择一张可装配的图。若启动目录自身校验失败，控制台报告 `invalid preinstalled package catalog`。[恢复与装配](../../crates/sos-services/src/bin/service_assembler.rs)

### 包的文件空间与授权

应用从 `/pkg` 启动时，PM 把工作区内的包名和本次修订的能力声明绑定到进程。VFS 在检查文件权限时从 PM 取得调用者的身份。安装同一份 ELF 或 WASM 的两个不同名称各有自己的私有内容。同名应用更新后可以继续访问已有敏感文件。

| 包访问的路径 | 内容和生命周期 |
|---|---|
| `/data/<文件>` | 当前 Workspace 共用，可按清单及启动者的文件权限读写。 |
| `/safe/<包名>/<文件>` | 存入当前 Workspace 的 Lore overlay，随已有提交、回滚机制管理。每次访问都要求清单声明 `safe_access` 且用户对这个包的租约有效。 |
| `/tmp/<包名>/<文件>` | 同名活动实例共用内存目录。最后一个实例正常或异常退出后释放，下一次启动看到空目录。 |

例如，给清单中名为 `notes` 的包授权十秒，执行 `caps grant-pkg-safe notes 10000`。提前撤销用 `caps revoke-pkg-safe notes`。在此期间，读取 `/safe/notes/draft` 仍要求 `fs_read`，写入仍要求 `fs_write`。授权在本 Workspace 生效。已提交的敏感文件随分支恢复，冷启动后需要重新授权才能访问。普通工具通过 `caps grant-safe` 使用自己的敏感区，与包私有内容分别存放。

VFS 路径上限是 128 字节。包名最多 120 字节，以便在 `/safe/<包名>/` 下至少能容纳一个文件名字节。
