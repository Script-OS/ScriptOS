# POC 实施计划（ScriptOS）

> 依据 `ARCHITECTURE.md`（2026-08 问答定稿）制定。本文件是 POC 任务拆分的**单一权威来源**。
> 任务启动前先读 `ARCHITECTURE.md` §1–§3（定位、蓝图、POC 范围）。文中所有路径均相对仓库根目录。

## 0. 目标

POC 第一阶段验证 6 条主线（+1 双轨执行）：

1. 包/装配机制（优先；F1 服务层装配 + F2 hivebase 双 guest 跨 guest 只读共享）
2. 两级隔离（VS 虚拟机 workspace + 轻量沙盒）
3. 极简微内核 + 系统服务栈
4. Capability 权限
5. 快照回滚 / 分支（lore 修订链）
6. 网络渠道抽象
7. 双轨执行：原生二进制 + wasm 载体（D19）

POC 第二阶段（可选）：lore server 跨机部署 + shadow 挂载模式。
明确后置：异构算子队列、统一虚拟内存、自研组网、UB 网络、行为审计全量、GUI。

## 1. 目录与文件所有权

```
crates/                       # Cargo workspace（任务启动时初始化）
├── boot/                     # Task A：启动链
├── hivebase/                 # Task B：HiveBase-H（HS 底座）
├── sos-kernel/               # Task C：极简微内核（共享契约 owner）
├── sos-services/             # Task D：系统服务栈
├── lore-store/               # Task E：lore 集成
├── mem/                      # Task MEM：size-class 堆（caller arena；非 mimalloc 移植）
├── fs/                       # Task FS-ARCH：Asterinas 形 vfs/ + fs_impls/（骨架已立）
├── virtio-blk/               # Task FS-BLK：块设备驱动（不进 fs/）
├── packaging/                # Task F1：包/装配（服务层；F2 改造 hivebase/boot）
├── security/                 # Task G：Capability
├── net/                      # Task H：网络渠道抽象
├── runtime-wasm/             # Task I：wasm 执行器
├── apps/                     # Task M 系列：应用 crate（/bin 命令二进制 + apps::cmd 模板库，D52）
└── shared/                   # 跨 crate 契约（Task C 定义并维护）
```

共享契约（syscall ABI、错误语义）owner = **Task C**；其他任务需要改契约时停止并反馈，不得自行扩展。

## 2. 依赖与并行规划

```
A → B → C → D ──→ F1（包/装配，服务层）→ F1b（死亡报告通道）
       ↘ E1（lore 库层，可最早启动）→ E2（服务接入，依赖 D）→ F1
       ↘ H（B 完成后即可，与 C/D 并行）
       ↘ F2（hivebase 双 guest + 跨 guest 只读共享，依赖 B + F1）
       ↘ J（交互闭环：输入 + 包启动 + shell，依赖 F1 + F1b + F2 + I 合入）
D 后并行：{F1, G, I}；F1 后 {F1b, F2}（F1b 可与 F2 并行）；J 依赖 F1/F1b/F2/I 合入后启动
```

| 批次 | 任务 | 并行性 |
|---|---|---|
| 严格顺序 | A → B → C → D | 启动链，必须串行 |
| 可提前 | E1（lore 库层验证，host 上即可） | 与 A/B/C 并行 |
| 并行 | H（依赖 B）、E2（依赖 D）、G（依赖 D+B）、F1（依赖 E2）、I（依赖 D） | 文件树互斥，可并行 |
| 后续 | F1b（死亡报告通道，依赖 F1 + Task C 确认编号 9）、F2（依赖 B + F1，hivebase/boot crate 授权面） | F1 完成后启动，独立 review；F1b 与 F2 可并行 |
| 后续 | J（交互闭环，依赖 F1 + F1b + F2 + I 合入；J1 的 W1 固件验证与 W5 ps 可在合入前并行准备） | 合入后启动；hivebase/sos-kernel/sos-services 文件所有权按任务归口 |
| 后续 | SM（多 hart 调度演进，依赖 W2/W2-FIX 合入；S0/S1 可与 M5/Shell-app/N3 并行启动；S2 需固件升级 preflight 先行） | 文件所有权：hivebase/boot/run.sh（+ 新 verify-mp.sh）；sos-kernel 预计零改动（guest 单 vCPU，D58） |
| **2026-08-17 架构师三线并行规划（POC 后阶段权威，用户批准启动）** | **A 特权线**：SM 系列 S0/S1 → S2 preflight → S2-1..6 central（-smp 2 验证/-smp 4 验收）→ S4 前台优先——hivebase/boot 排他、sos-kernel 零改动红线（D58）。**B 应用线**：Shell-app（D54，先行）→ M5（wc pilot）→ M6 选批 → M7/M8——apps/service_pm/service_shell/run.sh。**C OS 依赖线**：ROADMAP 清单 ① offset+len 读 → ③ 流式写 → ② STAT 元数据 → ⑦ 墙钟（FS/时钟系列，sos-services 面）；④ 管道/重定向（PIPE-1 已落地）⑤ 退出码（RESULT-1 已落地）⑥ env（ENV-1 已落地，D52④ 默认仍 `/bin`）⑧ 终端（TERM-1 已落地）。`&&`/`||`/内核 pipe/PS1 仍后置。**并行约束**：run.sh 三线共享——S1 判定块纯追加先行合入，随后 Shell-app 判定迁移（轻量错峰）；QEMU 验证资源（端口 18001 + 宿主负载敏感 flake）串行使用；主要矛盾 = 单 hart 顺序执行假设（内核 42 处 + hivebase 53 处论证）——S1 的 R1 三分法审计 + pick_next hart 中立契约（R2）是多 hart 的正确前置（先换骨架后上并发）。门禁恒为：VERIFY -smp 1 逐字回归 + 'D'/'N' 判定集 + 零 flake |
| **2026-08-19 原生 FS 架构（用户协同；机制权威 = `docs/FS-ARCH.md`）** | **FS-ARCH-0** → **FS-VFS** → 并行 **FS-RAM** / **FS-LORE** / **FS-BLK** → **FS-FAT**（RO 收口）→ **FS-FAT-W**（**2026-08-19 用户批准施工**）。块设备仍是 `virtio-blk`。 |
| **2026-08-19 用户续批（FS-FAT 收口后）** | 顺序：**FS-FAT-W**（收口基本 FS）→ **BIN-LORE**（`/bin` 从 cache 槽预算改挂 lorefs，投递改走已完成的 FAT/`/disk`）→ **M8 续**（`/bin/printenv` + `[`；`kill`/`date` 随 clock）→ **SHELL-V**（启动默认 = `/bin/shell`，VERIFY 单 shell 化）→ **FS Deferred**（>15872 流式 / STAT `ino` / 动态 mount / B `/disk`）→ 其余 Deferred → **clock**。`sos-kernel` 本波仍零改（kill 原语随 clock/⑨）。 |

## 3. 任务规格

### Task A：启动链
- **状态**：完成（2026-08-13）
- **目标**：BootROM → stage0 → HiveBase-M，对接 rustsbi，M 态 trap，切换到 VH/HS 模式
- **实现映射（D27）**：QEMU 内建 BootROM → rustsbi-qemu 固件（承载 stage0+HiveBase-M：M 态 trap 与 SBI）→ `boot/` crate（HiveBase-H，链接 0x80200000，进 HS 后实测验证特权级并打印）；固件 = rustsbi-qemu 0.2.0-alpha.3 CI 构建（Unreleased release 资产，gz sha256=0f571eb3…5af24 锁定）；v0.2.0-alpha.2 预编译产物在 QEMU 11 无输出已否决；升级路径 = 固定 commit 源码构建（**D57 已触发，2026-08-17**：固件升级为 RustSBI Prototyper @ b317b309 补丁恰一项源码构建——升级决策与验证状态见 S2 preflight 行与 build-fw.sh 头注释）
- **验证**：QEMU 启动到 HiveBase-M 打印 + 成功进入 HS 模式（真实启动链，非模拟）
- **约束**：只用 rustsbi，不自写 SBI
- **禁止**：越过 M 层直接实现 HS 功能

### Task B：HiveBase-H
- **状态**：完成（2026-08-13；B1/B2 均 review 通过 = 里程碑 M1 达成）
- **目标**：VS guest 创建/切换、VS 页表管理、workspace 生命周期原语、内存配额、SYSTEM 边界
- **实现映射（D28）**：guest 恒等映射（GPA=HPA、hgatp Sv39x4）+ 静态分区配额 + HS 顺序运行循环；trap 委派 HS 自主配置面 = stvec/hedeleg，medeleg 归 M 态固件（平台实测）；实现位于 `hivebase/` crate（D27：boot 仅保留进入点与交接）
- **B1（完成，review 通过 2026-08-13）**：HS trap 入口/出口、guest 上下文、hgatp Sv39x4 恒等映射根、guest 创建/销毁、顺序运行循环、SBI console 虚拟化（VS ecall → HS → M 转发）、崩溃隔离（guest A 非法指令仅 A 被终止，B 继续）
- **B1 平台事实（QEMU 11.0.3 实测，2026-08-13，架构师探针验证）**：① G 阶段（hgatp）叶 PTE 必须 U=1（QEMU 以 U 视角执行 G 阶段 walk），非叶 PTE 的 A/D/U 必须为 0，否则每次访存均报 guest-page fault；② SRET 进入 VS 需 sstatus.SPP=1 + hstatus.SPV=1（SPP=名义特权级，SPVP 只影响 HLV/HLVX/HSV，不参与 sret）；③ HS 不可读写 medeleg/mideleg（illegal instruction），hedeleg 可读写；④ VS 来源的 illegal-instruction（scause=2）与 ecall-from-VS（scause=10）经固件委派落入 HS stvec——**F1b 修正（2026-08-14）**：hedeleg bit2 委派落地后，guest 的 VS 态非法指令改经其自身 stvec（不再是 HS 路径），「VS->HS trap path CONFIRMED」行随正确演进消失；VS→HS 通道仍由 ecall-from-VS（scause=10）与 guest-page fault（20/21/23）持续验证
- **B2（完成，review 通过 2026-08-13）**：HPA 区域静态分配器（2MiB first-fit、可回收）+ 创建配额拒绝、G 阶段 fault 越界遏制（scause=20/21/23 显式分类、越界 guest 终止）、workspace 生命周期原语（create/destroy/restart，destroy 真实回收可复用、restart 真实重建）、SYSTEM 边界占位（类型级不可构造 + DENIED 诊断）
- **验证**：两个 guest 并存，一个崩溃不影响另一个；配额超限被拒（QEMU 实机验证）
- **约束**：不实现调度细节；接口定型后不可删减（D5/D6）；网络渠道规范归本任务（D26）

### Task C：极简微内核
- **状态**：完成（review 通过 2026-08-13；C1+C2 含时序缺陷根因闭环）
- **目标**：IPC + 调度 + 分页 + 中断；启动第一个用户态进程；定义 `shared/` 契约（syscall ABI、错误语义）
- **实现映射（D29/D30）**：sos-kernel 作为 hivebase 的 VS 级 guest（区域固定 0x85000000..0x87000000，QEMU loader 装配期装入）；用户进程 = VU 模式；内核自建 VS 级 Sv39 页表；时间片 = VS 定时器中断（HS 转发 set_timer + hvip/hideleg 注入，调度在内核）；进程演示 = PIC 嵌入进程映像
- **C1（完成，review 通过 2026-08-13）**：hivebase 定时器虚拟化（ecall 转发表加 TIME set_timer 与 SRST shutdown、S-timer 中断→hvip.VSTIP→hideleg 注入、sstatus.SIE 使能）+ sos-kernel 骨架（VS 入口、自清 bss、Sv39 页表、VU 进程创建、VU trap 入口与 syscall 分发 print/yield、真实定时器时间片轮转、两进程交替输出、SBI shutdown）。**验证摘要（真实 QEMU）**：satp Sv39 启用（0x8000000000085004）、HS 注入行（S-timer→ack(MAX)→hvip.VSTIP injected）、6 个 VS 定时器时间片 P1/P2 交替输出（1111/2222 多轮）、SRST shutdown 退出码 0。**实现补充事实**：VS 级中断交付 VS 时 vscause 写 S 级编号（VSTI 在内核观察为 cause=5，规范 §8.6.1）；vsstatus.SPP 会被 HS 往返的 hypervisor 寄存器 swap 污染为脏值，内核 trap 入口按 sepc 地址区间（用户区<0x80000000/内核区≥0x80000000）区分来源而非 SPP；HS sret 回 VS 会恢复 vsstatus 的 S 字段，内核 resume 需显式清 SPP 回 VU
- **C1 平台事实（补充，2026-08-13 架构师探针实测）**：⑤ rustsbi-qemu 源码 `mideleg=!0`（STIP 已委派 HS，coder 原「未委派」结论不成立）；真根因 = 每因使能位：HS 须开 sie.STIE（仅 sstatus.SIE 不够），且 HS 中断处理必须先 sbi set_timer(MAX) 应答清 STIP 防重入，再注入 hvip.VSTIP；内核（VS）侧须开其虚拟 sie.STIE+SIE 才能收到 VSTIP。csrsi 立即数仅 5 位，置 bit≥5 必须 li+csrs 寄存器形式
- **C2（完成，review 通过 2026-08-13）**：IPC 子系统（D31：send/recv，recv 阻塞 + 消息队列 + 结构化错误语义；进程状态 Running/Blocked）+ `shared/` 契约定义。功能验证（真实 QEMU）通过：P1→P2 ×4、QueueFull、InvalidPid、Blocked→唤醒、往返校验（K/K）、SRST shutdown。**时序缺陷根因闭环**：压力复验 ~1/8 概率在随机时间片崩溃——VU 进程被 resume 到 HS 镜像区 0x802010a2 且 satp=Bare 垃圾值（0x200000000）→ G 阶段指令取指 fault（scause=20，GPA 0x802010a0）。根因（行级实证）= hivebase `resume_guest`/`_enter_guest` 在 sret 前 `csrs sstatus, 0x122`（SIE=1）制造约 28 条指令的中断窗口：S-timer 中断（STIP）在该窗口交付时（V=0 陷阱 SPV←0、不做 hypervisor 寄存器 swap），HS trap 入口把 resume 尾部寄存器与 HS PC 当作 guest 状态存入 GuestContext；随后 resume_guest 重跑以被污染状态 sret，guest 携 HS 寄存器残值（t0=GuestContext 指针、t1=0x122）进入 HS 代码段，后续在 V=0 泄露态下经真实 sscratch 把 HS 状态写入 sos-kernel ProcessContext（实测指纹：P.sepc=0x802010a2、P.satp=vsstatus 形值 0x200000000、P.state=vsatp 低字节 0x07、P.regs[6]=0x122）→ resume_proc 以垃圾 sepc/satp sret 回 VU。**修复**：HS 尾部只置 SPP|SPIE（0x120），SIE 由 sret 自身恢复（SIE←SPIE=1）——STIP 只能在 guest 运行期间（V=1）交付，HS trap 入口保存的是真实 guest 状态；D30「HS 在 guest 运行期间可收 STIP」不受影响。sos-kernel 侧保留内核态 SIE/SPIE 屏蔽 + from-S VSTI 只应答分支作纵深防御（防 handler t 寄存器被 from-S 打断）。**压力验证**：修复前 3/25 失败；修复后 49 次连续全过 + 3×yes 扰动负载 5 次全过（共 54 次，均退出码 0 且 C2 OK）
- **验证**：用户态进程 IPC 消息往返、时间片轮转可见（QEMU 实机验证）
- **约束**：特权组件仅四样（IPC/调度/分页/中断）；契约变更必须回本任务确认
- **禁止**：加入任何非特权组件职责（文件、网络、驱动等一律用户态）

### Task D：系统服务栈
- **状态**：完成（review 通过 2026-08-14）
- **目标**：进程管理、Memory Manager（分配策略）、IPC 管理服务（注册/查找/申请 + 弹性池预扩容）
- **实现映射（D33）**：服务 = VU 进程（well-known pid 1/2/3），独立地址空间（每进程独立 Sv39 根，统一链接 VA 0x40000000）；内核原语 process_create/exit + map_block/unmap_block（2MiB 区块）；IPC 队列弹性扩容（初始 4）；服务二进制 QEMU loader 装配期装入；syscall 只追加 5+
- **设计输入（ARCHITECTURE §2.8）**：E2 指令执行注册表（行为按类型注册，服务调用可封装为指令）、E5 进程与独立地址空间绑定（区块表；替换 Task C 共享页表简化）、E6 IPC 耗尽重复回收直到成功 + 消耗归因初始调用者
- **D1（本步）**：内核扩展（动态进程表 ≤8、每进程独立 Sv39 根、process_create/exit、map_block/unmap_block、IPC 队列弹性扩容、syscall 5-8 追加）+ `sos-services` crate（进程管理服务 service-pm：Rust VU 进程，真实 IPC 收请求→调内核创建 P3→回复）+ 客户端测试进程（独立地址空间运行）+ B1/B2/C1/C2 全证据回归
- **D2（完成，D34）**：Memory Manager 服务（2MiB 区块策略 + 区块表，真实 IPC → 内核 map_block/unmap_block）+ IPC 管理服务（名字注册表 register/lookup + NotFound 可见性语义）+ 阈值预扩容（count ≥ 容量一半 → pre-expand 日志）+ E6 回收重试与归因验证（池耗尽 → yield 排空重试 ≤N 次 + 归因行）
- **D1 平台事实（2026-08-13，架构师定位 + 已修复）**：QEMU 11.0.3 sifive_test 写处理只登记优雅关机请求（qemu_system_shutdown_request_with_code，函数返回），rustsbi-qemu 0.2.0-alpha.3 的 SRST 处理器经 sifive-test-device pass()/fail()（`-> !` + unreachable!()）写 MMIO 后必触发 M 态 panic，与 QEMU 主循环竞态导致退出码 0/255 抖动（coder 首轮「11/11 稳定」仅以退出码 0 为判据，属误判；架构师 5 次复验 2 次 255）。已按 build-fw.sh 升级路径源码重建固件：固定 commit b82151a + 补丁 fw-patches/{rustsbi-qemu-nakedasm-srst,fast-trap-naked,aclint-naked}.patch（SRST 直写 MMIO 后停机 + 依赖 crate 的 asm!-in-naked 改 naked_asm!，E0787）+ 固定工具链 nightly-2025-03-15 + --remap-path-prefix 保证跨机器可复现 + 产物 sha256 重锁；修复后 10+10 次压力全过、零 panic
- **验证**：服务经真实 IPC 被调用；弹性池预扩容触发（QEMU 实机验证）
- **约束**：全部用户态；不实现行为审计（D22，仅留接口）

### Task E：lore 集成
- **已核实事实（2026-08-14，架构师）**：EpicGames/lore 为 Rust 工作区（19 crate，主包版本 0.8.7-nightly，`publish=false` → **必须 git 依赖固定 revision**，edition 2024）；lore-client/server/transport 为 tokio 生态，lore-revision（修订链/blake3/fastcdc/diffy）含 async 依赖——**整体无法在 no_std 的 POC 系统内直接复用**，裁剪评估是 E1 的明确产出（未决问题 #3 收口的输入；D35 由架构师据 E1 证据决策）
- **E1 打回事实（2026-08-14，coder 实测，宿主构建阻塞）**：① Epic 私有 quinn-proto fork：lore 全部公开 revision（8f50de7 初版→41759fd，含 v0.8.6）的 lore-transport 使用 `TransportConfig::max_rtt` 与 `TransportErrorCode::is_crypto`，二者只存在于 lore 仓库 `vendor/quinn-proto`（quinn 公开源 0.11.13/0.11.14/0.11.16/main 均无，diff/grep 实证）；lore 工作区根的 `[patch.crates-io]` 不被消费者 workspace 继承 → 以 git 依赖消费 lore 必须自建根级 patch + vendor 该 fork（违反 E1「不 vendor」不变量、超出授权面）。② MSRV：lore-base `lore_drain_tasks!` 宏使用 `Result::flatten`（std 自 **1.89.0** 稳定；E0658 在 rustup stable 1.88 复现）→ 1.88 不可构建；Homebrew 1.97.1 可过此点但不解决 ①。附带：cargo-platform 0.3.3（vergen build-dep）要求 rustc 1.91，锁 0.3.2 可规避（已验证，锁随回退一起撤销）
- **状态**：完成（review 通过 2026-08-14；E1 评估→D35→E2a 库→E2b 服务全链落地）
- **E2a（本步，D35 修订后重排）**：`crates/lore-store` 自研语义子集库（no_std + alloc）：blake3 内容寻址 + **自研 FastCDC 分块器（gear 滚动哈希 + min/avg/max，规格参照 FastCDC 论文；决策路径 A 已由架构师采纳）** + 对象存储后端 trait（内存后端先行）+ 不可变修订链（父指针）+ 轻量分支（名字 → revision）+ 检出物化；host 测试按 E1 四语义（内容寻址去重 / 修订链 / 分支独立 / 检出）Tier 2；**riscv64gc-unknown-none-elf 交叉 check 通过**（E2b 可行性证据）
- **E2a 打回事实（2026-08-14，coder 实测，rustup stable 1.88）**：fastcdc 在 crates.io 的**全部版本**（0.1.0–4.0.1，含最新稳定 4.0.1）均无 `#![no_std]`（逐版本 grep 实证）→ 任何版本在 riscv64gc-unknown-none-elf（无 std）上以 E0463「can't find crate for std」失败（隐式 `extern crate std` 注入无 std 可寻）。其中：4.0.1/3.x 的 v2020 模块顶层 `use std::fmt`/`use std::io::Read`/`impl std::error::Error`，E0463 + 141 个连带错误；2.0.0/1.x 主体源码在测试与 doc 注释外零 std 引用（逐行核实），但同样因缺 `#![no_std]` 而 E0463 + 18 个连带错误（derive/assert 宏随 std prelude 消失）——**一行 `#![no_std]` 即可修复 2.0.0，但需 vendor/补丁第三方 crate，违反 D35「不 vendor、crates.io 直接引用」与 E2a 依赖不变量**。blake3 1.8.6（`default-features=false`）单依赖 riscv 交叉 check **通过**（零警告）。上游 fastcdc-rs 无 no_std 相关 issue/PR。决策输入已由架构师裁决（2026-08-14）：**采纳 A（自研 FastCDC 分块器）**，D35 已修订——E2a 按修订后规格完成（验证摘要见 E2a 行）
- **E2a 验证摘要（2026-08-14，真实 cargo test + 交叉 check）**：六条测试全绿、零警告——`content_addressing_deduplicates_objects`（同内容二次提交：tree 相等、块全去重、内容对象零新增仅 +1 commit 对象、dedup 计数逐项核对）、`revision_chain_traverses_to_root`（父链到根、seq 3/2/1、地址只覆盖 parents+tree 的不可变性重算）、`branches_commit_independently`（A/B 各自提交父=共享祖先、指针隔离、checkout 互不受扰 + BranchNotFound/BranchExists/BranchTipEmpty 负向）、`checkout_materializes_and_verifies`（逐字节恢复 + 未知 revision → RevisionNotFound + corrupting-backend 块损坏 → HashMismatch）、`chunking_crosses_boundaries_and_dedupes`（512KiB→7 块跨边界；C||C 缝物理实测：前 n−1 块逐字节相同、缝块后切点重新对齐、2n−1 块中 2n−2 全去重、对象数仅 +3）、`chunker_is_deterministic_and_bounded`（两次切块边界一致；2MiB 重复内容全部 ≤256KiB、除末块外 ≥16KiB）。**交叉**：`cargo check -p lore-store --target riscv64gc-unknown-none-elf`（rustup stable 1.88，RUSTC 咒语）通过零警告——no_std 声明真实，E2b 可进系统。依赖 = 仅 blake3 1.8.6（default-features=false，Cargo.lock 已锁）
- **E2b（完成）**：语义子集作为系统服务接入——`service-store`（VU 服务，well-known pid 6，真实 IPC 提供 commit/checkout/branch/history；存储后端 = 向 MM 服务申请 3 块 2MiB 区块映射到自身地址空间的 RAM 后端，`StoreBackend` 真实语义）；`client-store`（VU 客户端，well-known pid 7）：生成内容 → MM 申请块写入 → 共享映射提交（HPA+大小，store 经内核 map_block 映射同块只读）→ 修改后二次提交（去重对象计数）→ 检出 v1 逐字节校验 → 分支独立提交；MM 协议扩展 alloc-va 与 map(hpa, perm, va) 命令
- **E2b 验证摘要（2026-08-14，真实 QEMU，10/10 压力全过）**：全链证据（B1/B2/C1/C2/D1/D2 不回归 + E2b 六判定 + SRST 退出码 0 零 panic）——store boot（pid 6，slot 6）→ MM alloc ×3（VA 0x50000000/0x50200000/0x50400000，HPA 0x858/0x85A/0x85C00000）→ 内核 map_block ×3；client-store（pid 7）MM alloc（0x85E00000）→ 生成 v1（256KiB xorshift64* 类随机内容——ramp 周期模式会使 gear 掩码短循环、去重永不发生，实测修正）→ commit R1（objects 0→8，chunks 6）；分支 exp @R1 → v3（尾段修改）commit R3（objects 8→11，**5/6 块去重**）；切回 main → v2（中段修改）commit R2（objects 11→14，5/6 去重，client 证据行「+3 objects vs +8 full re-store」）；checkout R1 逐字节校验「262144 bytes, byte-exact」；history(main)/history(exp) 各 2 条目 → 分支独立（main@R2、exp@R3、共享父 R1）；E2b OK → store final stats（objects 14, bytes 385484, puts 24, **deduplicated 10**, gets 12）→ bye → IPC-REG 退出 → 内核 SRST shutdown 退出码 0。E6 新容量证据（池 64）：P2 grew 4→8 + pre-expanded 8→16/16→32 完整保留；MM 洪水中 grew 4→8 + pre-expanded 8→16（消耗 12 槽）→ 「queue 16/16, elastic pool exhausted」QueueFull（真实耗尽）→ attempts 1-4 + 32 条归因行。共享读链：MM map(hpa,R,va) → 内核 map_block pid 6（日志逐行）→ store 经映射零拷贝借用提交 → R|W 重映射写回 revision/内容/历史
- **E2b 阻塞事实（已解决，2026-08-14 架构师裁决 + coder 实测）**：原阻塞 = 内核 IPC 池 44 槽被 D2 证据耗尽（P2 32 + P1 4 + MM 4 + IP 4 = 44/44），E2b 两个新进程各需 4 槽。裁决执行：① `IPC_POOL_TOTAL: 44 → 64`（核算：E6 洪水中 MM 队列 grow 4→8 + pre-expand 8→16 消耗 12 槽后真实耗尽「余 8 < 16」→ E2b 后驻留 P1 4 + P2 32 + MM 16 + IP 4 + ST 4 + CS 4 = 64 恰好；裁决原文 52 经洪水动力学实测不可行——洪水必然吞掉余量，64 为满足「真实耗尽证据 + 8 槽留 E2b」的最小值，已在 proc.rs 常量注释写明核算）；② p1.S E6 填充 5→17（第 18 条 QueueFull）；③ **槽位修正**：store/client 由 service-pm 在 D1 done 时预创建（彼时槽 1-5 全占用 → 确定性落入 slot 6/7 = well-known pid 6/7；若 D2 done 后创建，槽 1/5 被 PM/P3 让出会被内核复用导致 pid 身份漂移——实测证据）；store 的 boot alloc 延后到 IPC-REG 的 go（P1 的 D2 alloc 先占块 0，p1.S 硬编码 HPA 校验不回归）+ ready 握手（store boot 完成通知 IPC-REG 后才放行 client，防 client commit 与 store boot alloc 回复竞态——实测修正）
- **E1 裁剪评估（2026-08-14，coder；证据=各 crate Cargo.toml/源码实况）**：lore-revision（82.7K LOC，841 async fn，tonic/quinn/rustls/otel/keyring/tokio 依赖）：no_std **不可行**，async 结构性（state.rs 8.4K/123 async 为存取路径核心），提取四语义≈自研等量，**XL**；lore-storage（23K，383 async，lz4/zstd C 依赖）：chunker/fragment_engine/write_tracker 全 tokio 耦合、compress.rs 纯净但 C 依赖对 bare-metal 不友好，**L**；lore-base（6.3K，tokio/libc/backtrace/parking_lot）：Hash/类型/错误宏可提取（blake3/zerocopy/hex 均 no_std 友好）但需自研存储后端，**S–M**；lore-proto（12.7K，tonic）：prost 消息 alloc-only 可提取、tonic 层 no_std 不可行，**M**；lore-io（4.9K，runtime-free waker 设计）：io-uring/overlapped 后端与本系统无关，不提取、仅设计参考；lore-transport（10.9K）：quinn/rustls + fork 问题，**不可提取**。四语义覆盖度：内容寻址=Hash/nametable 核心小但嵌于异步 store 层；修订链=state/commit 全异步；分块去重=fastcdc **无 no_std 版本**（本行原「fastcdc 本身 no_std 干净」论断为 E1 未验证推断，已被 E2a 交叉构建证伪并修正，见 E2a 打回事实）；轻量分支=103 async fn 与 transport 纠缠。**结论建议**：系统内走「自研语义子集」（blake3 已验证 no_std；分块去重的依赖形态待 D35 修订——见 E2a 打回事实），不 vendor/不提取 lore 代码；lore 保留 host 侧使用前需先解决 fork patch + MSRV 两事实（D35 决策）
- **E1（完成，评估产出 = D35 决策输入，已被架构师采纳）**：宿主构建两条硬事实与裁剪评估见上方两条（结论 = 系统内自研语义子集 + lore 本体 host 侧 CLI/server）

### Task F1：包/装配机制（服务层，POC 第一优先）
- **状态**：完成（review 通过 2026-08-14）
- **目标**：包格式（d/p 依赖声明 + 内容 revision，lore tree object）；装配图解析与增量 reconciliation；统一键空间（注册表增量扩展：进程 provider / 装配器条目 provider，D42）；退出走 pm 服务协议（D43）；L-Raise 失败语义；E12 系统级优先解析策略
- **验证摘要（真实 QEMU，2026-08-14，12/12 压力全过）**：B1–E2b 全链证据回归（16 条判定全命中，E6 动力学在池 72 下逐行等价——P2 grew 4→8 + pre-expanded 8→16/16→32、MM 洪水 grew 4→8 + pre-expanded 8→16 + 「queue 16/16, elastic pool exhausted」QueueFull + attempts 1-4 + 归因行全部出现）+ F1 场景七步：装配图 G1（lib+app 装配绑定日志）→ G2（app v2）增量行「reconcile: subtree [entry app] re-assembled (1 bindings), rest untouched (lib)」→ G3 撤 lib（「withdraw: entry app stopped」先于「entry lib: reclaimed」，D40① 顺序）→ G4 badpkg（依赖 0x7373696d 未注册 →「FAILED」+「rolled back (1 provider key(s) uninstalled), no auto-retry」两行，一次失败不重试）→ G5 cli（d 键 stor →「resolve: key 0x00000000726f7473 -> system provider (E12)」+ bind-dep 运行时依赖边）→ 收敛检查「converged: 3 entries (1 active, 1 inactive, 1 failed), 1 bindings — registry state matches from-scratch assembly」→ F1 OK → 退出级联（store pid 6 全序列：registry dereg 1 条目 1 依赖者 → dependent 8 withdraw notified → withdrawn ack → MM reclaim 3 blocks → exit granted → assembler/MM/IPC-REG 依次走协议 → pm 注销 "PM  " 条目自清理 → IP 退出 → pm 终局自退）→ 内核 D2 terminal → SRST shutdown 退出码 0 零 panic。全部服务（P3/client/store/assembler/MM/IPC-REG）迁移 pm 退出协议；内核 exit 仅 pm 流程末步与兜底路径。
- **实现补充事实（2026-08-14，coder 实测）**：① 内核 IPC 池 64→72（裁决执行；核算注释在 proc.rs IPC_POOL_TOTAL）；② MM 区块池 6→8 = 死亡镜像复用（CS 镜像 0x86400000 E2b 末死亡、P3 镜像 0x86E00000 D2 前死亡；场景峰值并发 6 块 → 池下标 6/7 不可达，纪律注释在 service_mm BLOCK_POOL 与 mmu.rs 断言）；③ sos-services release 固定 opt-level=2（O3 在 riscv64gc 上对装配器巨型内联函数产生确定性误编译——错误基址寄存器读取、崩溃点随代码布局漂移；O2 全程稳定，注释在 .cargo/config.toml）；④ IPC-REG 注册表 8→16 条 + 条目类型 proc/asm-entry + CMD_REGISTER_ASM/DEREG_ASM/DEREG_PROC/BIND_DEP；MM owner/VA 追踪 + CMD_RECLAIM；⑤ 装配器自驱场景（无独立编排进程——镜像块预算 16 块全占，见 mmu.rs 布局断言）；⑥ p1.S 硬保证不回归：P3 走 exit_request→批准→bye→同片立即 exit（「bye 后立即 exit」池槽归还保证不变）；⑦ 编号空间撞车实测修正：CMD_DEREG_PROC(6) 与 MM CMD_SHUTDOWN(6) 同值致 IPC-REG 误判 ack 死锁——ack/批准判别一律含 sender pid 校验。
- **设计输入（ARCHITECTURE §2.8 + ADR）**：D36（装配器 = 用户态编排服务，well-known pid 8）、D37（干净重激活）、D38（workspace 级 realm，单键单 provider）、D39（装配图 + 包内声明）、D40（①撤出顺序+存活绑定 ②L-Raise ③interception 留 Task G）、D42、D43、D44（进程表 8→12、MM 区块池 6→8 常量授权）；E3 data/safe/temp 三层数据空间（落点分离）、E11 镜像创建三类型（= 配置投影）、E12 系统级优先策略
- **验证（真实 QEMU，单 guest）**：装配一个环境（图 → 绑定 → 进程/库绑定可见）；改图增量重装配（改一个 entry → 仅该子树重装配，evidence 行）；撤包 → 依赖者先停、提供者后回收（存活绑定可见）；启动失败 → 已装效应恢复 + 不自动重试；B1–E2b 全链证据回归
- **约束**：包格式预留 IR 载体（D19）；装配语义与 D6 统一抽象一致；不回改 Task D 已 review 语义（仅增量扩展）；syscall 契约不动（Task C）；slot 0–7 身份不变（D44）
- **F1 架构裁决（2026-08-14，coder 行级核算 + 架构师批准）**：① `IPC_POOL_TOTAL 64 → 72`（pm 常驻 +4、装配器预创建 +4 后洪水起点 60，72 池使空闲 12 与现有动力学逐槽一致，D2 的 E6 证据行不回归；proc.rs 注释含完整核算）；② MM 区块池 6→8 的新块取 client-store/P3 镜像块（0x86400000/0x86E00000）——「死亡镜像复用」语义，峰值并发 5 块保证池下标 6/7 不可达，mmu.rs 静态断言 + 分配顺序纪律注释；③ trap.rs 两条阶段文案在 F1 终局以旧措辞出现属纯文案过期，接受不改
- **本会话独立 review（2026-08-14，架构师；独立 QEMU 复验 1/1 通过，EXIT=0 全判定命中）**：结论 **PASS**。已知限制入档：① pm withdraw 等待无超时兜底（协作式假设；归 F1b Deferred——强杀需内核 kill 原语，另立项）；② 调用方对已死服务的阻塞调用永久 spin（归 F1b Deferred）；③ 跨服务命令编号共享 payload 字节、靠 sender-pid 判别（F1 已注释承认，命名空间化为演进项）。观察项：E2b 终局行为变更（store 保留 3 块不退出，服务装配器）为 F1 必要使能，E2b 证据链保留且已在协议注释更新——可接受。

### Task F1b：死亡报告通道（VU 致命 fault 死亡转换 + watch syscall）
- **状态**：完成（review 通过 2026-08-14）
- **F1b 验证摘要（2026-08-14，真实 QEMU，13 次全过 = 12 压力 + 1 终稿复验，均 EXIT=0 零 panic）**：两条裁决落地——① hedeleg bit2（hivebase/trap.rs `HEDELEG_C1` 加 `(1<<2)` + 注释/日志文案）：VU 非法指令经委派落入 VS 内核死亡转换；B1 判定不回归（guest A 死亡机制实证变化：scause=2 委派 VS → stvec=0 → GPA 0 取指 G 阶段 fault（scause=20）→ HS 遏制终止，「guest A = Dead」判定行不变；VS→HS trap path 改由 ecall-from-VS 与 guest-page fault 路径持续验证，入档修正）。② 「批准时撤销 watch」（watch a1=op：0 注册/1 清除；第三方 watcher 清除 → InvalidArg、无 watcher → 幂等 Success，内核区分文案）：pm 在 exit granted 回复前对批准对象清除（P3 特殊路径 exit_request→批准→bye→同片 exit 同覆盖，p1.S「bye 后立即 exit」硬保证不回归）→ **协议退出零死亡记录**（`death: pid 5/6/7/8, watcher none` 四行实证；MM/IP 走 no-op 清除）。场景证据：5 分支 rogue 全命中（scause=2/13/15 各诊断行 + unknown syscall a7=0x5aa + 绕协议 exit cause=Exit）→ 死亡记录 exactly-once=5（watch 表随槽复位；未 watch rogue 0 投递「watcher none」）→ pm 失效流程（dereg-proc 1→0 条目 + withdraw + MM reclaim，与协议退出同一代码路径）→ 注册条目随死亡清理（post-death lookup 'rog1' NotFound）；负向：watch 已死 pid/越界 pid → InvalidPid、op=7 → InvalidArg。B1–F1 全链 28 判定 + F1b 新判定（watch 注册/清除、P3 清除、MM no-op、协议退出无记录、exactly-once=5）全命中；五 crate（boot/hivebase/sos-kernel/sos-services/shared）干净重建零警告零错误；SRST shutdown 退出码 0。实现落点：hivebase/trap.rs（bit2 一行常量）、shared（SYSCALL_WATCH 语义 + WATCH_OP_*）、sos-kernel proc.rs（watch 四分支）/trap.rs（a1 分发）、service_pm.rs（注册三处 + 批准前清除一处）、run.sh（F1b 判定链）
- **F1b 平台事实与裁决（2026-08-14）**：① **hedeleg bit2 授权**：VU 态非法指令（scause=2）不经 hedeleg 委派不会落入 VS 内核——直达 HS 导致 hivebase 终止整个 kernel guest（实测）；hivebase `HEDELEG_C1` 加 `(1<<2)` 属 D28/D30 的 HS 自主委派配置面（hedeleg 本就是 HS 可读写 CSR），非装配语义/运行模型改造，架构师批准；B1 的 guest-A 探针是 VS 态非法指令（medeleg→HS 路径），与 VU bit2 委派互不干扰（实验已证 B1 判定不回归）。② **用户裁决「批准时撤销 watch」**：pm 批准 exit_request 前调 watch 清除（syscall 9 扩展 a1=op：0=注册/1=清除，仅 watcher==调用者生效）→ 协议退出不产生死亡记录；死亡记录只覆盖绕协议 exit 与 VU 致命 fault 两类

**Implementation Goal**：① 内核：VU 致命 fault（非法指令 scause=2、用户态 load/store page fault 13/15、未知 syscall）不再整机 halt，改为 `exit_process` 同款死亡转换（槽释放/根销毁/队列槽归还池）+ 结构化诊断行（pid + scause + sepc + stval）；② 新 syscall `watch`（a7=9）：watcher = 调用者自身，注册对该 pid 的死亡观察；死亡转换时内核向 watcher 投递结构化死亡记录 Message（sender = 死亡 pid，payload = cause 枚举 Exit/Fault）；③ pm：对全部自己创建的进程调 watch；收到死亡记录后走与协议退出相同的失效流程（dereg-proc → 依赖者 withdraw+ack → MM reclaim）；④ 验证场景：流氓进程非法指令 → death record → pm 失效流程证据；直接 exit syscall 绕协议 → 同一流程。

**Allowed Change Surface**：`crates/sos-kernel/src/{trap.rs, proc.rs, ipc.rs}`（死亡转换 + watch 表字段 + 内核侧消息投递）；`crates/shared/`（syscall 编号 9 + watch 契约注释）；`crates/sos-services/src/bin/service_pm.rs`（watch 注册 + 死亡记录处理）；`crates/boot/run.sh`（新证据判定行）；`docs/PLAN.md`、`crates/README.md`（完成记录）。不得动：hivebase、assembler 装配语义、IPC-REG/MM 协议语义、syscall 0–8。

**Required Invariants**：① VU 致命 fault = 单进程死亡，其余进程/guest 继续（与 B1 guest 级隔离分层一致）；② 死亡记录 exactly-once（每进程仅一次死亡转换，watch 表随进程槽复位清空）；③ 既有 syscall 编号 0–8 语义与错误码不动（D31/D33）；④ 死亡转换与 exit syscall 完全同款（复用 exit_process，禁止第二套逻辑）；⑤ pm 失效流程 = 协议路径同一代码路径（不复制）；⑥ B1–F1 全链证据（16+12 判定）回归，新场景为追加判定；⑦ 内核只报告事实（pid + cause），不承载依赖/服务语义。

**Authorized Complexity**：watch syscall（编号 9，D33 追加路径）+ 每进程 watcher 字段（u32，usize::MAX = 无）+ 死亡记录投递复用内核消息入队机制（E6 归因同模式）+ VU fatal trap 分支分类 + pm 死亡记录分支。无新数据结构超出一个字段与一个枚举。

**Forbidden Simplifications**：① 死亡记录不得硬编码投递 pm（watcher 必须显式注册）；② 不得用轮询/探测替代；③ 不得让 VU fault 保持整机 halt 或"终止但无记录"；④ 不得把 IPC-REG 依赖者/注册语义放进内核；⑤ 不得复制 exit 逻辑为第二套死亡路径；⑥ 不得改 syscall 0–8 编号或 Error 语义；⑦ pm 死亡记录处理不得吞错误（UnknownSender 必须结构化日志）。

**Dependencies And Ownership**：shared/ 契约 owner = Task C（编号 9 需 Task C 确认——本规格即确认请求）；sos-kernel = Task C owned crate（本规格为修改授权）；service_pm = sos-services（Task D/F1 授权面延续）；run.sh = boot crate。顺序：契约确认 → 内核死亡转换 + watch → pm 处理 → 场景编排与证据 → 全链回归。

**Verification Tier**：Tier 3（死亡/失败路径、跨模块、IPC 语义）。真实 QEMU 入口：① 流氓进程非法指令 → 诊断行 + death record + pm 失效流程证据（依赖者 withdraw 先行于 reclaim）；② 绕协议 exit → 同一流程证据；③ 双进程连续死亡 → watch 表正确复位（exactly-once）；④ B1–F1 全链 28 判定回归；⑤ 负向：watch 未注册进程死亡 → 无投递、系统不异常。失败判据 = 任何判定行缺失、进程死亡拖死其余进程、或死亡记录重复。

**Deferred Concerns**（ceiling / trigger / upgrade path）：① 依赖者 ack 超时兜底：pm withdraw 等待无超时（F1 review 已知限制）——ceiling = 协作式场景（全部服务为受控测试程序）；trigger = 恶意/缺陷依赖者或生产级服务出现；upgrade = rdtime deadline + 超时跳过记录（强杀需内核 kill 原语，另立项）。② 挂起调用的失效传播：调用方对已死服务的阻塞 IPC 永久 spin——ceiling = POC 单线程顺序场景；trigger = 异步/并发调用出现；upgrade = 调用超时或死亡记录广播至调用方。③ pm 自身死亡恢复：系统退化，兜底 = HiveBase guest restart（B2 已有），不自动重启。④ 多 watcher 与死亡记录审计归因（Task G）。

**Reject Conditions**：① Task C 拒绝 syscall 编号 9 或要求改动 0–8；② 需要修改 hivebase 或装配器装配语义；③ B1–F1 回归失败且无法归因于新场景编排；④ VU 死亡转换与 B1 guest 级隔离语义冲突无法分层消解；⑤ 需要引入轮询或内核内依赖语义才能完成。

### Task F2：HiveBase 双 guest + 跨 guest 只读共享（独立立项，依赖 F1）
- **状态**：完成（review 通过 2026-08-14）
- **目标**：per-guest 定时器上下文（双 deadline、定向 VSTIP 注入）；guest 轮转运行循环（trap/定时器驱动）；第二 guest 区域（0x87000000..0x89000000，32MiB）与配额；共享包 cache 区（0x89000000..0x8A000000，只读，两 guest G 阶段恒等映射、配额豁免，QEMU loader 装配期载入）；第二套内核/服务镜像装配；双 guest 同时运行各自装配域
- **验证摘要（真实 QEMU，2026-08-14，12/12 压力全过 + 终稿复验，均 EXIT=0 零 panic）**：B1–F1b 全链 48 条判定逐行回归 + F2 新增 7 条判定全命中（共 55 条）。**F2 证据链**：A 侧共享区校验（HS 经 kernel guest 的 hgatp 用 HLV 读：`GPA 0x89000000 -> HPA 0x89000000 word0=0x43534f53 word1=0x31303030 (R|X) OK`——A 的 guest 代码零改动且其 VS 级页表不覆盖 cache 区，故 A 侧校验由 HS 以 HLV 完成，HLV 成功即证明 A 的 G 阶段可翻译该 GPA）→ B2 创建（`create guest 'B2' (F2 offset fixture, 32 MiB)`：hgatp 偏移映射 GPA 0x85000000..0x87000000 → HPA 0x87000000..0x89000000 + 共享区恒等 R|X，探针 @ HPA 0x87E00000、入口 GPA 0x85E00000）→ 固定次序轮转（`rotate: entering guest ...` 行，每轮 per-guest 恢复 hgatp/hvip/上下文）→ B2 轻量场景（`[guest-B2] boot: offset-mapped VS guest`——B2 以 GPA 0x85E00000 在偏移映射下真实 VS 运行；`[guest-B2] shared cache verify: GPA 0x89000000 -> HPA 0x89000000, word0=0x43534f53 word1=0x31303030 (R|X) OK`——B 侧 VS 模式真实读取同一 HPA，公共内容块 HPA 一致证据）→ B2 per-guest 定时器（`[hivebase] S-timer: guest B2 deadline expired -> VSTIP injected into B2 (per-guest saved_hvip), rotating`——B2 的 deadline 在 kernel guest 运行期间到期，HS 定向注入仅 B2）→ B2 VSTI 第二轮（`[guest-B2] VSTI round 2: per-guest timer delivered`，B2 自带 VS 定时器 handler 应答）→ **隔离负向**（`out-of-bounds GPA access contained: terminating guest B2 (state = Dead)`——B2 越界读 GPA 0x8A000000 仅 B2 死，kernel guest 继续其完整 F1 链：C1 done → C2 OK → D1/D2 → E2b → F1 → F1b OK 全序列不回归，死亡记录 exactly-once=5 保持）→ A 的 SRST 经轮转循环延迟（收口语义）→ `[hivebase] F2 OK:` → 退出码 0。A 的 C1 定时器证据行原文案保留（`S-timer -> ack(MAX) -> hvip.VSTIP injected (hideleg bit6), guest resumed`——时序保证：B2 于 A 首片到期前已死，剩余 deadline 均 MAX，重编程即 ack(MAX)，文案与实际行为一致）。
- **F2 平台事实（2026-08-14，coder 实测 + QEMU 11.0.3 源码核对）**：① **hvip 与 mip 共享存储**（QEMU 11 csr.c `rmw_hvip64`：「VS* bits（2/6/10）maintained in mip…single source of truth」）：`csrr hvip` 返回 mip 值、`csrw hvip` 按 bits {1,2,5,6,9,10} 写 mip——对 hvip 的写必须读-改-写只动 bit6，全写会伪造/清除 STIP/SSIP/SEIP（实测踩坑：全写 saved_hvip 造成 mip.STIP 被伪造，guest 定时器链路失效）；故 saved_hvip 只存 VSTIP 位（0 或 0x40），进入恢复 `(read & !bit6) | saved`、离开保存 `read & bit6`。② **vstvec/vsie/vsscratch 是 guest 可写共享 CSR**：B2 探针写 vstvec 后 kernel guest 的 trap 落入 B2 的 GPA 空间（实测踩坑）——GuestContext 新增三字段，hs_entry.S 按 guest 保存/恢复（trap 入口保存、进入/恢复路径还原）。③ **HLV.W 编码**：riscv64gc-unknown-none-elf 默认 march 无 H 扩展，LLVM 集成汇编器拒绝 `hlv.w` 助记符；按特权规范直接编码（`0110100_00010_rs1_100_rd_1110011`，经 GNU binutils 反汇编实证，QEMU 执行验证）——为不越出授权面（.cargo/config.toml 不在 Allowed Change Surface），用 `.word 0x680542f3` + 固定寄存器。④ **QEMU generic loader 对 ELF 忽略 addr 参数**（按 program header 地址装载，B 区内核镜像首次装配与 A 区重叠致 QEMU 退出码 1）——run.sh 以 `riscv64-elf-objcopy -O binary` 平铺 sos-kernel 后按 addr 装入 0x87000000（字节 0 = 链接基址内容，与 B2 偏移映射逐字节对齐；服务镜像本为 flat bin 直接装配）。
- **设计决策（偏移映射 + 装配证据，D44）**：B2 的 hgatp 把 GPA 0x85000000..0x87000000 偏移映射到 HPA 0x87000000..0x89000000——**复用同一套 sos-kernel/服务二进制**（QEMU loader 把同一批镜像装到 B 区对应偏移，内核代码零改动）；B2 的实际运行场景为 hivebase 自有轻量探针（`guest_f2b.S`，VS 模式 + 自带 VSTI handler），以 GPA 0x85E00000 在偏移映射下执行——其成功运行即偏移映射的行为证据（若为恒等映射，GPA 0x85E00000 会执行 A 区 MM 池零页 → 立即非法指令死亡）；B 区装配镜像（内核平铺 + 7 服务 flat bin）+ 共享 cache 公共内容（run.sh 生成 "SOSC0001..." 装载 0x89000000）为第二 workspace 的装配证据。轮转触发 = set_timer 转发 / STIP / 终止 / SRST 四类返回码；console putchar 恢复同一 guest（保证双方证据行输出连续）。SRST 由轮转循环延迟到两 guest 证据收口后真正转发 M。
- **验证（真实 QEMU）**：guest A 装包 v1、guest B2 偏移映射启动同时运行；公共内容块 HPA 一致（跨 guest 只读共享证据）；两 guest 证据行收口后 SRST 退出码 0；B1–F1 全链回归
- **约束**：不推翻 D28/D30 已决语义（增量）；配额豁免仅限包 cache 区；hivebase 运行模型改造独立 review（run.sh 头注释的前向引用已在 D44 会话修正）

### Task G：Capability 权限
- **状态**：完成（review 通过 2026-08-14）
- **实现映射（D45）**：CAP 能力并入 PM（cap 命令组 query/grant-timeboxed/revoke/system_request；进程启动快照 = 用户 CAP 子集拷贝，D10 拷贝语义）；interception 检查 = store checkout 访问点向 PM query（D40③——策略在 PM，store 只 query 不内嵌策略表）；时限 = rdtime deadline（shared 追加 SYSCALL_TIME=10：a0=低 32 位/a1=高 32 位，内核 trap 一行转发；VU 不可直接 rdtime——scounteren.TM 未使能）；SYSTEM 边界保持 B2 类型级不可构造 + 服务层拒绝诊断；Error 只追加 CapDenied=6/CapExpired=7（0–5 不变）
- **验证摘要（真实 QEMU，2026-08-14，压力 10/10 全过 + 1 次开发复验）**：B1–F2 全链 55 判定回归全命中 + G 新 12 判定（cap snapshot: pid 5 <- user caps {STORE_READ, IPC_USE} 快照日志 → 用户级 revoke → pid 5 checkout 仍 Success（D10 快照拷贝实证：创建后改用户 CAP 不影响已建进程）→ bot Y 快照 {IPC_USE}（revoke 后新进程仅得子集）→ 未授权 checkout CapDenied（store D40③ 结构化拒绝，计数恰 2 = 未授权 + revoke 后）→ cap grant STORE_READ（deadline = now + 12 片 rdtime，往返余量论证见 G_GRANT_SLICES）→ checkout Success → busy-wait 超 deadline → CapExpired（计数恰 1；rdtime 逐次检查真实过期、授权被消费）→ 再授权 Success → revoke → CapDenied → SYSTEM 请求 DENIED → G OK）→ store 退出协议全序列继续 → 内核 D2 terminal → SRST 退出码 0 零 panic；F1b 死亡记录 exactly-once=5 判定不回归（bot 退出经 DIE 协议 + ipc_send 存活探针同步，不经 watch——不产生死亡记录）
- **实现补充事实（2026-08-14，coder 实测）**：① 内核 IPC 池 72 已满（P1 4 + P2 32 + MM 16 + IP 4 + PM 4 + store 4 + asm 4 = 68；G 场景 bot 需 +4/个）——两 bot 串行：bot X 完成快照实证后经 DIE 协议退出释放池槽，bot Y 复用 slot 5（快照记录随新进程覆盖 = per-process 快照实证）；② bot Y 占 slot 5 会阻断内核 D2 终局（条件含「P3 已退出」= slot 5 空）——场景末 bot Y 同样 DIE 退出（实测修正）；③ checkout bot = PIC blob（40 条指令，riscv64-elf-as 汇编 + objdump 核对编码）写入 MM 区块，经 process_create 从块 offset 0 执行；数据面 = bot 代码块内 hpa 字段 + 独立 checkout 数据块（PM 侧 0x50000000/0x50200000/0x50400000 三 VA 映射）；④ G 内容对象经 store 批准等待期间 commit（D43「teardown 期间依赖可读」落地：wait_exit_approval 继续服务 checkout/commit）；⑤ MM 区块池 G 时刻峰值 8/8（P1 块0 + store 3 + asm 1 + G 3 = 8；池下标 6/7 在 G 时刻可达——彼时 CS/P3 镜像进程均已死亡，死亡镜像复用纪律前提成立，service_mm BLOCK_POOL 注释已更新）；⑥ 判定行纯 ASCII 约定（日志管道非 ASCII 字节经 QEMU 控制台二次编码，grep 精确匹配失败——实测修正）；⑦ 12 片时限论证：授权后 checkout 往返 8 跳最坏 ~8 片、实测 2.1-2.4 片，12 片留 1.5× 余量防误判 CapExpired
- **目标**：CAP 继承链（启动快照）、时限授权、SYSTEM 仅开机入口
- **设计输入（D40③）**：CAP 载体 = 进程包装启动快照（committed view 固化，中途不漂移）；时限授权与 safe 写门控 = interception 元数据（策略在 context、运行时可调）；检查点在 SoS 服务层（D11 不变）
- **验证**：时限过期后权限被拒；进程启动仅得用户 CAP 子集；SYSTEM 边界拒绝运行路径
- **约束**：检查在 SoS 服务层，边界配额在 HiveBase（D11）

### Task H：网络渠道抽象
- **状态**：完成（review 待架构师；M4 最后一项——D16/D26/R7 落地）
- **R7 架构裁决（2026-08-15，coder 打回 + 架构师独立复核批准）**：原规格 BLK 插入点方案池数学不成立（打回证据：boot.log 行 4237 实证 blk 死后驻留 64 非规格声称的 60——ASM 存活持 4 槽被漏算；net@slot 12 的硬下限 = 60 基准 + 7 槽占位 28 + net 4 = 92 > 88；E6 洪水又把池封顶 ≤91（P3 持有式适配下 pre-expand 16→32 失败需 POOL < 92，p1.S 硬断言）→ 无池大小可行）。批准 R1/R7：**插入点 = MM 退出协议之后**（级联 blk → asm → MM（阶段 1 扩为六分配 + H 场景）→ IP（i_scenario 原样，probe_exit(MM) 即刻 InvalidPid 零改动））；**阶段 1 六分配**（I 双分配 + H 四分配：filler blob/net 可写/net DMA/app；区块池彼时 free 7，六分配后 free 1，err=0 逐条实证）；**8 filler 占 slot 2/5/6/7/8/9/10/11 + slot-2 幸存者机制**（app 确定性落 slot 5 的占位，H 场景末 DIE）→ net 落 slot 12（MAX_PROCS 13）→ **峰值池 80 ≤ 88**；帧数据面不经过 MM（net 创建后 pm 经内核 map_block 预映射 app 块进 net 根 NET_SCRATCH_VA=0x40C00000，CMD_SEND/RECV 直接经预映射 VA 搬运）；H 退出协议 = 专属内联（dereg 经 IP ✓；MM reclaim 显式跳过——MM 已死 + slot-2 filler 存活会拦截 CMD_RECLAIM 致 pm 永久等待，实测踩坑）；区块不归还（MM 已死，账本 moot，与 I 的 exec W 块同款纪律）。
- **目标**：统一渠道接口（应用只见性能指标）；两种渠道（virtio-net + 模拟低速渠道）走同一接口
- **验证**：同一 app 无修改切换渠道，仅指标不同
- **约束**：接口层规范归 HiveBase（D26）
- **验证摘要（真实 QEMU，2026-08-15）**：B1–J4 全链判定回归 + H 新判定全命中、SRST 退出码 0 零 panic、死亡记录计数恰 6 不回归、I 判定逐字不回归（压力见实现补充事实末行）。**证据链**：net 运行期装载（`process_create: pid 12 (NET) <- package cache region`，映像 0x89C00000 R|X）→ virtio 平台事实实证（`virtio mmio 0x10008000 magic 0x74726976, version 1 (legacy, QEMU 11 measured), device id 1 (net), features 0x39bf8064, MAC 525400123456`——**QEMU 11.0.3 virt 机 virtio-mmio 全部 8 槽实测 Version=1（legacy 传输）、net 设备落槽 7（0x10008000）**；`virtio legacy flow: GuestPageSize 4096 + QueueAlign + QueuePFN queues rx0/tx1 num 128, DRIVER_OK`——**QEMU virtio-net 队列序实测 RX=0/TX=1**（virtio_net_add_queue 先 add RX，首轮按 TX0/RX1 致 "virtio-net header not in first element" + used 环永不推进））→ IPC-REG 注册「net 」→ app1（slot 5）virtio 轮：8 帧 × 1024B（14B 以太头 + EtherType 0x88B5 + 确定性 pattern）经真实设备 → QEMU socket 后端（**实测流格式 = [4B 大端长度前缀][包体]**，net_socket_receive htonl 成帧；RX 方向 net_fill_rstate 同构要求长度前缀——回显纯帧字节会首 4B 误读为巨型长度零帧交付，实测踩坑）→ 宿主 echo helper（net_echo.py 按长度成帧解析 + 原包回显 + 帧间 60ms）→ 逐字节往返 byte-exact（`net-test: round complete - 8 frames x 1024B byte-exact, rx_bytes 8192, throughput_bps ~38Kbps`）→ CMD_SWITCH(2) 热切换（`switch -> channel 2 (simulated) (hot driver swap, D26)`，app 零修改、GO 语义两轮相同）→ app2（slot 5 复用）simulated 轮（内部回环 + rdtime 截止 1s/帧 + token bucket 384B/s，~19.7s，byte-exact，throughput ~3.3Kbps）→ **pm 指标断言**（`H metric assert: virtio throughput_bps 38211 > simulated 3320 (D16/D26)`——余量 ~11×；违反 PANIC，禁止放宽）→ app 退出协议 ×2 + net 退出协议（`exit protocol pid 12: exit granted`、`death: pid 12 (NET), watcher none`）→ slot-2 filler DIE → 池回 44 → i_scenario 原样（I 判定逐字不回归）→ H OK（`H OK: unified channel interface, same app, two channels, metrics differ (D16/D26)`）→ 终局 SRST 退出码 0。host 单测 `cargo test -p net` 17/17 绿（渠道语义/延迟/限速/指标/描述符环布局；simulated 注入假时钟）+
- **实现补充事实（2026-08-15，coder 实测）**：① 打回与 R7 裁决见 Task H 行首；② QEMU 11 平台事实（virtio-mmio 8 槽 Version=1 legacy、net 落槽 7、队列序 RX0/TX1、socket 后端 [4B 长度前缀] 成帧、TX 流 = [4B len][10B guest hdr 已裁为 host 侧 4B len 前缀 + 1024B 帧]、RX 要求同构长度前缀）逐项按实测处理并记录（Reject ⑤ 纪律）；③ virtio legacy 寄存器流：GuestPageSize=4096 → QueueSel → QueueNumMax 读 → QueueNum=128 → **QueueAlign=4（必须非零**——QEMU virtio_queue_update_rings 以 align 非零为环就绪条件，未写则 avail/used 恒 NULL、TX pop 读垃圾描述符）+ QueuePFN=环基址>>12（desc 基址 4KiB 对齐；desc/avail/used 三环连续排布）；状态流 = ACK → ACK|DRIVER → DRIVER_OK（legacy 无 FEATURES_OK——Forbidden ④ 针对 Version=2 设备，实测 Version=1 按事实）；TX 描述符 = [10B virtio_net_hdr 全零][L2 帧]（QEMU "header not in first element" 强制）、RX 缓冲 = [10B hdr][帧]（驱动剥 10）；④ net 服务状态区清零（可写块 = 复用 MM 池块，残留非零使 switch 跳过 simulated 构造——指标读垃圾实测踩坑）；⑤ 宿主 echo helper：连接阶段超时仅用于 connect（数据阶段 5s 空闲超时关闭连接 → 重连循环 → QEMU 每 accept 新连接即关闭旧连接 → 反复拍断丢帧，实测踩坑）；⑥ 环境性 flake 记录：~21 次运行中 2 次在 F2 首轮转（kernel 首进）处出现既存类时序 panic（scause=0xc sepc=0x85e00090，与 C2 已修复缺陷同位置类——netdev/socket 后端改变 QEMU 主循环时序后暴露概率变化；压力轮次披露，宿主平静重试即过）；⑦ net crate = no_std 零依赖（`#![no_std]` + 注入时钟 fn 指针；riscv64gc-unknown-none-elf 交叉 check 绿）；⑧ 五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）+ host `cargo test -p net` 17/17 绿

### Task I：wasm 双轨执行器
- **状态**：完成（review 通过 2026-08-14）
- **I 架构裁决（2026-08-14，coder 行级核算 + 架构师批准）**：① 授权 proc.rs 四处最小改动（HPA 校验放行 cache 区、PROC_NAMES[9]="EXEC"、cache 区镜像 perm **R|X(0x5) 而非 RWX**——误写转 VU store fault 走 F1b 单进程死亡而非 G 阶段杀死整个 guest、cache 区来源日志行）；② cache 区 VS 映射 **U=1 R**（执行器 VU 直读 cache VA 处 wasm 模块 = 运行期装载的真实数据路径）；执行器可写状态块经 MM alloc + map_block(0x40400000, RW) 独立提供
- **实现映射（D46）**：自研 wasm MVP 解释器子集（wasmtime 不进系统，D35 同款原则）——service-exec（well-known pid 9）内嵌 Rust 解释器（模块二进制解析 magic/version/type/import/function/memory/export/code/data 段 + i32/i64 栈机（算术/比较/移位/旋转/clz/ctz/popcnt）+ 内存 load/store + block/loop/br/br_if/call + **import 桥接真实 print syscall = libos 雏形**；结构化错误 → 诊断 + 退出协议，不静默）；执行器映像 QEMU loader 装入共享包 cache 区 0x89200000（+0x200000）、wasm 测试模块（131B 手写字节，run.sh printf 逐字段注释 + 长度自检）装入 0x89400000（+0x400000）；内核 mmu.rs 内核根加 cache 区 **U=1 R** 只读映射（8 叶）+ process_create 放行 cache 区 HPA + cache 区来源映像 **R|X**（安全理由见裁决①）+ `PROC_NAMES[9]="EXEC"` + cache 区来源证据日志行；pm 在退出级联自驱 I 场景（两段触发：MM 的 exit_request 时经 MM alloc 取得可写状态块；IP 的 exit_request 时先探针等 MM 死亡 → 5 个填充进程占 slot 2/5/6/7/8 → process_create(源=cache 区 HPA) 确定性落 slot 9）→ exec 经 U=1 R 共享映射直读 cache VA 装载模块 → 解释执行 → 输出 "WASM42"（6 次 import print → 真实 syscall 往返）→ 74 指令精确断言 → I OK → pm 退出协议（批准时撤销 watch → 无死亡记录，F1b 计数恰 5 不回归）
- **验证摘要（真实 QEMU，2026-08-14，压力 10/10 全过）**：B1–G 全链 67 判定回归全命中 + I 新 9 判定（`process_create: pid 9 (EXEC) <- package cache region` / service-exec boot / module loaded（131B，7 段计数 = 真实解析证据）/ "WASM42" 原始 import 输出 / `I OK: wasm app executed 74 instructions, syscall roundtrip via import print` / pm I exec result verified / `map_block: pid 9, VA 0x40400000`（可写状态块）/ `exit protocol pid 9: exit granted` / `death: pid 9 (EXEC), watcher none`）全命中；SRST 退出码 0 零 panic。host 侧解释器单测 4/4 绿（parse+run N=74 输出 "WASM42" + BadMagic/BadVersion/UnknownOpcode/截断/线性内存不足/空模块 NoEntryPoint 负向；测试 fixture 与 run.sh 生成模块逐字节一致实证）
- **实现补充事实（2026-08-14，coder 实测）**：① **slot 9 落位的池/槽数学**：退出级联中 store/asm/MM 相继退出使 slot 5-8 全部空闲且 IPC 池余量逐触发点变化——最终设计 = 两段触发 + 5 个填充进程（复用 G 的 BOT_BLOB，共享同块 recv 缓冲写入同值 DIE_MAGIC 良性）占 slot 2/5/6/7/8；exec 退出协议的 reclaim 步必须在填充进程退出后执行（slot 2 填充者会拦截发往 pid 2 的消息——实测死锁修正）；② **执行器进程形态**：cache 区映像 G 阶段只读 → 自有 exec_entry.S（sp=0x40404000 指向可写块、**首片 yield** 为 create/map 间 ~200ns 真实时间竞态窗口的纵深防护——yield 纯寄存器无内存访问，未映射也安全）、零可变 static（.bss/.data 为空，disasm 实证全部 store 为 sp/s6 相对）、值栈/线性内存位于 pm 经 map_block 映射进 exec 根的 MM 区块；③ **O2 布局敏感误调度**（与 F1 已入档 O3 误编译同病类，riscv64 后端）：pm 对 exec RESULT 载荷的普通索引读被优化成 pre-ecall 陈旧寄存器值（prints 实测读成 0 而内存实际为 6，逐字节转储实证；无关调试打印或 volatile 读均修复、普通读回归）——`payload_u32/payload_u64` volatile 读 helper 修复并注释，exec 的 GO/批准判别同款 volatile；④ 运行期装载证据 = 内核 process_create 的 cache 区分支日志（image 0x89200000、perm R|X）+ exec boot 行 + 模块装载行（7 段计数）；⑤ 压力期间观察到既存环境性 flake（与本次变更无关）：宿主高负载（load 9-12，Grow 客户端并行构建）下真实时间片边界落入服务打印中段 → P1/P2 噪声打断已 review 证据行——宿主机平静后 10/10 全过（机制：CLINT 为真实时间、证据行为逐字符 putstr；评审历史约 60+ 次运行未触发）
- **目标**：wasm 双轨执行器（自研 MVP 解释器子集，D46；wasmtime 不进系统）
- **设计输入（ARCHITECTURE §2.8）**：E10 IR 检查点执行模型（block 边界 checkpoint、caller 保存现场、block 参数、temp 隔离）——wasm 载体之外的深层设计参考，POC 不实现
- **验证**：wasm app 经执行器完成一次系统调用往返（import print → 真实 syscall）
- **约束**：独立任务可后置；原生路径不得因它阻塞（D19）

### Task J：控制台输入 + 包启动 + shell（交互闭环）
- **状态**：完成（review 通过 2026-08-15；J4 验证完成——见验证摘要）
- **J4 架构裁决（2026-08-15，coder 行级核算 + 架构师批准，选项 A）**：① 授权 `IPC_POOL_TOTAL 84→88`（blk +4 槽；洪水时刻实际驻留 68，池 88 下 free=20 → MM grow 4→8→pre-expand 8→16 → 余 8<16 ⇒ 与 84 池的 E6 证据逐字一致，池 <96 均不回归）+ `PROC_NAMES[11]="BLK"`；② 授权 i_scenario 填充源改造（J 相位释放 G 的 botX 块 0x86000000，I 时刻从 pm 二进制 BOT_BLOB 常量重写至新块）——**约束：I 的判定行逐字不回归**；③ blk 可写块用释放的 botX 块，分配时序纪律注释同步
- **目标**：J1 输入链——W1 固件验证（rustsbi-qemu@b82151a console_getchar；缺失走 fw-patches 补丁 + sha256 重锁）→ W2 HS getchar 转发（hivebase ecall 转发表，F2 已合入）→ W3 syscall getchar（**编号 11**，非阻塞 + NoData 结构化错误，内核不缓存）；J2 包启动——W5 pm ps 命令（零内核改动）+ W6 装配器 launch（包内容 = 真实可执行平铺二进制 → store checkout 物化到空闲 MM 块 → process_create，复用 D46 路径）；J3 shell 服务（well-known pid 10，slot 9 已被 service-exec 占用）
- **设计输入（ADR）**：D47（输入路径与语义，双 guest 下输入归属 guest A 独占）、D48（launch 与 ps）、D49（shell 形态）；F1b（死亡转换承接 app 崩溃）、G（cat 须处理 CapDenied 结构化错误）
- **验证（真实 QEMU）**：终端敲入 `echo hi` → 回显 + 输出；`run <entry>` → app 启动打印 → 退出回收证据（pm 协议序列）；`ps` 列表；`cat <rev>`；bad command 结构化错误行；崩溃 app → F1b death record → 系统继续；`exit` → 全链 SRST 退出码 0；B1–I 全链判定回归
- **约束**：不改 syscall 0–10；hivebase 仅加 getchar 转发路径（F2 语义不动）；shell 前台独占控制台（job control 非目标）；不引入 FS/argv/env/sleep syscall
- **验证摘要（真实 QEMU，2026-08-15，压力 11/11 全过（12 次尝试中 1 次宿主高负载环境性 flake，重试即过））**：B1–I 76 判定回归全命中 + J 新判定全命中——输入注入六命令按序证据：`echo hi`（回显 + "hi" 输出）/`badcmd`（unknown command 结构化错误行）/`run hello`（assembler launch：J prep commit → store checkout 物化 32768B → process_create pid 5 → "HELLO from package launch (D48)" → pm 协议退出 + 区块释放 "J app pid 5 (hello) exit protocol (pm protocol exit)"）→ `ps`（pm 清单 12 行 + "ps: app pid 5 (hello) exited (J launch record)"）→ `cat deadbeef`（store 访问点 "checkout CapDenied: pid 10" + shell "cat deadbeef -> CapDenied"——G 的 D40③ 语义不绕过）→ `run crash`（64 零字节 unimp → fatal scause=2 → F1b death record → pm 失效流程 "J app pid 5 (crash) death invalidation" + 区块释放）→ `exit`（"exit protocol pid 10: exit granted" → "J OK: console input ..." → 挂起的 store 退出协议恢复 "exit protocol pid 6: ... exit granted" → F1 级联自然收口）；SRST 退出码 0 零 panic；死亡记录计数恰 6（5 F1b rogues + 1 J crash app）、fatal scause=2 计数恰 3（F1b 2 + J crash 1）
- **实现补充事实（2026-08-15，coder 实测）**：① **shell 行长 O2 误编译（layout 敏感）**：原 tokenize 直接对行缓冲切片扫描（from_raw_parts + 索引循环）——O2 下实测行长读成 0x1FC000（2MiB−16KiB；内核陷阱内转储实证行长字段与缓冲内容均正确，但 execute_line 读到巨大值），put_arg 以巨大长度走查整个 2MiB 区块打印 NUL 直到 0x40600000 页错误死亡（fatal scause=13 stval=0x40600000）；O1 构建与加调试行均不触发。加固 = 行长钳制 LINE_CAP（真实不变量）+ read_volatile 拷贝到栈上局部数组后扫描 + 行缓冲写 write_volatile（与 Task I 的 payload_u32 同源纪律）；② **assembler handle_launch 的 sender 别名 bug**：msg 引用指向唯一 RECV 静态缓冲，checkout 的 recv_reply() 复用同一缓冲——晚读 msg.sender 读到 store 回复的 sender（pid 6），launch 回复发给 store（store "command 74 ignored"）而 pm 永远等待（死锁）。修复 = 函数顶先快照 sender 与参数；③ **pm 的 j_wait_msg**：launch 等待期间 store 的 D40③ cap query 必须即时服务（只 stash 会死锁）——G 的 g_wait_msg 同款纪律，j_mm_alloc/j_mm_free/handle_run 共用；④ **日志 em-dash 双编码（既存事实）**：rustsbi-qemu 的 console_putchar 用 `print!("{}", byte as char)`——≥0x80 字节按 Unicode 重编码为 UTF-8（0xE2→0xC3 0xA2），全日志 141 处 em-dash 均为 "â€"" 形态；B1–I 判定均截断于 dash 之前（既有约定），J 判定同款截断；**D57（2026-08-17）事实漂移（正向）**：新固件（RustSBI Prototyper）console_putchar 按原始字节输出——日志 em-dash 干净 UTF-8（实测 13–17 处随运行形态）、0 处 garble；既有判定「截断于 dash 前」仍兼容（零迁移）；⑤ 输入注入节奏（run.sh，压力稳定）：T0=40s 起 `echo hi`→2s→`badcmd`→2s→`run hello`→5s→`ps`→2s→`cat deadbeef`→2s→`run crash`→5s→`exit`，每条 < 16B（UART FIFO 不溢出）；⑥ 五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）；固件 sha256=94978ea4… 与 build-fw.sh 重锁一致（含 getchar 非阻塞补丁，已就绪未重建）
- **J4 验证摘要（真实 QEMU，2026-08-15，干净全链 1 次 + 压力 10/10 连续全过（0 flake，无需重试））**：B1–J 既有 76 判定回归全命中 + J4 16 判定全命中——blk 运行期装载（process_create: pid 11 (BLK) <- package cache region 0x89000000，映像 0x89A00000 R|X + 可写状态块 = 释放的 G botX 块 0x85E00000）、IPC-REG 注册「blk 」、shell snapshot s1（branch create + tip）/caps {IPC_USE}/rollback main（branch switch）经真实 store/pm 协议、blktest 数据面（write/read 共享块往返 byte-exact（块 42，512B）——shell 写块内 offset 0x10000（VA 0x40410000）经 blk mm_map 搬运 RAM disk 往返，IPC 消息流不冒充）+ 越界块号 65536 = OutOfRange 结构化 + size 几何（65536 × 512B）、blk pm 退出协议（watch clear(11) → exit granted → death: pid 11 (BLK), watcher none → J4 OK）；死亡记录计数恰 6、fatal scause=2/13/15 计数恰 3/2/2 不回归；E6 池 88 行为等价（E6/D2 判定逐字命中）；I 判定逐字不回归（process_create: pid 9 (EXEC) / WASM42 + I OK: wasm app executed 74 instructions / exit protocol pid 9 / death: pid 9 (EXEC), watcher none）；关断级联完整收口（asm → MM watch clear(2) no-op → IP → pm 自退 → SBI SRST）；SRST 退出码 0 零 panic；五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）
- **J4 实现补充事实（2026-08-15，coder 实测 + 架构师裁决 R1–R6）**：⑦ **blktest 根因 = BLK_BUF_VA 几何不一致**：旧值 0x40500000 落在 shell 可写块内 offset 1MiB（块 VA 0x40400000 + 0x100000），而 blk 载荷 offset = 0x10000（64KiB），读写位相差 0xF0000——调试实测写/破坏/校验三环一致落 0x40500000（内核 S 模式直读同 HPA 佐证）、blk 读 64KiB 恒零；修复 = BLK_BUF_VA 对齐 0x40410000（offset 0x10000 的真实 VA）+ 相关注释据实修正（无 O2 误编译；既有 volatile/#[inline(never)] 保留为跨 ecall 纪律 + 布局隔离纵深）；⑧ **关断级联三缺陷（J4 首达路径——此前 11/11 全过因 blktest MISMATCH spin 从未执行到）**：a) pm j_wait_msg/g_wait_msg 活锁——pending 恒含非匹配消息时 re-stash 后的 continue 跳过 recv 永不阻塞（blk 退出流程的 j_mm_free 等待实证静默空转），修复 = re-stash 后落穿 recv 与 wait_msg 对齐；b) pending 保序偏离——stash（队尾追加）把先到的 asm 退出请求移到 MM/IP 之后、i_scenario 运行时 slot 8 仍占用致填充落位 PANIC，修复 = push_pending_front 塞回队首（与 wait_msg pending 路径逐字同构）；c) i_scenario 填充块分配窗口——g_mm_alloc 放在 probe_exit(MM) 之后（MM 已死）必 InvalidPid，修复 = 阶段 1（MM 存活且服务 alloc 的唯一窗口）双分配（exec 可写块 + 填充块，两次 alloc 回复 err=0 日志行实证）+ FILLER_HPA 静态、阶段 2 只读；⑨ **池 88 的 E6 行为等价复核**：池 <96 时 E6 洪水 grow 4→8→pre-expand 8→16 → 余 8<16 与 84 池证据逐字一致（E6/D2 判定全命中）

### Task K：启动模式分离（VERIFY / NORMAL）
- **状态**：完成（review 待架构师，2026-08-15）
- **目标**：boot 模式字节驱动两种运行形态——**VERIFY**（默认，全部测试场景与证据行逐字回归）与 **NORMAL**（interactive：无演示进程输出、无场景自驱、内核抑制噪音日志、服务安静启动直达 shell；shell 全命令可用；exit 走同一退出级联 → SRST 退出码 0）。原则（用户 2026-08-15）：**测试归测试，测试不影响系统正常运行**——系统已是雏形，正常运行与测试验证必须分层（此前交互阶段 99.99% 日志为测试噪音）。
- **实现映射**：模式字节 = shared-cache.bin offset 0x20（'V'/'N'，run.sh 生成时写入；F2 校验只读 word0/word1 offset 0/4 不受影响——落位经 coder 核实）。三读点 + 延伸：内核 mmu.rs boot 读一次存静态（satp 启用前 Bare 直读 HPA 0x89000020；值非 'N' 一律 VERIFY，防御性默认）+ 噪音日志 gate（timer tick/switch、IPC send/recv/queued/woken/Blocked/pool reclaimed、grew/pre-expanded、map/unmap_block、process_create 成功行、watch 常规行、C1/C2/D1/D2 场景行——**保留 PANIC/fatal/死亡记录/内核 boot 行/SRST 行与全部错误路径**）；p1.S/p2.S 读模式字节（VA 0x89000020，cache 区 U=1 R 共享映射）NORMAL 下静默 yield（跳过 C2 前导与 1111/2222）；service-pm 读模式字节 + 场景钩子（F1b/G/J/I/H）全 mode gate + **normal_boot**（store→blk→net→assembler→shell：填充进程占位落 well-known slot，先分配后创建防首片 yield 竞态，go 同款 magic——IPC-REG/store 零协议改动）+ **NORMAL 关断级联**（shell exit → blk → net → store → fabricated withdraw → assembler F1 terminal 链 → MM → asm → IP → pm 自退 → 内核 D2 terminal SRST；每步复用 exit_protocol_steps）；service-assembler 读模式字节 NORMAL 下 go 后进服务主循环（j_prep + CMD_LAUNCH + withdraw 处理，不跑装配场景；数据区块 j_prep 后即借即还）；service-ipc-reg 主循环识别 MAGIC_STORE_READY（防 payload[0]=2 与 CMD_LOOKUP 撞车造成 IP↔store 无限 ping-pong，协议语义零改动）；run.sh interactive 判定三条（提示符 "sos> " 出现 + 零洪水行 grep -c = 0 + exit protocol pid 10: exit granted + 退出码 0）
- **验证摘要（真实 QEMU，2026-08-15）**：VERIFY 全链 7 次全过（判定 21 行全命中、死亡计数恰 6、fatal scause=2/13/15 计数 3/1/1、SRST 退出码 0、零漂移；唯一日志差异 = P1/P2 镜像 size 值（2963→3003、316→356——mode gate 代码 40B 的必然结果）与 rdtime 类运行期值（本就逐次运行非确定））；NORMAL 管道验证（interactive 模式注入 echo hi/ps/run hello/snapshot s1/caps/blktest/rollback main/exit）：提示符出现 + **零洪水行**（timer tick/1111/2222/IPC 噪音）→ 命令证据行（echo 回显/ps 清单/HELLO from package launch/snapshot branch create+tip/caps {STORE_READ, IPC_USE}/blktest byte-exact+OutOfRange+size/rollback branch switch）→ exit granted → 关断级联完整收口 → SRST 退出码 0，**连续 5 次全过（第 18–22 轮）**、总 12/18 通过（其余 4 轮环境性 flake + 2 轮驱动/判定缺陷已修复）；五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）
- **实现补充事实（2026-08-15，coder 实测）**：① **NORMAL 启动两缺陷修复**：net map 竞态——j_mm_alloc 阻塞 pm 等 MM 回复期间，轮转（slot 1→2..→12）先给新创建 net 的第二片执行其 rust_main 栈写，区块尚未映射 → fatal scause=15（首轮实测）；修复 = 先分配后创建（创建与 map_block 之间零阻塞，H 场景 phase-1 同纪律）。区块池 9 块需求 > 池 8（store 3 + filler + blk W + net W/DMA + asm data + shell W + app = 9；实测 assembler alloc FAIL）——修复 = filler 块汇编器相位前归还、asm 数据区块 j_prep 后即借即还（revision 已存静态、launch 不经 BLOCK_VA）、shell W 块兼作 shell 相位填充镜像（J4 共享块纪律：填充代码 < offset 0x200、shell 栈顶 offset 0x4000 向下生长）、稳态 7/8 余 1 供 run hello；② **环境性 flake 披露**：NORMAL 压力 18 轮中 4 轮在 F2 首轮转处出现既存类时序 PANIC（scause=0xc from-S、sepc=0x85e00090/0x4000083c/0x400015e0/0x400019a——与 Task H ⑥ 已入档缺陷同类：hivebase resume/轮转路径；NORMAL 早期 console 流量骤减改变暴露概率；同日 VERIFY 7/7 全过佐证非本次变更引入；宿主平静重试即过）；③ 洪水断言排除 MM 区块表位图行（"free=01111111" 含连续 1；F2 轮转可把行切在任意字节处 → 按 free=/1=free/=free 三片段形态排除）；④ ps 在 NORMAL 下打印 pm 静态知识面清单（"pid 5 (P3) exited" 等 = 快照语义，非场景执行）；⑤ 压力期间 1 轮 240s 驱动超时（会话本身完整、级联收尾被截）——驱动预算升至 300s 后不复现
- **约束**：shared/syscall 零改动；VERIFY 判定行逐字；NORMAL 不吞错误（IPC 错误行/PANIC/fatal 保持可见）；死亡记录语义不动（NORMAL 无 rogue 场景 → 计数 0，run.sh NORMAL 判定不查计数）

### Task FS-1：文件系统核心（vfs 服务 + lorefs + tmpfs，D51）
- **状态**：完成（2026-08-16；验证摘要与实现补充事实见下方）
- **目标**：VFS 服务（well-known pid 13，路径解析 + 挂载表 + D40③ cap 拦截 FS_READ/FS_WRITE）；lorefs 后端（`/` 挂 lore 仓库 main 分支 tip——目录=tree、文件=chunk、写=CoW 新 revision；快照/回滚=分支操作）；tmpfs 后端（`/tmp`，vfs 可写块内存 inode 树，有界 ENOSPC）；store 协议追加树级 commit；shell 真实 ls/cd/cat/mkdir/write/rm；snapshot/rollback 升级为根挂载分支语义；MAX_PROCS 13→14
- **验证摘要（真实 QEMU，2026-08-16）**：VERIFY 全链判定回归 + FS 段新判定全命中，压力 **5/5 全过**（B1–J 判定逐字回归 + FS 段 13 判定、死亡计数恰 6、fatal scause=2/13/15 计数 3/1/1 不回归、SRST 退出码 0 零 panic）；NORMAL 交互管道验证**通过 5 轮**（提示符 + 零洪水行 + FS 全命令链 cd/mkdir/write/cat/rm/ls/snapshot/rollback/caps/blktest + 关断级联 vfs 步 exit protocol pid 13 + death: pid 13 (VFS), watcher none + SRST 退出码 0）；host 测试 lore-store 12/12（含 fs.rs 6 条）绿。**证据链**：VERIFY 的 vfs 在 J 相位创建（`FS vfs service created pid 5`——filler DIE 后首个空闲槽，镜像物化自 RAM disk stash 0x8A200000；`service-vfs: boot` + `registered provider 'vfs ' pid 5` = own_pid() 真实落位，架构裁决⑤）→ J 相位 cat deadbeef 经 vfs（`read CapDenied: pid 10`——shell 快照无 FS_READ，判定等价迁移）/snapshot s1/caps {IPC_USE, FS_WRITE}/rollback main 经 vfs 全命中 → FS 场景（shell exit 的 J OK 行后、store 退出协议前——store 彼时 wait_exit_approval 继续服务）：pm 自授 FS_READ|FS_WRITE → lorefs 往返（mkdir/write/ls/read 逐字节/覆盖写 CoW/rm→ENOENT）→ tmpfs 往返 + **ENOSPC 结构化**（arena 8KiB，写 12000B）→ snapshot fs1 → 写 /after-snap.txt → rollback main → 新文件消失 + 旧文件逐字节复原 → **拦截证据**（无 cap rogue 落 slot 7 发 vfs READ → `read CapDenied: pid 7`，sender pid 可见；watch 清除 → DIE 零死亡记录）→ vfs CMD_SHUTDOWN → 退出协议（watch clear(5) → `exit protocol pid 5: exit granted` → death: pid 5 (P3), watcher none——vfs 落 slot 5 的死亡行进程名为静态槽名，零新增死亡记录由计数恰 6 判定覆盖）→ vfs 镜像块/客户端区块归还 → `FS OK: vfs full semantics verified` → 原级联自然继续（store 退出协议 → asm → MM → IP → I/H 场景逐字不回归 → SRST 退出码 0）。NORMAL：normal_boot = store→blk→vfs→assembler→shell（net 不常驻，架构裁决①——稳态区块 6/8 = store 3 + blk 1 + vfs 1 + shell 1，run hello 峰值 7/8；vfs 经 6 filler 占 5/7/8/9/10/12 落 slot 13；shell 获 FS_READ|FS_WRITE 授权证据行；caps 行 {STORE_READ, IPC_USE, FS_READ, FS_WRITE}）→ 命令链经 vfs 真实数据面 → 关断级联 shell → blk → vfs → store → fabricated withdraw → F1 terminal → SRST 退出码 0
- **实现补充事实（2026-08-16，coder 实测）**：① **判定等价迁移清单（旧行 → 新行）**：`checkout CapDenied: pid 10`（store 打印）→ `read CapDenied: pid 10`（vfs 打印，拦截点自 store checkout 迁至 vfs read——规格授权）；`caps 10 -> {IPC_USE}` → `caps 10 -> {IPC_USE, FS_WRITE}`（shell 查四位 + snapshot/rollback 经 vfs 需 FS_WRITE 授权，权限如实展示）；J app 判定 4 条 pid 5→7（`J run: app 'hello' launched pid 7`/`J app pid 7 (hello) exit protocol`/`ps: app pid 7 (hello) exited`/`J app pid 7 (crash) death invalidation`——vfs 落首个空闲槽 5 挤占 J app 槽位，裁决⑤的必然连带）。② **shell 栈搬迁后内存地图**：块 [0x40400000,0x40600000) 内——store-IO 独占区 [0,0x4000)、行缓冲/消息缓冲 [0x4000,0x4200)、cwd 缓冲 [0x4164,0x4268)、vfs pid 字段 [0x4164)、**栈 [0x8000,0xC000) 向下生长**（旧 [0,0x4000) 与 store-IO 重叠）、blk 缓冲 0x10000、PATH 0x14000、DATA 0x18000。③ **VERIFY FS 场景插入点行级时序**：shell exit_request → exit_protocol_steps(SHELL_PID)（shell W 块归还、watch clear(10)、批准）→ blk shutdown 发送 → J OK 行 → **fs_scenario**（彼时 store 在 wait_exit_approval 服务全部 lorefs 命令、MM/IP 存活、blk 的 exit_request 在 pending stash）→ exit_protocol_steps(ST_PID) 恢复。④ **区块账行级**：J 相位回收汇编器闲置数据区块（reclaim(ASM_PID)——F1 场景专用块、launch 路径不触碰、NORMAL 即借即还同款纪律；不回收则 vfs 块挤掉 app 区块 → run hello 的 MM alloc NoFreeSlot 实测）→ VERIFY 峰值 8/8（app 占用时）；FS 场景 7/8；NORMAL 峰值 6/8 稳态 6/8。⑤ **lib.rs syscall asm! 契约修正**：全部 asm! 加 `out("t1") _`——内核 entry.S 在保存进程 t1 前先用 t1 判 trap 来源（csrr t1, sepc）→ 进程 t1 跨 syscall 后恒为 0（既存内核缺陷，Task C 时期）；旧 asm! 未声明 clobber → LLVM 合法把常量地址放 t1 跨 ecall 复用，shell 新文件命令布局暴露（读 0x28 页错误 fatal scause=13 实测）；clobber 声明对齐代码生成与内核实际行为（语义零变化；内核保存顺序修复属 Task C 面，本任务不改）。⑥ **vfs 历史回溯边界**：StoreIpc 维护本进程 commit 修订集——bootstrap/rollback 沿历史对集外修订（E2b 的 256KiB blob 等）直接视为非树（空内容零 store 请求；否则 256KiB 物化压垮 store bump 堆 + 超 16KiB store-IO 区，实测 store PANIC alloc overflow）；升级路径见 Deferred。⑦ **fs_wait_msg 的 cap_query 字段级判别**：payload[0]=4 同时是 CMD_WRITE 与 CMD_CAP_QUERY——纯 sender+字节判别把 cap_query 误判为 write 回复（实测 PANIC err 1 = requester 字段）；判别 = [4..12] ∈[1,13] 且 [12..16] ∈{1,2,4,8}。⑧ **store 批准等待循环追加 CMD_HISTORY 服务**（一行——vfs 的 bootstrap/rollback 历史定位需要；裁决④「bootstrap/rollback 沿历史」的隐含要求；协议语义零改动）。⑨ **环境性 flake 披露**：NORMAL 压力 12 次尝试中 6 次在 boot 早期出现既存类时序 PANIC（scause=0xc from-S；地址 0x85e00090（K 已入档原文地址）×3 + 0x40000068 ×3——K/H 已入档「hivebase resume/轮转路径」病类：NORMAL 早期 console 流量骤减暴露 + 镜像布局变化（pm/vfs 代码增大）改变暴露概率；VERIFY 5/5 全过佐证非本任务引入；宿主平静重试即过；清理残留 QEMU 进程后通过率恢复）；hivebase 单独构建失败（无 .cargo target 配置——历来经 boot 依赖链 riscv 目标编译，非本任务引入）。⑩ rogue blob（32 条指令）编码经 riscv64-elf-as 汇编 + objdump 核对；vfs 镜像 73816B ≤ VFS_IMAGE_LEN 256KiB（run.sh 前置校验）。⑪ **架构师 review 修正（2026-08-16）**：`ls` 空参缺陷——`resolve_path` 对空 arg 走相对拼接分支，cwd="/tmp" 时拼出 `/tmp/`（尾斜杠）→ vfs split_path 拒绝 → EINVAL（架构师 NORMAL 复验实测 `service-vfs: ls /tmp/ -> EINVAL(bad path)`）；修正 = 空 arg 直接返回 cwd 原样（POSIX 语义：无参 ls 列当前目录），验证 = NORMAL 管道含无参 `ls` 2/2 全过（`service-vfs: ls /tmp -> 3 entries`）+ VERIFY 1 次全判定回归零影响；连带修正 normal_boot 启动行文案 net→vfs（「store -> blk -> net -> assembler -> shell」→「store -> blk -> vfs -> assembler -> shell」）
- **资源裁决点**：NORMAL 稳态区块 6/8（store 3 + blk 1 + vfs 1 + shell 1）+ vfs 可写块 = 镜像块本身（.bss 含 1MiB bump 堆 + tmpfs，不占独立块）——行级核算见 normal_boot/fs_scenario 头注释
- **架构裁决（2026-08-16，架构师独立核算）**：① **采纳「NORMAL 不常驻 net」**——内核 guest 区 32MiB 已全部分配（0x850 内核 / 0x852 MM / 0x854 IP / 0x856–0x862 池×6 / 0x864 CS / 0x866 ASM / 0x868 P1 / 0x86A P2 / 0x86C PM / 0x86E P3，mmu.rs 断言逐项核实）→ 池扩容不可行；NORMAL boot = store→blk→vfs→assembler→shell，稳态池 = store 3 + blk 1 + vfs 1 + shell 1 = 6/8，余 2（run hello 用 1 + 余量 1）；net 改为按需（N3 demo 时以填充进程占 5/7/9/13 落 slot 12，NET_PID 契约保留；VERIFY 的 H 场景不动）② **vfs 镜像藏匿点可行性**：RAM disk 0x8A200000 经内核共享中间表 U=1 RW 映射进全部 VU 根（D50 已建）——pm 无需 map_block 直读复制（mmu.rs hpa_valid 不含 RAM disk 区的障碍被共享中间表绕过，已核实）；blk 无启动期磁盘写入（grep 核实）③ **CAP 位值追认**：CAP_FS_READ=1<<2 / CAP_FS_WRITE=1<<3（规格草案 2/4 已被 CAP_IPC_USE 占用，coder 披露待追认→批准）④ **store 协议零新增**：树 commit = 内容 commit + TREE_MAGIC（bootstrap/rollback 沿历史跳过非树提交）——比新增 store 命令更简，后端单一所有者不变⑤ **VERIFY 的 vfs 注册须用 own_pid()**（vfs 落首个空闲槽 5，硬编码 VFS_PID=13 会注册错误 pid；NORMAL 下 own_pid()==13 天然一致）⑥ **FS 场景插入点** = shell exit_request 处理路径中「J OK」行之后、exit_protocol_steps(ST_PID) 之前（store 彼时仍在 wait_exit_approval 继续服务——lorefs bootstrap/commit/checkout 均可用）
- **架构师独立 review（2026-08-16）：PASS（含 1 处真实缺陷闭环）**。独立验证：host 12/12 + net 17/17；VERIFY 1/1（EXIT=0，FS OK、双 CapDenied pid 10/7、fatal 3/1/1、死亡 6 记录）；NORMAL 终验 1/1（无参 `ls` 序列全命中 + EXIT=0）。**review 发现并修正缺陷**：`resolve_path` 空 arg 拼出 `cwd/`（尾斜杠）→ vfs EINVAL——无参 `ls` 失败（coder 原序列用显式绝对路径未覆盖此路径）；修正 = 空 arg 直接返回 cwd 原样 + normal_boot 启动行文案 net→vfs（一行）。**追认批准（coder 披露项）**：R2 vfs 落槽 5 + J app 判定 4 条 pid 5→7 迁移（cat 经 vfs 要求 vfs 在 J 相位存在——原始指令该点内部矛盾，最小语义等价迁移消解）；R3 store wait_exit_approval 追加 CMD_HISTORY 一行（D43 teardown 可读 + G 先例）；R4 known_revs 历史回溯边界（POC 单实例；ceiling/trigger/upgrade 已入档）；R5 normal_boot filler 4→6（落位数学修正）；R6 J 相位回收汇编器闲置数据区块（实测必要）。内核 t1 clobber 论断经 entry.S 行级核实属实（csrr t1, sepc 先于保存 x6）——契约修正批准。观察项：NORMAL 早期既存类 flake 暴露率 ~50%（0x85e00090 + 新地址 0x40000068 同病类）→ 归 W 系列 hivebase 改动时立项修复
- **验证**：host FsBackend 单测（树编辑/CoW 父链/分支隔离/回滚一致/ENOSPC）；VERIFY 全判定回归 + FS 段新增（两后端 + 拦截 + 快照往返）+ 压力 ≥5；NORMAL 命令全序列 ≥5；五 crate 零警零错
- **约束**：零新 syscall；vfs 经 IPC 用 store（后端单一所有者）；cat 真实化后 CapDenied 判定等价保留
- **深化（2026-08-19）**：虚拟 Inode 契约 / Dual lorefs / 宿主 FAT32 = `FS-ARCH` 系列（机制 = `docs/FS-ARCH.md`）

### Task FS-2：vfs CMD_READ offset+len（ROADMAP 清单 ①；状态=实现完成——host+交叉；QEMU 整文件读由兼容论证覆盖）

> coreutils `head`/`tail`/`dd`/大文件 `wc`/`cp` 的 OS 依赖。协议裁决：不新命令、不新 syscall；复用 CMD_READ=3，载荷尾 4B（原未使用）= offset u32 LE。coreutils 本任务不实现 head/tail。

**Implementation Goal**：CMD_READ 支持部分读（offset + len），旧客户端 `data_len=0` + 未写 offset（`Message::new` 清零）仍为整文件读。lorefs/tmpfs 先整对象读出再 `vfs_protocol::read_slice` 切片（文件 ≤ 15872，不引入流式后端）。回复值 0 = 本次返回字节数；值 1 保持 0（STAT 元数据 = 清单 ②，本任务不做）。

**Allowed Change Surface**：`docs/PLAN.md`（本节 + 状态表）；`crates/apps/ROADMAP.md` §4 ① 一行立项指针；`crates/sos-services/src/lib.rs` **仅** `vfs_protocol`（CMD_READ 载荷/兼容注释 + `read_slice` helper + 常量文档）；`crates/sos-services/src/bin/service_vfs.rs`（dispatch/`fs_read`/`tmp_read` 接受 offset+len，走同一 helper）；`crates/apps/src/lib.rs` `client::vfs_io` 保持原签名 + 追加 `vfs_io_at`；`crates/README.md` sos-services / lore-store 行各一句。不得动：syscall 0–12、shared 布局、内核、hivebase、`bin_protocol`、CMD_READ 编号、WRITE/LS/STAT 语义、`service_pm::fs_req` / `service_shell::fs_io` 签名与调用点、`crates/apps/src/bin/**`、lore-store 读 API。

**Required Invariants**：① syscall 0–12 与 shared/ 零改动；② CMD_READ=3 不动；WRITE 完全不读 payload[28..32]；③ `offset=0 && len=0` = 整文件（旧行为）；VERIFY「read `<path>` -> N bytes」行在该路径逐字保留；④ `offset=N && len=0` = 从 N 到 EOF；⑤ `offset=N && len=L>0` = `min(L, remaining, FS_CONTENT_MAX)`；⑥ `offset > file_len` → Success + 0 字节；⑦ 目录仍 EISDIR；⑧ `data_len=0` 不得被 InvalidArg 守卫误杀；⑨ 值 0 = 本次返回字节数；⑩ host 测试经真实 helper 路径。

**Authorized Complexity**：载荷尾 4B 启用 + 一个纯函数 `read_slice`（lorefs/tmpfs 共用）。无新 syscall/命令/crate/流式后端。

**Forbidden Simplifications**：新命令 READ_AT / 改 CMD_READ 编号；为 15872 上限引入流式后端；漂旧 VERIFY 锚点；改 WRITE/LS/STAT 或 pm/shell 既有调用点；改 `bin_protocol`；在 coreutils 实现 head/tail。

**Dependencies And Ownership**：依赖 FS-1。契约 owner = `vfs_protocol`。coreutils 消费面后置（M8 head/tail）。

**Verification Tier**：Tier 2。`cargo test -p lore-store` 12/12 + `cargo test -p sos-services --lib`（含 `read_slice` 6）+ `cargo test -p apps` + riscv 交叉零警零错。整文件读兼容 = 旧客户端 payload[28..32]=0 + data_len=0。

**Deferred Concerns**：清单 ③ 流式写 / ② STAT 元数据 / 文件 > 15872 流式后端 / `/disk` FAT32。

**Reject Conditions**：需改 syscall/shared/内核/hivebase；需改 CMD_READ 编号或 WRITE/LS/STAT；旧客户端整文件读无法零回归。

**验证摘要（host + 交叉，2026-08-17）**：lore-store 12/12；sos-services lib 12/12（bin 表 2 + wasm 4 + `read_slice` 6）；apps 16/16；sos-services + apps riscv64 `--release` 零警零错。

### Task FS-3：vfs CMD_WRITE offset/append（ROADMAP 清单 ③；状态=实现完成——host+交叉）

> coreutils 大文件 `cp`/`dd`/`>>` 的 OS 依赖。不新命令、不新 syscall；复用 CMD_WRITE=4，载荷尾 4B（FS-2 起 READ 已用；旧 WRITE 客户端清零 = 覆盖）。

**Implementation Goal**：CMD_WRITE 支持覆盖 / 追加 / 定点写。`offset=0` 整文件覆盖（旧行为，含 `data_len=0` 空文件）。`offset=0xFFFFFFFF` 追加。`offset=N` 从 N 起写，超过原长零填。结果 > FS_CONTENT_MAX → InvalidArg。lorefs/tmpfs 先读出再 `write_apply` 再整对象写回（不引入流式后端）。值 0 = 本次写入字节数。

**Allowed Change Surface**：`docs/PLAN.md`（本节 + 状态表）；`crates/apps/ROADMAP.md` §4 ③；`crates/sos-services/src/lib.rs` `vfs_protocol`（CMD_WRITE 注释 + `WRITE_APPEND` + `write_apply` + host 测）；`crates/sos-services/src/bin/service_vfs.rs`（WRITE 读 [28..32]，`fs_write`/`tmp_write`）；`crates/apps/src/lib.rs` `vfs_io_at` 注释。不得动：syscall/shared/内核/hivebase/`bin_protocol`、CMD_WRITE 编号、READ/LS/STAT、`service_pm::fs_req` / `service_shell::fs_io` 调用点（仍走 offset=0）、lore-store 写 API。

**Required Invariants**：① syscall/shared 零改动；② CMD_WRITE=4 不动；③ `offset=0` = 覆盖（VERIFY write 行逐字）；④ `WRITE_APPEND` = 追加；⑤ `offset=N` 可增长、空洞零填；⑥ 超 FS_CONTENT_MAX → InvalidArg；⑦ 目录 EISDIR；⑧ 值 0 = 本次写入字节数；⑨ 旧客户端 `Message::new` 清零仍覆盖；⑩ host 测走真实 helper。

**Authorized Complexity**：载荷尾 4B 启用 + 一个纯函数 `write_apply`。无新 syscall/命令/流式后端。

**Forbidden Simplifications**：新命令 WRITE_AT / 改编号；漂旧 VERIFY 写锚点；改 READ/LS/STAT 或 pm/shell 既有调用点。

**Dependencies And Ownership**：依赖 FS-1/FS-2。契约 owner = `vfs_protocol`。

**Verification Tier**：Tier 2。`cargo test -p sos-services --lib`（含 `write_apply`）+ apps host + riscv 交叉。覆盖兼容 = offset=0。

**Deferred Concerns**：文件 > FS_CONTENT_MAX 流式后端 / 清单 ② STAT。

**Reject Conditions**：需改 syscall/shared/内核；旧客户端覆盖写无法零回归。

### Task FS-4：vfs CMD_STAT 文件大小（ROADMAP 清单 ② 大小半截；状态=实现完成——host+交叉）

> `ls -l` 需要 size。mtime 仍无（墙钟 = ⑦）。不新命令；CMD_STAT=2，值 1 = 字节数（目录 0）。tmpfs 本已返回 `n.len`；lorefs 经 `stat_meta` 检出内容长度。

**Implementation Goal**：lorefs STAT 值 1 = 文件大小。kind 仍值 0。旧客户端只读 kind 零回归。

**Allowed Change Surface**：`docs/PLAN.md`；`crates/apps/ROADMAP.md` §4 ②；`lore-store` `stat_meta` + fs_semantics 一行；`vfs_protocol` STAT 注释；`service_vfs::fs_stat`。不得动：syscall、CMD_STAT 编号、kind 编码、mtime。

**Required Invariants**：kind 不变；目录 size=0；文件 size=内容长；mtime 仍不声称。

**Verification Tier**：lore-store fs_semantics 6/6（含 size 断言）+ vfs 交叉。

**Deferred**：mtime / ls -l（⑦）。**AD-3 覆盖（2026-08-18 闭合）**：`stat_meta` 现读树上 size（写时记下）；`StoreIpc` save/restore 仍覆盖 READ/WRITE/HISTORY。经验教训见 SM 行。

### Task CLOCK-1：STAT mtime 起步（ROADMAP 清单 ⑦ 半截 + ② mtime 字段；状态=实现完成——host+交叉）

> `ls -l` / `touch -d` / `date` 需要时间戳。不新 syscall、不新命令。CMD_STAT 回复 payload `[24..32]` = mtime u64 LE。时钟源 = 既有 `SYSCALL_TIME`（rdtime ticks，非 Unix 墙钟）。

**Implementation Goal**：协议腾出 mtime 字段；tmpfs 写/mkdir 填 `syscall::time()`；lorefs 仍 0（树格式不改）。旧客户端只读值 0/值 1 零回归。

**Allowed Change Surface**：`docs/PLAN.md`；`crates/apps/ROADMAP.md` §4 ②⑦；`vfs_protocol` STAT 注释 + `stat_mtime`；`service_vfs` tmpfs `TmpNode.mtime` + `reply_mtime`。不得动：syscall 0–12、CMD_STAT 编号、kind/size 语义、lore-store 树格式、`date`/`ls -l`/`touch -d` 命令（M8）。

**Required Invariants**：kind/size 不变；旧 STAT 值 0/1 路径零回归；mtime=0 表示未知；rdtime 不是 Unix epoch。

**Verification Tier**：sos-services lib（含 `stat_mtime`）+ vfs 交叉。QEMU 由 VERIFY 覆盖「旧 STAT 客户端零回归」。

**Deferred**：lorefs 树带时间；boot 纪元 / RTC（真墙钟）；`date`/`touch -d`。`ls -l` 消费面 = CLOCK-1b。

### Task CLOCK-1b：`ls -l` 打印 mtime（CLOCK-1 消费面；状态=实现完成 2026-08-18）

**Implementation Goal**：`ls -l` 行 `f|d <size> <name> @<mtime>`。tmpfs 非 0；lorefs `@0`。既有锚 `f 5 note.txt` 仍为子串。零新槽、零新 syscall。

**Allowed Change Surface**：ls.rs；run.sh 判定；PLAN/ROADMAP。不得动 STAT 协议、VERIFY J。

**Required Invariants**：`f 5 note.txt` 仍命中；populated 33。

**Verification Tier**：`'D'` `f 5 note.txt @` 且非 `@0`。VERIFY 1/1。

**Deferred**：墙钟格式化；lorefs 非 0 = CLOCK-2。

**验证摘要（2026-08-18）**：ls 9720B。**VERIFY 1/1**（一次 FS_WRITE 切行重试）。**`'D'` attempt-1**：`f 5 note.txt @<nonzero>`；M8-2 锚 `f 5 note.txt` 仍命中。

### Task CLOCK-2：lorefs 树 mtime（CLOCK-1 Deferred；状态=实现完成 2026-08-18）

> CLOCK-1 协议已腾出 STAT `[24..32]`；tmpfs 写/mkdir 已填 rdtime；lorefs 仍恒 0（树格式无时间）。`ls -l /` 因而 `@0`。本任务把时间记进树条目。不 checkout。不改 syscall / CMD_STAT / kind / size。

**Implementation Goal**：树条目 `reserved=1` + size 后跟 mtime u64 LE。`reserved=0` 旧树仍可 parse，mtime=0。写 / mkdir 由 vfs 传入 `syscall::time()`。`stat_meta` → `(kind, size, mtime)`。`fs_stat` 走 `reply_mtime`。根 `/` mtime=0。`'D'` `ls -l /` 见 `d 0 bin @<nonzero>`。既有 `f 5 note.txt` 锚不动。

**Allowed Change Surface**：`docs/PLAN.md`；`crates/apps/ROADMAP.md` §4 ②⑦；`lore-store` `FsEntry` / serialize / parse / `stat_meta` / write / mkdir + `fs_semantics`；`service_vfs` CLOCK-1 注释 + `fs_stat` / write / mkdir；run.sh 判定 + `normal_retry` 注入。不得动：syscall 0–12、CMD_STAT 编号、kind/size 语义、STAT checkout、tmpfs、`date`/`touch -d`。

**Required Invariants**：kind/size 不变；STAT 不 checkout（AD-3）；v0 `reserved=0` 仍可 parse；mtime=0 仍=未知；rdtime 非 Unix epoch；populated 33；`f 5 note.txt` 仍命中。

**Authorized Complexity**：树条目 +8B + reserved 分派；write/mkdir 多一个 u64。无新 syscall / 命令 / crate。

**Forbidden Simplifications**：STAT checkout 取时间；改 syscall；把 mtime 塞进 size/kind；只填内存不落树（rollback 会丢）。

**Verification Tier**：host lore-store（mtime 填入 + v0 兼容）+ sos-services lib；vfs 交叉；VERIFY 1/1；`'D'` `d 0 bin @[1-9]` + `f 5 note.txt @[1-9]`。

**Deferred**：墙钟 / RTC；`date`/`touch -d`；`find -newer` = FIND-1。

**Reject Conditions**：VERIFY 漂移；STAT 再 checkout；v0 树 parse 失败；`f 5 note.txt` 失锚。

**验证摘要（2026-08-18）**：host lore-store e1 6 + fs 7（含 `fs_mtime_roundtrip_and_v0_compat`）、sos-services lib 20/20。vfs 交叉。**VERIFY 1/1**（两次切行 flake 后过）。**`'D'` attempt-1**：`d 0 bin @2911260` + `f 5 note.txt @141062310`；populated 33。

### Task FIND-1：`find -newer`（CLOCK-2 消费面；状态=实现完成 2026-08-18）

> CLOCK-2 后 lorefs/tmpfs STAT 均有 mtime。本任务给既有 `/bin/find` 加 `-newer <ref>`。零新槽、零新 syscall。

**Implementation Goal**：`find <dir> -newer <ref>`：STAT ref，递归 LS，子条目 STAT mtime **严格大于** ref 才命中。mtime=0（未知）不命中。`-name` 行为与 `find /tmp -> 3 matches` 锚不动。不组合 `-name`+`-newer`。

**Allowed Change Surface**：`find.rs`；`apps::cmd` 比较助手 + encode 解析 `-newer` 后一路径；help 一行；`cmd_tests`；run.sh / `normal_retry`；PLAN / ROADMAP。不得动：syscall、vfs 协议、BIN_APPS、VERIFY J、`find /tmp -name t` 计数。

**Required Invariants**：`find /tmp -> 3 matches` 仍恰 1；populated 33；镜像 ≤ IMAGE_CAP。

**Authorized Complexity**：walk 多分派；比较纯函数。无新命令 / 槽 / glob。

**Forbidden Simplifications**：硬编码命中列表；改 `-name` 子串语义；mtime=0 当最新。

**Verification Tier**：host cmd 比较 + encode。`'D'`：`find /tmp/rd -newer /tmp/t` 见 `find: /tmp/rd/f` + `find /tmp/rd -> 1 matches`。VERIFY 1/1。

**Deferred**：`-name`+`-newer` 组合；glob；`-mtime` 墙钟天数。

**Reject Conditions**：`find /tmp -> 3 matches` 漂移；VERIFY 漂移；新槽。

**验证摘要（2026-08-18）**：host apps 41+8。find 9744B / shell 36256B。**VERIFY 1/1**。**`'D'` attempt-1**：`find: /tmp/rd/f` + `find /tmp/rd -> 1 matches`；`find /tmp -> 3 matches` 不回归。

### Task FS-ARCH 系列：原生文件系统架构（2026-08-19 用户协同；机制权威 = `docs/FS-ARCH.md`）

> 用户四条：① VFS 必须向服务暴露虚拟 Inode（Linux 哲学；lorefs 内部可以没有 inode 表，但要合成；ramfs/FAT 用 inode 组织）。② lorefs = Dual（POSIX inode 门面盖在 lore 对象上）。③ `/disk` = 宿主可见 FAT32 virtio-blk 镜像（≥64MiB + LFN），和其他电脑互通。④ FAT 只读先行，写登记为 FS-FAT-W。
> 顺序：FS-ARCH-0 → FS-VFS → 并行 FS-RAM / FS-LORE / FS-BLK → FS-FAT → FS-FAT-W（只登记）。`sos-kernel` 零改动；不发明 M8；不开 E4-②。

### Task FS-ARCH-0：原生 FS 决策记录（D51 深化；状态=设计完成并登记 2026-08-19）

**Implementation Goal**：把 D51 方案 C 写成可执行约束：VFS 契约 = 虚拟 Inode；lorefs Dual；`/disk` = 宿主 FAT32 virtio 镜像；ramfs/fatfs 靠依赖；快照仅 lore 分支；不抢与 D51 冲突的 D 号。只改文档。

**Allowed Change Surface**：`docs/PLAN.md`（本节 + 状态表）；`docs/ARCHITECTURE.md` 决策表 **仅当用户批准 D 号**。不得动任何 crate / `run.sh` / 内核。

**Required Invariants**：D51 三挂载语义不变；PLAN 仍是活权威；syscall 0–12 不动；vfs CMD 1–10 不动。

**Authorized Complexity**：一份决策记录。无代码。

**Forbidden Simplifications**：把本文当已改 PLAN；发明 D66 写入 ARCHITECTURE 而不经用户；把路径型 `VfsBackend` 或 RAM disk FAT16 写成已定实现。

**Dependencies And Ownership**：无代码依赖。owner = 架构师 / PLAN。

**Verification Tier**：文档审阅。无 QEMU。

**Deferred Concerns**：正式 D 号；B 的 `/disk`；FAT 写（见 FS-FAT-W）。

**Reject Conditions**：改内核；改 D51 方案 C；把 OpenZFS 列为本轮实现。

---

### Task FS-VFS：`FileSystem` + `Inode` + 注册表 + 路径走路门面（状态=实现完成 2026-08-19）

**Implementation Goal**：`crates/fs`（Asterinas 形：`vfs/` + `fs_impls/`；`file/`/`pipe/` 不预留，按需再建；`no_std+alloc`，**零外部依赖**，手工 `FsFlags`/`FsProperties`）。骨架已立。本任务填满 `vfs/`：`walk`/`strip_mount`、`FsType` 注册 lorefs/tmpfs（memory）。`service_vfs::dispatch`：`split_path` → `strip_mount` → `walk` → inode 方法。`CMD_LS` 由**服务**把 `readdir_at` 编成 `name` + 可选 `'/'` + `'\n'`。`CMD_WRITE` 走 create-on-write 算法（缺则 `create(File)`）。lorefs 与 tmpfs **先仍在本 bin**（inode shim），再由 FS-RAM/FS-LORE 迁入 `fs_impls/`。`CMD_SNAPSHOT`/`ROLLBACK` 仍短路到 `FsBackend`。CMD 号、载荷、`read_slice`/`write_apply`、cap 位置不动。两后端对外行为逐字等价。`readdir_at`：`offset==0` 全量；非零 = 跳过 N 条。

**Allowed Change Surface**：`crates/fs/**`（已建）；根 `Cargo.toml`（已加 member）；`crates/README.md`；PLAN 本节+状态表；`service_vfs.rs` dispatch/`fs_*`/`tmp_*` 接线；`vfs_protocol` **仅注释**。不得动：syscall、shared、内核、hivebase、CMD 编号、lore-store 树格式、`FsBackend` 签名、tmpfs 64/8KiB、`run.sh` 既有锚、apps。

**Required Invariants**：① syscall 0–12 与 CMD 1–10 不动；② VERIFY FS 段逐字（ENOSPC 文案、lorefs CoW、CapDenied pid）；③ `'D'` `find /tmp -> 3 matches` 恰 1（依赖 LS `name/`+`\n`）；④ lore 子串锚；⑤ `ls /` 仍合成 `tmp/`；⑥ STAT 不 checkout；⑦ NORMAL 6/8；⑧ `touch`/`write` 缺文件仍创建。

**Authorized Complexity**：一个小 crate + shim + if/else 改走路 + 一段 create-on-write。无新 syscall/命令/dentry/dyn 池/`ino` 协议字段/`bitflags` crate。

**Forbidden Simplifications**：把 VFS 搬进内核；把 snapshot 塞进 `Inode`；改挂载名；顺手抽 ramfs / 链 fatfs / 开 virtio-blk；引入 fd 表。

**Dependencies And Ownership**：依赖 FS-ARCH-0。owner = `crates/fs`（`vfs/`）+ `vfs_protocol`。`service_vfs` 消费。

**Verification Tier**：`cargo test -p fs`（`walk`/`strip_mount` / 默认 ENOTDIR / 假 FS / 拒 `..`）；lore-store + sos-services lib；riscv 交叉；VERIFY `-smp 1` 1/1；`'D'` `/tmp` 锚。

**Deferred Concerns**：抽出 ramfs；虚拟 inode 深化；`/disk`；动态 mount；STAT 载荷带 `ino`。

**Reject Conditions**：VERIFY 漂移且不能归因 rotate 切行；改内核/syscall/CMD；STAT checkout；ENOSPC 文案变化。

**验证摘要（2026-08-19）**：host `cargo test -p fs` 8/8（`strip_mount`/`walk` 拒 `..` / 假 FS / LS 行格式 / 最长前缀）；sos-services lib 20/20；lore-store fs_semantics 7/7。riscv `service-vfs` 90224B ≤ `VFS_IMAGE_LEN`。**VERIFY 1/1** EXIT=0：`FS OK` + `tmpfs write ENOSPC: arena` + CapDenied pid 10/7。**`'D'` attempt-1**：`find /tmp -> 3 matches`。dispatch = `match_mount` + `walk` + inode；WRITE 仍一次 lore 提交；snapshot/rollback 不进 Inode。对照 Tolaria《Linux 文件系统》：`FileSystem`≈superblock，`Inode`=inode，`walk`=`link_path_walk`；无 dentry/file。

---

### Task FS-RAM：inode 组织的 `crates/fs` ramfs（状态=实现完成 2026-08-19）

**Implementation Goal**：把 tmpfs 抽到 `crates/fs/src/fs_impls/ramfs`：真实 inode 表，目录持有子节点，`ino=槽+1`，`impl FileSystem+Inode`。`fs_impls/tmpfs.rs` 仍是 ramfs 别名（挂载名 `tmpfs`）。服务只留 ENOSPC 文案与 cap/协议。

**Allowed Change Surface**：`crates/fs/src/fs_impls/ramfs/**`、`tmpfs.rs`；`service_vfs.rs` 删内联 tmpfs；`mem/README.md` 一行；PLAN / crates/README。不得动：8KiB、64 节点、ENOSPC 锚、`HEAP_SIZE`、syscall、lorefs、`MOUNT_TMP`、find。

**Required Invariants**：写 12000B → 同一 ENOSPC 行；`/tmp/note.txt` 往返；64 inode；`find /tmp -> 3 matches` 恰 1；HIST-2；tmpfs mtime 非 0。

**Authorized Complexity**：搬迁 + 目录子列表 + `impl Inode`。无新命令、无并堆。

**Forbidden Simplifications**：并进 1MiB 堆；改挂载名为 `ramfs`；放松 64/8KiB；无限 hashmap。

**Dependencies And Ownership**：依赖 FS-VFS。owner = `crates/fs`（`fs_impls/ramfs`）。

**Verification Tier**：`cargo test -p fs`（节点满/arena 满/`ino` 稳定）；交叉 vfs；VERIFY 1/1；`'D'` `/tmp`。

**Deferred Concerns**：ramfs 迁出 vfs 镜像块；swap。

**Reject Conditions**：ENOSPC 文案变；`find /tmp -> 3 matches` 漂移；VERIFY 漂移。

**验证摘要（2026-08-19）**：`cargo test -p fs` 12/12（含 ramfs 节点满 / 12KiB 写 ENOSPC / ino 稳定）。service-vfs 删内联表，走 `ramfs::global()`。**VERIFY 1/1** `tmpfs write ENOSPC: arena`。**`'D'` attempt-1** `find /tmp -> 3 matches`。挂载名仍 `tmpfs`。

---

### Task FS-LORE：虚拟 inode 门面（非 ZFS；状态=实现完成 2026-08-19）

**Implementation Goal**：`LoreFs`/`LoreInode` 合成虚拟节点：`lookup` 走树，`metadata` 不 checkout，`read_at` 才 checkout。在 **`lore-store` 导出 `pub fn virtual_ino(path, kind, object) -> u64`**（规范绝对路径：`"/"`→1；目录=`b"LFDI"||b"/bin"`；文件=commit[:8]）。适配器一行转发。`fs.rs` 头注释写后路 trigger。树格式、`TREE_MAGIC`、CLOCK-2、store 协议不动。snapshot/rollback 仍只经 `FsBackend`。`lore-store` **不**依赖 `vfs`。

**Allowed Change Surface**：`lore-store/src/fs.rs`（`virtual_ino` + 注释）；`tests/fs_semantics.rs`（只测纯函数：同内容同 ino、覆盖后 ino 变、同路径目录 rollback 后 ino 不变）；`crates/fs/src/fs_impls/lorefs/**` Dual 适配器；`service_vfs.rs` 接线；PLAN。不得动：序列化布局、store 协议、syscall、ramfs、fatfs 依赖、M8、E4-②。

**Required Invariants**：`fs_semantics` 全绿（含 `virtual_ino`）；snapshot/rollback VERIFY；`reserved=1` mtime；v0 可 parse；AD-3。

**Authorized Complexity**：一个纯函数 + 虚拟 inode 包装。零新对象类型、零树字段、零 `vfs` 依赖。

**Forbidden Simplifications**：开始写目录 Merkle；STAT checkout；改 `TREE_MAGIC`；把 `ino` 塞进 STAT 值 1。

**Dependencies And Ownership**：依赖 FS-VFS。owner = `lore-store`（语义）+ `crates/fs`（`fs_impls/lorefs` 门面）。store 仍是对象唯一所有者。`lore-store` **不**依赖 `fs`。

**Verification Tier**：lore-store host；VERIFY snapshot/rollback；`'D'` `d 0 bin @[1-9]`。

**Deferred Concerns**：树内持久 ino；硬链 `nlink`；per-dir Merkle；tx；BlkBackend 池；dataset。

**Reject Conditions**：树格式变化；新 store 命令；ZFS 实现；动 M8 / E4-②。

**验证摘要（2026-08-19）**：`virtual_ino` 导出；`fs_semantics` 8/8（含覆盖后文件 ino 变、目录 rollback 后 ino 不变）。`LoreNode::ino`/`metadata` 转发。STAT 载荷仍不带 ino。**VERIFY 1/1** snapshot/rollback 不回归。**`'D'`** `d 0 bin @2956080`。

---

### Task FS-BLK：virtio-blk 第二盘 + 镜像装配（状态=实现完成 2026-08-19）

**Implementation Goal**：`crates/virtio-blk` legacy 驱动（**零 `.bss`/`.data`**，状态全在调用方 W 块切片）。init 按本文 10 步抄 net：reset→ACK→DRIVER、Features 写 0、GuestPageSize=4096、QueueSel=0、QueueNum=16、**QueueAlign=4**、QueuePFN=`(W_GPA+0x10000)>>12`、DRIVER_OK、**config+0 u64 = capacity**。3 描述符链 hdr+data+status。`service-blk`：盘 0 逐字不变；盘 1 = virtio-blk。`disk_id` 零兼容。GO `[4..12]=W_GPA`。盘 1 `CMD_WRITE` **拒绝**。`run.sh`：64MiB 零文件 + `-device virtio-blk-device` **写在 net 之后**。hivebase / 内核 / syscall 零改。

**Allowed Change Surface**：新 `crates/virtio-blk/**`；`service_blk.rs`；`blk_protocol`（disk_id / GO W_GPA / 盘 1 几何）；`service_pm` GO 填 W_GPA；`run.sh` QEMU 行 + 零镜像；`blktest` 不得改语义；PLAN / crates/README。若 H 的 `0x10008000` 碎：**只许在本任务**把 grep 改为扫描语义并写实现补充事实。不得动：syscall、内核、hivebase 页表、vfs CMD、RAM disk 几何、LBA 42、cache 槽、net 驱动源码。

**Required Invariants**：① blktest byte-exact + OutOfRange + size（盘 0）；② NORMAL 6/8；③ blk 映像与 `virtio-blk` crate 仍无 .bss；④ **VERIFY 1/1 含 H `0x10008000` 行，或本任务已迁判定**；⑤ 盘 1 WRITE → 结构化拒绝；⑥ 盘 1 SIZE = config capacity；⑦ 不覆盖 `0x8A200000` / `0x8A400000`。

**Authorized Complexity**：一个无 static 的驱动 crate + blk 分盘 + GO 8 字节 + QEMU 两行。无新 pid、无新 MM 块、无 FAT 解析。

**Forbidden Simplifications**：新 disk 服务；vfs 直摸 MMIO；硬编码槽号；盘 1 复用 RAM disk LBA；打开盘 1 写；QueueAlign=0；用 HPA 而不是 GPA 填 QueuePFN。

**Dependencies And Ownership**：可与 FS-VFS 并行（文件树：blk vs vfs）。owner = `virtio-blk` + `blk_protocol`。

**Verification Tier**：host 环布局测（对标 net）；交叉 blk（`nm`/size 确认无 .bss）；**VERIFY 1/1 含 H 是合入门禁**；`'D'` blktest。盘 1 SIZE 证据行。

**Deferred Concerns**：FAT 超块（FS-FAT）；盘 1 写（FS-FAT-W）；B 的 MMIO。

**Reject Conditions**：blktest 回归失败；**H net 槽判定碎且本 PR 未修**；加了 MM 块导致 6/8 破；改内核；crate 引入 `.bss`。

**验证摘要（2026-08-19）**：`crates/virtio-blk` legacy 10 步 + 3-desc 链；host 4/4。`disk_id` 零兼容 host 2/2。`service-blk` 14904B，crate `nm` 无 B/D/C。`run.sh` 64MiB `target/disk.img` + `-device virtio-blk-device` 写在 net 之后。**实测槽**：blk DeviceID=2 **槽 6 = `0x10007000`**；net 仍 **`0x10008000`**（H 门禁未迁）。capacity **131072**（config，64MiB/512）。盘 1 `CMD_WRITE` → `ERR_READ_ONLY=3`。**B 无 virtio MMIO**：`normal_boot` 不填 W_GPA（A NORMAL 与 B 同路径）；VERIFY A 的 `j_scenario` 填 W_GPA 并 init。**VERIFY 1/1**（一次 D1 切行重试）含 H `0x10008000` + DRIVER_OK + 盘 0 blktest/size。**`'D'`** `/bin/blktest` byte-exact + OutOfRange + size。

**实现补充事实**：① QEMU virt 机两设备时仍从槽尾分配：先 net=槽 7、后 blk=槽 6。② 首轮 `normal_boot` 填 W_GPA → B 扫 `0x10001000` G-stage fault 杀 WB。③ FS-FAT 落地 A NORMAL 盘 1 时须惰性 init 或 A-only 填 GPA，禁止对 B 扫 MMIO。

---

### Task FS-FAT：FAT32+LFN 只读适配 + `/disk`（状态=实现完成 2026-08-19）

**Implementation Goal**：`crates/fs/src/fs_impls/fatfs`：`BlkStorage` → blk `disk_id=1`，bounce = vfs `.bss` `FAT_BOUNCE` + vfs GO `[4..12]=VFS_HPA`（`j_mm_alloc`/`vfs_materialize` 池块，**禁止** `VFS_RAMDISK_VA`）。`FatInode` 持 `Rc<RefCell<fatfs::FileSystem<BlkStorage>>>` + `rel`，每次 `read_at`/`readdir_at` 重开（不存 `File`/`Dir`）。`flags=RDONLY`。host `fatimg`（`crates/fs` bin）：**`FormatVolumeOptions::new().fat_type(Fat32).bytes_per_cluster(512)`** + `assert_eq!(fs.fat_type(), Fat32)`，再写 `README.TXT` + LFN 名。静态表加 `/disk`。`CMD_MOUNTS`=3。`ls /` 合成 `disk/`。WRITE/MKDIR/RM → `ERR_ROFS=11`，客户端打印 **`EROFS`**。mtime=0。`/bin/lore` **必须**打印 `, /disk = fatfs`。互通：宿主写 → guest `ls`/`cat`。

**Allowed Change Surface**：`crates/fs/src/fs_impls/fatfs/**`（含 host bin `fatimg` + optional `fatfs` git dep）；根 `Cargo.lock`；`vfs_protocol` `MOUNT_DISK`/`ERR_ROFS`；`service_vfs.rs` 挂表 + 只读闸 + `ls /` 合成 + `FAT_BOUNCE` + 惰性 `FileSystem::new`；`service_pm` **两处** vfs GO（`normal_boot` + VERIFY `fs_scenario`）填 **`VFS_HPA`**（非 stash）；`apps/src/lib.rs` `vfs_err_name` + `apps/src/bin/shell.rs` + `service_shell.rs` 加 `EROFS`；**`lore.rs` 名字列表必改**；`run.sh` 格式化 + **追加**判定（针 `EROFS`、`cat /disk/README.TXT`、`llvm-size`/`wc -c`）；`normal_retry.sh` 可选；PLAN。不得动：syscall、内核、store、lore 树、tmpfs 契约、CMD 号、`VFS_IMAGE_LEN` 上限、盘 0、`apps/linker.ld` 的 `0x14000` 断言（不收紧到 `0xC000`）。

**Required Invariants**：① VERIFY/`'D'` `/tmp` 锚不动；② lore 子串仍命中且整行含 `/disk = fatfs`；③ guest `cat /disk/README.TXT` 与镜像一致；④ `/disk` WRITE 打印 `EROFS`（码 11）；⑤ bounce 在 **`VFS_HPA` 池块** 内，不碰 requester PATH/DATA、不碰 stash；⑥ vfs flat ≤ 256KiB（开 unicode 前 ≤180KiB）；⑦ NORMAL 6/8；⑧ blktest 不回归；⑨ 镜像 `fat_type()==Fat32`；⑩ **`normal_boot` 与 `fs_scenario` 两处 GO `[4..12]` 均为非零 `VFS_HPA`，且 ≠ `VFS_RAMDISK_VA`**。

**Authorized Complexity**：适配 crate + 预置 FAT32（显式 options）+ 挂表 + 错误码 11 + GO 8 字节。无 guest 写、无新 MM 块、无客户端 0xC000 洞。

**Forbidden Simplifications**：vendor 整树；0.3.6；RAM disk 切片当 FAT；无参 `FormatVolumeOptions::new()`（会得到 FAT16）；钉 requester HPA；**GO 填 `VFS_RAMDISK_VA` / `0x8A200000`**；只改一处 GO；把 `File`/`Dir` 存进 `FatInode`；开 `log_level_*`/`std`/`chrono`；改 ENOSPC 文案；lore.rs 只改计数不改名字。

**Dependencies And Ownership**：依赖 FS-VFS + FS-BLK。owner = `crates/fs`（`fs_impls/fatfs`）+ `vfs_protocol` disk 常量。

**Verification Tier**：host：`format_volume` 后 `fat_type()==Fat32` + LFN `readdir`；交叉印 `wc -c` vs 180KiB/256KiB；VERIFY 1/1；`'D'` `cat /disk/README.TXT` + `EROFS` + LFN 名 `ls` 可见 + `lore status` 含 `/disk = fatfs`。

**Deferred Concerns**：guest 写 = FS-FAT-W；unicode（体积门后）；扇区缓存；FAT readdir cookie；B `/disk`；>15872 流式。

**Reject Conditions**：VERIFY/`find /tmp` 漂移；镜像实际是 FAT16；flat 超 256KiB 却偷改上限；stash/LBA 42 被碰；引入 logger；bounce 用 requester HPA；**任一 vfs GO 携带 `VFS_RAMDISK_VA` / `0x8A200000` 或零**。

**验证摘要（2026-08-19）**：host `fatimg` + `fat32_format` 2/2（显式 Fat32；无参 options 仍 FAT16）。`service-vfs` **135280B** ≤ 180KiB。盘 1 DMA 走 W 块内 512 对齐 bounce 再拷调用方（跨块 GPA 直 DMA 首轮 I/O 失败）。blk **惰性 init**（B 不扫 MMIO）。vfs GO 两处填池 `VFS_HPA`。**VERIFY 1/1**：`fatfs mounted /disk (131072 sectors)` + README 28B + `EROFS` + `FS fatfs RO ok`；H `0x10008000` 不碎。`CMD_MOUNTS`=3；`lore status` 含 `/disk = fatfs`。

**实现补充事实**：① rust-fatfs `File`/`Dir` 不进 inode，按 `rel` 重开。② `ERR_ROFS=11`。③ `normal_boot` 与 `j_scenario` 均填 blk W_GPA，但 init 推迟到首次 `disk_id=1`。

---

### Task FS-FAT-W：guest FAT 写（状态=实现完成 2026-08-19；VERIFY 1/1）

**Implementation Goal**：打开盘 1 写闸。`BlkStorage::write` 真写扇区（`write512` 回调 + 非整扇区 RMW）。`FatInode::{write_at,create,unlink,rmdir,resize}` 走 rust-fatfs（`create_file`/`create_dir`/`remove`/`truncate`；`File`/`Dir` 仍不存 inode，按 `rel` 重开）。`FatFs`/`FatMount` `flags` 去掉 `RDONLY`。`service-blk` 盘 1 `CMD_WRITE` 走 virtio OUT（W 块 bounce 先 copy-in 再 `transfer(write=true)`）。`service_vfs` 去掉 `/disk` EROFS 闸；`CMD_WRITE` `/disk` 走 inode create-on-write，不再误进 lorefs `fs_write`。每写 `flush`（write-through）。互通反向：guest 写 → 宿主 `fatimg --cat` 可见。

**Allowed Change Surface**：`crates/fs/src/fs_impls/fatfs/**`；`fatimg` 加 `--cat`；`service_blk.rs` 盘 1 WRITE；`blk_protocol` 注释（`ERR_READ_ONLY` 码保留，盘 1 不再用）；`service_vfs.rs` 闸/WRITE 分路/`fat_write512`；`service_pm` `fs_scenario` ④′；`run.sh`/`normal_retry.sh` 锚点 RO→写往返；PLAN / ROADMAP 一行。不得动：syscall、内核、hivebase、盘 0、LBA 42、`/tmp` 锚、CMD 号、`VFS_IMAGE_LEN`、STORE_IO、cache 槽（BIN-LORE 另立）。

**Required Invariants**：① VERIFY `/tmp` 与 lorefs snapshot/rollback 逐字；② H `0x10008000`；③ README + LFN 仍在；④ `write /disk/x` 成功且读回；⑤ 宿主 `--cat` 见同一内容；⑥ 盘 0 blktest 不回归；⑦ NORMAL 6/8；⑧ B 仍不扫 MMIO（惰性 init）；⑨ bounce 仍在 W 块 / VFS_HPA，不碰 stash。

**Authorized Complexity**：storage 写回调 + inode 五方法 + blk 盘 1 WRITE + vfs 一条 WRITE 分路 + fatimg `--cat`。无新 pid、无新 MM 块、无脏缓存层。

**Forbidden Simplifications**：只改闸不真写盘；跨块 GPA DMA（必须 bounce）；顺手做 BIN-LORE / M8 / 流式；改 ENOSPC 文案。

**Dependencies And Ownership**：依赖 FS-FAT。owner = `crates/fs` fatfs + `virtio-blk`/`service_blk` + `vfs_protocol` 注释。

**Verification Tier**：host `fat32_format` + BlkStorage 写往返；交叉 vfs/blk；VERIFY 1/1（新锚 `FS fatfs RW ok` 替换 `RO ok`）；`'D'` `write /disk/x -> ok` + `cat` 见内容；QEMU 退出后宿主目录 `fat-test/x` 可见（vvfat）。FAT 类型接受 FAT16/32（vvfat 常见 FAT16）。

**Deferred Concerns**：fdisk 多分区；FAT12/16 混挂；扇区缓存；unicode。

**Reject Conditions**：VERIFY `/tmp` 漂移；盘 0 回归失败；B 扫 MMIO；改内核。

**验证摘要（2026-08-19）**：**VERIFY 1/1** EXIT=0：`fatfs mounted /disk (131072 sectors, part lba 0)` + `write /disk/x -> 1 bytes (fatfs)` + `FS fatfs RW ok`；H `0x10008000` 不碎。宿主 `fatimg --cat disk.img x` = `x`。测试文件来自 `crates/boot/fat-test/`，`fatimg --from-dir` 打进 64MiB FAT32 raw（vvfat 直挂 virtio = ~500MiB MBR + dirty FSInfo，按扇区 IPC 扫 FAT 楔死，不用）。8 槽写穿缓存：无缓存时写 FAT 同一扇区空转；64 槽结构体过 64KiB VU 栈 → README EINVAL。盘 1 virtio OUT 真写。

**实现补充事实**：① QEMU `fat:rw:dir` 作 virtio-blk 是带 MBR 的 ~503MiB 盘，不是 superfloppy。② rust-fatfs 写 FAT 后若读不到刚写的扇区会在同一 LBA 上 alloc 死循环。

---

### 启动妥协盘点（2026-08-19；接到已完成部分）

组件不全时的临时接法，以及现在接到哪。

| 妥协 | 现状（代码事实） | 接到 | 任务 |
|---|---|---|---|
| `/bin` cache 槽预算 | **BIN-LORE 已退役槽**。投递 = FAT `/disk/bin/<n>` → lorefs `/bin` | 已接到 FAT raw | **BIN-LORE**（本批） |
| store / 用户文件在 RAM | store 3×2MiB MM 块；RAM disk 32MiB 也当过藏匿点 | QEMU **raw** virtio 盘 = lore 对象持久化（lorefs 读写语义不变） | **STORE-DISK** |
| FAT 测试靠 fatimg 每次重格式化 | `target/disk.img` 64MiB raw | QEMU **vvfat** 挂宿主 `fat-test/`（README / LFN / 用例文件） | **FS-FAT-W / VVFAT** |
| ramfs 当通用盘 | `/tmp` 8KiB 易失 | **仅 VFS 未起来时的 init**；用户文件不进 ramfs | 纪律（本批起） |
| `FS_CONTENT_MAX` ≈48KiB | store 数据面 `[0, STORE_IO)`；AD-3 `/bin/shell` `.text` 与该区重叠 | 流式读/写，exec 不再整文件塞 DATA_OFF | FS Deferred 流式（BIN-LORE 之后） |
| VERIFY 双 shell | NORMAL = `/bin/shell`；VERIFY = `service_shell` 作 J 驱动（AD-4） | 启动默认一律 `/bin/shell` | **SHELL-V** |
| `/disk` 只读 | FS-FAT RDONLY 闸 + blk 盘 1 `ERR_READ_ONLY` | guest 写 + 宿主可见 | **FS-FAT-W**（本批） |
| vfs 镜像 RAM disk stash | `0x8A200000` 平铺，pm 复制进池块。135280B > `FS_CONTENT_MAX`，不能走今天的 vfs 文件 | 流式之后可改 `/disk` 投递 | FS Deferred 流式 |
| NORMAL 不常驻 net | MM 池 8/8，稳态 6/8 | 仍受池约束；不本批扩池 | 后置 |
| B 无 `/disk` | **已接到（原文 `archive/原始设计文档.md`）**：物理挂载 = hivebase G 阶段；FS 可见 = USER/WORKSPACE 归属 tag。未指定物理隐藏且权限层未齐 → 默认都可见。A/B 都映射 virtio MMIO；每笔 I/O 重装 QueuePFN | 已接到 | **BIN-LORE** |
| `printenv` 内建 / 无 `[` | M8 暂停 | M8 续 | **M8-7** |
| `\|` 走 `/tmp/.pipe` | PIPE-1；无内核 pipe | 后置（用户：clock 之后才到这类） | 后置 |
| STAT 不带 `ino` / 无动态 mount | FS-VFS Deferred | 协议追加须另立规格 | FS Deferred |

**仍后置（本批不碰）**：`&&`/`||`、内核 pipe、PS1、E4-②（BIN-LORE 直接取消槽预算）、W3 剩余、S3/N5/D60、CLOCK-3、kill、lore server、异构队列。

---

### Task STORE-DISK：lore 对象上 QEMU raw（状态=待 FS-FAT-W；用户 2026-08-19）

> 用户：「数据存储用 QEMU 挂 raw，类似 lorefs 读写。不要再从内存划区存文件。VFS 没起来时才用 ramfs 做 init。」

**Implementation Goal**：新 raw 镜像 `target/lore.img` + 第二块 virtio-blk（**写在 net 之后**，H `0x10008000` 必须仍命中）。`disk_id=2`。`lore-store` 增加块后端（`StoreBackend` 已是缝）：对象 get/put 走 blk 扇区，不再把用户文件内容放在 MM 3×2MiB RAM。工作集可以暂用现有堆，**权威副本在 raw**。lorefs 门面不动（仍 Dual / 树 CoW / 快照=分支）。

**Allowed Change Surface**：`lore-store` 后端；`service_store`；`service_blk` 第二 virtio；`blk_protocol` disk_id=2；`run.sh` raw 镜像 + 第二 `-device virtio-blk-device`（net 之后）；PLAN。不得动：syscall、内核、树格式、`TREE_MAGIC`、VERIFY lore 去重锚语义。

**Required Invariants**：E2b 去重/检出/分支证据仍成立（可迁「经 raw」）；H net 槽不碎；RAM disk **不再**承载文件；blktest 若仍用盘 0 须在规格里写明「只测块设备，不是文件」。

**Forbidden Simplifications**：把 raw 当第二个 FAT；把对象再镜像进 0x8A000000；改树格式。

**Dependencies**：FS-FAT-W（盘 1 写闸已开；本任务是盘 2）。

---

### Task BIN-LORE：`/bin` 投递改挂 lorefs（状态=实现完成 2026-08-19）

**Implementation Goal**：消灭 `/bin` cache 槽预算。`fatimg` 把 `BIN_APPS` 镜像写入 FAT `/bin/<name>`。`bin_fill` 改为 vfs READ `/disk/bin/<name>` → WRITE `/bin/<name>`（lorefs）。`BIN_APPS` 只留 tag+名（去 `va`）。run.sh 不再按 48KiB 槽打包 `0x89810000`。exec 仍 vfs READ `/bin/<cmd>`。populated 文案迁「from /disk/bin」。

**Allowed Change Surface**：`fatimg`；`bin_protocol`（去槽 VA）；`service_pm::bin_fill`；run.sh 打包段；`cmd_tests` 表；PLAN / COREUTILS 预算表。不得动：exec 协议、SHELL_PID、VERIFY J、syscall、内核。

**Required Invariants**：populated 35；`/bin/shell` boot；IMAGE 仍 ≤ 今日 `FS_CONTENT_MAX`（流式另立）；VERIFY 不跑 `/bin` 填充则零影响或判定迁「无槽」。

**Forbidden Simplifications**：把 `/bin` 改挂 ramfs 或只 PATH=`/disk/bin` 而不落 lorefs；顺手抬 `FS_CONTENT_MAX`。

**Dependencies**：FS-FAT-W。

**验证摘要（2026-08-19）**：host fatimg 递归 `--from-dir` + `fat32_format` 5/5；`BIN_APPS` 去 `va`；`IMAGE_CAP = FS_CONTENT_MAX`；run.sh 不再打 `0x89810000` 槽。**可见性（原文 `archive/原始设计文档.md`）**：物理挂载 = hivebase G 阶段；FS = USER/WORKSPACE tag；未指定且权限层未齐 → 默认都可见。B 映射 virtio MMIO；QueuePFN 首笔失败则 +`GUEST_OFFSET`（B GPA≠HPA）。**VERIFY 1/1** EXIT=0：A `FS fatfs RW ok`；B close-out `FS /bin populated: 35 commands (... from /disk/bin)` + `[B]sos:/>`。H `0x10008000` 不碎。

---

### Task SHELL-V：启动默认 `/bin/shell`（状态=待 BIN-LORE）

**Implementation Goal**：VERIFY 也走 `/bin/shell`（取消 AD-4 服务 shell 作 J 驱动）。J 判定迁到 app shell 输出。pid 10 / 退出级联不变。

**Allowed Change Surface**：`service_pm` VERIFY shell 相位；`service_shell` 可留作死代码或删启动；run.sh J 判定；`SHELL-APP.md` AD-4。不得动：syscall、内核、pid 10。

**Dependencies**：BIN-LORE（VERIFY 也要能读到 `/bin/shell`——或 VERIFY 仍走 cache 直到 BIN-LORE 合入）。

---

### Task M8-7：`/bin/printenv` + `[`（状态=待 BIN-LORE；用户批准 M8 续）

**Implementation Goal**：独立 `/bin/printenv`（消费 ENV-1 区；内建可留别名）。`[` 与 `test` 同语义，名作 argv[0]。`kill`/`date` **不**做（clock / ⑨）。

**Dependencies**：BIN-LORE（新命令不再占槽）。clock 之后才做 `date`/`touch -d`/`kill`。

---

### Task TERM-1：终端面取舍（ROADMAP 清单 ⑧；状态=评估落地——零新 syscall）

> `stty` / 规范终端模式面。当前 getchar=11 非阻塞单字符。行编辑已在 `/bin/shell` 内（Ctrl+A/E 等 + Tab）。

**Implementation Goal**：评估取舍并记录结论——**保持 shell 内编辑为唯一终端面**，不新 syscall、不新内核终端模式。`clear` 仍纯 app（ANSI）。

**Allowed Change Surface**：`docs/PLAN.md`；`crates/apps/ROADMAP.md` §4 ⑧。不得动：syscall 0–12、shared、内核、hivebase。

**Required Invariants**：getchar 11 / NoData 语义不变；VERIFY 服务 shell 不动。

**Deferred**：规范 termios/stty（trigger=应用需要查询/设置模式）；历史联动。

### Task RESULT-1：退出码通道（ROADMAP 清单 ⑤ 起步；状态=实现完成 2026-08-18）

> D52 第三层已写 GO/RESULT，M1 起 RESULT 对 `/bin` 退出码 Deferred。`exit_protocol` 现无状态字节；shell 前台只 `probe_exit`（InvalidPid）。不改 syscall 0–12。**不**做 `&&`/`||` 语法、不做内核 exit 带码、不改 D52④ PATH。⑤ 与 ⑥ 不同：本项不修订 PATH/argv 环境区。

**Implementation Goal**：`exit_protocol` 载荷 `[4..8]`=status u32（0=成功，非 0=失败；缺省 0 兼容旧客户端）→ pm 记下最近一次 **CMD_EXEC 子进程** 的 status → shell `probe_exit` 之后经既有 pm 回复或死亡/退出路径读到该值并保存（供后续 `&&`/`||`）。VERIFY 服务 shell 不消费。零新 syscall。

**Allowed Change Surface**：`apps::cmd::exit_protocol`（可选 status）；各 `/bin` 可分批改失败路径为非 0（本项至少 echo 成功=0 + 一条失败命令）；`service_pm` 记录 last-exec-status；`apps/bin/shell.rs` 收码；`docs/PLAN.md`；`ROADMAP.md` §4 ⑤。不得动：syscall、shared Error 0–7、内核 exit、VERIFY J 判定文案、D52④。

**Required Invariants**：旧 `exit_protocol()` = status 0；协议退出仍撤销 watch（零死亡记录）；区块/槽账不变；VERIFY 逐字。

**Authorized Complexity**：payload 4 字节 + pm 一个 u32 字段 + shell 一个 last_status。无新命令号（走 exit_request 既有命令）。

**Forbidden Simplifications**：用打印字符串冒充退出码；改内核 process_exit ABI；顺手做管道/env。

**Dependencies And Ownership**：apps + service_pm。若被迫加 syscall 或改内核 exit → 停止。

**Verification Tier**：host 不覆盖 ecall。QEMU `'D'`：成功命令后 last_status=0；一条失败路径（ENOENT/usage）非 0。VERIFY 1/1。

**Deferred**：`&&`/`||` 语法；`test`/`[`（M8）；内核 exit 带码。

**Reject Conditions**：需改 syscall/shared/内核；VERIFY 漂移且无法归因。

**验证摘要（2026-08-18）**：host apps 33+6。QEMU `'D'` 短链：`echo hi` → `last_status 0`；`wc /nosuchfile` → ENOENT + `last_status 1`；exit protocol pid 10。**VERIFY 1/1 EXIT=0**（一次 FS_WRITE 切行重试，既有病类）。实现：`exit_protocol()`=`status 0`；`exit_protocol_status` 写 `[4..8]`；pm 仅当 sender==M2_EXEC_PID 写入 `SHELL_W+LAST_STATUS_OFF`（0x13FF8）；F1b 写 255；shell `probe_exit` 后读并 `'D'` 打印；cat/wc 失败路径 status 1。无新命令号、无内核改动。

### Task ENV-1：环境变量 + 动态 PATH（ROADMAP 清单 ⑥；状态=实现完成 2026-08-18）

> 用户 2026-08-18：「④⑥ 都需要做」。D52④「PATH 固定 `/bin`」修订为本项：默认仍 `/bin`，可 `export PATH=` 覆盖。不新 syscall。printenv/export/unset = **shell 内建**（不新 /bin 命令）。

**Implementation Goal**：env 区 `ENV_OFF=0x20000`（|count u32|`KEY=VAL\0`…，≤1KiB、≤16 条）。shell 维护 env（默认 `PATH=/bin`）；`$VAR`/`${VAR}` 展开；`export`/`unset`/`printenv`；CMD_EXEC `[16..20]=env_len` `[20..24]=env_off`，pm 写入子进程镜像块 `ENV_OFF`。PATH 查找按 `:` 分段 STAT。

**Allowed Change Surface**：`apps::cmd`（env/expand/path_next + 单测）；`shell.rs` 内建；`service_pm` handle_exec 写 env；`shell_protocol`/`bin_protocol` 常量；`run.sh`/`normal_retry.sh` `'D'` 注入与判定；PLAN/ROADMAP。不得动：syscall 0–12、内核、VERIFY J 文案。

**Required Invariants**：未 export 时 PATH 仍 `/bin`（既有 exec 链零回归）；env 缺省 count=0 兼容旧客户端；区块账不变。

**Verification Tier**：host cmd 单测 + QEMU `'D'`：`export FOO=hi` / `printenv FOO` / `echo $FOO` / PATH 仍能 exec。VERIFY 1/1。

**Deferred**：PS1；`/bin/printenv` 独立命令（M8）。

**验证摘要（2026-08-18）**：host apps 35+6。QEMU `'D'` attempt-2：`export FOO=envok1` → `export ok`；`printenv FOO` → `envok1`；`echo $FOO` → `echo: argc=1 argv[1]=envok1`；既有 `/bin` PATH exec 不回归。**VERIFY 1/1**（一次 FS_WRITE 切行重试）。实现：env 区 `ENV_OFF`；shell 内建 + `$VAR` 展开；CMD_EXEC 传 env；PATH `:` STAT（查找写 NUL，防 `/bin/write` 尾污染 `/bin/catte`）。E4 ①b：槽/STORE_IO 48KiB（shell 36736 > 旧 IMAGE_CAP 32248）。

### Task PIPE-1：管道与重定向（ROADMAP 清单 ④；状态=实现完成 2026-08-18）

> 用户 2026-08-18 同期批准。POC 不做内核 fd/pipe syscall（40B IPC 不能流式；无 fd 表）。**stdout 抽象** = W 块捕获区（GO flag）；`>`/`>>` = 捕获后 vfs WRITE/APPEND；`|` = 捕获写入 `/tmp/.pipe` 再作为下一命令文件参数（顺序交接）；`<` = 把文件路径并入 argv。ceiling = 无并发生产者/消费者。upgrade = 内核 pipe syscall + stdin 读。

**Implementation Goal**：shell 解析 `|` `>` `>>` `<`（host 可测）；CMD_EXEC `[24..28]=flags` bit0=捕获；pm 在 W 块 `STDOUT_OFF` 置 flag，退出前拷到 shell `PIPE_BUF_OFF`；apps `console` 在 flag=1 时 putchar 进捕获区（不打 UART）。最多 3 段管道。

**Allowed Change Surface**：`apps::cmd` parse_stages；`shell.rs` 分发；`service_pm` handle_exec/exec_freed/GO flags；`sos_services::console` 捕获钩子；`apps::client::wait_go`；判定与注入；PLAN/ROADMAP。不得动：syscall 0–12、内核、VERIFY J。

**Required Invariants**：无重定向时 putchar 仍 UART；捕获不碰 AD-3 `.text`（区在 0x22000+）；VERIFY 服务 shell 零消费。

**Verification Tier**：host parse 单测 + QEMU `'D'`：`echo hi > /tmp/o` + `cat /tmp/o`；`echo hi | wc -l`。VERIFY 1/1。

**Deferred**：内核 pipe；并发流；stderr；`2>`。

**验证摘要（2026-08-18）**：host parse 单测。QEMU `'D'` 同轮：`echo redir > /tmp/o` + `cat /tmp/o -> 27 bytes`；`echo piped | wc -l` → `/tmp/.pipe` 27B + `wc /tmp/.pipe -> 1 lines`。**VERIFY 1/1**。实现：`split_pipes`/`strip_redir`；GO bit0 捕获；pm 拷 W `STDOUT_OFF` → shell `PIPE_BUF_OFF`；`>`/`>>` = vfs WRITE/APPEND。无内核 pipe。

### Task MEM：系统内存管理（摆脱写死配额；状态=MEM-8 完成 2026-08-18）

> 用户 2026-08-18：「转向丰富系统本身，比如系统内存管理，参考 microsoft/mimalloc，比如 workspace 的内存动态分配，逐步摆脱写死的依赖。」**不是**把 mimalloc 15k LOC 搬进 no_std。参考的是 size-class + 空闲链表，落到 ScriptOS 的两层：① caller arena 上的堆库（替换日后服务里的写死缓冲）；② workspace HPA 区域可增长（B2 静态 2MiB 配额的第一刀动态化 = E1/W3 配额调整的起步）。

### Task MEM-1：size-class 堆 + workspace grow（状态=实现完成 2026-08-18）

**Implementation Goal**：① `crates/mem`：`no_std`、零依赖、caller 提供 arena；size class 16..=1024 + 大对象 bump/first-fit；8 字节头；host 单测覆盖复用/OOM/double-free。② syscall 12 **op 7 `WS_OP_GROW`**：a1=id、a2=额外 2MiB 单位数（≥1）；只吃紧邻空闲记录 + 追加恒等映射；id 0/1 拒；回复 data=新 size 字节。create 默认仍 2MiB（W1 复用 start HPA 不变量）。`/bin/ws grow <id> <n>`。

**Allowed Change Surface**：`crates/mem/**`；根 `Cargo.toml` 成员；`shared` 只追加 `WS_OP_GROW=7` + a2 例外说明（op 0–6 仍必须 0）；hivebase `alloc::region_grow` / `mmu::extend_identity_map` / `workspace::ws_grow`；sos-kernel trap 白名单 0..7 且 op 7 转发 a2；`apps` `ws.rs`/`ws_sub_op`/单测；`run.sh`/`normal_retry.sh` 判定与注入；PLAN/ARCHITECTURE/crates/README/ROADMAP quota 行。不得动：create 默认 2MiB、VERIFY J 文案、W1 region 起点 `0x8e200000`、syscall 0–11、D58 以外的 sos-kernel 行为（本项只动 syscall 12 转发面）。

**Required Invariants**：op 0–6 + a2=0 逐字；VERIFY ws_scenario 不调 grow；destroy→create 仍落 `0x8e200000`；VERIFY `-smp 1` 逐字。

**Authorized Complexity**：heap ~200 行 + grow 一条相邻扩展。无 mimalloc 页堆/TLS/mmap。无 coalesce。

**Forbidden Simplifications**：把 mimalloc 源码 vendor 进来；grow 搬迁 guest；改 create 默认大小；顺手做 MM 区块动态化 / 服务堆接入（MEM-2）。

**Dependencies And Ownership**：堆库 = `mem`；grow 语义 = hivebase（D28）；契约追加 = shared / sos-kernel 转发。若被迫新 syscall 编号 → 停止。

**Verification Tier**：host `cargo test -p mem` + `cargo test -p apps`（ws grow 映射）。QEMU `'D'`：`ws grow 2 1` → HS `size 4 MiB` + app `grew id 2`；既有 W1 复用/restart 不回归。VERIFY 1/1。

**Deferred**：MEM-2 把服务写死缓冲迁到 `mem` 堆；64 KiB page heap / 多 hart shard；grow 非相邻 / shrink / W3 完整配额查询；id 0/1 资源升级（E1 sudo 式鉴权）。

**Reject Conditions**：vendor mimalloc；VERIFY 漂移且无法归因；create 默认不再 2MiB 导致 W1 复用锚点失效。

**验证摘要（2026-08-18）**：host `cargo test -p mem` **10/10**（class 复用/跨 class 不串/大对象/OOM/double-free）。apps `--lib --tests` **38+6**（`ws_sub_op("grow")`）。交叉 boot/hivebase/sos-kernel/sos-services/apps 零警零错。QEMU **`'D'` attempt-1**：HS `[hivebase] ws op: grow -> ws id 2, region 0x000000008e200000 size 4 MiB` + app `ws: grew id 2, size 4 MiB`；随后 create 仍 `0x8e200000..0x8e400000 (2 MiB)`（W1 复用起点）。**VERIFY 1/1 EXIT=0**（ws_scenario 不调 grow）。实现：`crates/mem` caller arena；`region_grow` 只吃紧邻空闲；syscall 12 op 7 转发 a2；id 0/1 拒。非 mimalloc 移植。

### Task MEM-2：服务 bump 堆改为 size-class 回收（状态=实现完成 2026-08-18）

> MEM-1 Deferred「把服务写死缓冲迁到 mem 堆」。实证痛点已在册：`BumpAllocator` 只分配不释放 → NORMAL 会话 ~30KB/exec 泄漏，HEAP_SIZE 1MiB→1.75MiB 是扩容补丁不是回收。store/vfs 的 `#[global_allocator]` 是系统里唯一的通用堆。

**Implementation Goal**：`sos-services::bump` 同一 1.75MiB `.bss` arena 上改走 `mem::Heap`；`dealloc` 按 class / 大对象链表回收。`HEAP_SIZE` 与槽位账不动。`mem` 头改 16 字节，payload 16 对齐（`GlobalAlloc`）。tmpfs 8KiB first-fit **不动**（ENOSPC 契约）。零新 syscall。

**Allowed Change Surface**：`crates/mem`（头 16B / 对齐，host 测同步）；`sos-services` `bump` 模块 + `Cargo.toml` 加 `mem`；store/vfs 头注释；PLAN / `mem/README.md` / crates/README。不得动：HEAP_SIZE、tmpfs、syscall、VERIFY J 文案、W 块 offset、hivebase grow。

**Required Invariants**：store/vfs 仍各有独立 1.75MiB `.bss` 堆；镜像 NOBITS 堆不进平铺文件；vfs 平铺 < 256KiB；E2b checkout / `'D'` 长会话不 OOM。

**Authorized Complexity**：GlobalAlloc 薄封装 + 头 16B。不引入锁、不缩堆、不改 lore-store。

**Forbidden Simplifications**：继续只扩 HEAP_SIZE；vendor mimalloc；顺手改 tmpfs / MM 区块池。

**Dependencies And Ownership**：堆语义 = `mem`；接入 = sos-services bump。若被迫改 syscall / 区块账 → 停止。

**Verification Tier**：host `mem` + sos-services bump 复用单测。VERIFY 1/1（E2b 物化回收后仍过）。`'D'` 1/1（原泄漏会话）。

**Deferred**：缩 HEAP_SIZE；tmpfs 迁 heap；W 块 offset 动态化；64KiB page heap。

**Reject Conditions**：VERIFY 漂移且无法归因；vfs 镜像 ≥256KiB；会话 OOM。

**验证摘要（2026-08-18）**：host `mem` 10/10 + sos-services lib **21/21**（+2 recycle）。交叉 store 54272 / vfs 82032（<256KiB）。QEMU **`'D'` attempt-5**（前 4 次 = 既有 UART 吞首字节 / rotate 切行 / 注入漏命令，非堆损坏；第 5 次全序列含 grow 4MiB）。**VERIFY 1/1**（两次 FS_WRITE 授权行 rotate 切行重试，既有病类）。实现：同一 1.75MiB `.bss` arena + `mem::Heap`；`dealloc` 回收；头 16B。tmpfs / HEAP_SIZE / 槽账不动。

### Task MEM-3：撤销 N3 泄漏扩容（HEAP_SIZE 1.75→1MiB；状态=实现完成 2026-08-18）

> MEM-2 Deferred 首项。1.75MiB 是 bump 不回收时的累计补丁（~30KB/exec × 会话）。回收后活对象峰值应按 E2b 原论证回到 1MiB（256KiB 物化 + 元数据；顺序 checkout 复用同一大块）。

**Implementation Goal**：`HEAP_SIZE = 0x10_0000`（1MiB）。槽位账改写：store/vfs 2MiB 块内 镜像+1MiB 堆+64KiB 栈。tmpfs / syscall / VERIFY J 不动。OOM = 既有 null→alloc panic，可观察。

**Allowed Change Surface**：`sos-services` `bump::HEAP_SIZE` + 头注释；store/vfs 注释；`mem/README` 消费者行；PLAN / crates/README / 状态表。不得动：tmpfs、syscall、grow、W 块 offset。

**Required Invariants**：E2b checkout 不 OOM；`'D'` 长会话不 OOM；vfs 平铺仍 <256KiB；.bss NOBITS。

**Authorized Complexity**：改一个常量。禁止顺手做水位打印改既有判定行。

**Forbidden Simplifications**：留 1.75「以防万一」；缩到 1MiB 以下无峰值证据。

**Verification Tier**：host pin `HEAP_SIZE==1MiB`。VERIFY 1/1。`'D'` 1/1。失败 = store/vfs alloc panic。

**Deferred**：再缩；tmpfs 迁堆；W 块 offset。

**Reject Conditions**：E2b/`'D'` OOM；VERIFY 漂移且无法归因。

**验证摘要（2026-08-18）**：host sos-services lib **20/20**（回收+对齐+`HEAP_SIZE==1MiB` 合成一条，避 static 并行互踩）。交叉 store/vfs 镜像尺寸未变（NOBITS）。QEMU **`'D'` attempt-2**（attempt-1 help 行注入漏，既有 UART 病类）零 PANIC / 零 alloc OOM + grow 4MiB。**VERIFY 1/1 EXIT=0** attempt-1。1.75MiB 泄漏补丁已撤销。

### Task MEM-4：tmpfs 内容区改走 `mem::Heap`（状态=实现完成 2026-08-18）

> MEM-3 Deferred「tmpfs 迁堆」。`/tmp` 另有一套 first-fit + 16 槽空闲表（表满则泄漏）。与 store/vfs 通用堆重复。8KiB 上限是 VERIFY ENOSPC 契约（写 12000B），不能并进 1MiB 通用堆。

**Implementation Goal**：同一 8KiB `.bss` arena 上 `mem::Heap`。`tmpfs_alloc`/`tmpfs_free` 改 heap；删 cursor + free 表。节点仍存 arena 内 payload 偏移 + len（len=0 无块）。ENOSPC 文案 `tmpfs write ENOSPC: arena` 逐字。零新 syscall。

**Allowed Change Surface**：`service_vfs.rs` tmpfs 分配面 + 头注释；`mem/README` 消费者；PLAN / 状态表。不得动：`TMPFS_ARENA=8KiB`、ENOSPC 判定锚点、通用 `HEAP_SIZE`、syscall、lorefs。

**Required Invariants**：写 12000B → 同一 ENOSPC 行；`/tmp/note.txt` 小文件 roundtrip；inode 64 上限不动。

**Authorized Complexity**：换分配器，不改 vfs 协议。

**Forbidden Simplifications**：并进 1MiB 通用堆（会破坏 8KiB ENOSPC）；留 first-fit 双轨。

**Verification Tier**：VERIFY 1/1（ENOSPC 锚点）。`'D'` `/tmp` 命令不回归。

**Deferred**：W 块 offset；64KiB page heap；再缩 1MiB。

**Reject Conditions**：ENOSPC 行消失或改文案；小文件写坏。

**验证摘要（2026-08-18）**：交叉 vfs 82032 未涨。VERIFY 先 0/1（FS_WRITE 授权行 rotate 切，既有病类；日志已有 `tmpfs write ENOSPC: arena (8192B)` + `FS tmpfs roundtrip ok`）→ 重试 **1/1 EXIT=0**。`'D'` attempt-1 全过。删 first-fit/空闲表；8KiB 独立 Heap，不并进 1MiB 通用堆。

### Task MEM-5：workspace 配额查询（W3 查询面起步；状态=实现完成 2026-08-18）

> grow（MEM-1）能扩，status 只回 `region_start`。把 size 塞进 status 的 `data>>8` 会污染 W1 的 `0x8e200000` 锚点。独立 op 8。

**Implementation Goal**：syscall 12 **op 8 `WS_OP_QUOTA`**：a1=id、a2=0；成功 data=region_size 字节。id 0/1 可查（32MiB 预留）。`/bin/ws quota <id>`。grow 后注入 `ws quota 2` → 4 MiB。

**Allowed Change Surface**：shared 只追加 `WS_OP_QUOTA=8`；内核白名单 0..8（op 8 的 a2 必须 0）；hivebase `ws_quota`；apps `ws.rs`/`ws_sub_op`/单测；inject/判定；PLAN/ROADMAP quota 行。不得动：status 打包、create 2MiB、VERIFY J。

**Required Invariants**：status `data>>8` 仍是 start；op 0–6 a2=0；op 7 a2≥1。

**Authorized Complexity**：一查 size，不改配额策略、不做 shrink。

**Forbidden Simplifications**：改 status 位布局冒充查询。

**Verification Tier**：host `ws_sub_op("quota")`。`'D'`：HS + app `size 4 MiB`。VERIFY 1/1（ws_scenario 不调 op 8）。

**Deferred**：shrink；非相邻 grow；W3 共享 cache 目录化。

**Reject Conditions**：W1 region 锚点漂移；VERIFY 因 op 白名单回归。

**验证摘要（2026-08-18）**：host apps `--lib --tests` **38+6**（`ws_sub_op("quota")`）。交叉 boot/hivebase/sos-kernel/apps 零警零错。QEMU **`'D'` attempt-1**：HS `[hivebase] ws op: quota -> ws id 2, size 4 MiB` + app `ws: id 2, size 4 MiB`；grow 4 MiB；随后 create 仍 `0x8e200000..0x8e400000 (2 MiB)`。**VERIFY 1/1 EXIT=0**（ws_scenario 不调 op 8）。独立 op 8，status `data>>8` 仍是 start。

### Task MEM-6：workspace shrink（W3 调整面对偶；状态=实现完成 2026-08-18）

> grow 能扩不能还。查询面（MEM-5）已能读 size。缩回高地址 2MiB 单位，把余量还进 first-fit。不搬迁、不合并不相邻。

**Implementation Goal**：syscall 12 **op 9 `WS_OP_SHRINK`**：a1=id、a2=单位数（≥1）；只削高地址；剩余必须 ≥2MiB；id 0/1 拒。还记录：紧邻空闲则向下延伸，否则新空闲槽。清高地址恒等 PTE + `hfence.gvma`。成功 data=新 size 字节。`/bin/ws shrink <id> <n>`。grow 后 `ws shrink 2 1` → 2 MiB，再 `ws quota 2` → 2 MiB。

**Allowed Change Surface**：shared 只追加 `WS_OP_SHRINK=9`；内核白名单 0..9（op 7/9 的 a2≥1）；hivebase `region_shrink` / `shrink_identity_map` / `ws_shrink`；apps `ws.rs`/`ws_sub_op`/单测；inject/判定；PLAN/ROADMAP/ARCHITECTURE。不得动：status 打包、create 2MiB、VERIFY J。

**Required Invariants**：status `data>>8` 仍是 start；op 0–6/8 a2=0；op 7/9 a2≥1；destroy→create 仍 `0x8e200000`。

**Authorized Complexity**：grow 的逆：削高地址 + 还一条空闲。不 coalesce 非相邻、不缩 0/1、不改 create 默认。

**Forbidden Simplifications**：只改记账不清 PTE（guest 仍能摸已还页）；缩到 2MiB 以下（探针在起点）。

**Verification Tier**：host `ws_sub_op("shrink")`。`'D'`：HS + app shrink `size 2 MiB` + 二次 quota `size 2 MiB`。VERIFY 1/1。

**Deferred**：非相邻 grow；W3 共享 cache 目录化；id 0/1 sudo。

**Reject Conditions**：W1 region 锚点漂移；VERIFY 因 op 白名单回归；shrink 后 create 不再 2MiB 起点。

**验证摘要（2026-08-18）**：host apps `--lib --tests` **38+6**（`ws_sub_op("shrink")`）。交叉 boot/hivebase/sos-kernel/apps 零警零错。QEMU **`'D'` attempt-1**：grow 4 MiB → quota 4 → shrink 2 → quota 2；HS `shrink -> ws id 2, region 0x000000008e200000 size 2 MiB` + app `ws: shrunk id 2, size 2 MiB`；随后 create 仍 `0x8e200000..0x8e400000 (2 MiB)`。**VERIFY 1/1 EXIT=0**。只削高地址 + 清 PTE；id 0/1 / 剩余 <2MiB 拒。

### Task MEM-7：相邻空闲合并（堆大对象 + HPA 记录；状态=实现完成 2026-08-18）

> grow/shrink 之后 destroy 会留下两条紧邻空闲（2MiB + 余量）。32 槽不合并会把 first-fit 写死耗尽。`mem::Heap` 大对象同样 first-fit 不合并且无法拼回更大块。mimalloc 的下一刀是 coalesce，不是 page heap。

**Implementation Goal**：① `mem::Heap` 大对象 free 后合并地址相邻块（`A.end == B.start`，吞掉被并块的 16B 头）。size-class 链不动。host 单测：两块 large 释放后再申请大于单块的 size 成功。② hivebase `region_free`/`region_shrink` 后合并紧邻空闲记录。destroy→create 仍 `0x8e200000`。零新 syscall。

**Allowed Change Surface**：`crates/mem`（large 链 + host 测）；hivebase `alloc.rs`（`coalesce_free`）+ 可选 HS 诊断行；PLAN / `mem/README` / crates/README / 状态表。不得动：create 2MiB、status 打包、syscall 白名单、VERIFY J 文案。

**Required Invariants**：W1 复用起点；class 复用指针不变；double-free 仍 no-op。

**Authorized Complexity**：free 后扫一遍合并。不 split large、不做 64KiB page heap、不合并不相邻。

**Forbidden Simplifications**：只改注释宣称「会合并」；改 first-fit 成 best-fit。

**Verification Tier**：host `cargo test -p mem`（+coalesce）。`'D'`：shrink+destroy 后 HS coalesce 行 + create 仍 `0x8e200000`。VERIFY 1/1。

**Deferred**：64KiB page heap；非相邻 grow；W3 共享 cache 目录化；id 0/1 sudo；W 块 offset。

**Reject Conditions**：W1 锚点漂移；class 跨档复用；VERIFY 漂移且无法归因。

**验证摘要（2026-08-18）**：host `cargo test -p mem` **11/11**（+`large_adjacent_free_coalesces`）。交叉 boot/hivebase/sos-services 零警零错。QEMU **`'D'` attempt-3**（前 2 次 = 既有 UART 吞 argv / B mkdir 注入漏，非分配器）；HS `region coalesce: 1 merge(s), largest free 28 MiB @ 0x8e200000` ×3 + create 仍 `0x8e200000`。**VERIFY 1/1**（先 0/1 FS_WRITE 授权行 rotate 切，既有病类；日志已有 coalesce + W1 复用）。size-class 链不动；大对象 / HPA 只并 `A.end==B.start`。

### Task MEM-8：64KiB page heap（第一刀；状态=实现完成 2026-08-18）

> MEM-7 Deferred 首项。class 链占满 arena 后，另一 class / 大对象无法复用那片地址。mimalloc 把 arena 切成 64KiB 页，页空则整页还给别的 class。不是 TLS/mmap，不是 vendor。

**Implementation Goal**：`mem::Heap` 按页记账。`PAGE=64KiB`；arena &lt; 64KiB（tmpfs 8KiB、host 小测）= 单页，class+large 仍共一个 bump。arena ≥ 128KiB：class 页从低地址长，large 从高地址长。页 `live==0` 时摘掉该页上的 class 空闲链并回收。store/vfs 1MiB = 16 页。零新 syscall。

**Allowed Change Surface**：`crates/mem`（Heap + host 测）；`mem/README`；PLAN / crates/README / 状态表。不得动：HEAP_SIZE、tmpfs 8KiB、syscall、hivebase、VERIFY J。

**Required Invariants**：8KiB ENOSPC 仍触发；1MiB 堆 E2b/`'D'` 不 OOM；class 复用（页未空时）指针不变；double-free 仍 no-op。

**Authorized Complexity**：页 live + 回收位图。不 per-page 独立 class 链表（沿用全局 class 链，回收时摘节点）。无 TLS。

**Forbidden Simplifications**：小 arena 也强制 64KiB（会弄死 tmpfs）；空页不摘链就回收（UAF）。

**Verification Tier**：host `cargo test -p mem`（+空页换 class）。VERIFY 1/1。`'D'` 1/1 零 alloc OOM。

**Deferred**：多 hart shard；非相邻 grow；W3 共享 cache；id 0/1 sudo；W 块 offset。

**Reject Conditions**：tmpfs ENOSPC 消失；store/vfs OOM；VERIFY 漂移且无法归因。

**验证摘要（2026-08-18）**：host `cargo test -p mem` **13/13**。QEMU **VERIFY 1/1 EXIT=0**。**`'D'` attempt-1**：populated 30 + 全序列 + 零 `out of memory`/`heap exhausted`。store/vfs 1MiB 页堆扛住长会话。

### Task MEM-9：store/vfs 堆 +1 页（M8-5 触发；状态=实现完成 2026-08-18）

> M8-5 第 33 槽 `/bin/dd` 后 `'D'` 两次在 switch-0 后 `ls` 命中 `service-store PANIC: library/alloc/src/alloc.rs:437`。M8-4（32 槽）同序列 attempt-1 过。触发 = 33 份 lorefs `/bin` 物化 + 长会话 checkout 把 16×64KiB 页顶满（MEM-8 空页才回收）。不是新泄漏补丁，是容量 +1 页。

**Implementation Goal**：`HEAP_SIZE` 1MiB → 1MiB+64KiB（17 页）。2MiB 服务块账仍成立（镜像 + 堆 + 64KiB 栈 < 2MiB）。tmpfs 8KiB / syscall / VERIFY J 不动。

**Allowed Change Surface**：`sos-services` `bump::HEAP_SIZE` + 注释 + host pin；store/vfs 注释；PLAN / 状态表。不得动 tmpfs、syscall、内核、hivebase。

**Required Invariants**：host pin 新值；M8-5 `'D'` 零 alloc panic；VERIFY 1/1。

**Authorized Complexity**：常量 +1 页。不改分配器。

**Forbidden Simplifications**：回到 1.75MiB；顺手改 tmpfs。

**Verification Tier**：host `HEAP_SIZE==0x110000`。VERIFY 1/1。`'D'` 1/1 含 dd 证据、零 store PANIC。

**Deferred**：页内整理；按对象 GC lore 中间树。

**Reject Conditions**：tmpfs ENOSPC 消失；VERIFY 漂移。

**验证摘要（2026-08-18）**：host pin `HEAP_SIZE==0x110000` + sos-services 20/20。**VERIFY 1/1**。**`'D'` attempt-1** 零 store PANIC + M8-5 dd 证据。2MiB 块账仍成立。

### Task MEM-10：store/vfs 堆再 +1 页（M8-6 触发；状态=实现完成 2026-08-18）

> M8-6 第 35 槽后 `'D'` 再次 `service-store PANIC: library/alloc/src/alloc.rs:437`。`tr`/`cut` 本身已出证据。同 MEM-9：容量 +1 页，不是泄漏补丁。

**Implementation Goal**：`HEAP_SIZE` 1MiB+64KiB → 1MiB+128KiB（18 页）。2MiB 服务块账仍成立。tmpfs / syscall / VERIFY J 不动。

**Allowed Change Surface**：`bump::HEAP_SIZE` + 注释 + host pin；store/vfs 注释；PLAN / 状态表。不得动 tmpfs、syscall、内核。

**Required Invariants**：host pin `0x120000`；`'D'` 零 store PANIC；VERIFY 1/1。

**Authorized Complexity**：常量 +1 页。

**Forbidden Simplifications**：回到 1.75MiB。

**Verification Tier**：host pin。VERIFY 1/1。`'D'` 含 tr/cut + 零 PANIC。

**Reject Conditions**：tmpfs ENOSPC 消失；VERIFY 漂移。

**验证摘要（2026-08-18）**：host pin `HEAP_SIZE==0x120000`。**`'D'` attempt-2** 零 store PANIC。2MiB 块账仍成立。

### Task PT：页表与物理内存所有权（D65；状态=PT-5 实现完成 2026-08-18）

> 用户 2026-08-18：「QEMU 只指定给多少硬件内存，ScriptOS 自行把内存管理起来，包括起始虚拟地址和物理地址的页表转换。结合 Tolaria 页表资料与本架构，设计独有页表管理，登记 PLAN/架构，分批实现。」权威设计 = `ARCHITECTURE.md` §2.10 + D65。本系列是那份设计的任务拆分。**不是** Linux mm 移植，**不是** 影子页表。

### Task PT-1：发现硬件 RAM（状态=实现完成 2026-08-18）

**Implementation Goal**：从 rustsbi 交给 payload 的 opaque（FDT）解析 `/memory` `reg`；失败则试 `0x80070000`（本固件实测 DTB 落点）；再失败则 fallback `0x80000000`+256MiB 并打标。打印 `[hivebase] PT-1 ram: 0x…0x… (N MiB) via dtb|fallback`。与现行 `REGION_ALLOC_*` 对照一行（覆盖/不足）。**零改映射**。

**Allowed Change Surface**：boot 把 a1 传给 hivebase；`hivebase` 新 `ram.rs` + `start` 调用；run.sh 存在性判定；PLAN/ARCHITECTURE。不得动：alloc 记录、hgatp、satp、syscall、VERIFY J 文案。

**Required Invariants**：现行 `region allocator:` 行仍打印原区间；B2/W1 HPA 锚点不动。

**Authorized Complexity**：最小 FDT walker（magic + struct + `#address-cells`/`#size-cells` + `device_type=memory` 的 `reg`）。无通用 DTB 库。

**Forbidden Simplifications**：把 `-m 256M` 再写死一遍当「发现」；PT-1 就改映射。

**Verification Tier**：VERIFY + `'D'` 见 `PT-1 ram:` 且含 `256 MiB`。既有判定不回归。

**Deferred**：帧池（PT-2）；动态 G 阶段（PT-3）；PT 页从帧池出（PT-4）；MM 去 HPA 常量（PT-5）。

**Reject Conditions**：改任何 PTE/REGION_*；VERIFY 因新行计数误伤（新行必须不撞既有锚点）。

**验证摘要（2026-08-18）**：QEMU **VERIFY 1/1 EXIT=0**。证据 `[hivebase] PT-1 ram: 0x80000000..0x90000000 (256 MiB) via dtb` + `PT-1 vs region: … covered`。opaque/a1 即 FDT（非 fallback）。零改映射。

### Task PT-2：HPA 帧池（状态=实现完成 2026-08-18；依赖 PT-1）

**Implementation Goal**：把 PT-1 发现的 RAM 切成 2MiB HPA 帧。登记 reserved：`[discovered.base, REGION_ALLOC_BASE)`（固件 / DTB / HS / PT 池 / guest A·B）、分配器范围内现行 in-use 装配区（内核 / B2 / cache / ramdisk / B-ramdisk / B-clone）、`[REGION_ALLOC_END, discovered.end)`。打印 `[hivebase] PT-2 frames: N total, R reserved, F free (2 MiB)`。自由帧计数可查。**hgatp 仍按今日静态表构建。region_alloc 记录不动。不发帧。**

**Allowed Change Surface**：hivebase 新 `frames.rs` + `start_with_dtb` 调用；run.sh 存在性判定；PLAN / ARCHITECTURE / crates/README。不得动：alloc 记录、hgatp、satp、syscall、VERIFY J 文案、`REGION_*`、W1 起点。

**Required Invariants**：`region allocator:` 行仍打印原区间；PT-1 行仍在；B2/W1 HPA 锚点不动。本批自由帧与 `region_alloc` 空闲同构（`-m 256M` 期望 128 total / 22 free）。

**Authorized Complexity**：静态 reserved 表，上限 512 帧（1 GiB）。无 buddy、无 `alloc_frame`。

**Forbidden Simplifications**：把帧数写死成 128 当「发现」；PT-2 就改 hgatp / 发帧；把 MMIO（非 RAM）算进帧池。

**Dependencies And Ownership**：RAM 窗口 = `ram.rs`；帧记账 = `frames.rs`；映射仍 = `mmu.rs` 静态表。

**Verification Tier**：VERIFY + `'D'` 见 `PT-2 frames:` 且含 `128 total`。既有判定不回归。

**Deferred**：`alloc_frame` / 非相邻 grow（PT-3）；PT 页从帧池出（PT-4）；MM 去 HPA 常量（PT-5）。

**Reject Conditions**：改任何 PTE / `REGION_*`；VERIFY 因新行误伤（新行不得撞既有锚点）。

**验证摘要（2026-08-18）**：QEMU **VERIFY 1/1 EXIT=0**。证据 `[hivebase] PT-2 frames: 128 total, 106 reserved, 22 free (2 MiB)`（与 `region_alloc` 空闲同构：16+28 MiB）。PT-1 `via dtb` 不回归；`region allocator: 0x84000000..0x8fe00000` 不动；hgatp 根仍 0x81000000 起静态池。零改映射、不发帧。

### Task PT-3：动态 guest G 阶段（状态=实现完成 2026-08-18；依赖 PT-2）

**Implementation Goal**：动态 ws 的 GPA 窗口保持连续；HPA 可散。grow 先吃紧邻（MEM-1 路径不回归），无紧邻则 `region_alloc` 取 2MiB 帧、按帧建 G 阶段叶（GPA ≠ HPA）+ `hfence.gvma`。shrink / destroy 按 GPA 高地址先还散帧。id 0/1 与 loader 区仍恒等。create 默认仍 2MiB、W1 起点 `0x8e200000` 不动。启动期打印帧池 alloc/free 复原 + scatter leaf 回读。

**Allowed Change Surface**：`frames.rs` alloc/free + 与 `region_*` 同步；`mmu.rs` `map_frame`/`unmap_frame`/`leaf_hpa`；`GuestContext` 尾部 `prefix_size`/`extra_*`；`workspace` grow/shrink；`lifecycle` destroy 还散帧；`start_with_dtb` 冒烟；run.sh 存在性判定；PLAN/ARCHITECTURE。不得动：syscall 0–12 编号、create 默认 2MiB、W1 起点、id 0/1 映射、内核 satp、VERIFY J 文案。

**Required Invariants**：相邻 grow 文案/4 MiB 不回归；destroy→create 仍 `0x8e200000`；id 0/1 拒 grow/shrink；VERIFY `-smp 1`。

**Authorized Complexity**：每 guest 最多 16 个散帧；`map_range` 已有 GPA≠HPA。无 buddy、不改 8 组 PT 池（PT-4）。

**Forbidden Simplifications**：搬 guest 拼 HPA；影子页表；PT-3 就改内核 satp / loader 恒等。

**Dependencies And Ownership**：HPA = 帧池 + region 记录同步；G 阶段叶 = hivebase mmu；策略仍在 MM。

**Verification Tier**：VERIFY 见 `PT-3 pool:` 复原 + `PT-3 pte:` scatter leaf。既有判定不回归。`'D'` 相邻 grow 4 MiB 不回归。

**Deferred**：create 整段改走帧池（仍 region first-fit，W1）；PT 页出帧池（PT-4）；MM 去 HPA 常量（PT-5）。

**Reject Conditions**：W1 起点漂移；id 0/1 被 grow；VERIFY 因新行误伤。

**验证摘要（2026-08-18）**：QEMU **VERIFY 1/1 EXIT=0**。证据 `PT-3 pool: alloc/free 2 MiB @ 0x84000000 (count restored)` + `PT-3 pte: GPA 0x8e200000 -> HPA 0x8e600000 (scatter leaf ok)`。PT-1/PT-2 不回归；W1/B2 锚点不动。grow 仍先紧邻，无邻则散帧 + `hfence.gvma`。id 0/1 恒等。

### Task PT-4：页表页出帧池（状态=实现完成 2026-08-18；依赖 PT-3）

**Implementation Goal**：8 组写死 PT 池退役。root/mid 改从一帧 2MiB slab 切 32KiB 组（Sv39x4 root 16KiB 对齐 + mid 4KiB，几何不变）。slab 落在已 reserved 的空闲帧 `0x81200000`（boot-land 空隙），**不** `alloc_frame` 抢 `0x84000000`（C/D / W1 first-fit 不变量）。容量 64 组。打印 `[hivebase] PT-4 slab: 0x…, 64 groups (2 MiB frame)`。`pt_alloc`/`pt_free` API 形状不变。

**Allowed Change Surface**：`alloc.rs` PT 池；`context.rs` slab 基址；`lib.rs` 打印 + 冒烟仍走 `pt_alloc`；run.sh 存在性判定；PLAN/ARCHITECTURE/crates/README。不得动：syscall、satp、create 默认 2MiB、W1 起点、id 0/1 映射、自由帧 22、`REGION_*`。

**Required Invariants**：PT-1/2/3 行仍在；C/D 仍 `0x84000000`；W1 仍 `0x8e200000`；配额「free 28 MiB」不回归；VERIFY `-smp 1`。

**Authorized Complexity**：一帧 64 槽 bitmap。不向自由池再要第二帧（耗尽仍 `OutOfPageTables`）。

**Forbidden Simplifications**：继续 8 组写死；从 first-fit 自由帧偷 slab 导致 W1 漂移。

**Dependencies And Ownership**：帧库存 = `frames.rs`；切组 = `alloc::pt_*`。guest 建表仍 `mmu.rs`。

**Verification Tier**：VERIFY 见 `PT-4 slab:` 且含 `64 groups`。既有判定不回归。

**Deferred**：多 slab / 自由帧扩 PT（trigger = 64 组不够）；PT-5 MM GPA。

**Reject Conditions**：C/D 或 W1 HPA 漂移；自由帧数不再 22；VERIFY 因新行误伤。

**验证摘要（2026-08-18）**：QEMU **VERIFY 1/1 EXIT=0**。证据 `PT-4 slab: 0x81200000, 64 groups (2 MiB frame)`。guest A hgatp root `0x81200000`（旧 8 组池 0x81000000 退役）。C/D 仍 `0x84000000`；配额 `free 28 MiB`；PT-2 仍 `22 free`。不抢 first-fit。

### Task PT-5：内核/MM 只谈 GPA 区块（状态=实现完成 2026-08-18；依赖 PT-3）

**Implementation Goal**：syscall 6 `map_block` a2、syscall 5 镜像源，对内核与 MM 都是 **GPA**（workspace 窗口），不是 HPA。恒等窗口下数值与今日相同。MM 区块池地址表与分配策略不动。打印 `[hivebase] PT-5: map_block a2 is GPA`。内核成功行 `-> GPA`。P1/F2 既有「HPA」证据行不动（G 阶段 GPA→HPA 仍正确）。

**Allowed Change Surface**：`shared` 契约注释；sos-kernel `map_block`/`create_process` 参数与校验名、trap 注释、成功行文案；sos-services syscall 封装 + `service_mm` 注释/内部名；hivebase 一行；run.sh 存在性判定；PLAN/ARCHITECTURE/crates/README。不得动：syscall 编号/布局、MM 池地址、P1.S 证据串、F2/W2 `GPA -> HPA` 行、4KiB、换出。

**Required Invariants**：I 判定 `map_block: pid 9, VA 0x40400000` 仍命中；C/D/`0x8e200000`/22 free；VERIFY `-smp 1`。

**Authorized Complexity**：改名 + 契约注释。不搬区块池、不改 satp 几何。

**Forbidden Simplifications**：把 G 阶段校验行改成 GPA=GPA；顺手 4KiB；改 MM 策略。

**Dependencies And Ownership**：契约 = shared；映射原语 = sos-kernel；策略 = MM。HPA 仍只在 HiveBase。

**Verification Tier**：VERIFY 见 `PT-5: map_block a2 is GPA` + 既有 I/F2 判定。数值不漂。

**Deferred**：散帧 workspace 上 MM 池不再写死 GPA 常量；4KiB；换出。

**Reject Conditions**：I/F2 锚点漂；MM 池地址变；VERIFY 因新行误伤。

**验证摘要（2026-08-18）**：QEMU **VERIFY 1/1 EXIT=0**（attempt-1 FS_WRITE 授权行轮转切行，retry 过）。证据 `PT-5: map_block a2 is GPA (workspace window)` + 内核 `map_block: … -> GPA 0x86800000`（数值与旧 HPA 常量同）。I `pid 9, VA 0x40400000` / F2 `GPA -> HPA` 不回归。MM 池地址不动。

### Task M 系列：最小系统——命令即二进制 + PATH + argv ABI（D52）
- **状态**：计划批准（2026-08-16 用户批准写入；依赖 FS-1）。**M1 完成（架构师 review 通过 2026-08-16：独立复验 NORMAL 1/1——`echo: argc=2 argv[1]=hello argv[2]=world` + `echo: argc=0` 证据行命中、三行断言与 FS 判定不回归、EXIT=0）**
- **D52 决策**（用户确认 2026-08-16）：①系统命令集独立为应用 crate `crates/apps/`（workspace 成员）；②`/bin` 文件格式 = sos 平铺映像（ELF 工具链 → objcopy，统一链接 VA 0x40000000 + entry 约定），**不做内核侧 ELF 解析**；wasm 双轨后置（ceiling=解释器 MVP import 面；trigger=协议 import ABI 覆盖命令需求；upgrade=/bin 双格式共存）；③argv 块进命令进程可写块固定 offset（零新 syscall，pm 填充）；④PATH = POC 固定 `/bin` 查找；⑤`cd`/`exit` 保留 shell 内建（cwd 是 shell 进程状态；exit 是 shell 生命周期）
- **ABI 三层**（M 系列的架构定位）：syscall 面（0–11 固化）→ 服务 IPC 协议（vfs/pm/store/…）→ 进程启动契约（链接 VA + 可写块 + GO/RESULT + 退出协议 + argv 块）。每个 /bin 命令 = 第三层的可执行体现，链接协议库演示一条完整 ABI 链
- **Task M1：argv ABI 与启动契约**：argv 块协议（argc + 指针数组 + 字符串区）；`apps::cmd` 模板库（argv volatile 解析 + pm 退出协议封装）；host 单测 + `echo` 带参数 QEMU 实测。RESULT 协议实际用途后移至 M2 判定需要时引入（Deferred——M1 的 app 输出证据行经控制台打印判定，不依赖 RESULT 载荷）
- **M1 验证摘要（真实 QEMU + host，2026-08-16，见本轮 Coder Result）**：VERIFY 1/1 全判定逐字回归（hello/crash 判定不动；j_prep 追加 echo 提交行，无既有判定漂移）+ EXIT=0 零 panic；NORMAL 管道注入 **3/3 连续全过（0 flake，无需重试）**——注入序列在 `run hello` 之前追加 `run echo`（零 argv 负向）与 `run echo hello world`（argv 正向，3s 间隔）：三行断言（N1）不回归 + FS 判定不回归 + 新判定「echo: argc=0」恰 1 +「echo: argc=2 argv[1]=hello argv[2]=world」恰 1（echo 输出由 argv 逐字节产生，禁止硬编码；echo 窗口实测 = 回显行 + 证据行 + 内核 death/err 保留行——NORMAL 全日志 [sos-services] 行保持 53 不增，echo app 协议步骤行全 quiet() 静默）+ SRST 退出码 0；host `cargo test -p apps`（argc/arg/边界/负向，10 条）全绿 + `cargo test -p lore-store` 12/12 不回归；构建五 crate + apps 零警零错
- **M1 实现补充事实（2026-08-16，coder 实测）**：① **argv 块协议常量与指针填充方式**：app 块 ARGV_OFF=0x1F000（VA 0x4001F000）、ARGV_MAX=1KiB、ARGC_MAX=16；布局 = |argc u32 LE|[argv[i] 绝对 VA u32 LE × argc]|字符串区 NUL 分隔|；pm 在 CMD_LAUNCH 之前写入（pm 根 APP_VA_PM+ARGV_OFF；checkout 只写 [0,len) 且 len ≤ 64KiB——两区不重叠，不变量 ⑤）；指针 = IMAGE_VA + ARGV_OFF + 头长(4+4·argc) + 字符串区累计 offset；argc=0 只写 4 字节头（`run hello`/`run crash` 不带 argv 行为逐字不变）；argv 源 = shell 可写块 SHELL_ARGV_OFF=0x1C000（VA 0x4041C000，FS-1 布局空闲区已核实）——数据面 shell 块 → pm → app 块，禁止 IPC 消息流冒充（invariant ⑦）② **apps/linker.ld 布局**：统一链接 VA 0x40000000；text/rodata/data/bss+16KiB 栈全压 0x40010000 以下（echo 实测栈顶 0x40005FF8）+ `ASSERT(_stack_top < BASE_ADDRESS + 0x1F000)` 链接期静态断言布局末端 < ARGV_OFF（不变量 ⑤）③ **apps::cmd 设计**：解析层经 `VaMem` trait 注入内存访问（目标 = RawVaMem 绝对 VA volatile 直读；host = 假块切片）——macOS 禁止 sub-4GiB 映射，真实内存无法承载 u32 VA 域，注入接缝使边界/NUL/UTF-8/成功 deref 全部在 host 真实执行（含 argc>16 钳制、指针越区/头内拒绝、未终止拒绝、非 UTF-8 拒绝、空串 roundtrip）；echo bin 双目标形态（riscv = no_std+no_main+entry.S；host = std main() 桩供 cargo test bin harness）④ **echo 镜像装配**：RAM disk 0x8A400000（vfs 0x8A200000 与 blktest 块 42 均无冲突），run.sh loader 装入 + 前置校验 < ECHO_LEN=64KiB（实测 5120B）；assembler j_prep 经内核共享中间表 U=1 RW 直读提交 store（HELLO 同款路径），ECHO_REV/WHICH_ECHO=2 新常量；launch 链全真实（store commit → checkout 物化 → process_create → argv 全链，invariant ⑧）⑤ **NORMAL 序列修改点**：注入序列 `ps` 之后、`run hello` 之前插入 `run echo`（sleep 3）与 `run echo hello world`（sleep 3）；run.sh NORMAL 判定追加两条计数恰 1 判定（argc=0 负向行 + argv 证据行）；N1 三行断言窗口不受影响（`run echo hello world` 回显行不含子串 "run hello"，且 awk 有 echo 排除）⑥ **apps 构建形态**：apps/.cargo/config.toml 不设 [build] target（host `cargo test -p apps` 保持可跑），riscv 构建 = 显式 `--target riscv64gc-unknown-none-elf` + [target.riscv64gc-unknown-none-elf] rustflags（-T apps/linker.ld + --oformat=binary + opt-level=2——riscv64 后端 O3 误编译病史同 sos-services 纪律）
- **M2 验证摘要（真实 QEMU + host，2026-08-16，见本轮 Coder Result）**：VERIFY **3/3** 全判定逐字回归（/bin 打包不触碰 VERIFY 判定；j_prep echo 提交行不回归）+ EXIT=0 零 panic；NORMAL 管道注入命令族全序列（echo hi/cd /tmp/mkdir demo/write note.txt hello/cat note.txt/ls/rm note.txt/ps/nosuchcmd/run echo/run echo hello world/run hello/snapshot s1/caps/blktest/run crash/rollback main/exit——非内建全经 /bin PATH exec）**4/4 连续全过（0 flake，终稿后无需重试）**：/bin 填充证据行 + exec 链证据行（exec /bin/ls -> pid 5——vfs READ→块→create→argv→W-map→GO）+ 迁移后 app 证据行（echo: argc=1 argv[1]=hi、mkdir /tmp/demo -> ok（shell 按 cwd 解析绝对路径证据）、write/cat/rm/ps/snapshot/rollback/caps/blktest 全行）+ nosuchcmd PATH 查找失败结构化负向 + run crash F1b 死亡接管（死亡记录 + pm 失效行 + 后续 rollback 仍执行）+ M1 argv 判定（argc=0/argc=2）不回归 + N1 run hello 三行断言与零洪水不回归 + 关断级联 + SRST 退出码 0；host `cargo test -p apps` 13/13 + `cargo test -p lore-store` 12/12 + sos-services lib 6/6（bin 表 2 + wasm 4）绿；五 crate + apps riscv 构建零警零错；12 镜像总字节 104312（每镜像 ≤ 15872 FS_CONTENT_MAX + 4KiB 槽 196608B 打包 ≤ hello 槽预算）。环境性 flake 披露见下方实现补充事实 ⑩。
- **M2 实现补充事实（2026-08-16，coder 实测）**：① **cache 地址表行级核算**：BIN_CACHE_BASE=0x89810000（hello 槽尾）、BIN_SLOT=0x4000（16KiB/槽，12 槽共 196608B，终点 0x89840000 ≤ 0x89A00000 hello 槽 2MiB 边界）；12 镜像（echo 5104 / ls 9448 / cat 9496 / mkdir 9480 / rm 9448 / write 9632 / ps 4808 / snapshot 9520 / rollback 9512 / caps 9224 / blktest 9352 / run 9288，总 104312B）——run.sh BIN_LENS 与 lib.rs BIN_APPS len 互指 + 每镜像 ≤ FS_CONTENT_MAX（15872）与槽大小三重前置校验 + pm 侧运行时检查（违反 PANIC）。apps riscv 构建直接输出平铺二进制（--oformat=binary，M1 同款）——「objcopy 平铺」步骤不必要（事实记录）。② **/bin 填充时序与区块账**：normal_boot vfs GO 之后、assembler/shell 之前——pm 自授 FS_READ|FS_WRITE（长时限）→ j_mm_alloc 客户端区块（BIN_FILL_VA_PM=0x50E00000，峰值 7/8）→ vfs MKDIR /bin → 逐命令 cache VA 直读 → DATA 区 → vfs WRITE /bin/<cmd>（lorefs CoW 树提交，store/vfs 协议零新增；known_revs 边界不破——树提交全由 vfs 写出）→ 区块归还（回 6/8）→ 证据行「FS /bin populated: 12 commands」。③ **exec 全链**：shell vfs STAT /bin/<cmd>（PATH 查找；ENOENT → unknown command 结构化行）→ CMD_EXEC（[4..8]=tag、[8..12]=argv_len、[12..16]=argv_off）→ pm：tag→表→镜像块（APP_VA_PM）→ vfs READ（镜像块 = 客户端区块；**vfs 既有语义内容落 DATA_OFF——vfs 协议未改（不在授权面），pm 拷贝至块 offset 0 = 链接 VA 起点**）→ write_argv_block_at（M1 复用，源 = shell 块）→ W 块（0x50C00000）→ 先分配后创建 → process_create(镜像块) → map_block(app, 0x40400000, W块, RW)（零阻塞）→ cap grant FS_READ|FS_WRITE（命令 fresh deadline + pm/shell 刷新——STAT 链长授权）→ watch → GO（EXEC_GO_MAGIC + W 块 HPA）→ 回复 pid → shell 前台探针。退出 = apps::cmd exit_protocol → pm exit_protocol_steps exec 分支（exec_freed：镜像+W 两区块归还）；崩溃 = F1b 死亡记录 → handle_death_record exec 分支 + shell 继续。④ **`run <app>` 区块复用（行级账）**：/bin/run exec = 8/8 峰值——handle_run 新分配 app 区块必 NoFreeSlot（9/8）→ **源 = exec W 块时复用为 app 镜像块**（unmap 出 run 根 → argv 写复用块 ARGV_OFF → CMD_LAUNCH（checkout [0, size) 与 ARGV_OFF 0x1F000 不重叠）→ exec W 记录清零交接——run 退出只还镜像块）：稳态 6 → run exec 8 → app 复用 W（仍 8）→ app 退出 7 → run 退出 6；峰值 ≤8 行级满足（Reject「>8」不触发）。⑤ **CMD_RUN 载荷 [16..24] = argv 源 HPA u64**（M2 追加）：shell 直发 = shell 自己的 W 块（语义与 M1 逐字不变）、/bin/run 转发 = run 的 W 块；pm 按源判别（shell W → M1 新分配路径；exec W → 复用路径；其它 → ARGV_SRC_VA_PM 瞬映射通用路径）。⑥ **echo 双路径统一起始**：全部 apps 命令以 apps::client::wait_go() 起始——M1 汇编器 launch 路径由 pm 在 launch 后补发 GO（W 块 HPA=0，echo 不用 W）；/bin 路径 GO 携带 W 块 HPA（vfs/blk 数据面参数）。⑦ **apps::cmd 参数编号事实**：argv[i] 槽 = 第 i 个用户参数（0 起；M1 echo 标注 argv[i+1]）——命令 app 一律 arg(0) 取第一个参数（实现期一度误用 arg(1) 取首参——实证为 mkdir 打印 usage/run echo 误启 hello 的根因，非误编译）。⑧ **判定迁移清单**（旧行 → 新行，NORMAL）：`service-shell: ls -> service-vfs` → app-ls `ls -> N entries`；`service-shell: caps 10 -> {…}` → app-caps `caps 10 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)`；`service-shell: blktest -> …` → app-blktest 同文案去前缀；`service-shell: ps -> N entries` → app-ps；`service-shell: mkdir/write/read/rm/cat 请求行` → app 结果行（路径 = 绝对 = cwd 解析证据）；`unknown command: badcmd (type 'help'…)`（VERIFY 保留）→ NORMAL `unknown command: nosuchcmd (not in /bin — PATH lookup failed)`；vfs 侧行（tmpfs per-command、store branch create/switch）与 pm 侧行（ps 清单/exit granted/FS vfs created）保留不动。⑨ **LOG_FLAT 碎片归一化判定流**：F2 轮转可在任意字节切分证据行（HS/B2/内核错误路径行整行插入）——切点随镜像布局漂移（实测：/bin 打包使「FS vfs service created pid 13」与「exit protocol pid 10: exit granted」切点漂移致判定抖动）；NORMAL 存在性/计数判定一律经归一化流（剔除 [hivebase]/[guest-B2]/[sos-kernel] 行——保留 death:/fatal: 死亡记录面——后拼接）重查：锚点与判定语义不变、仅容忍碎片。⑩ **压力与 flake 披露**：NORMAL 验证全期 ~35 次尝试中 17 次在 boot 早期/退出级联期出现既存类时序 PANIC（scause=0xc from-S @ 0x40000068 / 0x85e00090 / 0x400000d0 / 0x4000006c 等——K/FS-1/H 已入档 hivebase resume/轮转病类，镜像布局变化改变暴露地址与概率；当日宿主 load 3.5–11（macOS 存储管理进程持续高 CPU），flake 率一度 ~90%——宿主平静后终稿 4/4 连续全过 0 flake）；另 1 次 macOS sh 段错误（根因 = 本轮 run.sh 判定重构期间把 exit-pid-10 判定误插进 check_line 函数体致自我递归——实现缺陷，已修复并复验）；注入时序自适应（等提示符后注入，boot 延迟方差不再丢 UART 输入）。本轮其余实现缺陷（fs_req 客户端 VA 硬编码 FS_CLIENT_VA_PM 致 NORMAL /bin 填充 store fault 死亡 + apps arg(1)/arg(0) 参数编号 + 判定锚点切分健壮性（LOG_FLAT 归一化流 + 双锚点 OR 判定））已修复并各以全链验证覆盖。
- **Task M3：交互打磨（完成 2026-08-16）**：提示符带 cwd（`sos:/>`/`sos:/tmp>`）；help 分组列 /bin 13 命令（含 ws）+ 内建 + 特性入口；错误消息统一（unknown command = PATH 查找失败 + 已知命令提示）
- **验证（每任务门禁）**：VERIFY 全判定回归；NORMAL 命令族全序列实测（exec 往返 + argv 语义 + 崩溃接管）；槽位/区块账与 run hello 同账（串行前台 = 1 槽复用）
- **Deferred**：fd 流式接口与管道/重定向（trigger=多进程数据流）；动态 PATH 环境变量；tab 补全/行编辑增强；shell 脚本
- **Task M4：coreutils 仓库规范与框架文档化（2026-08-17；状态=完成——文档交付零代码；D53 决策）**：用户裁定——先不写代码，重点 = 形成 ScriptOS 独有的 coreutils 默认二进制应用仓库与框架、**后续独立演进**。三权分立：① `crates/apps/COREUTILS.md`（crate 内规范权威：定位/uutils 采纳-改造-拒绝映射表/命令分类法/仓库组织/命令编写规范十要素/预算权威数值表/新增命令现状 9–10 触点清单/测试矩阵/演进规则）；② `crates/apps/ROADMAP.md`（crate 内路线图权威：命令 backlog（P0 零 OS 依赖 / P1 需 OS 小扩展 / P2 需管道-fd-退出码-环境变量大件 + B 类系统命令候选）+ 框架演进项 E1 槽自描述头（消灭 `*_BIN_LEN`/`BIN_LENS` 尺寸镜像 + 错序运行时 PANIC 化，tag=名前 4 字节）、E2 parse_opts 最小选项解析、E3 scaffold、E4 槽区预算、E5 multicall（各带 ceiling/trigger/upgrade）+ **OS 侧 ABI 依赖清单十条**（① vfs offset+len 读 ② STAT 元数据 ③ 流式/追加写 ④ 管道与重定向 ⑤ 退出码 RESULT ⑥ 环境变量/动态 PATH ⑦ 墙钟时间 ⑧ 终端控制 ⑨ kill 原语 ⑩ 熵源——每条 = 需要什么/需求命令/当前阻塞点（引用已核实协议事实）/建议方向/OS 侧归属，**只标注不实现**）；③ 全局文档同步（本行 + 状态表 + 里程碑 + `crates/README.md` apps 行 + `docs/ARCHITECTURE.md` §2.1 一行指针）。**接口原则（D53）**：coreutils 计划与开发文档随 crate 独立演进；对 OS 侧 ABI 的新需求仅在 ROADMAP 清单标注，OS 侧（Task C/D 系列）由用户单独分析实现，coreutils 只消费。**pilot = `wc [-c|-l] <path>`**（用户确认 2026-08-17），与 E1/E2 同批立项（Task M5，D55，规格见下方 M5 行）。本任务 Tier 0 纯文档——零代码改动、VERIFY/NORMAL 判定零影响、不 commit。**实现批次规格见下方 Task M5/M6/M7/M8 行；Shell-app（D54）见其后独立节。**
- **Task M5：coreutils 框架实现批次（E1 槽自描述头 + E2 parse_opts + E3 scaffold + pilot wc；状态=实现完成——QEMU 门禁通过，待架构师 review；D55）**：框架三演进项 + pilot 命令同批落地、互相验证（E1/E2 = wc 的注册与选项基础设施；wc = E1/E2 的全链证明）。**推荐实现顺序 = Shell-app（D54）先行、本任务后行**：Shell-app 为第 14 命令（`/bin/shell`，规格已冻结）；wc = **第 15 命令/第 15 槽**。基线互指：若按推荐顺序（Shell-app 先落地），本任务基线 = 14 命令 +「populated: 14」+ demo ×7 已删 + help 在 shell app 内；若用户选择反向顺序，本任务按 13 命令基线执行（wc 临时为第 14 槽），Shell-app 落地时其「第 14 命令」文案与 `SHELL_BIN_LEN` 条目按 E1 后流程同步（两种顺序收敛同一终态）。
  - **E1 槽自描述头**：/bin 槽头 = `|tag u32 LE|len u32 LE|镜像@槽+8|`；tag = 命令名前 4 字节（不足右侧空格补齐，与既有 TAG_* 编码同规则——run.sh 从名字派生，零新增镜像表）；len = 构建期实测自动写入。`bin_protocol` 增 `BIN_HEADER_LEN=8`、`IMAGE_CAP = FS_CONTENT_MAX − 8 = 15864`；`BinApp` 删 `len` 字段；**删除全部 `*_BIN_LEN` 常量（含 Shell-app 若已落地的 `SHELL_BIN_LEN`）**。run.sh 打包段改 `name:path` 对列表 + 自动头 + 删 `BIN_LENS`（前置校验 = 镜像存在 + len ≤ IMAGE_CAP + 槽预算）。service_pm `bin_fill` 读槽头 tag+len：tag ≠ 表项 tag → **PANIC**（错序/错名响亮暴露，现状为静默装错）；len 越界 → PANIC；镜像直读 `va + BIN_HEADER_LEN` 起。`handle_exec` 的 `entry.len` 守卫迁至 vfs READ 返回的真实 `rlen` 校验（真值，严于表守卫）。零 VERIFY 影响（VERIFY 不跑 /bin）；/bin 树每次 boot 重建（RAM 后端）→ 零迁移。
  - **E2 parse_opts**：`apps::cmd::parse_opts`——单破折号短选项、单字符、不支持组合（`-ab`）、不支持长选项与选项带值（Deferred）；已知选项表 → bitmap + 位置参数索引；`--` 终止符；未知选项 → 结构化拒绝。host 单测覆盖正常/未知/`--`/无选项/空输入。
  - **E3 scaffold**：`crates/apps/new-command.sh <name>` 幂等生成 `src/bin/<name>.rs` 骨架（COREUTILS.md §5 全要素）+ 追加 `Cargo.toml [[bin]]`（已存在跳过）+ 打印剩余手工步骤（COREUTILS.md §7 清单 3–10）。
  - **pilot wc（第 15 命令）**：`wc [-c|-l] <path>`——wait_go → parse_opts（至多一个选项，均无 = 默认 -l，ScriptOS 独有语义非 GNU 兼容，文档注明差异）→ vfs READ（data_len=0 整文件）→ 计数（-c 打印协议返回字节数、-l 数 '\n'，纯逻辑 `apps::cmd::count_lines` host 可测）→ 证据行 `wc <path> -> N lines/bytes`（真实行为产生，禁止硬编码）→ 结构化错误（未知选项 usage / ENOENT / CapDenied 可见）→ exit_protocol。`TAG_WC`（"wc  "）+ BIN_APPS 第 15 项。
  - **集成面（基线 = Shell-app 落地后；反向顺序则按 13 命令基线等价执行）**：help 文件命令组加 `wc [-c|-l] <path>`（Shell-app 后 help 在 shell app 内；反向顺序则改 service_shell `help_grouped`）；非内建分发若相对路径解析按命令登记则加 wc 项（实现期实证，否则注入用绝对路径——证据行随真实行为）；`service_pm` 证据行「FS /bin populated: 15 commands (…,shell,wc)」（反向顺序 = 14）；run.sh 对应判定同步；normal_retry.sh 注入 wc 块（`wc -l note.txt`/`wc -c note.txt`/`wc -x note.txt` 未知选项负向/`wc /nosuchfile` ENOENT 负向，各 sleep 2，插入当时序列的写/读命令附近）；run.sh NORMAL 判定段加 wc 证据行断言（计数恰 1）；`cmd_tests.rs` bin 表测试更新（15 项/tag 唯一/槽对齐/槽头几何 +8）。
  - **Allowed Change Surface**：`crates/apps/*`（lib.rs 新 helper、src/bin/wc.rs、Cargo.toml、tests/cmd_tests.rs、new-command.sh、COREUTILS.md/ROADMAP.md 状态同步）；`crates/sos-services/src/lib.rs`（仅 bin_protocol 模块）；`crates/sos-services/src/bin/service_pm.rs`（仅 bin_fill/handle_exec）；`crates/sos-services/src/bin/service_shell.rs` 或 `crates/apps/src/bin/shell.rs`（仅 help 分组行 + 若实证需要的路径解析表 wc 项——按当时 shell 形态）；`crates/boot/run.sh`（仅 bin 打包段 + NORMAL 判定段）；`crates/boot/normal_retry.sh`（wc 注入块）；本文件（本行验证摘要）。**不得动**：shared/sos-kernel/hivebase/lore-store/net、syscall 0–12、vfs/blk/pm 协议编号与既有语义、MM/IPC/进程槽核算、VERIFY 判定集、既有 13 命令 bin 源码、docs/SHELL-APP.md（仅按互指需要同步其 `SHELL_BIN_LEN`/「第 14 命令」文案时先经用户确认）。
  - **Required Invariants**：① syscall 0–12 与 shared/ 零改动；② D52 ABI 不变量（argv 块几何、argv[0]=首用户参数、exit_protocol、GO/RESULT、链接布局 ASSERT）；③ 硬预算（镜像 ≤15864、槽 16KiB、/bin 区 ≤0x89A00000、池账不动）；④ 既有 NORMAL 证据行锚点字节级稳定（除批准的 populated 计数迁移与 wc 新增）；VERIFY 逐字回归；⑤ 证据行由真实行为产生、协议行 quiet() gate、错误不吞；⑥ 双层校验（run.sh 前置 + pm PANIC）；tag 编码规则在 COREUTILS.md 与 bin_protocol 注释互指；⑦ host 全绿 + 五 crate + apps 构建零警零错。
  - **Authorized Complexity**：槽头 8B + pm 两处校验（净增约 40 行）；parse_opts（≤80 行）+ count_lines（≤15 行）+ 单测；wc bin（60–90 行）；new-command.sh（60–80 行）。无新 syscall/协议命令/crate/alloc/运行时注册表。
  - **Forbidden Simplifications**：① 保留 BIN_LENS/*_BIN_LEN 镜像（必须删净）；② wc 硬编码计数输出；③ 绕过 exit_protocol 或吞错误；④ 改 VERIFY 判定或既有 13 命令行为；⑤ 槽头校验失败静默；⑥ 同事实多文档重复维护；⑦ 引入长选项/组合选项机制；⑧ 动 pm 槽位/区块/IPC 池核算与填充时序。
  - **Dependencies And Ownership**：顺序 = bin_protocol 契约 → run.sh 打包（互指同步）→ pm bin_fill/handle_exec → apps 框架+单测 → wc bin + registry + help → 注入 + 判定 → 文档收口 → 全链验证。契约 owner：bin_protocol = sos-services；run.sh 互指处 = boot；apps 框架 = apps。若被迫动 vfs/pm 协议语义 → 停止反馈。
  - **Verification Tier**：Tier 2（公共打包契约 + 跨模块集成）为主 + 真实入口验收：host 全绿；riscv 零警零错；QEMU VERIFY 1/1 逐字回归 + NORMAL 'D'（normal_retry.sh）≥3/3（既有全序列不回归 + wc 四证据 + populated 计数 + exec 链 + help 含 wc + SRST 0）。失败判据 = 任一既有判定缺失/计数漂移、wc 证据行缺失、日志 PANIC、VERIFY 漂移、host 红、构建警告。对抗性检查（架构师 review 期）：临时调换打包列表相邻两命令 → 预期 pm 槽头 tag 校验 PANIC（错序检测可证伪）。
  - **Deferred Concerns**（ceiling/trigger/upgrade）：① 槽区耗尽（E4）；② 长选项/组合/带值（trigger=首个需要命令立项）；③ multicall（E5）；④ fd 流式/管道、动态 PATH（ROADMAP §4 清单 ④⑥，OS 侧）。
  - **Reject Conditions**：需改 syscall/shared；需改 vfs/pm 协议既有编号/语义（仅允许 bin_fill/handle_exec 内部调整）；需动内核/池核算；VERIFY 漂移且无法证明与打包顺序无关；槽头改造无法在 NORMAL 全链证明；需引入 alloc/新依赖（含 clap 类）；既有 13 命令行为或证据行被改；host 或 riscv 构建无法保持零警零错。
  - **验证摘要（真实 QEMU + host，2026-08-17）**：host apps `--lib --tests` **26/26**（+parse_opts / count_lines / 15 项表）+ sos-services lib **12/12**。riscv apps+sos-services 零警零错。**VERIFY 1/1** EXIT=0（一次 FS_WRITE 授权行 rotate 切行，平静重试即过——既有病类）。**'D' 3/3 attempt-1**：populated 15 + `wc /tmp/note.txt -> 0 lines` / `-> 5 bytes` / `unknown option -x` / `wc /nosuchfile -> ENOENT` 各恰 1 + help 含 `wc [-c|-l] <path>` + 既有全序列不回归 + SRST 0。E1 槽头已在 B 收口 `populated: 15` 证明（tag 匹配、无 PANIC）。
  - **实现补充事实**：① 槽头 = run.sh `printf '%-4.4s'` + python3 LE u32 len + 镜像 + 槽内填零；pm `bin_fill` volatile 读头。② `BinApp` 删 `len`；`handle_exec`/`n_boot_shell` 以 vfs READ `rlen` 校验 IMAGE_CAP。③ wc 默认 `-l`（非 GNU）；相对路径未进 `is_path_cmd`（选项在路径前）——注入用绝对路径。④ `new-command.sh` 幂等生成骨架 + `[[bin]]`。
- **Task M6：P0 命令第二批（状态=实现完成 2026-08-18；QEMU 'D' 1/1）**：用户选批全部 P0。24 `BIN_APPS`（+touch/pwd/clear/sleep/cmp/blake3sum/find/cp/mv；rm `-r`）。**E4 ① 同批**：槽 16→32KiB + `STORE_IO` 32KiB（`IMAGE_CAP=32248`）。host apps `--lib --tests` 32+6 + sos-services 17/17。**'D' attempt-1**：populated 24 + M6 证据行 + 既有全序列 + SRST 0。VERIFY 1/1（同日）。
- **Task M7：B 类系统命令（状态=实现完成 2026-08-18；用户选零依赖批）**

**Implementation Goal**：零 OS 新协议。① `/bin/lore`：`status` = vfs CMD_MOUNTS → `lore status -> / = lorefs, /tmp = tmpfs`；`checkout <branch>` = vfs CMD_ROLLBACK；`log [branch]` = store CMD_BRANCH_TIP（默认 main）→ `lore log <b> -> tip seq N`。② `/bin/netstat`：net CMD_METRICS；服务不在 → `netstat -> not running`；在则打印 throughput。quota 已是 `/bin/ws quota`。caps 查询面已覆盖，本批不加新 caps 二进制。第 29/30 槽。providers/meminfo Deferred。

**Allowed Change Surface**：apps lore/netstat + Cargo.toml + help；bin_protocol 表/测试；pm populated；run.sh 打包/判定；normal_retry 注入；PLAN/ROADMAP。不得动 syscall/内核/VERIFY J、caps 默认行。

**Required Invariants**：populated 30；槽区 ≤ 0x89A00000；`caps 10 -> {…}` 逐字；VERIFY `-smp 1`。

**Authorized Complexity**：两命令走既有 vfs/store/net 协议。无 list/stats 新命令。

**Forbidden Simplifications**：硬编码 tip/吞吐；改 caps 默认证据行。

**Verification Tier**：host 表 30。`'D'`：`lore status`、`lore checkout main`、`lore log main`、`netstat -> not running`。VERIFY 1/1。

**Deferred**：providers、meminfo、lore log 全链 history 块、netstat 在 net 存活时的吞吐行（需 net 常驻）。

**Reject Conditions**：VERIFY 漂移；caps 默认行变；槽越界。

**验证摘要（2026-08-18）**：host apps 38+6、sos-services lib 20/20。**VERIFY 1/1**（MEM-8 同轮，28 命令面；本批判定在 `'D'`）。**`'D'` attempt-1**：`lore status -> / = lorefs, /tmp = tmpfs (2 mounts)`；`lore log main -> tip seq 64`；`lore checkout main -> ok`；`netstat -> not running`；populated 30。caps 默认行不动。
- **Task M8：P1/P2 命令（状态=分批；M8-1..6）**：head/tail + `ls -l` + grep/test + sort/uniq + dd + **tr/cut（M8-6）**。其余暂停：kill/date 需 OS 原语；printenv 仍内建；`[` Deferred。**预算更正（2026-08-18）**：hello 槽尾 `0x89810000..0x89A00000` ÷ 48KiB = **41 槽**（不是 33）。33 槽终点 `0x8999C000`；第 34 槽起 `0x899A8000`（`0x8999C000+0xC000`，先前误加成 `0x89A08000`）。E4-② 推迟到 41 槽用尽。

### Task M8-6：`tr` + `cut`（ROADMAP P2 ④；状态=实现完成 2026-08-18）

> 槽预算更正后仍有 8 个 48KiB 空位。本批落地内存内 `tr`/`cut`。零新 syscall。不新打包区。

**Implementation Goal**：① `tr <from> <to> <file>`：等长字节集 1:1 映射，证据 `tr <from> <to> <file> -> N bytes`。空集 / 不等长 → status 1。② `cut -f N <file>`：每行第 N 个空白分隔字段（1 起），证据 `cut <file> -> N lines`。N=0 / 非数字 / 缺 `-f` → status 1。第 34/35 槽（终点 `0x899B4000` < `0x89A00000`）。

**Allowed Change Surface**：`apps::cmd` tr/cut 纯函数 + encode 末参路径；`src/bin/{tr,cut}.rs`；Cargo.toml；bin_protocol；populated；help；line_edit COMMANDS；run.sh / normal_retry；PLAN / ROADMAP / COREUTILS。不得动：syscall、内核、VERIFY J、printenv 内建。

**Required Invariants**：populated 35；槽区 ≤ 0x89A00000；dd / `find /tmp -> 3 matches` 锚不动。

**Authorized Complexity**：字节表映射 + 空白字段。无 `-d`/`-s`/`-c` 区间。

**Forbidden Simplifications**：硬编码输出；改 printenv 分流；悄悄扩 E4-②。

**Verification Tier**：host 映射/字段 + 表 35。`'D'`：`tr ac xz /tmp/tr.in -> 3 bytes`；`cut /tmp/cut.in -> 1 lines`。VERIFY 1/1。

**Deferred**：`tr -d`；`cut -c` / 自定义 `-d`；E4-②；kill/date/`[`/`/bin/printenv`。

**Reject Conditions**：VERIFY 漂移；槽越界；33 命令锚点丢。

**验证摘要（2026-08-18）**：host apps 43+8、sos-services 20/20。tr 9624B / cut 9728B / shell 40448B。**VERIFY 1/1**（切行重试）。**`'D'` attempt-2**（attempt-1 help 注入漏）：`xbz` + `tr ac xz /tmp/tr.in -> 3 bytes`；`cut /tmp/cut.in -> 1 lines`；populated 35。35×48KiB 终点 `0x899B4000`。首轮 store OOM → MEM-10。

### Task HIST-2：历史落盘 + Ctrl+P/N（ROADMAP §2.1 upgrade；状态=实现完成 2026-08-18）

**Implementation Goal**：HIST-1 环在 boot 从 `/tmp/.history` 装入（ENOENT 忽略）；每次入环后整文件覆盖写出（tmpfs，不进 lorefs）。格式 = 一行一条、最旧在前、最多 50。Ctrl+P/N = ↑/↓。证据：`cat /tmp/.history` 见 `echo zhist` 且 `cat /tmp/.history ->` 字节行。零新槽、零新 syscall。

**Allowed Change Surface**：`line_edit` pack/load + Ctrl+P/N；`shell.rs` vfs READ/WRITE；run.sh/normal_retry；PLAN/ROADMAP。不得动 syscall/内核/VERIFY J、BIN_APPS、lorefs。

**Required Invariants**：既有 `zhist`/`echo hi` 计数不动；镜像 ≤ IMAGE_CAP；`/tmp` ENOSPC 锚点不动。`find /tmp -name t` 因子串命中 `.history` 改为 3 matches。

**Authorized Complexity**：整文件读写。无追加、无加锁。

**Forbidden Simplifications**：硬编码文件内容；写 lorefs `/`。

**Verification Tier**：host pack/load 单测。`'D'`：`cat /tmp/.history ->` 且内容含 `echo zhist`。VERIFY 1/1。

**Deferred**：cwd 相对 `.history`；跨 boot lorefs 持久。

**Reject Conditions**：VERIFY 漂移；store OOM。

**验证摘要（2026-08-18）**：host line_edit 8/8。shell 36232。**VERIFY 1/1**。**`'D'` attempt-1**（空闲刷盘，避免每命令 WRITE 拖垮注入）：`cat /tmp/.history ->` + 内容 `echo zhist`；`find /tmp -> 3 matches`（`.history` 子串 `t`）；zhist×2 / echo hi×2 不回归。

### Task HIST-1：shell 命令历史（ROADMAP §2.1；状态=实现完成 2026-08-18）

**Implementation Goal**：apps-shell 内存环 50 条（ironclad 同款上限）。非空行 Enter 入环（与上一条相同则跳过）。`↑`/`↓`（CSI A/B）调出/退回；退尽则空行。证据：`echo zhist` 再 Up+Enter → `echo: argc=1 argv[1]=zhist` 计数 2。零新槽、零新 syscall。不落盘。

**Allowed Change Surface**：`line_edit` Key::Up/Down + hist 纯逻辑/单测；`shell.rs` 环与刷新；run.sh/normal_retry；PLAN/ROADMAP。不得动 syscall/内核/VERIFY J、BIN_APPS。

**Required Invariants**：镜像仍 ≤ IMAGE_CAP；布局 < PATH_OFF 0x14000；既有 echo 计数锚点不动。

**Authorized Complexity**：50×行环 + 游标。无文件 `.history`。

**Forbidden Simplifications**：硬编码回放；改既有 `echo hi` 计数（证据串不得以 `hi` 为前缀）。

**Verification Tier**：host hist/decode 单测。`'D'`：`zhist` 行计数 2。VERIFY 1/1。

**Deferred**：vfs 落盘 `.history`；Ctrl+P/N；搜索。

**Reject Conditions**：VERIFY 漂移；镜像越 IMAGE_CAP。

**验证摘要（2026-08-18）**：host line_edit 7/7（+hist 环）。shell 镜像 36144 ≤ IMAGE_CAP。**VERIFY 1/1**。**`'D'` attempt-1**：`echo zhist` + CSI-A/Enter → `argv[1]=zhist` 计数 2；既有 `echo hi` 仍为 2。

### Task M8-5：`dd`（ROADMAP P1 `if=`/`of=` 起步；状态=实现完成 2026-08-18）

**Implementation Goal**：`dd if=<src> of=<dst>` 整文件复制（vfs READ → 同块 DATA 原位 WRITE）。证据 `dd if=<src> of=<dst> -> N bytes`。缺 `if=`/`of=`、未知 operand、ENOENT → status 1。第 33 槽（末个 48KiB 槽：33×48KiB 终点 0x8999C000 < 0x89A00000）。零新 syscall。无 `bs=`/`count=`/`skip=`/`seek=`。

**Allowed Change Surface**：apps::cmd parse_dd + 单测；src/bin/dd.rs；Cargo.toml；bin_protocol；populated；help；run.sh/normal_retry；PLAN/ROADMAP/COREUTILS。不得动 syscall/内核/VERIFY J。

**Required Invariants**：populated 33；槽区 ≤ 0x89A00000；sort/uniq 锚点不动。

**Authorized Complexity**：`if=`/`of=` 两键；整文件一次读写。无块设备面。

**Forbidden Simplifications**：硬编码字节数；复用 `/bin/cp` 文案。

**Verification Tier**：host parse_dd 单测。`'D'`：`dd if=/tmp/note.txt of=/tmp/d.out -> 5 bytes`。VERIFY 1/1。

**Deferred**：`bs=`/`count=`/`skip=`/`seek=`；块设备；`tr`/`cut`；`/bin/printenv`；kill/date/`[`。

**Reject Conditions**：VERIFY 漂移；槽越界。

**验证摘要（2026-08-18）**：host apps 40+6、sos-services 20/20。**VERIFY 1/1**。首轮 `'D'` 两次在 switch-0 后 `ls` 命中 store alloc panic（33 `/bin` 物化顶满 16 页）→ MEM-9 +1 页后 **`'D'` attempt-1**：`dd if=/tmp/note.txt of=/tmp/d.out -> 5 bytes`；sort/uniq 锚点不回归；populated 33；零 PANIC。33×48KiB 终点 0x8999C000 < 0x89A00000。

### Task M8-4：`sort` + `uniq`（ROADMAP P2 ④⑤ 内存内起步；状态=实现完成 2026-08-18）

**Implementation Goal**：`sort <file>` 按行字典序（字节序）排序后打印，证据 `sort <file> -> N lines`。`uniq <file>` 去掉**相邻**重复行，证据 `uniq <file> -> N lines`。管道文件作参数。ENOENT/缺参 status 1。第 31/32 槽。零新 syscall。`printenv` 仍 shell 内建。

**Allowed Change Surface**：apps::cmd 行序/去重 + 单测；src/bin/{sort,uniq}.rs；Cargo.toml；bin_protocol；populated；help；is_path_cmd；run.sh/normal_retry；PLAN/ROADMAP。不得动 syscall/内核/VERIFY J、printenv 内建。

**Required Invariants**：populated 32；槽区 ≤ 0x89A00000；grep/test 锚点不动。

**Authorized Complexity**：≤256 行插入排序；uniq 只比邻行。无 `-u`/`-n`/`-f`。

**Forbidden Simplifications**：硬编码输出；改 printenv 分流。

**Verification Tier**：host 行序/去重单测。`'D'`：`sort /tmp/note.txt -> 1 lines`；`echo piped | sort`；写两行相同再 `uniq`。VERIFY 1/1。

**Deferred**：`sort -n`/`-r`；`uniq -c`；tr/cut；`/bin/printenv`；dd/kill/date。

**Reject Conditions**：VERIFY 漂移；槽越界。

**验证摘要（2026-08-18）**：host apps 39+6、sos-services lib 20/20。**VERIFY 1/1 EXIT=0**（populated 32 在 B 收口可见）。**`'D'` attempt-1**：`sort /tmp/note.txt -> 1 lines`；`echo piped | sort` → `sort /tmp/.pipe -> 1 lines`；`echo hello > /tmp/dup.txt` + `>>` 再 `uniq /tmp/dup.txt -> 1 lines`（54B/两行相邻去重）；populated 32。32×48KiB 终点 0x89990000 < 0x89A00000。
- **Task M8-3：`grep` + `test`（ROADMAP P2 ④⑤；状态=实现完成 2026-08-18）**

**Implementation Goal**：`grep <pat> <file>` 子串匹配（`name_matches`），打印命中行 + `grep <pat> <file> -> N matches`，N=0 则 status 1。管道 = 上一段 `/tmp/.pipe` 作文件。`test -f|-d <path>` / `test -z|-n <s>` / `test <a> =|!= <b>`，证据 `test … -> 0|1` + `exit_protocol_status`。第 27/28 槽。`[` Deferred。

**Allowed Change Surface**：apps::cmd 纯逻辑+单测；src/bin/{grep,test}.rs；Cargo.toml；bin_protocol；populated；help；run.sh/normal_retry；PLAN/ROADMAP/COREUTILS。不得动 syscall/内核/VERIFY J。

**Verification Tier**：host + `'D'`：`grep ell /tmp/note.txt -> 1`；`echo piped | grep piped`；`test -f /tmp/note.txt -> 0`；`test -f /nosuchfile -> 1`；`test hello = hello -> 0`。VERIFY 1/1。

**Deferred**：regex/`-i`/`-v`；`[` 配对 `]`；`-eq` 数值。

**验证摘要（2026-08-18）**：host apps 38 + sos-services 19。`'D'` attempt-1：`grep ell /tmp/note.txt -> 1 matches`；`echo piped | grep piped` → `grep piped /tmp/.pipe -> 1 matches`；`test -f /tmp/note.txt -> 0`；`test -f /nosuchfile -> 1`；`test hello = hello -> 0`；populated 28。**VERIFY 1/1**。
- **Task M8-1：`head`/`tail`（ROADMAP P1 ①；状态=实现完成 2026-08-18）**

**Implementation Goal**：`head|tail [-n N|-c N] <path>`。默认 `-n 10`。`-c` 走 `vfs_io_at`（head offset=0 len=N；tail STAT size 后 offset=size−N）。`-n` 整文件读后 `first_n_lines`/`last_n_lines`（host 可测；无尾换行的末段算 1 行）。未知选项/缺路径/ENOENT 结构化 + status 1。第 25/26 槽。不新 syscall。

**Allowed Change Surface**：`apps::cmd` parse_head_tail + 行切片 + 单测；`src/bin/{head,tail}.rs`；Cargo.toml；bin_protocol TAG/BIN_APPS；service_pm populated；help/feat；run.sh 打包/判定；normal_retry 注入；PLAN/ROADMAP/COREUTILS。不得动：syscall、内核、VERIFY J 文案。

**Required Invariants**：既有 wc `parse_opts` 语义不动；populated 26；槽区 ≤ 0x89A00000；无重定向时输出 UART。

**Verification Tier**：host 单测 + QEMU `'D'`：`head -c 2 /tmp/note.txt` → 2 bytes；`tail -c 3` → 3 bytes；`head -n 1` 整文件 5 bytes；未知 `-x`；ENOENT。VERIFY 1/1。

**Deferred**：组合 `-n10`；stdin/`-`；多文件。

**Reject Conditions**：改 syscall/内核；VERIFY 漂移且无法归因。

**验证摘要（2026-08-18）**：host apps 37 + sos-services 19。QEMU `'D'` attempt-1：`head -c 2 /tmp/note.txt -> 2 bytes`；`tail -c 3 -> 3 bytes`；`head -n 1 -> 5 bytes`；`unknown option -x`；`head /nosuchfile -> ENOENT`；populated 26。**VERIFY 1/1 EXIT=0**。26×48KiB 终点 0x89948000 < 0x89A00000。

- **Task M8-2：`ls -l`（ROADMAP P1 ②；状态=实现完成 2026-08-18）**：既有 `/bin/ls` 加 `-l`。默认无选项行为与 `ls -> N entries` 锚点不动。`-l` 对每个条目 STAT（kind/size/mtime rdtime）。证据行 `ls -l <path> -> N entries` + `f <size> <name>`。**验证**：host 37；`'D'` attempt-1 `f 5 note.txt` + `ls -l /tmp ->`；VERIFY 1/1。

**Implementation Goal**：`parse_opts` `-l`；无 path 仍注入 cwd。不新槽、不新 syscall。

**Allowed Change Surface**：ls.rs、encode_exec_argv ls 无路径仍带 cwd、client STAT mtime、help、注入/判定、PLAN/ROADMAP。不得动 VERIFY J。

**Verification Tier**：host 单测 + `'D'` `ls -l /tmp` 见 `f 5 note.txt`。VERIFY 1/1。

- **OS 侧依赖立项清单（coreutils 需求接口；OS 侧 owner，只登记不实现）**：十条（① vfs offset+len 读 **——FS-2 已落地** ② vfs STAT 元数据 ③ vfs 流式/追加写 **——FS-3 落地中（见 Task FS-3 节）** ④ 管道与重定向 ⑤ 退出码 RESULT ⑥ 环境变量/动态 PATH ⑦ 墙钟时间 ⑧ 终端控制 ⑨ kill 原语 ⑩ 熵源（可选项））——完整规格（需求命令/当前阻塞点/建议方向/ceiling-trigger-upgrade）在 `crates/apps/ROADMAP.md` §4（单一权威，本表不重复）。各项由用户选定后在对应任务系列立项：①②③ → FS 系列；④⑤⑥⑧ → 内核/shell/pm（⑤涉及 D52④ 修订需用户确认；⑥的 Shell-app v1.1 特性表见 ROADMAP §2.1）；⑦ → 时钟源（内核/服务）；⑨ → 内核 + pm（F1b Deferred ① 已在册）；⑩ → 可选项。coreutils 侧在落地后按新协议消费，不自行实现。

### Task Shell-app：`/bin/shell` 用户态应用替换 boot 服务 shell（2026-08-17 立项，D54；架构权威 = `docs/SHELL-APP.md`）
- **状态**：计划批准（用户 2026-08-17 确认：shell app 实现参考 ironclad-shell 基本功能与模式，不照抄；需要 OS（pm）与 coreutils（apps）协同更改；在 docs/ 下建单独文档；当前 shell 作为 OS 启动默认 shell，后续再扩展；v1 = 核心 REPL/解析/分发，env/历史/管道重定向进 roadmap）。**治理（2026-08-17 增量分析裁定）**：`/bin/shell` 在 coreutils 框架中作为一个 app **独立演进**——本任务（D54）只落地 v1 实现与判定迁移；v1 之后的一切特性增量由 `crates/apps/ROADMAP.md` §2.1 驱动立项（Task M 系列批次，与其它命令同治理；`docs/SHELL-APP.md` §6 只作指针不重复维护）。
- **目标**：crates/apps 新增第 14 命令 `shell`（D52 第三层 ABI 可执行体现，COREUTILS.md §5 十要素）→ **NORMAL（'N'/'D'）boot 默认 shell**：pm normal_boot 末步改 boot exec 链（vfs READ `/bin/shell` → 单块双角色（镜像 + 数据面，布局断言收紧 < 0x14000）→ process_create 落 pid 10（fillers 5/7/9 不变）→ grant/watch/GO）→ REPL（提示符 `[A]/[B]sos:cwd>` + getchar 轮询 + echo/backspace + 前台跳变重印；内建 cd/exit/help/about/feat；其余 /bin PATH exec（14 命令）；argv 转发隐式源 SHELL_W_VA_PM 不变；FS 自刷新；banner）。**VERIFY 保留服务 shell**（J 相位判定逐字零迁移；服务 shell = 测试驱动，client-store/client-test 先例）。退出级联触发点（sender==SHELL_PID 10）、CMD_EXEC/CMD_RUN/GO/退出协议**零协议改动**。区块账稳态 6/8 不变。demo ×7 → roadmap（镜像 15872 硬限 + v1 范围）。
- **约束**：VERIFY 判定逐字；pid 10 固定；区块账 6/8 稳态 / 峰值 ≤8/8；单块单次归还（boot exec 不写 M2_EXEC_PID）；shell 镜像 ≤ FS_CONTENT_MAX 15872；布局 < 0x14000 链接断言；不新增公共契约。
- **判定迁移**：interactive-debug 段——保留（提示符/banner/零洪水/exit protocol pid 10/cap grant/vfs·store·app 行/三行断言/W2 行/switch 拒绝与 [B]sos 重印）；迁移（cd 委托行、B 侧 shell 行前缀 service-shell → apps-shell）；删除（demo ×7 注入与判定段）；重基线（W1/W2 ws 计数扣除 demo ws 贡献）；新增（boot shell exec 证据行、/bin populated: 14 commands）。interactive（'N'）注入删 demo snapshot，判定零改动。迁移清单与锚点逐项见 `docs/SHELL-APP.md` §5。
- **任务拆分**（单一 coder 顺序 A→B→C，合并顺序同）：A = apps crate（shell bin + 纯逻辑 host 单测 + linker.ld 断言收紧 + bin_protocol TAG_SHELL/BIN_APPS/SHELL_BIN_LEN）；B = service_pm（normal_boot boot exec 变体 + SHELL_W_HPA 记录，exit/级联分支零改动）；C = run.sh 判定迁移 + 注入序列 + 文档同步（PLAN 本行验证记录 + crates/README.md apps 行 + COREUTILS.md 索引）。九字段 Coder Task Spec 见 `docs/SHELL-APP.md` §9。
- **验证门禁**：host `cargo test -p apps` 全绿（13→14 表测试 + 纯逻辑单测）；VERIFY 1/1 逐字回归；interactive-debug ≥3/3；interactive ≥3/3；区块账/退出账运行时核对；B workspace（[B]sos:/> + 命令族 + 退出收口）。
- **状态更新（2026-08-17）**：Task A+B+C 落地 + QEMU 门禁通过。**不维护 HANDOFF**（交接快照，理解后不再改）。
- **验证摘要（真实 QEMU + host，2026-08-17）**：host `cargo test --lib --tests` **24/24** 绿。**VERIFY 1/1** EXIT=0（一次 W1「address reuse」裸 grep 被 rotate 切行，平静重试即过——既有切行病类，非本任务引入；B 收口 `[B]sos:/>` + `NORMAL boot shell: exec /bin/shell -> pid 10` + 双 SRST）。**'D' 3/3**（normal_retry：attempt-1 直过 1 次 + 重试后过 2 次；全序列 echo/cd/mkdir/write/cat/ls/rm/ps/nosuchcmd/run echo/run hello/snapshot/caps/ws/blktest/run crash/rollback/help/about/feat/switch 1→B 命令族/switch 0→exit；`caps 10 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE}`；SRST 0）。**'N' 3/3**（echo hi / ls / run hello / exit；提示符+banner+零洪水+零 K_NOISE+零 SVC_NOISE + HELLO + SRST 0）。
- **实现补充事实（2026-08-17）**：① **boot 串行**（B 收口 / 'D' 池账）：assembler GO → `j_prep` + 数据块归还 → `MAGIC_PREP_READY`（0xF1A0_0003）→ pm 才 `n_boot_shell`。过早把 shell GO 会让 REPL 接输入 exec（+2）与 `j_prep`（+1）叠在 filler 仍占用时打满 9/8——B 收口实测 hello commit err 9 + map HPA=9 洪水；'D' 实测 echo 抢在 `j_prep` 前同样 9/8。稳态仍 6/8，j_prep / shell 峰值各 7/8。② **boot shell 快照**：`n_boot_shell` 在 FS grant 之前 `cap_snapshot_record`（`USER_CAPS_BOOT` = STORE_READ|IPC_USE）——缺则 `/bin/caps` 只见 `{FS_READ, FS_WRITE}`，'D' 判定失配。③ **B mkdir 判定迁移**：lorefs 成功行 `if !quiet()`（'D' 不打印 `service-vfs: mkdir /demo -> ok (lorefs tree commit)`）；锚点迁至用户可见 `mkdir /demo -> ok`（A 侧是 `/tmp/demo` tmpfs，`/demo` 为 B 专属）。④ **注入加固**：`normal_retry.sh` 每轮先清空 `boot.log`（否则与 run.sh 并行的等待立刻命中上一轮提示符，命令灌进 UART 过早）；末尾 `exit` 发两次（防 `e` 被切丢成 `xit`）。⑤ **NORMAL 默认 shell 文案打磨（2026-08-18）**：apps-shell 不再打印 `demo_protocol::BANNER`（该常量含 `service-shell:` 前缀与 `demo <feat>`，留给 VERIFY 服务 shell 字节稳定）。本面 banner = `ScriptOS v0.1-alpha - NORMAL mode … try 'help' / 'about' / 'feat'`（判定锚 `ScriptOS v0.1-alpha` / `net-on-demand; try 'help'` 保留）；about/feat 尾句去掉「试 demo」；feat 的 fs 行补 `wc`。help 分组已含 `wc [-c|-l] <path>`、无 demo。文案抽成 `apps::cmd` 宿主可测常量（`NORMAL_BANNER` / `HELP_*` / `ABOUT_*` / `FEAT_LINES`）——`shell.rs` 只 putstr 这些常量；host 测试 `normal_shell_copy_matches_current_surface`（27/27）。**本增量 QEMU（2026-08-18）**：`'N'` 短注入（help/about/feat/exit）**2/2** EXIT=0——banner 无 `service-shell:` / 无 `demo <feat>`，help 含 `wc [-c|-l] <path>`，用户可见 leftover grep = 0。VERIFY 先 0/2（180s 看门狗，见⑥）→ 修 `grow_impl` 后 **1/1** EXIT=0（一次 D1 `P2 grew` 裸 grep 被 rotate 切行，平静重试即过——既有切行病类）；收口「OK: 真实启动链验证通过」。M6/S2 未开工（M6 待用户选批）。⑥ **IPC 队列扩容丢消息（2026-08-18）**：`MessageQueue::grow_impl` 原地 `slots[i] = slots[(head+i)%cap]` 在 `head != 0` 时覆盖尚未搬出的活槽。D57 的 p1.S 自适应 E6 洪水会在中途让 MM 排空（head 前移）后留下 ping；store boot ALLOC 入队触发 `pre-expanded: 16 -> 32` 丢掉队尾 ALLOC → store `recv_reply` 永等、MM 排空后 Blocked。修 = 经临时缓冲按环序搬完全部旧 cap 个下标再接新槽。实证：修后 `boot alloc 1/3..3/3` err 0 + E2b dedup。

### Task N 系列：NORMAL 模式交互打磨（用户批准路线并入，2026-08-16）
- **状态**：计划批准（依赖：N1 独立于 M 系列；N2/N3 依赖 M2）。**N1 完成（架构师 review 通过 2026-08-16：独立复验 VERIFY 1/1 + NORMAL 1/1 三行断言命中；quiet() 无缓存 static 偏差已追认——R|X 零 .bss 硬纪律，逐次读语义等价）**
- **N1 服务级 NORMAL 静默**：`sos_services` 增加 `quiet()` 助手（读模式字节，服务 boot 缓存）；全部服务（mm/store/pm/ipc-reg/blk/net/shell/assembler）的协议步骤日志包 `if !quiet()` gate——**错误/诊断/死亡记录/用户可见输出保留**（不吞错误）；VERIFY 逐字不变。验收指标：`run hello` 全程 = 命令回显 + 应用输出 + 提示符（三行，run.sh NORMAL 断言）
- **N1 验证摘要（真实 QEMU，2026-08-16）**：VERIFY 1/1 全过（「OK: 真实启动链验证通过」全判定命中——quiet() 在 'V' 下恒 false，零漂移）；NORMAL 管道注入 **3/3 连续全过**（提示符/零洪水/exit granted 三判定 + 三行断言 + FS 全命令链 + SRST 退出码 0；注入序列 = echo hi/cd /tmp/mkdir demo/write note.txt hello/cat note.txt/ls/rm note.txt/ps/run hello/snapshot s1/caps/blktest/rollback main/exit）；run hello 窗口实测 = `sos> run hello` + `HELLO from package launch (D48)` + `sos> ` 三行（内核 process_exit/death/IPC err 保留行不参与服务静默计数）；NORMAL 全日志 [sos-services] 行 200+ → 53（剩余 = boot 行/判定证据行/命令结果/错误行）；五 crate riscv64 构建零警零错；host lore-store 12/12 绿 + sos-services wasm 4/4 绿。压力期间 2 轮既存类环境性 flake（scause=0xc @ 0x85e00090 / 0x40003184——K/FS-1 已入档 hivebase resume/轮转路径病类；镜像布局变化（gate 代码）改变暴露地址，非本任务引入；平静重试即过）
- **N1 实现补充事实（2026-08-16，coder 实测）**：① **quiet() 无缓存 static（与规格「服务 boot 首次调用缓存到 static」的偏差）**——cache 区 R|X 映像服务（shell/blk/net/exec）有「零可变 static、.bss/.data 为空」硬纪律（entry.S 头注释），缓存 static 使 .bss 非空、首次缓存赋值在 R|X 映像区触发 store fault 死亡（VERIFY 首轮实测 blk/shell fatal scause=15 stval 落 .bss）；修正 = 逐次 volatile 读模式字节（语义与缓存等价：字节 boot 后不回写、「值非 'N' 恒 false」不变；代价 = 每 gate 判定一次 volatile 读，协议步骤频率非热路径）——偏差与理由已注释于 lib.rs quiet 模块头；② **三行断言实现** = awk 窗口提取（回显行 = 含 "run hello" 且非 [sos-services] 前缀 → 行首 "sos> " 提示符行截止；断言窗口内 [sos-services] 行 = 0、HELLO 恰 1、提示符已出现），内核 death/err 行与 F2 轮转切行碎片不参与计数（Task K 洪水判定同款前缀排除风格）；**反例检查** = 窗口内注入 1 行伪造 store checkout 行 → 计数 1 → 断言失败（可证伪实测）；③ **gate 例外清单（run.sh NORMAL 判定证据行，不 gate）**：pm 的 shell(pid 10)/vfs(pid 13) exit granted 行、FS vfs 创建/授权行、vfs boot/registered 行、vfs tmpfs per-command 结果行（mkdir/write/read/rm/ls tmpfs）、store branch create/switch -> ok 行——其余全部协议步骤行（exit protocol 各步/watch clear/reclaim/dereg、register ack、MM alloc/map/reclaim 成功行、cap query Success 与 grant 常规行、GO/ready、launch 协议行、blk/net 协议步骤行、服务侧 exit_request 发送/批准行、hello app 的 boot/exit 协议行）在 NORMAL 全静默；VERIFY 下 quiet() 恒 false → 全部逐字不变；④ **保留面核验**：err != Success 打印（MM reclaim send failed/(MM exited) skip 行实测保留）、PANIC/fatal/死亡记录（run hello 窗口内 kernel death: pid 5 保留行实测）、CapDenied 诊断（cat/blktest 结构化错误行保留）、shell 用户可见输出（提示符/回显/命令结果/ps 清单全保留）
- **N2 启动体验（完成 2026-08-16）**：boot banner 一行（`ScriptOS v0.1-alpha - NORMAL mode (interactive; services quiet) - features: ...`，GO 后仅 NORMAL 打印）+ 服务 boot 行收敛 gate（NORMAL 只余 banner + 判定证据行 + 错误面）+ run.sh NORMAL 判定加 banner 行断言
- **N3 特性展示（完成 2026-08-16）**：`about`（系统简介）/`feat`（特性清单）/`demo <feat>` 引导故事线——demo snapshot（真实 vfs→store：写文件→分支→编辑→rollback 复原）、demo caps（真实 revoke→vfs CapDenied→re-grant 恢复）、demo crash（/bin/run exec 链 + F1b 死亡接管 + shell 继续）、demo blk（/bin/blktest 真实链）、demo wasm（**如实降级**：NORMAL 下 exec 未常驻——说明性输出 + 指向 VERIFY 的实况，不伪装）、demo net（**net 按需启动**：FS-1 裁决①——pm 填充进程落 slot 12 创建 net（稳态 6/8 → +2 = 8/8 峰值）→ simulated 轮 rx_bytes 8192/吞吐 ~3.3Kbps → 退出协议 → 稳态恢复）、demo ws（/bin/ws exec 链 + syscall 12 + 地址复用）；help 分组（文件命令/系统命令/内建/ScriptOS 特性）
- **M3/N2/N3 验证摘要（真实 QEMU，2026-08-16）**：VERIFY 1/1 全判定逐字回归（架构师复验；banner/cwd 提示符/demo 均不触碰 VERIFY 判定）+ NORMAL 1/1 attempt-1 直过（架构师复验；注入序列含 help/about/feat/demo ×7——banner 行、cwd 提示符 `sos:/tmp>`、每 demo 收口证据、net 按需创建/退出全链、ws 地址复用、既有判定全回归 + SRST 退出码 0 零 panic 零 flake）；实现补充事实：demo net 的区块账 = 稳态 6/8 → net W/DMA +2 = 8/8 峰值 → 退出回 6/8（pm 注释行级核算）；demo wasm 为规格预授权的如实降级（exec 非常驻 NORMAL，说明性输出明确标注「honest statement, not simulated」）

### Task W 系列：多 workspace 交互（目标 = W2 并存可见，用户选定 2026-08-16）
- **状态**：计划批准（路线 W1 → W2；W3 Deferred）。**W1 完成（架构师 review 通过 2026-08-16：独立复验 VERIFY 1/1 + NORMAL 1/1 attempt-1 直过；review 修正一处——NORMAL ws 计数判定锚点迁至 HS 侧原子行，修正后复验 NORMAL 3/3 + 架构师终验 1/1）**。**W2 完成（架构师 review 通过 2026-08-17：独立复验 VERIFY 1/1（含 review 修正后）+ NORMAL 1/1 attempt-1 直过；review 修正一处——VERIFY 的 B 侧证据判定（boot 计数/vfs created/[B]sos 提示符）从裸 grep 迁至 W2_FLAT 归一化流（架构师复验实测：B 提示符被 HS rotate 行切入、原始行内锚点不连续——与 NORMAL 的 LOG_FLAT 同款容错）；裁决 A 与 entry.S t1 追认均已复核）**
- **三个架构缺口**（W 系列落地要件）：① 管理通路——workspace 操作在 HS（hivebase，D28 职责），需新转发链（syscall → VS 内核 → ecall → HS guest 表操作），**ABI 扩展已获用户批准**（syscall 编号 12 追加，0–11 不动，经 Task C 契约确认路径）——**W1 已落地**；② 第二完整 workspace——B 区偏移映射二进制复用已验证（F2），需镜像表更新至当前服务全集 + 第二套内核真实启动自驱；③ 控制台前台切换——D47 输入归属 A 独占 → 引入前台 workspace 概念与输入路由
- **W1 管理通路与生命周期**：syscall 12（workspace op 组：list/status/create/destroy/restart）+ hivebase ecall 转发表扩展 + guest 表容量核对（MAX_GUESTS=8）；shell `ws` 命令族（/bin/ws，M2 后）；boot 后动态创建/销毁/重建 guest 的生命周期演示（地址复用可见）。验证：VERIFY 全回归 + workspace 场景证据 + NORMAL `ws` 实测
- **W1 验证摘要（真实 QEMU，2026-08-16，见本轮 Coder Result）**：VERIFY 终稿 4/4 连续全过（`-nographic` 终稿配置；全判定逐字回归 + W1 场景段全证据 + 死亡计数恰 6、fatal scause=2/13/15 恰 3/1/1 不回归 + SRST 退出码 0 零 panic 零 flake）+ NORMAL 终稿 4/4 连续全过（attempt 1 全过；ws 全序列经 /bin exec + syscall 12 往返 + destroy→create 地址复用证据（region 0x8c000000 ×2）+ 动态 guest 轮转接入（rotate 行 + probe boot 行）+ 三行断言/零洪水/既有命令族不回归 + SRST 退出码 0）；**架构师 review 修正后复验（2026-08-16）**：NORMAL 连续 3/3 attempt-1 全过（原子侧计数判定零误报）+ VERIFY 1/1 全判定回归 EXIT=0；host `cargo test -p apps` 16/16（+3 ws 解析）+ `cargo test -p lore-store` 12/12 不回归；五 crate + apps riscv 构建零警零错。**证据链**：VERIFY 的 ws_scenario（FS 场景之后、store 退出协议之前——pm 直调 syscall 12）list 初始 2（bitmap 0x03 = kernel A + B2 Dead）→ status 0/1 Running/Dead + 负向（destroy id 0 / status id 7 / destroy id 9 → InvalidArg）→ create → ws id 2、region 0x8c000000（hivebase 分配器 first-fit + 探针装载 + 轮转接入；ws_rotation_window 55ms spin 跨片界保证真实进入轮转）→ list 3（0x07）→ status(C)=Running → destroy → create 同区（region 0x8c000000 == previous——地址复用证据）→ destroy → restart（region 再现）→ destroy 净零 → list 回落 2 → W1 OK；动态 guest 证据 = [guest-W] probe boot + rotate: entering guest W2（VERIFY spin 30+ 次进入）+ hivebase ws op 行。NORMAL：/bin/ws exec 链（vfs STAT→READ→块→create→argv→GO）13 命令族 + ws 全序列证据行 + 地址复用 + 关断级联不回归
- **W1 实现补充事实（2026-08-16，coder 实测）**：① **QEMU 11 串口输入交付链缺陷与三项加固**（行级机制见 hivebase console.rs 注释）：spin 探针的定时器/VSTI 循环使 chardev 交付链冻结（stdio fd watch 停读 stdin 后无 re-arm；serial trace 实证 guest 侧轮询健康 4600+ LSR 读恒 DR=0、交付停止；7 配置矩阵（mux/no-mux × poke/无 × FIFO/无）复现）——修复 = **guest_w.S 模式门控**（'V'=VERIFY spin 全证据；NORMAL = boot 行 + 入轮转证据后即刻越界终止——create/destroy/restart/地址复用全语义由 guest 表操作承载，不受探针终止影响）+ uart_enable_fifo（boot 期写 FCR=0x01）+ uart_poke_rx（DR=0 时 dummy RBR 读触发 accept_input re-arm，**先于 M 态 getchar**——反序会吞字节）② **syscall 12 契约字段表**：a0=op（0 list/1 status/2 create/3 destroy/4 restart）、a1=id、a2=reserved=0；返回 a0=Error（追加 NoSpace=9）、a1=data（list = count|位图<<8；status = 状态|region_start<<8；create/restart = 新 ws id；destroy = 0）；ws id 空间 0=kernel A（不可 destroy/restart）、1=B2、2..7 动态（first-fit）；③ **ecall 转发编号** = a7=0x57533132（"WS12"，内核 console.rs 与 hivebase trap.rs 互指；内核转发显式置 a2=0——HS 以 g.regs[12] 复查 reserved，首轮实测内核 a2 残值传入致 InvalidArg）；④ **动态 guest 轮转接入**：run_rotation 改以 ws 表为集（scenario 固定注册 ws 0=kernel/1=B2；kernel→B2→W2 次序 = ws id 升序；reprogram/STIP 注入遍历全表；SRST = 全系统收口——全部存活 guest 置 Done，动态 spin guest 无关机请求路径否则永续轮转）——F2 固定次序是 ws 表初始内容的特例，B1–J/F2 判定逐字不回归（A/B2 注入行按 handle 判别）；⑤ **探针镜像复制与对齐**：guest_w.S 全 pc-relative + .option norvc（sepc+4 语义），恒等映射 entry = region_start（2MiB 对齐）——任意分配器区域直接 memcpy 可运行；ws guest hgatp 追加共享 cache R|X 映射（模式字节读点 0x89000020，与内核/p1.S 同源）；⑥ **VERIFY 场景插入点行级时序**：handle_exit_request(SHELL_PID) 的 fs_scenario 之后、exit_protocol_steps(ST_PID) 之前——彼时 store/MM/IP 存活、无其它场景运行；动态 guest 存活期间 A 的真实时间片被 W2 的 200ms 片打断（VS 定时器语义不变），场景段避开判定密集区、场景末 destroy 净零恢复节奏；⑦ **区块/槽位账**：ws guest 不占 MM 区块/进程槽/IPC 池（HS 层资源）——三账零变化；hivebase 资源账：区域 first-fit（记录 0=D 区 in-use → ws create 落 0x8C000000；destroy 后记录序保证同区复用——行级核算见 workspace.rs 模块头）、页表组 5/6/7 循环、guest 槽 5 循环、ws id 2 循环；⑧ **/bin 槽位账**：13 槽 × 16KiB = 0x34000，终点 0x89844000 ≤ 0x89A00000 hello 槽预算；ws 镜像 13880B ≤ FS_CONTENT_MAX 15872；⑨ **NORMAL 序列修改点**：normal_retry.sh 在 caps 之后、blktest 之前插入 ws 块（8 命令、2-3s 间隔）；run.sh NORMAL 判定追加 ws 断言（list×2 位图 0x03 计数恰 2、create 同 region 计数恰 2、status/destroy×2/restart、rotate 行；LOG_FLAT 追加剔除 [guest-W] 前缀——动态 guest 行可切分证据行）；「FS /bin populated」判定 12→13 命令（W1 自身的断言迁移）；⑩ **压力与 flake**：VERIFY 终稿 4/4 零 flake（全期 10 次全过）；NORMAL 终稿 4/4 零 flake（全期 8 尝试 7 次 attempt-1 直过 + 1 次 attempt-2——早期配置（-serial stdio + spin 探针）下的交付 wedge 残留（create 行计数 1/2），终稿配置后不复现；已入档既存类环境性 flake 未出现）；⑪ **架构师 review 判定健壮性修正（2026-08-16）**：NORMAL ws 计数判定锚点自 app（VU）侧行改为 **hivebase 侧行原子计数**（HS putstr 单 trap 执行流内完成、轮转只在 trap 边界发生——app 侧 putstr 可被轮转在任意字节切分，架构师独立复验 attempt-1 实测机制完好（HS 侧 create 同区 ×2 + destroy 行完整）而 app 侧行被切致计数 1≠2 误报）；ws_list 补 HS 侧证据行（此前无原子 list 锚点）；list/create/destroy 计数 + restart 存在性全迁 HS 侧（create 断言 ≥2——显式 ×2 + restart 内部 ×1 = 3），app 侧行保留为双锚点辅助存在性；VERIFY W1 段核实全为存在性判定零计数锚点；修正后 NORMAL 连续 3/3 attempt-1 全过 + VERIFY 1/1 全判定回归 EXIT=0
- **W2 并存可见**：B 区镜像表更新 + 第二套 sos-kernel 完整启动自驱（独立服务栈）+ `ws switch <n>` 控制台前台切换（提示符 `[A]sos>` / `[B]sos>`）+ per-workspace 输入路由 + 隔离证据（B 内崩溃不影响 A）。验证：双 workspace 各自 shell 命令实测 + 切换往返 + SRST 收口
- **W2 架构裁决（架构师 2026-08-16）**：**A1** B 强制 NORMAL 静默 boot（per-guest 模式字节）——B 的 G 阶段映射把 cache 首块 GPA 0x89000000..0x89200000 改指 **B-clone 区**（新 2MiB 保留区 0x8E000000..0x8E200000，run.sh 复制 SOSC 数据块 + 模式字节 'N' 写入）；B 的内核/pm 读同一 VA 0x89000020 得 'N' → 内核噪音 gate + pm normal_boot 静默启动（B 绝不执行 VERIFY 场景链）；A 侧 cache 8 块恒等共享不变；F2 的「A/B2 同一 HPA 共享区校验」判定等价迁移（B 的 word0 校验指向 clone——内容一致）。**A2** B-ramdisk 独立 32MiB（0x8C000000..0x8E000000 分配器保留；B 的 G 阶段 GPA 0x8A000000..0x8C000000 → B-ramdisk RW——恒等 VA、偏移 HPA；run.sh 把 vfs 平铺镜像复制到 B-ramdisk 0x8C200000）。**A3** B 内核 = 同一二进制平铺（F2 的 objcopy 机制）；B 区只装内核镜像 + **内核装配域**（pm/mm/ipc-reg/store/assembler——内核 main.rs 与 pm normal_boot 的直接镜像源，常量在授权面之外；client-store/client-test（VERIFY 演示进程）移除——B 绝不创建；运行期服务（shell/blk/net/exec/vfs/apps）全部来自共享 cache / B-ramdisk；A3 的「无服务镜像表」按此解释入档，coder 判读供架构师复核）。**A4** 输入路由 = 前台 guest 独占——hivebase 记前台 ws id（默认 0=A）；getchar 转发只向前台 guest 内核交付真实字符，后台 getchar 一律 NoData(-1)；`ws switch <n>` = syscall 12 新 op 5；shell 提示符 [A]/[B] = op 6（自身 ws id + 前台查询）。**A5** 隔离证据——B 内 run crash → B 内核 F1b 死亡接管（独立死亡记录）+ B 继续；VERIFY 死亡计数恰 6 = A 侧计数（B 零污染）。**A6** SRST 收口——NORMAL：A 的 exit → 全系统同步收口（B 空转 → B 侧同步关机）→ 真正 SRST；VERIFY：A 的 SRST → 先 boot B workspace（静默 boot 证据）→ B 的 shell 首次 op 6（B_READY 信号）→ 5 轮转点 → 同步收口 B → 真正 SRST（F2 同款「先收口再关机」）。**VERIFY 的 B2（ws 1）= F2 探针**（pm ws_scenario 的 status(1)=Dead 断言与 F2 判定逐字回归的必然——B2=内核则 status(1)=Running → PANIC）；**NORMAL 的 ws 1 = B workspace 内核**，A 的 shell 首次 op 6 触发创建（boot 相位错开——双栈并发 boot 会互切对方证据行）。
- **W2 验证摘要（真实 QEMU，2026-08-17）**：VERIFY 修复前连续 3/3 全过 + Fix A 后复验 2/2（B1–J/F2 全判定回归——F2 B 侧共享区校验行按 A1 等价迁移至 B-clone；W1 region 锚点迁移 0x8e200000；死亡计数恰 6、fatal 3/1/1 不回归（B 零污染）；B 静默 boot 证据（boot 行恰 2 + [B]sos + vfs created pid 13 + op 6 self 2）+ SRST 双收口 + EXIT=0 零 panic 零 flake）+ NORMAL 连续 3/3 attempt-1 直过（双提示符等待 → A 命令族全回归（含 demo net——Fix A 后零 PANIC）→ switch 1 → B 命令族（echo hi/ls/mkdir demo/run hello/ws list/run crash/ls——B 的独立 /bin/vfs/store 全链 + B 崩溃隔离）→ switch 0 → A 继续 → exit 双收口 EXIT=0 零 flake）；host `cargo test -p apps` 16/16 + `cargo test -p lore-store` 12/12 不回归；五 crate + apps riscv 构建零警零错。首轮缺陷定位链（不计入终稿压力）：B 的 FS 授权到期（CapExpired → 授权自刷新修复）、内核 entry.S t1 覆盖缺陷（W2 实测复现 FS-1 既存缺陷的异步面——修复后零复现，架构师追认入面）、提示符切分致等待超时（等待锚点迁 HS 原子行）、demo net 抢占竞态（打回 → 裁决 A 修复，见实现补充事实 ⑫）。
- **W2 实现补充事实（2026-08-17，coder 实测）**：① **B-clone/B-ramdisk 地址表与 G 阶段映射**：B-clone = 0x8E000000..0x8E200000（2MiB，R|X——GPA 0x89000000..0x89200000 改指；run.sh 生成 target/b-clone.bin = SOSC 数据块复制 + 模式字节 'N' 恒写 offset 0x20）；B-ramdisk = 0x8C000000..0x8E000000（32MiB，RW 无 X——GPA 0x8A000000..0x8C000000 偏移映射）；B workspace 的 G 阶段 = 偏移内核区（0x85000000..0x87000000 → B 区）+ B-clone + cache 余 7 块恒等 R|X + B-ramdisk RW；F2 探针（VERIFY）的 G 阶段 = 偏移内核区 + B-clone + cache 余 7 块（无 B-ramdisk——探针越界读 0x8A000000 必须 fault）。分配器记录：0..4 不变 + 5 = B-ramdisk in-use + 6 = B-clone in-use + 7 = 0x8E200000..0x8FE00000 自由 28MiB——**W1 的 ws create first-fit 自 0x8c000000 迁至 0x8e200000**（destroy→create 同区复用机制不变）。② **A3 判读（供架构师复核）**：B 区 loader 表 = 内核平铺 + pm/mm/ipc-reg/store/assembler 5 服务（内核 main.rs create_process(PM/MM/IP_HPA) 与 pm normal_boot precreate(STORE/ASM_HPA) 的常量在授权面之外，必须保留镜像）；移除 client-store/client-test（VERIFY 演示进程，B 绝不创建）；运行期服务（shell/blk/net/exec + vfs + /bin apps）全部来自共享 cache（0x892/0x894/0x896/0x898/0x89A/0x89C/0x89E00000）与 B-ramdisk（vfs 0x8C200000）——「B 的服务全部运行期从共享 cache 装载」对运行期服务字面成立。③ **前台状态与 getchar 路由（行级）**：workspace.rs FOREGROUND 静态（默认 0）+ ws_switch（op 5：handle_of 在位校验 → set_foreground → HS 原子证据行）/ws_self（op 6：current_ws_id = ws 表按 ctx 指针比对 CURRENT_GUEST → self_id | fg<<8；副作用 = 非 0 ws 置 B_READY、ws 0 在 NORMAL 且 ws 1 空时创建 B workspace）；trap.rs getchar 分支 = uart_poke_rx 恒执行（交付链 re-arm 健康）→ current_ws_id == foreground ? M 态 getchar : usize::MAX（后台 NoData，不消费真实数据）。④ **chardev 缺陷（W1 残余风险 1）与 B 侧输入冻结实测定位与解决（行级）**：B shell 输入实测暴露两类问题——(a) **W1 已入档缺陷未复现于交付链本身**：前后台 shell 的密集 getchar 轮询（实测 ~25k 次/s）恒触发 uart_poke_rx 的 accept_input re-arm + boot 期 FIFO 使能，交付链健康（W1 残余风险 1 的升级路径「shell 密集轮询」闭合，无需固件/QEMU 修复）；(b) **「switch 后 B 收不到输入」的真根因 = 内核 entry.S 的 t1 覆盖缺陷**（FS-1 已入档「内核 trap 入口先覆盖 t1 再保存」的既存缺陷的异步面）：VSTI 在 VU 交付时 entry.S 先 `csrr t1,sepc` 覆盖 t1 再保存——VU 进程的 t1 每次陷阱后变 0/1；编译器把循环不变量放 t1 的代码被 VSTI 打断即用 0 值继续——B 的 store 的 FastCDC GEAR 表基址在 t1（chunker.rs GEAR 常量表，循环全程 t1 承载），轮转下 B 的片界 VSTI 落入循环 → `ld 0(a5)` 页错误（实测 scause=13 sepc=0x40005774 stval=0，反汇编行级定位）→ store 死亡 → pm 失效链 → B 的 /bin 填充/vfs 提交永久等待（「B 静默 boot 卡死」的同源形态）；B 的 shell 同病类死亡 = 输入冻结的直接形态。修复 = **sos-kernel entry.S 两行位移**（`sd x6,0x030(t0)` 移至 `csrr t1,sepc` 之前——保存先于暂存；from-S 路径的 ctx[x6] 写入为不可达路径（内核态 SIE=0 纪律）的纵深防御代价，sscratch 由 resume_proc 修复）——**授权面外最小内核修复（sos-kernel/src/entry.S），coder 打回面披露 → 架构师追认入面（2026-08-17 裁决 2：Task C 面缺陷的正确修法；注释写明 FS-1 review 已记录的缺陷根源 + B workspace FastCDC GEAR 表基址暴露路径；服务侧 asm! clobber 声明保留为纵深防御）**。修复后 B 的 store/shell 零死亡、B 命令族全链、双向切换输入路由实测通过。⑤ **判定迁移清单（逐条）**：VERIFY——(1) F2 B 侧共享区校验行 "HPA 0x89000000" → "HPA 0x8E000000 (B-clone)"（A1 声明）；(2)-(5) W1 ws_scenario 的 4 条 pm 侧 region 锚点 0x8c000000 → 0x8e200000（create/status/reuse/restart——allocator 预留前移的必然）。NORMAL——(6) RUN_HELLO_WINDOW 提示符 `^sos:` → `^\[A\]sos:`（身份前缀）；(7) WS_LIST2 4 → 5（B 侧 ws list +1）；(8) WS_CREATE2 HS 锚点 region 0x8c000000 → 0x8e200000；(9) restart HS 行 region 同迁；(10)-(12) app 侧 created/status/restarted check_line region 同迁；(13) ECHO_HI 1 → 2（B 侧 echo hi）；(14) LS_APP ≥1 → ≥3（B 崩溃后 ls ×2 + A ×1）。⑥ **A 计数判定污染审计表**（VERIFY 中 B 的可能输出 vs A 的计数判定）：死亡记录 "death record: pid " 恰 6——B 零（filler 走 DIE=exit syscall、watcher none → "death:" 非 "death record:"）✓；fatal scause=2/13/15 恰 3/1/1——B 零 fatal ✓；unknown syscall a7=0x5aa——B 无 ✓；IPC 池 grew/pre-expanded/reclaimed——B 内核 gate ✓；"death: pid 6 (P6)"/"death: pid 8 (ASM)" 存在性——B 的 filler 死亡为 "death: pid 5 (P3) watcher none"（slot 名）不撞锚 ✓；[sos-kernel] boot 行——B 恰贡献 1（新判定计数恰 2 = A + B）✓；[sos-services] pm 场景行（cap snapshot/death invalidation/W1 ws 行）——B 的 pm 走 normal_boot 不跑场景 ✓；B 的 normal_boot 三行（FS vfs created pid 13/cap grant FS_READ|FS_WRITE//bin populated）在 VERIFY 无对应计数判定 ✓（"created pid 13" 为 W2 新存在性判定——A 在 VERIFY 的 vfs 创建文案不同，无伪命中）。⑦ **双栈区块账**：B 的池/槽/区块全部 per-guest（B 内核自己的 8 块 MM 池 = 0x87600000..0x88200000 + 0x88400000 + 0x88E00000 死亡镜像复用块——偏移映射下同一常量天然成立；VERIFY 中 F2 探针块 0x87E00000 位于 B 池块 4，探针已死后 B 的 vfs 物化覆盖为良性（入档））；A 的资源账零变化；hivebase 资源账：VERIFY = 页表组 6/8、guest 槽 6/8（A/B/C-D/kernel/B2 探针/WB）；NORMAL = 页表组 5/8、guest 槽 5/8（A/B/C-D/kernel/B2 内核）+ 动态 W2 循环。⑧ **B 区装配域镜像与 MM 池几何**：B 的内核 tiled @0x87000000；pm@0x88C00000、mm@0x87200000、ipc-reg@0x87400000、store@0x88200000、assembler@0x88600000（run.sh loader；client-store@0x88400000/client-test@0x88E00000 移除——两址为 B 的 MM 池死亡镜像复用块，B 峰值 exec 8/8 以零页数据块使用，无镜像依赖）。⑨ **B 侧 FS 授权到期缺陷（W2 NORMAL 首轮实测定位与修复，行级）**：B 的 pm 在 normal_boot 授 shell FS_READ|FS_WRITE（timeboxed rdtime deadline ~100s，FS_GRANT_SLICES_LONG(2000)）；A 的整段命令相位 ~90s 期间 B 后台空转、无 exec 刷新链——B 的首命令 STAT 时授权已过期（pm cap_query CapExpired 消费 → 后续 CapDenied，"vfs err 7" 全命令失败，实测日志行级定位）——**且 pm 自身（pid 1）的 FS 授权同批到期**（handle_exec 的 vfs READ 以 pm 身份查询——shell 单侧修复后 exec 仍在 pm READ 步 CapDenied，二轮实测定位）。修复 = **shell 侧授权自刷新**（service_shell.rs exec_cmd：STAT 得 CapDenied → 经 pm CMD_CAP_GRANT（demo caps 同款既有通路，零新协议/零新 pm 代码）重授**本进程与 pm 自身**的 FS_READ|FS_WRITE（时限 DEMO_FS_REGRANT_TICKS = 与 normal_boot 长授权同款）→ 重试一次；随后每次 exec 的 pm 侧刷新（M2 handle_exec）维持授权链存活）。timeboxed 授权语义不破坏（刷新即授权生命周期本义；demo caps 的 revoke→CapDenied 证据路径不经 exec_cmd 的 STAT 不受影响）。⑩ **NORMAL 驱动与等待面修复**：normal_retry 的注入就绪等待锚点自 `[B]sos`（B 提示符——9 字符打印可被轮转切分，实测切于 "]" 与 "sos:" 之间 → 裸 grep 永不命中 → 等待超时 → 注入迟到 → watchdog 误杀）迁至 **HS 原子行 `ws op: self -> ws id 1`**（B 的 shell GO 证据——HS putstr 单 trap 流内完成不可切分，W1 review 纪律）；run.sh 的 [B]sos 判定保持 check_line（LOG_FLAT 双锚点——碎片拼接后命中，切分免疫）。NORMAL 的 NET_DEATH_NONE 计数迁移 2 → 3（B 的 normal_boot 同款 vfs 相位 slot-12 filler 死亡 +1）；ECHO_HI 1 → 2、HELLO 恰 2、crash invalidation 恰 3（A run crash + A demo crash + B run crash）、LS_APP ≥3（B 崩溃后 ls ×2）、WS_LIST2 4 → 5（B 侧 ws list）——全部 W2 相位连带的判定迁移，入 ⑤ 清单。⑪ **压力与 flake**：VERIFY 修复前 3/3 连续全过 + Fix A 后复验 2/2 连续全过（另 1 次 coder 自伤——运行中编辑 run.sh 致 shell 增量读脚本语法错，非系统缺陷、不计入，已按纪律不再运行中改脚本）；NORMAL Fix A 后 3/3 连续 attempt-1 直过（每轮全证据复核：[B]sos ×9、switch 1/0、mkdir /demo、demo net round ×2、crash invalidation 恰 3、exit protocol pid 10、SRST 双收口、PANIC=0；首轮缺陷定位失败 N 次不计入终稿）；已入档既存类环境性 flake（F2 首轮转处/宿主高负载）未出现。⑫ **demo net 抢占竞态（coder 打回 → 架构师裁决 A，2026-08-17；W2 打回根因链行级证据）**：NORMAL 终稿压力期 A 侧 `demo net` 稳定失败（~2/4 次）——`fatal: pid 12 (NET), scause=15, sepc=0x400006d4, stval=0x40403ff8`（net rust_main 首条 store 打 W 块，未映射）落在 `process_create` 证据行打印途中 → `watch: pid 12 = InvalidPid` → PANIC。根因链（rdtime 打点实测，/tmp/w2dbg_t1.txt）：① 内核 `next_running(1)` 线性扫描跳过 Blocked 的 shell/fillers/vfs——pm 被 VSTI 抢占后唯一 Running 的下一进程 = 刚创建的 net(12)；net 第 1 片 = entry yield 回 pm、第 2 片 = rust_main → fault（两次调度事件）；② 每片调度 = VSTI 注入（from-U 时间片轮转）；注入节奏实测健康（STIP 成对 ~3.5ms 内 + 对间 ~50ms；guest deadline 恒 rdtime+~0x79500 ≈ 49.7ms——定时器链路无 bug）；③ 窗口 = create→watch ≈ 90–150ms（~75 字符证据行 × 每 entry ~1.2–2.0ms——**大头 = 每轮 ~90 字符 rotate 证据行（W1 证据契约逐字固定）+ B2 常驻 churn**）→ 两次注入（~50ms 间隔）轻松落入；④ W1 从未触发 = B2（F2 探针）早死 → 轮转退化 A-only → 每 entry ~30–50µs → 窗口 ~2–4ms ≪ 50ms。in-surface 排除表（逐项）：减慢/停止注入（FS 授权按 slice 过期→FS-1 判定断）、轮转量子调参（rotate 行成本主导 + W1 判定漂移）、NORMAL 抑制 rotate 行（窗口 ~2–4ms 但残留 ~2–5%/次 flake，违反零 flake 不变量）、console 突发期延迟注入（时序启发式 = flake by design）、net entry recv 门控（cache 区镜像 R|X——recv 缓冲必须落 W 未映射，循环依赖）、加长 TIME_SLICE（C1/C2 slice 语义 + FS slice 经济）、新 syscall（违反不变量①）。**裁决 A 执行（service_pm.rs handle_net_demo）**：process_create → map_block×3 **零 VU 输出直连** → 证据行逐字合并打印（create 行仍先于 map 行——判定锚点不变）→ cap_snapshot_record → watch → GO；窗口缩至 ~10 条 VU 指令（µs 级，残留 ~1e-5/次可接受）；窗口内死亡由 map_block InvalidPid 显性 PANIC 兜底（不静默）。裁决 B（内核 Created 态）被拒（爆炸半径不符）。执行后 NORMAL 连续 3/3 attempt-1 直过（demo net 零 PANIC）。
- **W2-FIX 交互缺陷修复（2026-08-17，用户实测三缺陷）**：① 切到死 workspace 交互冻结（W1 workaround「模式门控终止」：NORMAL 探针越界自杀 → `ws switch 2` 后前台 = 死 guest → getchar 路由无处可去）② 创建第三个 workspace 看似失败（同一根因——create 全链成功但探针即死）③ switch 后提示符不立即出现（B shell 不知自己成为前台，无重印机制）。**实现**：guest_w.S 移除模式门控自杀——**终稿 = 20ms deadline + WFI 睡眠、零 VSTIP 机制**（目标 1 的「恒 spin」实测不可行，根因链三段：a) spin 探针（200ms 片）的远期 deadline 恒占轮转「干净进入」槽（唯一无 pending VSTIP 的进入 = 内核 guest 的 VU 时间片来源）→ 内核 A/B 每次进入都带 pending VSTIP → 立即 set_timer 轮转 → VU（shell）永无执行 → getchar 轮询停 → 输入链冻结（'D' 实测 ws create 后冻结 ~13min；rotation trace 实证风暴中内核干净进入 = 0）；b) 片长缩至 20ms 后干净进入槽轮转回内核 guest（trace 实证），但探针 VSTI 应答链暴露 QEMU 11 不可靠面——VS 级陷阱清 vsstatus.SIE 且把 vsie.VSTIE(0x40) 消费翻译为 STIE(0x20)；探针 handler 无 sret 路径（set_timer ecall 落入 HS 轮转离开）→ 不显式重开则下一次注入永不交付（僵尸：deadline 被 HS 置 MAX、saved VSTIP 永挂 → 全 deadline MAX 时全系统无 trap 楔死）；显式重开（SIE+VSTIE+清 sip bit5/6）实测 3 次完整应答后仍落入无限重发循环（'12' marker 实证——pending 位在应答后仍存活，软件记账经 putchar 陷阱的 saved/restore 每轮重建 pending）；c) 终稿移除 VSTIP 机制（stvec/vsie/SIE 一律不装）——注入的 pending VSTIP 无使能位永不交付；探针每次轮转访问的 set_timer ecall 由 HS 清除 CSR 位（trap.rs SET_TIMER 分支）→ pending 不残留。20ms ≤ 内核片 50ms → 探针 deadline 恒为最小 → 干净进入槽轮转回内核 guest（trace 实证内核干净进入 5818 次/轮、交替干净/pending 健康）；d) **WFI → spin 终稿修正（架构师裁决扩面后）**：WFI 睡眠使 vCPU 停摆、QEMU 11 虚拟时钟停止推进 → 时钟驱动的 STIP 唤醒与 chardev 主循环自愈全停摆——'N' 实测 serial trace 在探针首个 WFI 后访问率自 ~600 行/s 塌缩至 ~2 行/s、输入链永久停顿；monitor 聚焦切换注入实测恢复（stdio 路径存活、字节滞留 mux/串口侧——断点逐环取证：serial RBR 读路径 accept_input 无条件（QEMU 11 serial.c 源码核证）、mux 按聚焦前端 per-ring 缓冲、fd watch 由 io_watch_poll 的 can_read 电平转换重建、聚焦切换经 mux_chr_update_read_handlers 重建 stdio watch——WFI 停摆虚拟时钟后全部自愈路径失去主循环迭代驱动）；spin 保持 vCPU/时钟推进，STIP 每 20ms 正常抢占，轮转与输入链健康（CPU 燃烧可接受——探针语义；20ms 片 ≠ 「恒 spin」的 200ms 饥饿根因，diag-5 trace 实证 20ms spin 下内核干净进入恢复）。workspace.rs ws_switch 三重校验（在册 → Running → 交互；per-ws-id 交互标志 INTERACTIVE——内核装配域注册处 mark_interactive（ws 0 kernel A / NORMAL ws 1 B workspace 内核 / VERIFY ws 2 WB）、release() 清除防 destroy 后同 id 探针继承）+ 三种 HS 结构化诊断行 + 前台不变；service_shell.rs 读行循环 NoData 路径每 512 次查一次 op 6 fg 位（false→true 跳变 → prompt() 立即重印，含 [A]/[B] 前缀与 cwd；VERIFY quiet() gate 零改动）；op 6 诊断行 per-ws-id 一次性门控（周期重查不刷屏；既有判定锚点全锚定首次调用）+ A 的 B 创建仅首次 op 6 触发（周期重查不复活 destroy 后的 B）。**判定迁移清单（逐条）**：D1 'D' 的 W1 ③ status 注释迁移（Dead → Running；锚点本不含状态零改动）；D2 guest_w.S boot 行文案（"mode-gated: VERIFY spins, NORMAL terminates" → "20ms deadline + spin"；全部判定只锚定 `[guest-W] ws probe boot` 前缀，零迁移）；D3 'D' 新增 switch 2 拒绝计数恰 1（normal_retry 注入恰一次）+ switch 1/0 后 [B]/[A]sos 顺序判定（W2FIX_FLAT 专用归一化流——保留 [hivebase] ws op 行作原子顺序锚点）；D4 'N' 用户序列条件判定（switch 1 行存在才验证拒绝 + 双顺序——verify-normal.sh 旧序列兼容）；D5 normal_retry 序列追加 `ws switch 2`；D6 apps/ws switch 错误行用户可读化 + 文案从简（镜像 14016B 字节预算——BIN_APPS len 在授权面外不可迁）。**验证**：VERIFY 2/2 全判定回归 EXIT=0（rotate: entering guest W2 ×19、boot 行、status Running、op 6 self 2 全证据；PANIC=0）；'D' 3/3（normal_retry 全判定集——含 switch 2 拒绝计数恰 1 + [B]/[A] 顺序判定）；'N' 3/3（用户实测序列全链 ws create→Running→status 2→switch 2 结构化拒绝+前台不变→switch 1→B echo hi→switch 0→[B]/[A] 提示符即时重印→exit→SRST 双收口，EXIT=0 零噪音断言零 flake）；host 不回归（apps 16/16 + lore-store 12/12）；五 crate + apps riscv 构建零警零错；W3（真实交互 workspace 含 shell）仍为 Deferred 大项。
- **W3（Deferred）**：跨 workspace 共享的用户面暴露（共享 cache 目录化）+ workspace 级配额查询/调整。**MEM-1/5/6（2026-08-18）**：op 7 相邻 grow + op 8 quota + op 9 高地址 shrink（id 0/1 不可）。非相邻 / 共享 cache 目录化 / id 0/1 sudo 仍后置。
- **约束**：F2 轮转/共享语义不回归（B2 探针证据保留或等价迁移）；per-guest 定时器/轮转语义不动；hivebase 改动独立 review（F2 先例）

**当前路线（2026-08-16 批准；2026-08-17 全部完成）**：FS-1（完成）→ N1（完成）→ M1（完成）→ M2（完成）→ **FIX-HS（完成，架构师 review 通过 2026-08-16：双根因机制级闭环——①HS sret 的 SPP 无条件置 1 使 VU 来源陷阱 sret 落入 VS 特权（QEMU helper_sret/STIP-V=1 不区分 VS/VU 实证）②vsepc 跨轮转 stale 携带（B2 探针 spin PC 0x85e00090 流入 kernel guest）；修复 = trap_priv（hstatus.SPVP 落盘）+ vsepc 按 guest 保存/恢复；TRAP_RING 取证 + sync-vsepc 反例指纹入档；coder load 扰动压力 20/20 零 flake + VERIFY 3/3，架构师独立复验压力 6/6 + VERIFY 2/2）** → **W1（完成，架构师 review 通过）** → **M3+N2+N3（完成，架构师 review 通过）** → **W2（完成，架构师 review 通过 2026-08-17：独立复验 VERIFY 1/1（review 修正 W2_FLAT 归一化后）+ NORMAL 1/1 attempt-1 直过；双 workspace 并存可见——B workspace 真实内核自驱启动 + 前台切换 + 输入路由 + 隔离 + SRST 双收口；coder 打回 demo net 抢占竞态 → 裁决 A + entry.S t1 修复追认入面）** → **三模式 debug 分级（完成 2026-08-17：'V'/'D'/'N' 三元化——K 原则最终形态，见状态表行与本轮 Coder Result）** → **W2-FIX 交互缺陷修复（完成 2026-08-17：打回后按架构师裁决扩面修复——探针 20ms spin + 零 VSTIP 终稿 / switch 三重校验 + 前台不变 / shell 前台跳变提示符重印；VERIFY 2/2 + 'D' 3/3 + 'N' 3/3，见状态表行与本轮 Coder Result）**。**路线收口：W3（跨 workspace 共享用户面）+ workspace 配额 + N3 demo 切换条目为 Deferred 后置项。** **M4（完成 2026-08-17，D53）**：coreutils 仓库规范与框架文档化（COREUTILS.md + ROADMAP.md + 全局文档同步，零代码）——实现批次规格已入本文件（M5 九字段见 Task M 系列 M5 行；M6/M7/M8 行已立），OS 侧依赖实现（ROADMAP 清单十条）由用户选定后在对应任务系列立项。**Shell-app（实现完成 2026-08-17，D54；QEMU 门禁通过，待架构师 review）**：`/bin/shell` 用户态应用替换 NORMAL boot 服务 shell（第 14 命令 + pm boot exec + VERIFY 保留服务 shell + 判定迁移）——架构权威 `docs/SHELL-APP.md`；VERIFY 1/1 + 'D' 3/3 + 'N' 3/3，见 Task Shell-app 节。**M5（计划批准待启动 2026-08-17，D55）**：E1 槽自描述头 + E2 parse_opts + E3 scaffold + wc pilot（第 15 命令；九字段规格见 Task M 系列 M5 行；基线互指——Shell-app 先行则本任务基线 = 14 命令、反向顺序则文案同步迁移）→ **M6+（backlog 批次，待用户选批立项）**；OS 侧依赖实现（ROADMAP 清单十条）由用户选定后在对应任务系列立项。

### Task SM 系列：多 hart 调度演进（2026-08-17 立项，D56–D64；用户逐项确认十决策）

- **状态**：计划批准（架构师 2026-08-17 提交）。决策权威 = `ARCHITECTURE.md` §2.9 + §4 D56–D64；本行是任务拆分与路线的权威来源。设计输入 = scx/sched_ext（机制/策略分离、DSQ、central、watchdog）+ rCore-N SMP 报告 + K210 多核移植报告（启动协议/per-hart 锚定/单所有权与 .bss 教训——两文档要点已并入 §2.9）。
- **路线**：**S0 → S1 → S2（含 preflight）→ S4**；S3/N5/单 guest 多 vCPU/用户态策略服务/控制台 Phase 2-3 为 Deferred（各自触发条件见 ARCHITECTURE §6）。**D57（S2 preflight ① 固件升级）落地完成（2026-08-17，D57-A）**：构建/适配/文档已落地，回归②（'D' run crash 陷阱链断裂）经固件补丁恰一项（medeleg bit2/bit4 委派恢复）行级闭合。**回归①已修（2026-08-17，裁决 A）**：`p1.S` 序无关收包（按 sender 判别 PM 回复 vs P3 hello，齐包后规范序打印）+ E6 洪水改为灌到 QueueFull（不假设 17+1 原子——新固件下 MM 可在洪水中途获调度排空）。VERIFY 1/1 EXIT=0 全判定通过（含一次 FS_WRITE 授权行被 rotate 切行的环境性 flake，平静重试即过）。'D'/'N' 路径 p1 静默，零行为变化。
- **S0 规则与登记**（纯文档/注释，零行为变化）：R1–R11 已在 ARCHITECTURE §2.9 生效；产出「单 hart 假设登记清单」——全部「单 hart 顺序执行」SAFETY 论证处（workspace.rs/alloc.rs/lifecycle.rs/bump 等 35+ 处）+ HOST_FRAME/CURRENT_GUEST/run_rotation static mut（6 个）的多 hart 迁移标注 + boot 契约显式化（`rust_main(hartid)` 分流语义 + 停靠 = .bss 屏障不变量，K210 教训入档）。允许改动面：注释与文档。
- **S1 机制面（单 hart 运行，默认 RR 零回归）**：① `pick_next` 决策点抽象（hart 中立契约：输入 = 本 hart 视角队列快照值语义——R2；替换 `next_runnable` 线性扫描为策略回调，默认 RR 语义逐字等价）；② **guest 状态机四分**（D61：Ready/Running(hart)/Dead/Done + 单所有权不变量——K210 double-run bug 类预防；ws_status/switch/destroy 校验面适配，状态可见语义零变化）；③ idle disarm（guest 自我报告空闲 → deadline=MAX 不参与轮转；S2 接 UART RX 中断唤醒，D60）；④ 饥饿 watchdog（per-guest 连续未选中计数超限 → 结构化诊断 + 强制调度一次；pick_next 非法返回 → 结构化错误 + 回退 RR——两者负向可断言）；⑤ R8 输入串行化重构（poke+getchar 只由前台宿主 hart 执行，后台只查 FOREGROUND 返回 NoData——单 hart 下零风险、S2 前置必修）。禁止：改 RR 语义、改 VERIFY 判定、引入锁/原子（单 hart 尚不需要）。验证：VERIFY/NORMAL 既有判定逐字回归 + 新增负向锚点（饥饿诊断、非法 pick 回退）；host 测试不回归。
- **S1 实现（2026-08-17；代码落地，QEMU 由主会话串行——Shell-app 同日 VERIFY 1/1 / 'D' 3/3 / 'N' 3/3 覆盖默认 RR 零回归）**：hivebase `sched.rs` = `QueueSnapshot` 值语义 + `pick_next`/`pick_next_rr`（VERIFY 恒 RR，次序 kernel→B2→W2 与原 `next_runnable` 环形扫描等价）+ `rotate_to_next`（park Ready → pick → mark Running{0}）+ 饥饿阈值 **64** + idle_disarm HS 钩子（既有 guest 不调用）。`GuestState` 四分：`ws_status`/`ws_switch` 可见语义 Ready≡Running=0。R8 谓词 `is_foreground_host_hart` / `this_hart_may_touch_uart`（S1 poke 仍一律执行）。S0 R1 三分法注释落在 hivebase static mut + boot `rust_main(hartid)` / `entry.S` .bss 屏障。交叉构建 hivebase+boot release。负向锚点未进 `run.sh`（只打结构化行）：`[hivebase] pick_next: invalid handle ` / `[hivebase] starve: guest `。
- **S2 preflight（S2 前置，可独立立项先行）**：① **固件升级 rustsbi 0.4.1（D57）——评估完成 + 落地执行中（2026-08-17；评估报告 = target/fw-eval/REPORT.md（gitignored 评估产物），结论与本行决策记录为权威）**。**决策记录**：新固件 = rustsbi/rustsbi main @ **b317b309**（RustSBI Prototyper，jump 模式 0x80200000；旧 rustsbi-qemu 仓库已归档、b82151a 旧路径废弃）；工具链 = **nightly-2026-05-11**（上游 pin；3 个近期 nightly 干净构建中选定）；**补丁集 = 恰此一项（D57-A 决策，2026-08-17）**：`rustsbi-prototyper-medeleg-delegation.patch`（fw-patches/）——保留 medeleg bit2/bit0/bit4 委派 S（上游 main.rs:171-180 无条件清除 bit2/bit4 遮蔽 H 扩展 hedeleg 委派，根因链见「D57 阻断」回归②；bit0 上游本就未清）；M 态软件转发保留给真实 M 态陷阱（bit9 ecall-from-HS 与 bit6 store/AMO-misaligned 仍留 M）；build-fw.sh 断言 = 补丁集恰此一项（porcelain 恰 1 文件 + 工作树 diff 与补丁逐字节一致，未知改动仍拒）。旧 4 补丁 nakedasm-srst/fast-trap-naked/aclint-naked/getchar-nonblock 全部废弃删除——SRST 上游已修（直写 MMIO+wfi，退出码 0 确定性）、naked asm! 上游已修（aclint/fast-trap git rev 依赖已 naked_asm! 化）、getchar 上游原生非阻塞）；**Sstc「boot 即挂起 STIP」= 必处理项，我方适配（落地）**：hivebase configure_traps 启动期写 `stimecmp = usize::MAX`（HS 经 menvcfg.STCE=1 可写，探针实证；旧固件无 Sstc 无此问题；注释见 hivebase trap.rs）；构建 = build-fw.sh 重写（补丁集恰一项 + config.toml 复制（include_toml 编译期嵌入）+ `-Zbuild-std=core,alloc` + pie + remap-path）+ 产物 sha256 重锁 = **ad5ed6154c61…008f42**（D57-A 补丁后构建实测；零补丁基线 cbbca7510…890f7 与评估候选逐字节一致，存史）。**平台事实三条入档**：① em-dash 双编码消失（新固件 console 输出干净 UTF-8——实测新固件日志 0 处 garble / 13+ 处干净 em-dash，旧固件全日志百处级 "â€"" 形态；既有判定均「截断于 dash 前」——兼容零迁移，run.sh 注释与 Task J 行事实已同步）；② `-smp 2` 下 boot hart 由 QEMU BootROM 竞速决定（评估实测两次分别 hart 0/1；本任务落地复验 8/8 次 hart 0——单机竞速倾向、非固件确定性；未启动副 hart M 态 wfi 停靠零干扰，firmware 横幅 Enabled HARTs [0,1] 与完整链正常推进）；③ stvec 目标必须 4 字节对齐（探针教训——SUBALIGN(4)；sec_trap 曾落 0x80200022 → stvec mode=2 → 重入风暴）。**验证状态（D57-A 落地完成，2026-08-17）**：五 crate + apps 干净重建零警零错 ✓；VERIFY 1/1：B1/B2/C1/C2/D1 判定全过 + 零 PANIC + C1 定时器行（S-timer→ack(MAX)→hvip.VSTIP injected）保持——如实停在回归①（D2 OK 缺失 + "[P1] PM reply FAIL" 消息序失同步签名，与阻断记录同相位；不掩盖、不在本任务修复）；'D' 3 轮驱动 2 次 attempt-1 全过（run crash → F1b 死亡接管 → shell 继续，crash invalidation 恰 3 / 零 PANIC——回归②闭合）+ 1 次 attempt-1 环境性 flake（demo net GO 后 IPC 队列消息损坏致 (0,0) InvalidArg 死循环；run-1/run-3 同相位 byte-exact 干净、attempt-2 重试即过，签名与 Task K ② 已入档病类同族）；SRST 压力 10/10 退出码 0 零 panic（'N' 形态全链 boot→exit；W2 SRST 行 10/10）；'N' 纯净 NORMAL 判定集 1/1 EXIT=0 ✓（零补丁落地时记录，SRST 正常关机 + 零噪音断言 + 0 garble）；T2 探针行级证据 vscause=2 硬件直写（对照 M-delegate 基线 VS 视图 scause=0）。**D57 阻断（coder 打回，待架构师裁决；2026-08-17 落地实测，两起独立回归）**：**① VERIFY**：全判定链在新固件下系统性停在 D1 相位（2/2 复现，同一切点）——P1 的 recv 先收到 P3 hello（magic d1d1d1d1）而非 PM 的 create 回复（"[P1] PM reply FAIL" → 消息序失同步 → D2 永不收口 → 兜底超时）。根因链 = **P1 的消息序假设（pre-existing 竞态）被固件切换暴露**：P1 假设 PM 回复先于 P3 hello 到达（同接收者 FIFO = 到达序，D31 契约不保证跨发送者序）；PM 的 handle_create 在回复前还有 cap snapshot/watch/负向测试多个打印段——新固件使 guest 侧有效执行速率/相位漂移（M 态 console 路径速度差异 + boot 相位迁移），时间片边界恰落入 create→回复窗口（旧固件相位下 30+ 次 VERIFY 从未触发）；切点逐字节一致（tick 3→P2、tick 4→P3 后 P3 hello 抢先）。**② 'D'（interactive-debug）——根因已行级闭环（2026-08-17，逐环取证）**：A 的 run crash 注入点确定性内核 PANIC（2/2，同点同址）——"PANIC: unhandled trap scause=0xc, sepc=stval=0x80200f5c"（0x80200f5c = _hs_trap_entry 反汇编实证）。**完整陷阱链（QEMU -d int 全系统 trace + /tmp/d57-trap-probe 隔离探针 + QEMU 11.0.3 源码三层实证）**：① crash app（VU，VA 0x40000000）执行 0x0000（illegal）→ ② QEMU 交付序（cpu_helper.c:2355-2358）：`mode = (medeleg bit2 ? S : M)` **先于** hedeleg/vsmode_exc 判定——新固件 main.rs:171-180 无条件清除 medeleg bit2/bit0/bit4（旧固件 bit2 委托）→ VU 非法指令改投 **M 态**（hivebase 的 hedeleg bit2 被 medeleg 遮蔽，F1b 路径失效）→ ③ 固件 illegal_instruction_handler::delegate()（trap/handler.rs:217-233）软件转发：写 S 级 sepc/scause/stval + MPP=S + mepc=stvec + mret，**不处理 H 扩展（不读 hedeleg、不清 MPV）** → ④ QEMU helper_mret（op_helper.c）：prev_virt = mstatus.MPV（陷阱入 M 时 cpu_helper.c:2463 置 1）→ **以 VS 模式（V=1）mret 到 HS stvec** → ⑤ VS 模式在 0x80200f5c 取指（内核 guest 页表无 0x80200000 映射）→ exec_page_fault（scause=12）→ hedeleg bit12 → 内核 from-S（sepc ≥ 0x80000000）→ PANIC。**隔离探针实证**：T3（VS 源 0x0000）→ 转发再入证据 ss=vsscratch 标记 0xBEEF0003（V=1 实证）、scause 视图=0（合成的 scause=2 落在 scause_hs，VS 视图不可见）、sepc 视图=guest 自身 sepc；T2（VU 源 0x0000，hedeleg bit2=1）→ 同款 M-delegate 链（trace 单条 illegal 后无后续 trap + 记录视图 V=1）——hedeleg 被 medeleg 遮蔽的直接实证。**三路径判定**：a）固件配置开关 = **无**（medeleg 清除无条件硬编码；config.toml 无陷阱键；hypervisor feature 仅影响 rfence.rs）；b）hivebase/hs_entry.S 适配 = **不可行**（转发再入在 guest 页表下执行，HS 入口代码根本不会运行——取指先 fault；合成陷阱态在 HS 级视图不可见；任何适配需把 HS 代码映射进每个 guest = 隔离破坏）；c）**固件契约断裂成立**——delegate 软件转发是纯 S 模式（无 H）设计，与 H 扩展 hypervisor 的 hedeleg 陷阱委托模型不兼容。**修复候选（供用户 D57 决策，均在授权面外）**：① 回退旧固件（b82151a + 4 补丁，git 历史完好；代价 = 失去 HSM/IPI/SUSP/RFENCE——S2 central 无 SMP 能力）；② fork prototyper 修 delegate 的 H 语义（V=1 源陷阱经 hedeleg 注入 guest（写 vscause/vsepc + 回 vstvec）或至少清 MPV 使 V=0 转发 + hs_entry 适配合成陷阱）——「零补丁」目标需重新定义为「固定 commit 源码构建」（fork 非补丁集）；③ 上游 issue/PR 等合入（周期不可控）；④ 另寻固件（无现成替代）。回归①修复候选：A）p1.S 序无关收包（D31 契约不保证跨发送者序，demo 假设修复的正当所有者）；B）service_pm handle_create 先回复后负向（窗口缩至 ~50µs，残留非零 flake 面）。评估报告 §3「全链推进」仅覆盖 NORMAL 形态（服务场景链从未在新固件上运行过）——VERIFY/'D' 场景链的回归缺口即本次落地暴露。**D57-A 决策执行记录（2026-08-17，用户确认，回归②闭合）**：修复候选 ①-④ 中经用户决策取「补丁恰一项」路线——新固件 + `rustsbi-prototyper-medeleg-delegation.patch`（medeleg bit2/bit4 清除移除，bit0 上游本就未清；bit9 ecall-from-HS 与 bit6 store-misaligned 留 M 的真实 M 陷阱处理不动）；build-fw.sh 断言放宽为补丁集恰此一项（porcelain 恰 1 文件 + 工作树 diff 与补丁逐字节一致）+ sha 重锁 ad5ed6154c61…008f42（本任务构建实测）。验证：五 crate + apps 干净重建零警零错；VERIFY 1/1 到 D2 判定前全过（B1/B2/C1/C2/D1 判定命中、零 PANIC）并如实停在回归①（D2 OK 缺失 + "[P1] PM reply FAIL" 消息序失同步签名）；'D' 2/2 attempt-1 全过（run crash → F1b 死亡接管 → shell 继续，crash invalidation 恰 3、零 PANIC）；T2 探针复验行级证据 = vscause=2 硬件直写（对照 M-delegate 基线 VS 视图 scause=0）——medeleg → S(HS) → hedeleg bit2 → VS stvec 链恢复实证；SRST 压力 10/10 退出码 0 零 panic；旧固件链回退面保持（rustsbi-qemu.bin/源码原位，git 历史 sha 94978ea4… 未动）。② 平台事实矩阵实测入档：mp_hook 停靠与 `send_ipi` 唤醒（副 hart 打印 hartid）、`-smp 2` H 扩展 per-hart CSR 矩阵（hgatp/hvip/hedeleg/hideleg 逐项，类比 B1 平台事实流程）、hvip/mip 共享存储 quirk 多 hart 表现、console_putchar 多 hart 并发行为、副 hart HS 栈来源（必要时 hivebase .bss 自备 per-hart 栈）、UART RX 中断能力（PLIC/UART16550，D60 前提）。产出 = 平台事实条目并入对应模块头注释 + PLAN 本行。
- **S2-1 实现（2026-08-18；唤醒链落地，副 hart 停靠不进 `run_rotation`）**：固件 boot hart 竞速（D57 平台事实②）→ 第一个进入 payload 的 hart 做全局 init（R11），HSM `hart_start` 拉起其余 hart（`_start_secondary` 不二次清 .bss，K210 屏障）。副 hart 进 HS 后停靠——S2-2 才进 `run_rotation`（HOST_FRAME 尚未 per-hart）。`send_ipi` 返回 success，但副 hart 在 SIE=0 下读 `sip.SSIP` 恒 0（开 SIE 需 stvec，属 S2-4）；唤醒可见性 = 共享 `KICK` 旗 + `entered`/`kick received` 行。D59 Phase 1 提前：`putstr`/`putdec`/`puthex` AMO 锁 + irq-save（单次 helper 连续）。`verify-mp.sh`（-smp 2，固件+boot，20s）：副 hart 进入 + kick。VERIFY `-smp 1` 1/1（一次 FS_WRITE 切行重试）——`hart_start skipped` 一行，场景链零回归。sos-kernel 零改动（D58）。
- **S2-2 实现（2026-08-18；per-hart 锚定，副 hart 仍停靠）**：`HOST_FRAMES`/`CURRENT_GUESTS` 各 4 槽（stride 256/8）；`GuestContext.host_hart` @ 0x140（陷阱入口 tp 是 guest x4，不能用来索引）；boot `tp=hartid`；`hs_entry.S` 按 hart 索引。per-hart `IDLE_CTXS` 就位。`verify-mp.sh` 追加 `S2-2 host_frame hart N ok`。VERIFY `-smp 1` 1/1（2026-08-18，E4 后复验）。sos-kernel 零改动。
- **S2-3 实现（2026-08-18；`Running(hart)` 落地，副 hart 仍停靠）**：`rotate_to_next` / `run_by_handle` / 初态标 `Running { this_hart_id() }`，不再写死 0。`-smp 1` 恒 hart 0。副 hart 不进 `run_rotation`（无 S2-4 RPC 前双跑）。sos-kernel 零改动。
- **S2-4 实现（2026-08-18；RPC 槽 + boot ping）**：决策 hart = init hart（R11）。`rpc::call` 同 hart 本地、跨 hart 写槽 + `kick_hart` + 忙等 DONE。WS12 经 RPC（smp 1 = 本地）。副 hart kick 后 ping，`verify-mp` 见 `S2-4 rpc hart N ok`。副 hart 仍停靠。`serve_boot_ping` 须收齐 **全部** 副 hart ping（`-smp 4` 三发；过早返回未完成的 `call` 卡死）。sos-kernel 零改动。
- **S2-5 实现（2026-08-18；关机法定人数）**：`HALT_DRILL`/`HALT_REAL` + ack 位图。副 hart 忙等停靠（SIE=0 WFI 看不见旗）。boot 演习收齐 ack 不 SRST；真 SRST 前 `halt_secondaries_for_srst`。`verify-mp`：`halt ack` + `halt quorum ok`。`-smp 1` 无副 hart 直接过。
- **S2-6 实现（2026-08-18；控制台纪律）**：panic owner 选举 + emergency raw UART；R8 有副 hart 时仅前台宿主 poke UART；R4 starve 行仅决策 hart。D59 Phase 1 锁沿用。D60 UART RX 中断路由仍后置（需 SIE+PLIC）。
- **S2 central scheduling（-smp 2 验证 / -smp 4 验收，D56/D58）**：六个机制件（每个独立可验收）：S2-1 副 hart 唤醒链与 boot 分流（**已落地**，见上；ceiling = 副 hart 停靠）→ S2-2 per-hart 锚定后才「各自 run_rotation」（R6/R11）；S2-2 per-hart 锚定（sscratch/当前 ctx 锚定方案——HOST_FRAME/CURRENT_GUEST/轮转 static per-hart 化，每 hart 有 per-hart idle ctx；K210 tp 方案为备选）；S2-3 状态机启用（S1 四分在 Running(hart) 上落地）；S2-4 WS12 跨 hart RPC（请求槽 + IPI kick + 阻塞等待——WFI+IPI，回复写回 guest a0/a1；R3/R9/R10）；S2-5 多 hart 关机协议（SRST 广播收口 → 执行 hart 终止当前 guest → 全部 WFI → 决策 hart 真正 SRST——W2 双收口语义多 hart 化）；S2-6 控制台纪律落地（D59 record 级 AMO 锁 + per-hart 格式化 + irq-save + panic owner 选举 + emergency raw UART；R4 决策 hart 独占调度诊断行；R8 前台宿主独占 UART；D60 UART RX 中断路由唤醒空闲 hart）。内核/服务栈零改动（guest 单 vCPU，D58——改动越面即打回）。
- **S4 前台优先策略（D62）**：`pick_next` 的新策略实现——前台 guest 优先获得时间片、后台让路（交互 guest 不被探针/后台饿死）；VERIFY 恒 RR；判定新增前台优先锚点，VERIFY 零回归。
- **S4 实现（2026-08-18）**：`QueueSnapshot.fg` 值语义捕获前台句柄。`pick_next`：VERIFY → `pick_next_rr`；NORMAL（'N'/'D'）→ `pick_next_fg`（后台片结束立刻回前台，从前台出发仍 RR）。两 guest 与 RR 同构；三 guest 以上前台每隔一片（探针不能连跑）。一次性行 `[hivebase] S4 pick_next: foreground-first (ws id N)`——'D' 存在性判定，VERIFY 负向不得出现。sos-kernel 零改动。
- **S4 验证（2026-08-18）**：host 无 hivebase 单测环境（no_std）。**VERIFY 1/1 EXIT=0**（S4 行负向未出现；全判定回归）。verify-mp -smp 2 EXIT=0。'D' 日志见 S4 行（ws id 0）。
- **实际使用 / debug 分离（2026-08-18）**：hivebase `mode_clean()`=`'N'`。HS 成功诊断（ws op / rotate 首入 / S4 行）在 `'N'` 静默。**`'N'` 不再于首次 op 6 自检拉 B**——`ws switch 1` 懒创建。apps-shell 仅前台印 banner/提示符（后台 B 不抢串口）。`'D'` 仍预创建 B + 全诊断（判定锚点）。VERIFY 收口创建 WB 时 `set_foreground(2)`——否则后台不印 `[B]sos`，W2 判定失配。**VERIFY 1/1 EXIT=0**（2026-08-18，vfs save/restore 后；一次 FS_WRITE 切行 + 一次收口前台未设，修后复验过）。
- **`/bin/shell` echo 后非法指令（2026-08-18，已闭合）**：`echo hi` 后 `scause=2 sepc=0x4000100c stval=0x61205d73`。行级窗口：boot materialize / rust_main / `exec-enter` 仍为镜像字 `0x864a002c`；`vfs_io(STAT)` 返回后 `0x40001000` 起 16B = `/bin/echo` 文件 `0x1000` 处 `"[sos-services] apps"`（echo 5104B）。**根因**：FS-4 `stat_meta` 为取 size 对文件做 `checkout_content`；store 协议把内容写在客户端块 offset 0（`STORE_IO_OFF`）。AD-3 单块下客户端块 = shell 镜像，STAT `/bin/echo` 把 echo 平铺盖住 `execute_line`。HPA 三分无别名；栈压穿已排除。**修**：① `StoreIpc` 每次 store 往返 save/restore `[0, STORE_IO_SIZE)`（READ/WRITE/HISTORY 仍要）；② lorefs 树条目带 size，`stat_meta` 不再 checkout。QEMU 'D' 短链：`echo hi` → `cd /tmp` → `ls` → `exit protocol pid 10`，零 pid 10 fatal。S4 非根因。
- **经验教训（2026-08-18，本缺陷 + 隔离回归）**：
  1. **共享块分区是契约，不是注释。** 协议写「客户端须允许 `[0, STORE_IO)` 被破坏」而 AD-3 把 `.text` 放在 offset 0——E4 把该区抬到 32KiB、FS-4 STAT 再 checkout，三件事单独都对，交在同一 HPA 上就是静默改 `.text`。以后：要么链接期/运行期断言「可执行镜像不得作 store I/O 客户端」，要么 I/O 根本不要打 offset 0。
  2. **非法指令的 stval 是被写进去的字节，不是译码误报。** 先对 **所有** 候选镜像同一偏移做 16B 比对。本例 `0x61205d73` 看起来像 shell `PREFIX`，其实是 echo@0x1000——两串共享 `"[sos-services] apps"` 前 16B。4 字转储 + 跨文件比对一次就能排除「PREFIX 被 memcpy 到 0x1000」。
  3. **时间切开的 peek 比栈假设便宜。** boot / `rust_main` / `exec-enter` / `after-stat` 四个点一轮 QEMU 就能定写者。先排除 HPA 别名和栈压穿是对的，但不要在排除后继续猜 pm 野写。
  4. **为元数据去物化整文件是设计倒退。** STAT size 应在写时落树。checkout 取 `len()` 会把任意 `/bin/*` 盖到调用者块头。
  5. **用户面隔离会吃掉判定生产者。** 后台不印提示符对 `'N'`/`'D'` 正确；VERIFY 收口断言 `[B]sos` 却依赖后台 B 印提示符。改 gate 时同步改断言，或收口时 `set_foreground`（本次做法）。
  6. **构建面：** apps/sos-services 必须在 crate 目录构建才吃到 `.cargo/config.toml`（`--oformat=binary`、链接脚本）。sos-services host 测从仓库根 `cargo test -p sos-services`。杀 QEMU 用 `pkill -x qemu-system-riscv64`，禁止 `pgrep -f`（会匹配到包装脚本）。
- **验证载体（D63）**：VERIFY 保持 `-smp 1` 逐字零回归；新增 `verify-mp.sh`（boot crate 所有权）承载 -smp 2/-smp 4 锚点（副 hart 进入、per-hart RPC 往返、关机收口、饥饿诊断负向、console 不交错 record 断言）；S1 由既有 VERIFY/NORMAL + 新增负向验证。
- **Deferred（各带触发条件，详见 ARCHITECTURE §6）**：S3 分层 DSQ（hart>4 或负载均衡需求）；N5 per-hart 时间统计（D64）；单 guest 多 vCPU；用户态调度策略服务；EDF 相对截止期；控制台 Phase 2/3；运行时策略热切换。
- **打回条件**：VERIFY 判定漂移且无法归因于本任务新增锚点；固件升级破坏既有平台事实且无替代路径（回报用户，D57）；S2 需要修改 sos-kernel 语义或共享契约（内核/服务零改动线被打破）；引入 BPF/verifier/热插拔类组件；S1 引入锁或改变 RR 行为。



## 4. 全局禁止事项（所有任务）

- 不引入宏内核组件——系统功能一律用户态服务。
- 不提前实现后置项（异构队列、统一虚拟内存、全量行为审计、UB 网络、自研组网）。
- 不新增架构中不存在的抽象/兼容层；发现与 `ARCHITECTURE.md` 冲突 → **停止并反馈**，不自行扩大范围。
- 测试必须经真实入口（QEMU 启动链 / 真实 IPC 调用），禁止手写中间状态宣称完成。
- 不修改 `ARCHITECTURE.md` 已决决策；需要推翻时先记录 ADR。

## 5. 里程碑

| 里程碑 | 范围 | 验收 |
|---|---|---|
| **M1** | A + B | HiveBase 在 QEMU 跑起来，两个 VS guest 页表隔离生效 |
| **M2** | C + D | 微内核 + 服务栈跑通，第一个原生 app 执行 |
| **M3** | E + F1 + F1b + F2 | 达成（2026-08-14）：包/装配 + 快照回滚/分支生效（POC 第一优先项；E2b 存储服务完成、F1 服务层装配完成、F1b 死亡报告通道完成、F2 双 guest 跨 guest 只读共享完成） |
| **M4** | G + H + I + J | Capability（G 已完成）、网络渠道（H 已完成）、wasm 双轨、交互闭环（输入 + 包启动 + shell）收口（2026-08-15 达成） |
| **M5（多 hart）** | SM 系列 S2 | central 形态验收：-smp 2 验证、-smp 4 验收——副 hart 唤醒链 + per-hart 执行环境 + 跨 hart RPC + 多 hart 关机 + 控制台 record 级串行化（D56–D64；VERIFY -smp 1 零回归 + verify-mp.sh 锚点全命中） |

> 注：Task M 系列的 **M4（coreutils 框架文档化，2026-08-17，D53）** 为应用层文档任务，不构成新里程碑，跟踪见 §7 任务状态表（`M4 coreutils 框架文档` 行）；其实现批次规格已入 PLAN——**M5（框架 E1/E2/E3 + wc pilot，D55）** 见 Task M 系列 M5 行、**Shell-app（D54）** 见其独立节；M6/M7/M8 批次与 OS 侧依赖实现（ROADMAP 清单十条）在立项时归入对应任务系列。
> 里程碑 M5 与 Task M 系列批次名 M5（D55）同号不同物：里程碑表列的是多 hart central 形态验收，Task M 系列的 M5 是 coreutils 框架实现任务——两处互不冲突（参照 M4 注的既有先例）。

## 6. 打回条件（coder 必须停止并反馈）

- 需要修改未授权范围、共享契约或其它任务 owned 文件
- 发现架构文档与实现冲突且无法自行消解
- 测试无法经真实入口验证
- 任何任务试图扩大 POC 范围（如引入后置项）

## 7. 任务状态（2026-08-13 起维护）

| 任务 | 状态 | 备注 |
|---|---|---|
| A 启动链 | 完成 | 固件 0.2.0-alpha.3 CI + sha256 锁定；真实 QEMU 验证 HS 进入。**D57 固件升级（2026-08-17，S2 preflight）**：固件 = RustSBI Prototyper（rustsbi 0.4.1 系 @ b317b309，jump 模式，补丁集恰一项（D57-A medeleg 委派恢复），nightly-2026-05-11，sha256 重锁 ad5ed6154c61…；旧链 b82151a + 4 补丁废弃，旧 sha 94978ea4… 保留在 git 历史可回退）；升级决策/平台事实/阻断项见 S2 preflight 行 |
| B HiveBase-H | 完成（M1 达成） | D28：恒等映射+静态分区+顺序循环；平台事实见 Task B 行；B1/B2 真实 QEMU 验证：A 非法指令→Dead、B 完整运行→Done、C 越界读 scause=21→遏制终止、destroy→create 地址复用、restart 重建、200MiB 配额拒绝、SYSTEM 拒绝，退出码 0 |
| C 极简微内核 | 完成 | D29/D30/D31：内核为 VS 级 guest、VS 级 Sv39 页表、VS 定时器虚拟化、shared/ 契约；真实 QEMU 验证：C1 六时间片交替 + C2 IPC 往返/阻塞唤醒/QueueFull/InvalidPid，退出码 0；C2 时序缺陷（HS resume 尾部 SIE 窗口）根因闭环，49+5 次压力全过 |
| D 系统服务栈 | 完成（M2 达成） | D33/D34：服务=VU 进程（独立地址空间、统一 VA 0x40000000；well-known pid 1=PM、2=MM、3=IPC-REG，P2/P3 迁 slot 4/5 让位）、内核原语 process_create/exit + map_block/unmap_block、IPC 弹性扩容（满时 grew 4→8→16 + 阈值 pre-expanded 8→16/16→32，池 44 耗尽 QueueFull）。D1 验证摘要（真实 QEMU，2026-08-13）：B1/B2/C1/C2 证据不回归 + P1→PM 真实 IPC 创建请求 → process_create（独立根 satp 互异）→ P3 VU 运行/发消息/退出 + 负向 InvalidArg/InvalidPid + D1 OK。D2 验证摘要（真实 QEMU，2026-08-14）：MM alloc→内核 map_block→P1 写读魔数校验（真实映射）→free→unmap→同块复用（块表位图日志）+ IPC-REG register/lookup 命中 pid 1 + 未注册名 NotFound（err=5）+ 阈值预扩容 16→32 + E6 池耗尽 QueueFull→yield 排空→重试 4 次逐次日志→成功 + 归因行（slots freed for MM, attributed to sender P1）+ D2 OK→终局 SRST shutdown；16 次连续全过（10 串行 + 3×2 并行扰动），退出码 0、零 panic |
| E lore 集成 | 完成（review 通过 2026-08-14） | E1 评估→D35→E2a 自研语义子集库（blake3 + 自研 FastCDC 分块器）→E2b 系统服务接入（service-store/client-store + 共享映射数据面 + 真实去重/检出/分支证据，10/10 压力全过）；验证摘要见 Task E 行 |
| F 包/装配机制 | F1 完成（review 通过 2026-08-14）；F1b 完成（review 通过 2026-08-14）；F2 完成（review 通过 2026-08-14，M3 达成） | F1 服务层装配（service-assembler pid 8 + pm 退出协议 D43 + 统一键空间 D42 + 增量 reconciliation + L-Raise + E12，12/12 压力全过）；F1b 死亡报告通道（VU 致命 fault 死亡转换 + watch 9 注册/清除 + 批准时撤销 watch + 死亡记录 exactly-once=5 + pm 失效流程，13 次全过）见 Task F1b 行；F2 双 guest 跨 guest 只读共享（per-guest 定时器上下文 + 固定次序轮转 + B2 偏移映射复用同一套二进制 + 共享包 cache 区 R|X 只读 + 隔离负向，12/12 压力全过，55 条判定全命中）见 Task F2 行 |
| G Capability 权限 | 完成（review 通过 2026-08-14，M4 第一项） | D45 最小权限面：CAP 并入 PM（cap 命令组 query/grant-timeboxed/revoke/system_request + 进程启动快照 = 用户 CAP 集拷贝 + 临时授权表 rdtime deadline）；store checkout D40③ interception 检查点（策略在 PM、store 只 query）；SYSCALL_TIME=10 内核一行转发 rdtime；Error 追加 CapDenied=6/CapExpired=7；SYSTEM 运行期拒绝诊断。真实 QEMU 验证：B1–F2 55 判定回归 + G 12 判定（快照日志/用户级 revoke 快照实证/CapDenied×2/授权成功/CapExpired×1/revoke/SYSTEM 拒绝/G OK），压力 10/10 全过、SRST 退出码 0 零 panic；验证摘要与实现补充事实见 Task G 行 |
| I wasm 双轨执行器 | 完成（review 通过 2026-08-14，M4 第二项） | D46 自研 MVP 解释器子集（wasmtime 不进系统）：service-exec（well-known pid 9）内嵌解释器（解析 + i32/i64 栈机 + 内存 + 控制流 + call + import 桥接真实 print syscall = libos 雏形）；执行器映像装入 cache 区 0x89200000 运行期 process_create 装载（slot 9，R|X——裁决授权 proc.rs 最小改动）；wasm 模块 131B 手写字节经 U=1 R 共享映射直读装载；pm 两段触发自驱场景（5 填充进程占 slot 2/5/6/7/8）；真实 QEMU：B1–G 67 判定回归 + I 9 判定（"WASM42" + 74 指令 + I OK + 退出协议无死亡记录），压力 10/10 全过、退出码 0 零 panic；host 解释器单测 4/4；验证摘要与实现补充事实（含 O2 误调度 volatile 修复）见 Task I 行 |
| J 交互闭环 | 完成（review 通过 2026-08-15，M4 第三项） | 控制台输入（getchar syscall 11，非阻塞+NoData）+ 装配器 launch（包→块→进程）+ shell 服务 pid 10（D47–D49）：W1 固件 getchar 非阻塞补丁（sha256 重锁 94978ea4…）+ W2 HS 转发 + W3 syscall 11 + W5 ps + W6 launch + shell（shell_entry.S + service_shell.rs + service-hello）+ run.sh 输入注入（T0=40s 起六命令管道）；B1–I 76 判定回归 + J 新判定全命中，压力 11/11 全过（1 次宿主高负载环境性 flake 重试即过）、SRST 退出码 0 零 panic；验证摘要与实现补充事实（shell 行长 O2 误编译加固 / launch sender 别名修复 / j_wait_msg cap query 服务 / em-dash 双编码判定截断）见 Task J 行；**J4（D50）完成**：RAM disk 块设备服务（blk pid 11：共享块数据面往返 byte-exact + 越界结构化 + size 几何 + pm 退出协议）+ shell snapshot/caps/rollback 真实协议 + 关断级联三缺陷修复（blktest VA 几何 / pm 等待活锁与保序 / i_scenario 分配窗口），干净全链 + 压力 10/10 全过、死亡计数恰 6、退出码 0 零 panic——J4 验证摘要见 Task J 行 |
| H 网络渠道抽象 | 完成（2026-08-15；R7 裁决 + 全链 + 压力；M4 收口） | D16/D26 统一渠道接口：net crate（no_std 零依赖：Channel trait + ChannelMetrics + 结构化错误 + virtio 驱动 + simulated 驱动，host 单测 17/17）+ service-net（well-known pid 12，MAX_PROCS 13；渠道协议 CMD_SEND/RECV/METRICS/SWITCH/SHUTDOWN + 热切换）+ net-test app（同一二进制两渠道各跑一轮，byte-exact + 指标）+ hivebase/kernel 两级 MMIO 映射（0x10000000..0x10200000 恒等 RW）+ pm H 场景（R7 插入点 = MM 退出协议后，阶段 1 六分配 + 8 filler + slot-2 幸存者，峰值池 80 ≤ 88）+ run.sh（QEMU netdev/socket 后端 + 宿主 echo helper + H 判定）。QEMU 11 平台事实逐项实证：virtio-mmio Version=1（legacy 传输）/net 落槽 7（0x10008000）/virtio-net 队列序 RX0=TX1/socket 后端 [4B 长度前缀] 成帧。真实 QEMU：virtio 轮 byte-exact（吞吐 ~38Kbps）+ simulated 轮 byte-exact（~3.3Kbps）+ pm 指标断言 38211 > 3320 + H OK + 死亡计数恰 6 + I 判定逐字不回归 + SRST 退出码 0 零 panic；验证摘要与实现补充事实（含 R7 打回证据）见 Task H 行 |
| K 启动模式分离 | 完成（review 待架构师，2026-08-15） | boot 模式字节（shared-cache.bin offset 0x20，'V'/'N'）驱动 VERIFY/NORMAL 双形态：内核噪音日志 gate（保留错误/死亡/SRST 行）+ P1/P2 NORMAL 静默 yield + pm normal_boot（填充进程占位落 well-known slot、先分配后创建、服务安静启动直达 shell）+ NORMAL 关断级联（复用 exit_protocol_steps + fabricated withdraw → F1 terminal 链 → SRST）+ assembler NORMAL 服务主循环（j_prep 后数据区块即借即还）+ IPC-REG ready 识别 + run.sh interactive 判定三条（提示符/零洪水/exit granted）。VERIFY 7/7 全过零漂移（判定 21 行、死亡恰 6）、NORMAL 管道连续 5 次全过（零洪水行、全命令真实经 store/blk/pm 协议、SRST 退出码 0）、五 crate 构建零警零错；环境性 flake 披露与实现补充事实见 Task K 行。**三模式分级（2026-08-17）**：模式字节三元化 'V'/'D'/'N'（见「三模式 debug 分级」行） |
| FS-1 文件系统核心 | 完成（架构师 review 通过 2026-08-16） | D51：vfs 服务（VERIFY 落首个空闲槽 5 / NORMAL slot 13）+ lorefs（CoW 树提交/快照回滚原生）+ tmpfs（ENOSPC 结构化）+ shell 真实文件命令；MAX_PROCS 14。VERIFY 5/5 + 架构师复验 1/1、NORMAL 通过 5 轮 + 修正后 2/2 + 架构师终验 1/1（含无参 ls）、lore-store 12/12 绿；判定等价迁移清单、架构裁决与 review 追认见 Task FS-1 行 |
| FS-2 vfs CMD_READ offset+len | 实现完成（2026-08-17；host+交叉） | ROADMAP 清单 ①：CMD_READ=3 载荷 [28..32]=offset u32；offset=0+len=0 整文件零回归；部分读经 `vfs_protocol::read_slice`；host lore-store 12/12 + sos-services lib 12/12（含 slice 6）+ apps 16/16；riscv 交叉零警零错；九字段见 Task FS-2 节 |
| FS-3 vfs CMD_WRITE offset/append | 实现完成（2026-08-18；host+交叉） | ROADMAP 清单 ③：CMD_WRITE=4 [28..32]=offset；0=覆盖、`WRITE_APPEND`=追加、N=定点零填；`write_apply` 5 测；sos-services lib 17/17；九字段见 Task FS-3 节 |
| FS-4 vfs CMD_STAT 大小 | 实现完成（2026-08-18；树带 size + save/restore） | 清单 ②：STAT 值 1 = 树上 size。checkout 取 len 会盖 AD-3 `.text`。经验教训见 SM 行 |
| RESULT-1 退出码起步 | 实现完成（2026-08-18） | 清单 ⑤：exit_request `[4..8]`=status；pm 写 shell 块 `LAST_STATUS_OFF`；`'D'` echo→0 / wc ENOENT→1。VERIFY 服务 shell 不消费 |
| ENV-1 环境变量 + PATH | 实现完成（2026-08-18） | 清单 ⑥：env 区 + `$VAR` + export/unset/printenv 内建；默认 PATH=/bin；`'D'` export/printenv/echo $FOO。E4 ①b 48KiB 槽。VERIFY 1/1 |
| PIPE-1 管道/重定向 | 实现完成（2026-08-18） | 清单 ④：`|` `>` `>>` `<`；stdout 捕获 + `/tmp/.pipe`；`'D'` `> /tmp/o` + `echo \| wc -l`。无内核 pipe。VERIFY 1/1 |
| MEM-1 size-class 堆 + ws grow | 实现完成（2026-08-18） | 非 mimalloc 移植。`crates/mem` 10/10 + `'D'` grow 2→4 MiB + W1 复用起点不回归。VERIFY 1/1。 |
| MEM-2 服务堆回收 | 实现完成（2026-08-18） | store/vfs bump → `mem::Heap` 回收。host 21/21。`'D'` + VERIFY 1/1（切行重试）。HEAP_SIZE/tmpfs 不动。 |
| MEM-3 撤销泄漏扩容 | 实现完成（2026-08-18） | `HEAP_SIZE` 1.75→1MiB。`'D'` + VERIFY 1/1 零 OOM。 |
| MEM-4 tmpfs 迁 heap | 实现完成（2026-08-18） | `/tmp` 8KiB `mem::Heap`。ENOSPC 锚点逐字。VERIFY 1/1 + `'D'` 1/1。 |
| MEM-5 ws quota 查询 | 实现完成（2026-08-18） | syscall 12 op 8。`'D'` grow 后 `size 4 MiB`。VERIFY 1/1。不改 status 打包。 |
| MEM-6 ws shrink | 实现完成（2026-08-18） | syscall 12 op 9。`'D'` grow 4 → shrink 2 → quota 2。VERIFY 1/1。W1 复用起点不回归。 |
| MEM-7 相邻空闲合并 | 实现完成（2026-08-18） | heap 大对象 + HPA 记录 coalesce。host 11/11。`'D'` 28 MiB @ 0x8e200000。VERIFY 1/1（切行重试）。 |
| MEM-8 64KiB page heap | 实现完成（2026-08-18） | mem 13/13。VERIFY 1/1 + `'D'` 1/1 零 OOM |
| MEM-9 store/vfs +1 页 | 实现完成（2026-08-18） | HEAP_SIZE +64KiB。`'D'` 零 store PANIC |
| MEM-10 store/vfs 再 +1 页 | 实现完成（2026-08-18） | HEAP_SIZE 0x120000。`'D'` 零 store PANIC |
| PT-1 发现硬件 RAM | 实现完成（2026-08-18，D65） | DTB `/memory` → 256 MiB via dtb。VERIFY 1/1。零改映射 |
| PT-2 HPA 帧池 | 实现完成（2026-08-18，D65） | 128 total / 106 reserved / 22 free。VERIFY 1/1。零改映射 |
| PT-3 动态 guest G 阶段 | 实现完成（2026-08-18，D65） | 散帧叶 GPA≠HPA + 帧池取还复原。VERIFY 1/1。id 0/1 恒等 |
| PT-4 页表页出帧池 | 实现完成（2026-08-18，D65） | 64 组 slab @ 0x81200000。VERIFY 1/1。C/D/W1 不漂 |
| PT-5 内核/MM 只谈 GPA | 实现完成（2026-08-18，D65） | map_block a2 = GPA。VERIFY 1/1。池地址/I/F2 不漂 |
| CLOCK-1 STAT mtime 起步 | 实现完成（2026-08-18；host+交叉） | 清单 ⑦ 起步 + ② mtime 字段：STAT `[24..32]`=rdtime；tmpfs 填；lorefs 0。非 Unix 墙钟 |
| CLOCK-1b ls -l mtime | 实现完成（2026-08-18） | `f\|d <size> <name> @<mtime>`。`'D'` tmpfs 非 0 |
| CLOCK-2 lorefs 树 mtime | 实现完成（2026-08-18） | 树 reserved=1 + mtime；STAT 不 checkout；v0 兼容。`'D'` `d 0 bin @<nonzero>` |
| FIND-1 find -newer | 实现完成（2026-08-18） | CLOCK-2 消费面。`'D'` `find /tmp/rd -> 1 matches` |
| FS-ARCH-0 原生 FS 决策 | 设计完成并登记（2026-08-19） | VFS=虚拟 Inode；lorefs Dual；`/disk`=宿主 FAT32 virtio；机制 = `docs/FS-ARCH.md`。不抢 D66 |
| FS-VFS FileSystem+Inode | 实现完成（2026-08-19） | `crates/fs` walk + service_vfs inode shim。VERIFY 1/1 + `'D'` `find /tmp -> 3 matches`。CMD 1–10 不动 |
| FS-RAM inode ramfs | 实现完成（2026-08-19） | `fs_impls/ramfs`；挂载名 `tmpfs`；VERIFY ENOSPC + `'D'` find /tmp |
| FS-LORE 虚拟 inode 门面 | 实现完成（2026-08-19） | `virtual_ino`；覆盖后文件 ino 变；STAT 载荷不带 ino |
| FS-BLK virtio-blk 第二盘 | 实现完成（2026-08-19） | 槽 6=`0x10007000` capacity 131072；net 仍 `0x10008000`；B 不填 W_GPA。VERIFY 1/1 + `'D'` blktest |
| FS-FAT FAT32 只读 /disk | 实现完成（2026-08-19） | fatimg FAT32+LFN；vfs 135280B；VERIFY README+EROFS；惰性 virtio |
| FS-FAT-W guest FAT 写 | 实现完成（2026-08-19；VERIFY 1/1） | 盘 1 可写；测试文件 = 宿主 `fat-test/` → fatimg raw；`--cat x` 互通 |
| STORE-DISK lore 上 raw | 待 FS-FAT-W | 用户文件权威副本 = QEMU raw；禁止再划 RAM 存文件 |
| BIN-LORE /bin 投递 | 实现完成（2026-08-19） | 槽预算退役；FAT `/disk/bin` → lorefs `/bin`；A/B 同挂载 |
| SHELL-V 默认 /bin/shell | 待 BIN-LORE | VERIFY 单 shell 化 |
| M8-7 printenv + `[` | 待 BIN-LORE | M8 续；kill/date 随 clock |
| 启动妥协盘点 | 已登记（2026-08-19） | 见 FS-ARCH 系列盘点段 |
| TERM-1 终端面取舍 | 评估落地（2026-08-18；零新 syscall） | 清单 ⑧：shell 内行编辑为唯一终端面；getchar 11 不变 |
| M1 argv ABI | 完成（review 待架构师，2026-08-16） | D52 第三层 ABI 首段：argv 块协议（app 块 ARGV_OFF 0x1F000 = |argc u32 LE|绝对 VA 指针数组|NUL 分隔字符串区|，区 ≤1KiB、argc ≤16；pm 在 CMD_LAUNCH 前经共享块数据面写入——shell 块 SHELL_ARGV_OFF 0x1C000 → pm → app 块，禁止 IPC 消息流冒充）+ crates/apps（apps::cmd 模板库：VaMem 注入解析 argc/arg + pm 退出协议封装 + host 10 条单测；echo 命令 app：RAM disk 0x8A400000 装配 → j_prep 提交 store → launch 链真实）+ `run <app> <args...>` argv 透传（CMD_RUN 载荷 argv_len/argv_off；argc>16 或区超限 → InvalidArg 结构化）+ run.sh NORMAL 判定（argc=0 负向 + argv 证据行，计数恰 1）。VERIFY 逐字回归 + NORMAL echo 实测；验证摘要与实现补充事实见 Task M 系列 M1 行 |
| M2 /bin + PATH | 完成（2026-08-16，review 待架构师） | apps crate 12 命令二进制 → NORMAL boot pm 经 vfs WRITE 填充 lorefs /bin 树（cache 槽尾 0x89810000 打包 + BIN_APPS 地址表互指）→ shell 非内建 PATH 查找 exec（vfs STAT → CMD_EXEC：vfs READ 物化镜像块 + W 块 + argv + GO）→ 前台等待 → 崩溃 F1b 死亡接管；判定等价迁移 + LOG_FLAT 碎片归一化；验证摘要与实现补充事实见 Task M 系列 M2 行 |
| W1 workspace 管理通路 | 完成（2026-08-16，review 待架构师） | syscall 12 workspace op 组（list/status/create/destroy/restart；内核只校验/转发 ecall 0x57533132 → HS hivebase guest 表——内核零 workspace 语义）+ hivebase workspace id 空间（0=kernel/1=B2/2..7 动态）+ 动态 guest 表 ops（B2 原语复用 + 真实回收 + 地址复用）+ 轮转动态 guest 集（F2 固定次序扩为动态集，SRST 全系统收口）+ guest_w.S 探针（W1 时代 VERIFY spin/NORMAL 即刻终止——QEMU 11 串口输入交付链缺陷规避；**W2-FIX 起 20ms deadline + spin、零 VSTIP 机制——模式门控自杀移除**）+ /bin/ws 命令族（13 命令第 13 槽）+ pm ws_scenario（FS 后插入）+ VERIFY/NORMAL 判定与注入；VERIFY 4/4 + NORMAL 4/4 零 flake、死亡恰 6 不回归；验证摘要与实现补充事实见 Task W 系列行 |
| W2 双 workspace 并存可见 | 完成（架构师 review 通过 2026-08-17） | 架构裁决 A1-A6：B-clone（0x8E000000，SOSC 复制 + 模式字节 'N'；B 的 G 阶段 cache 首块改指——B 内核/pm 读 VA 0x89000020 得 'N' → 噪音 gate + normal_boot 静默启动）+ B-ramdisk 32MiB（0x8C000000..0x8E000000，GPA 0x8A000000..0x8C000000 偏移 RW——vfs 藏匿/blk 数据面隔离）+ B 区 = 内核平铺 + 内核装配域（pm/mm/ipc-reg/store/assembler；client-store/client-test 移除）+ 前台状态/getchar 独占路由（默认 0=A；后台 NoData）+ syscall 12 op 5 switch/op 6 self + shell 提示符 [A]/[B] + /bin/ws switch 子命令 + VERIFY = B2 探针（F2 判定逐字 + pm ws_scenario status(1)=Dead 前提）/NORMAL = B workspace 内核（A 的 op 6 触发创建）+ SRST 双收口（NORMAL 全系统同步收口/VERIFY A 收口后 boot B → B_READY（op 6 信号）→ 同步收口）+ B 侧 FS 授权自刷新（长后台空闲到期 → CMD_CAP_GRANT 既有通路重授——W2 实测缺陷修复）+ 内核 entry.S t1 保存次序修复（FS-1 既存缺陷异步面——B store FastCDC GEAR 基址被 VSTI 打断覆盖；架构师追认）+ demo net 抢占竞态修复（coder 打回 → 裁决 A：pm create→map×3 零输出直连）；VERIFY 修复前 3/3 + Fix A 后 2/2、NORMAL Fix A 后 3/3、架构师独立复验 VERIFY 1/1（W2_FLAT 判定归一化修正后）+ NORMAL 1/1 attempt-1；判定迁移清单与污染审计表见 Task W 系列行。**三模式分级（2026-08-17）**：B-clone 字节改 'D'（VERIFY/interactive-debug；interactive 纯净 NORMAL 下写 'N'——B 与 A 同款纯净，零噪音断言覆盖全日志） |
| M3 交互打磨 | 完成（2026-08-16） | cwd 提示符 + help 列 /bin + 错误消息统一（见 Task M3 行） |
| SM 多 hart 调度演进 | S0..S2-6 + S4 + -smp 4 机制验收（2026-08-18） | **S4** VERIFY 1/1 恒 RR。**verify-mp** -smp 2/-smp 4 进入+frame+RPC+halt quorum。副 hart 仍停靠。D60 后置。 |
| M4 coreutils 框架文档 | 完成（2026-08-17，D53；零代码） | coreutils 仓库规范与框架文档化：`crates/apps/COREUTILS.md`（规范权威——uutils 映射/分类法/编写规范/预算表/新增命令触点清单/测试矩阵）+ `crates/apps/ROADMAP.md`（路线图权威——命令 backlog P0/P1/P2 + B 类候选 + 框架演进项 E1-E5 各带 ceiling/trigger/upgrade + OS 侧 ABI 依赖清单十条，只标注不实现）。接口原则：coreutils crate 独立演进，OS 依赖由 OS 侧单独分析实现。详见 Task M 系列 M4 行 |
| M5 coreutils 框架实现 | 实现完成（2026-08-17，D55；QEMU 门禁通过，待架构师 review） | E1 槽头（删全部 `*_BIN_LEN`/BIN_LENS；tag+len 头；错序 PANIC）+ E2 parse_opts + E3 new-command.sh + wc 第 15 命令（9728B）。host apps 27/27（含 D54 文案常量测试）+ sos-services lib 12/12；VERIFY 1/1（一次 FS_WRITE 切行 flake 重试即过）+ 'D' 3/3 attempt-1。验证摘要见 Task M 系列 M5 行 |
| M6 P0 命令第二批 | 实现完成（2026-08-18；'D' 1/1） | 24 命令 + rm `-r` + E4 32KiB 槽。'D' attempt-1 全序列 + M6 证据；VERIFY 1/1 |
| M7 B 类系统命令 | 实现完成（2026-08-18） | lore + netstat。`'D'` tip seq / not running。providers/meminfo Deferred |
| M8 P1/P2 命令 | M8-1..6 完成；M8-7 待 BIN-LORE | 用户批准续。printenv/`[` 走 BIN-LORE 后新命令；kill/date 随 clock |
| HIST-1 shell 历史 | 实现完成（2026-08-18） | 50 条内存环 + ↑/↓。`'D'` zhist ×2 |
| HIST-2 历史落盘 | 实现完成（2026-08-18） | `/tmp/.history` 空闲刷盘 + Ctrl+P/N。`'D'` cat 见 zhist |
| Shell-app /bin/shell 用户态应用 | 实现完成 + 行编辑 + ENV-1/PIPE-1（2026-08-18） | v1 同前。行编辑同前。**ENV-1/PIPE-1**：内建 export/unset/printenv + `$VAR` + `|` `>` `>>` `<`。镜像 36736，E4 ①b 48KiB 槽。VERIFY 服务 shell 不动。 |
| N1 服务级 NORMAL 静默 | 完成（review 通过 2026-08-16） | sos_services quiet()（读模式字节 VA 0x89000020、值非 'N' 恒 false）+ 全部服务（mm/store/pm/ipc-reg/blk/net/shell/assembler/vfs/hello）协议步骤日志 `if !quiet()` gate（错误/PANIC/死亡记录/拒绝诊断/用户可见输出保留）+ run.sh NORMAL run hello 三行断言。VERIFY 1/1 全过零漂移、NORMAL 3/3 连续全过（三判定 + 三行断言 + FS 全命令链 + SRST 0）、lore-store 12/12 + wasm 4/4 绿、五 crate 零警零错；验证摘要与实现补充事实见 Task N 系列行 |
| 三模式 debug 分级 | 完成（架构师 review 通过 2026-08-17） | 模式字节 0x89000020 三元化：'V' = VERIFY（逐字不回归）/ 'D' = 应用级 debug（= 现 NORMAL 全行为，承载现 NORMAL 全判定集——run.sh interactive-debug）/ 'N' = 纯净 NORMAL（零 debug 干扰——内核只留 boot/SRST/PANIC/fatal/死亡记录投递行、服务只留用户可见面；run.sh interactive 新判定集 = 提示符 + banner + 零噪音扩展断言 + 退出码 0）。实现：内核 mmu.rs 三态读点 + mode_clean()、process_exit 成功行/death watcher-none 行/IPC InvalidPid 行 clean gate（proc.rs/trap.rs/ipc.rs）、sos_services clean() 助手（quiet() = != 'V' 语义扩展）、N1 例外证据行 + pm exec 行 + shell cd 委托行 clean gate（pm/vfs/shell/store）、hivebase mode_normal() = != 'V'（B 装配/轮转首入门控对 'D'/'N' 同款）、p1.S/p2.S 'D' 静默、run.sh 三分支 + B-clone 'D'（interactive 纯净下 'N'）。门禁：VERIFY 1 次全判定回归 + interactive-debug ≥3 次现 NORMAL 全判定集 + interactive ≥3 次新判定集 + 用户实测序列（help/ls/cd tmp/ls/cat/demo snapshot/exit）日志仅用户可见行。**架构师 review（2026-08-17）**：独立复验 'N' 纯净 1/1（32 行日志、零噪音断言通过）+ 'D' 1/1 attempt-1 直过；4 处越面披露（hivebase 一行比较 / p1.S-p2.S 'D' 分支 / service_store.rs 分支行 gate / B-clone 在纯净下 'N'）全部追认——每项均为规格内部矛盾的合理消解且有行为证据 |
| W2-FIX 交互缺陷修复 | 完成（架构师 review 通过 2026-08-17：独立复验 'N' 用户实测序列 1/1——ws create → Running → switch 2 结构化拒绝 + 前台不变 → switch 1 → [B]sos 立即出现 → echo → switch 0 → [A]sos 立即出现 → SRST 双收口，零噪音断言通过） | 用户实测三缺陷：① 切到死 workspace 交互冻结 ② 第三 workspace 创建看似失败（同根因）③ switch 后提示符不立即出现。实现：guest_w.S 模式门控自杀移除 → **20ms deadline + spin、零 VSTIP 机制**（终稿——扩面诊断链：原「恒 spin」的 200ms 远期 deadline 吞噬轮转「干净进入」槽 → 内核 VU 饥饿 → 输入冻结（trace 实证）；VSTI handler 的 QEMU 11 应答不可靠面（VS 陷阱清 SIE + 消费 VSTIE、handler 无 sret 路径 → 僵尸/楔死，'12' marker 实证无限重发）；WFI 睡眠停摆 vCPU → 虚拟时钟冻结 → STIP 唤醒与 chardev 自愈停摆（'N' 实测 serial trace 访问率 600/s→2/s 塌缩 + monitor 聚焦切换恢复证据）——20ms spin + 零 VSTIP = 三重根因全消解）；ws_switch 三重校验（在册/Running/交互——per-ws-id 交互标志 mark_interactive/release 清除）+ 三种 HS 结构化拒绝诊断行 + 前台不变；shell 空闲段（每 512 次 NoData 查一次 op 6 fg 位）false→true 跳变 → 立即重印 [A]/[B] 提示符；op 6 诊断行一次性门控 + B 创建仅 A 首次 op 6 触发。判定：'D' 追加 ws switch 2 拒绝计数恰 1 + switch 1/0 后 [B]/[A]sos 顺序判定（W2FIX_FLAT 归一化流）；'N' 用户序列条件判定。**验证**：VERIFY 2/2 + 'D' 3/3（normal_retry 全判定集）+ 'N' 3/3（用户实测序列全链 + EXIT=0）+ 架构师独立复验 'N' 1/1 + host 不回归——见本轮 Coder Result |
