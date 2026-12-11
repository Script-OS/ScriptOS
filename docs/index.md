# ScriptOS 架构与设计文档

本目录维护 ScriptOS 的核心架构设计与渐进式演进路线图。文档与代码遵循同一工程准则：**保持概念极简、边界正交、始终可运行演进**。

## 文档地图

1. **[整体分层与 Workspace 架构](architecture/overview.md)**
   - M / HS / VS / VU 四特权级职责边界
   - Workspace 统一抽象（隔离级别作为属性）与多 Workspace 协同
   - 物理内存与虚拟地址空间布局、系统确定性启动与有序关机序列
2. **[存储架构：共享 CAS 与 LayerFS 式 WorkspaceOverlay](architecture/storage.md)**
   - `data` / `safe` / `temp` 三类空间语义
   - 借鉴 LayerFS 的双层架构：共享只读内容寻址存储（FastCDC + BLAKE3）+ 每 Workspace 轻量可写 `WorkspaceOverlay`
   - 零拷贝快照挂载、Whiteout 墓碑、显式 `commit`、任意深度递归 `fork` 与 `.lww` 冲突收敛规则
3. **[安全模型、能力句柄 IPC 与声明式包装配](architecture/security-and-ipc.md)**
   - 硬件特权隔离（`kernel_caps` + Sv39 设备/目录隔离）+ `CAP` 模板与单次限时受控 `SYSTEM` 配置凭证（无 `sudo`/`su`，策略持久化于 Lore）
   - 内核防 ABA 轻量能力句柄 IPC 与 `service-ipc-reg` 带通道治理的类型化指令契约注册表
   - Cordis 风格的声明式只读包装配（多版本 Realm、官方源优先、硬件反枚举与快照导出）
4. **[双轨执行模型、4KiB W^X 分页与指标网络渠道](architecture/execution-and-networking.md)**
   - RISC-V Native PIE ELF（全部 36/36 `/bin` 命令，含 `shell` 与 `top`）与 WASM（原生 `env` + 可选 WASI Preview 1）透明双轨执行
   - 微内核 4KiB W^X 分页、按需弹性用户栈（K2）、零分配进程遥测（S3）与用户态 `service-mm` 动态 Slab 解耦
   - 仅向应用暴露性能指标的统一网络渠道（`Channel`）、ANSI/VT100 帧缓冲与跨 Workspace 受控通道
5. **[驱动接口契约与通道治理](architecture/driver-interface.md)**
   - 用户态驱动接口契约（`DriverContract`：`blk` / `net` v1.0）与 `KCAP_DEV_MAP` 最小硬件隔离
   - `OpcodeSpec` 零膨胀通道分级（`Stable` / `Experimental` / `Deprecated`）与受控 `SYSTEM` 开关治理
6. **[演进路线图](roadmap.md)**
   - Phase 1（用户空间 36/36 PIE 化与可复现固件）与 Phase 2（Workspace 生命周期、安全治理、离线归档与跨 VM 实时增量同步、运行时与 WASI/UI 打磨）完整闭环基线及 Phase 3 长期实验线

## 工程准则（反过度防御纪律）

ScriptOS 遵循 **Gall 定律**（*“一个能工作的复杂系统必然是从一个能工作的简单系统原位演化而来的”*）：

- **信任硬件边界，拒绝内部零信任仪式**：隔离由 RISC-V `hgatp`（HS 态）与 `satp`（VS 态）页表硬件强制执行；系统内部服务之间不搞启动期全链路自哈希互证、多层加密收据（Witness/Receipt）或静态编译期角色账本。
- **机制与策略分离**：`hivebase` 管跨 Workspace 物理配额与设备归属，`sos-kernel` 只做最小 CPU 驱动（上下文切换、页表原语、IPC 投递），调度策略、包装配策略、文件系统与驱动均留在用户态服务中独立演进。
- **真实运行取代内嵌剧本**：内核与系统服务中绝不塞入测试分支、模式字节或槽位填充傀儡进程；所有验证通过宿主端单元测试与外部 QEMU 交互脚本完成。
