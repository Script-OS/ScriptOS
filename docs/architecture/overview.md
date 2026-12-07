# 整体分层与 Workspace 架构

## 1. 四特权级硬件分层

ScriptOS 利用 RISC-V H 扩展将系统拆分为职责严格的四层：

```mermaid
flowchart TD
    subgraph VU["VU 态：用户态服务与应用"]
        APPS["/bin/shell、35 个原生命令、PIE ELF 与 .wasm 双轨载荷"]
        SVCS["系统服务栈：PM / MM(4KiB Slab) / IPC-Reg(Schema) / Store / Blk / VFS(Overlay) / Assembler / Exec / Net"]
    end
    subgraph VS["VS 态：sos-kernel（极简微内核）"]
        KRN["Sv39 2MiB+4KiB W^X 页表 | 抢占调度 | 防 ABA 能力句柄 IPC | Death Watcher"]
    end
    subgraph HS["HS 态：hivebase（虚拟化资源底座）"]
        HB["DTB 内存发现 | hgatp G 阶段隔离 | 共享只读包缓存 | 双核并行调度 | 跨 Workspace 受控通道"]
    end
    subgraph M["M 态：RustSBI 固件"]
        SBI["硬件引导 | 时钟源 | 系统复位 (SRST)"]
    end

    APPS --> SVCS
    APPS --> KRN
    SVCS --> KRN
    KRN --> HB
    HB --> SBI
```

### 各层边界不变量

- **M 态（RustSBI）**：仅负责硬件上电初始化、定时器中断投递与 `SRST` 关机，不包含任何 OS 策略。
- **HS 态（`hivebase`）**：管理整机物理内存（2MiB 帧/区域池）、`hgatp` Sv39x4 两级地址转换、跨 Workspace 只读包缓存共享、主核（Hart 0）交互/MMIO 工作区轮转与副核（Hart 1）无 MMIO 计算工作区并发执行，以及受控的跨 Workspace 指标邮箱通道。
- **VS 态（`sos-kernel`）**：定位为**最小 CPU 驱动**。代码保持在千行级规模，仅提供 19 个正交机制系统调用（控制台 I/O、让出 CPU、40B IPC 与防 ABA 能力句柄铸造/发送/单调收窄转授/销毁、进程创建/原子启动/退出、2MiB 块与 4KiB W^X 页映射/解映射、Death Watcher、单调时钟与 Workspace 转发），不解析 ELF/WASM、不认识文件系统或网络协议。
- **VU 态（`sos-services` + `apps`）**：每个系统服务与用户命令都运行在各自独立的 Sv39 用户地址空间中；原生 PIE ELF 应用按 4KiB 粒度分离映射 `R|X` 代码页、`R` 只读数据/参数页、`R|W` 数据/栈页并留出未映射硬件 Guard Page，故障进程由微内核转化为结构化死亡消息交由 `service-pm` 与 `service-mm` 回收。

## 2. Workspace 核心抽象与双核并行模型

在 ScriptOS 中，**Workspace 是计算、存储视图、权限边界与资源配额的第一抽象**，传统的“虚拟机”与“轻量计算沙盒”统一在同一组契约之下：

- **隔离级别与多核亲和是 Workspace 的内生属性**：
  - **强隔离完整 Workspace（`ws 0` / `ws 1`）**：拥有独立 `hgatp` 根页表、独立 `sos-kernel` 实例、完整服务栈与独立块设备 RAM 盘。`ws 1`（`ws-b`）通过 G 阶段地址偏移（`GUEST_OFFSET = +0x0200_0000`）复用同一套内核与服务镜像，固定在主核（Hart 0）上轮转以无竞争访问共享 VirtIO MMIO 与前台串口。
  - **并行计算 Workspace（`ws 2..7`）**：由用户态按需通过 `ws create / status / grow / shrink / quota / restart / destroy` 即时创建与弹性扩缩容；不包含任何设备 MMIO 映射，在多核环境下由副核（Hart 1）原子认领并以 VS 模式真正并行执行（`ws status <id>` 实时展示运行核与执行切片计数）。
- **受控跨 Workspace 指标通道（`hivebase::channel`）**：
  不同 Workspace 之间不存在任何共享可写物理页；跨界通信统一经 HS 层有界邮箱环（`ws send <dst> <msg>`、`ws recv`、`ws chan [id]`）以寄存器值拷贝完成，同时记录收发帧数、字节数、单向投递延迟（ticks）与满环丢包指标。
- **零冗余只读包共享**：所有 Workspace 在 G 阶段共享同一段只读物理包缓存区（`0x8900_0000..0x8A00_0000`，权限 `R|X` 无 `W`），只读软件包代码在整机物理内存中仅驻留一份。

## 3. 物理内存布局（QEMU `virt` 基线）

| 物理地址区间（HPA） | 大小 | 归属与用途 |
|---|---|---|
| `0x8000_0000..0x8020_0000` | 2 MiB | M 态 RustSBI 固件区 |
| `0x8020_0000..0x8400_0000` | 62 MiB | HS 态 `boot` + `hivebase` 代码、G 阶段页表池与每核栈 |
| `0x8400_0000..0x8500_0000` | 16 MiB | 动态计算 Workspace 物理内存池（段一） |
| `0x8500_0000..0x8700_0000` | 32 MiB | **Workspace A**（`0x8500_0000` 内核 + 核心服务初始镜像 + `0x85E0_0000..0x8700_0000` 共 9 个 2MiB `service-mm` 池块，按需切分 512×4KiB Slab） |
| `0x8700_0000..0x8900_0000` | 32 MiB | **Workspace B**（G 阶段将 GPA `0x8500_0000..0x8700_0000` 偏移映射至此） |
| `0x8900_0000..0x8A00_0000` | 16 MiB | **跨 Workspace 共享只读区**。首槽容纳 Shell 初始化脚本和从 `0x8902_0000` 开始的系统命令镜像，后续槽容纳包目录、示例载体和按需启动的服务。 |
| `0x8A00_0000..0x8C00_0000` | 32 MiB | Workspace A 独立块设备 RAM 区 |
| `0x8C00_0000..0x8E00_0000` | 32 MiB | Workspace B 独立块设备 RAM 区 |
| `0x8E00_0000..0x8FE0_0000` | 30 MiB | 动态计算 Workspace 物理内存池（段二） |

## 4. 确定性服务启动与有序关机

系统启动不依赖任何槽位填充进程，PID 分配清晰固定：

1. **内核引导创建**：`0 = idle`，`1 = service-pm`，`2 = service-mm`，`3 = service-ipc-reg`（自举加载 `"reg "` 指令契约表）。
2. **PM 顺序编排（握手驱动、无竞态）**：
   - 创建 `4 = service-store`，启动 `5 = service-blk` 并等待块服务注册完成；
   - 将扇区交换页映射给存储服务，通知其打开本工作区的 Lore 卷并等待 `MAGIC_STORE_READY`；
   - 启动 `6 = service-vfs` 并发布 `"vfs "`。VFS 在 `/` 使用当前分支的文件树，在 `/bin` 挂载随系统交付的只读工具；
   - 创建缺少的 `/data`、`/safe` 并提交初始用户目录。已有完整根的提交序号保持不变；
   - 启动 `7 = service-assembler` 完成初始 Cordis 包装配；
   - 发布 `"pm  "` 指令契约并启动 `8 = /bin/shell`，进入交互式提示符 `[A]sos:/>`。
3. **有序关机级联**：用户在 Shell 执行 `exit` 后，`service-pm` 按逆依赖顺序通知各核心服务走完退出协议并释放内存块/页，最后由内核通过 `SRST` 请求 `hivebase` 安全停靠副核并关闭整机。
