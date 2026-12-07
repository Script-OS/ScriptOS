# 双轨执行模型、4KiB W^X 分页与指标网络渠道

## 1. Native PIE ELF 与 WASM 透明双轨执行

Shell 默认在 `/bin` 查找裸命令。执行 `export PATH=/disk:/bin` 后，输入 `pie_demo.elf hello` 会启动 `/disk/pie_demo.elf`，并把 `hello` 作为第一个参数。带斜线的命令直接按 VFS 路径查找，例如 `/disk/demo.wasm`，或在 `cd /disk` 后执行 `./demo.wasm`。相对路径支持前导 `./`，其余分量沿用 VFS 的路径规则。

Shell 将选中的完整路径交给 `service-pm`，VFS 根据发起进程的权限读取目标文件。只读 `/bin` 从本次启动的命令镜像提供 35 个系统工具。构建新镜像后，使用已有磁盘启动也会得到新工具。`echo`、`pwd`、`sleep`、`wc`、`cat`、`head` 和 `tail` 共用标准 ELF 的 4 KiB W^X 装载器，其余 28 个使用平铺装载。PM 在进程开始执行前归还暂存块。若所选文件无法执行，Shell 报告对应路径的错误。

`/bin/echo one two` 将整段文本作为一个实参回显。`run echo one two` 通过同一份 `/bin/echo` 回显两个实参。两条命令的输出都可以捕获。若 PATH 中存在优先级更高的同名文件，裸命令 `echo` 运行该文件，`run echo` 仍执行系统路径。

执行 `cd /tmp` 后，`pwd` 和 `/bin/pwd` 均输出 `pwd -> /tmp`。Shell 只为系统路径传入工作目录，其他目录中名为 `pwd` 的应用接收用户输入的参数。`sleep 001` 等待一秒并输出 `sleep 001 -> ok`。两个命令的输出都可进入管道或重定向到文件。

`wc` 默认统计换行符，`-c` 统计完整文件的字节数。输入上限为 48,640 字节。Shell 按当前目录解析文件名，管道输入沿用 `/tmp/.pipe`。例如 `wc -c report > counts` 会将带路径和字节数的报告写入当前目录的 `counts`。参数或文件读取错误返回 1。

`cat report` 在控制台预览前 1,024 字节并显示完整长度。`cat report > copy`、`head -n 2 report | wc -c` 和 `tail -c 12 report > end` 将所选的原始字节送入标准输出，捕获上限为 2,048 字节，摘要和诊断显示在控制台。`head` 和 `tail` 默认取十行。`cat` 与按行读取的上限为 48,640 字节。按字节读取时 VFS 直接从指定偏移开始，可以取更大 FAT 文件的首尾。

| 维度 | RISC-V Native PIE ELF 轨道（`\x7fELF`） | WASM IR 轨道（`\0asm`） |
|---|---|---|
| **典型负载** | 系统工具、计算密集型任务、独立编译的原生位置无关程序 | 跨架构可移植脚本、轻量插件、确定性沙盒函数 |
| **装载与重定位** | `sos-services::elf::ElfPlan` 解析 `ET_EXEC`/`ET_DYN`、校验段级与页级 W^X、按 `PIE_DEFAULT_BASE` (`0x4010_0000`) 应用 `R_RISCV_RELATIVE` 动态重定位 | 将任意 VFS `.wasm` 模块载入 `service-exec` 模块窗口，经 `no_std` MVP 解释器校验并执行 |
| **硬件隔离保护** | 4KiB 独立叶页表：代码段 `PAGE_PERM_RX`、只读数据与 `ARGV` 页 `PAGE_PERM_R`、数据/栈页 `PAGE_PERM_RW` + 栈底未映射硬件 Guard Page (`0x402F_B000`) | 64KiB 线性内存显式边界检查 + 受控宿主系统调用桥接（`env.print` -> `SYSCALL_PRINT`） |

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

在 Shell 中运行 `/disk/sdk.elf | wc -c` 可读到 19 字节；`/disk/sdk.wasm > /tmp/hello` 会把同样的字节写入文件。`run` 转发启动时也继承捕获目的地。与平铺工具相同，每次保存输出的前 2048 字节。原生程序直接使用底层控制台系统调用打印的诊断仍显示在控制台。

应用用 `sos_app::read(&mut buf)` 分次读取标准输入，返回本次读到的字节数。无输入、缓冲区为空或已到文件尾时返回 `0`。例如 `/disk/checksum.elf < /disk/input.bin` 读取文件，`/disk/checksum.elf /disk/input.bin` 只收到路径实参。`/disk/sdk.elf | run /disk/checksum.wasm` 则让 WASM 应用读取上游捕获的字节。[分片读取示例](../../crates/sos-app/examples/checksum.rs)

Shell 按当前目录解析重定向路径，以自身的 VFS 读权限取得输入快照。重定向文件的上限为 48,640 字节。找不到文件或读权限不足时，Shell 在启动应用和写输出文件之前返回失败。PM 为前台 ELF 映射只读输入页，WASM 通过 `env.read` 把有效字节复制到本实例的线性内存。

`sos_app::fs::read(path, out)` 读取完整文件，`fs::write(path, bytes)` 创建或替换文件，`fs::list(path, out)` 逐行返回目录条目，目录名附 `/`。路径使用绝对 UTF-8 字节串。三个函数返回 `Result<usize, u32>`，成功值是字节数。读取和列目录时，缓冲区不足返回 VFS 错误码 `5`，调用方缓冲区保留原内容。写入空切片会把文件截断为零字节。[文件操作示例](../../crates/sos-app/examples/fileop.rs)

原生应用和 WASM 执行器共用 VFS 客户端。首次文件操作时，客户端取得仅含 SEND 权限的 VFS 句柄，并向 MM 申请一个独立工作块。VFS 用内核填写的发送者 PID 查找该块，每次操作均检查该进程的文件权限。PM 按启动者当前权限派生应用权限，`/safe` 租约沿用原截止时刻。工作块在进程退出后回到原池。

`sos_app::monotonic_ticks()` 返回 Workspace 的 64 位单调时钟计数，当前 QEMU virt 每秒一千万 tick。计算耗时可取两次读数之差。`sos_app::yield_now()` 主动让出当前进程，调度器再次选中它时，程序从调用处继续。WASM 的两个同名导入调用相同的内核接口。

`sos_app::ws_send(dst, bytes)` 向目标 Workspace 的邮箱投递 1 至 32 字节。`sos_app::ws_recv(&mut frame)` 接受一个 `[u8; 32]`，返回 `(来源 Workspace, 有效长度)`，只有有效前缀会被改写。空邮箱返回 `WorkspaceError::NoData`，邮箱已满时发送返回 `QueueFull`。零字节和高位字节均作为普通负载传递。

SDK 和 `ws` 命令都在一次用户态系统调用中通过寄存器交付整帧。VS 在该调用返回前完成与 HS 的分片交换，同工作区的用户进程无法在帧中途抢占。不同工作区之间的数据仍经过同一个有界 FIFO 邮箱，来源由 HS 填写。

### 进程装配态启动与故障隔离闭环

- **两阶段无竞态启动**：装载 4KiB ELF 时，`service-pm` 先调用 `process_create(0, 0, entry_va)` 创建处于 `Suspended` 装配态的空地址空间进程（此时定时器抢占不会调度该半成品进程），完成全部 4KiB W^X 页映射与 `watch` 注册后，再调用 `process_start(pid, entry_va, STACK_TOP_VA)` 原子切换至 `Ready`。
- **硬件异常遏制与自动回收**：若进程尝试改写自身 `RX` 代码页（W^X 违规）或下溢触碰栈底未映射 Guard Page，硬件立即触发 `scause=15` 页异常；`sos-kernel` 销毁故障进程并通知 `service-pm`，随后 `service-mm` `CMD_RECLAIM` 自动解映射并归还该进程名下全部 4KiB 页与空置 Slab 块。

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
2. **VS 态页表原语层（`sos-kernel::mmu`）**
   同时支持服务大块零拷贝数据面所需的 2MiB 大页原语（`map_block` / `unmap_block`）与应用细粒度隔离所需的 **4KiB L0 页表原语**（`map_page` / `unmap_page`）。内核在 `map_page` 入口强校验 `!(W && X)`，并在 L0 页表全空或进程退出时自动回收页表槽。
3. **VU 态分配策略层（`service-mm` + `crates/mem`）**
   - `service-mm`（PID 2）在管理 9 × 2MiB 区块池的同时，按需将空闲 2MiB 块动态切分为 **512 × 4KiB 清零物理页 Slab**（`CMD_ALLOC_PAGE` / `CMD_FREE_PAGE` / `CMD_MM_STATS`）；当 Slab 内 4KiB 页全部释放时，底层 2MiB 块自动归还大块池，实现稳态零额外内存占用。
   - `crates/mem` 为服务内部堆提供带外 `Page` 描述符与分级（Size-Class）分配器，杜绝块头越界写破坏堆元数据。

## 3. 统一指标化网络渠道与跨 Workspace 通道

ScriptOS 在节点内与节点间贯穿统一的**性能指标化通道（Metric-Driven Channel）**思想：

- **外部与模拟网络渠道（`crates/net` + `service-net`）**：
  统一 `Channel` trait（`VirtioNetChannel` 真实网卡驱动与 `SimulatedChannel` 延迟/令牌桶限速渠道），实时统计并向应用暴露吞吐率（`throughput_bps`）、收发帧/字节数与往返时延（`avg_latency`），支持运行期无感切换底层渠道。
- **跨 Workspace 受控交换通道（`hivebase::channel`）**：
  HS 层为每个 Workspace 维护独立的有界邮箱环与同构指标账本（收发帧数、字节数、投递时延 ticks 与丢包计数），使主核交互 Workspace（`ws 0`、`ws 1`）与副核并行计算 Workspace（`ws 2..7`）能够在零共享可写内存的前提下高效安全协同。
