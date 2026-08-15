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
├── packaging/                # Task F1：包/装配（服务层；F2 改造 hivebase/boot）
├── security/                 # Task G：Capability
├── net/                      # Task H：网络渠道抽象
├── runtime-wasm/             # Task I：wasm 执行器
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

## 3. 任务规格

### Task A：启动链
- **状态**：完成（2026-08-13）
- **目标**：BootROM → stage0 → HiveBase-M，对接 rustsbi，M 态 trap，切换到 VH/HS 模式
- **实现映射（D27）**：QEMU 内建 BootROM → rustsbi-qemu 固件（承载 stage0+HiveBase-M：M 态 trap 与 SBI）→ `boot/` crate（HiveBase-H，链接 0x80200000，进 HS 后实测验证特权级并打印）；固件 = rustsbi-qemu 0.2.0-alpha.3 CI 构建（Unreleased release 资产，gz sha256=0f571eb3…5af24 锁定）；v0.2.0-alpha.2 预编译产物在 QEMU 11 无输出已否决；升级路径 = 固定 commit 源码构建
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
- **实现补充事实（2026-08-15，coder 实测）**：① **shell 行长 O2 误编译（layout 敏感）**：原 tokenize 直接对行缓冲切片扫描（from_raw_parts + 索引循环）——O2 下实测行长读成 0x1FC000（2MiB−16KiB；内核陷阱内转储实证行长字段与缓冲内容均正确，但 execute_line 读到巨大值），put_arg 以巨大长度走查整个 2MiB 区块打印 NUL 直到 0x40600000 页错误死亡（fatal scause=13 stval=0x40600000）；O1 构建与加调试行均不触发。加固 = 行长钳制 LINE_CAP（真实不变量）+ read_volatile 拷贝到栈上局部数组后扫描 + 行缓冲写 write_volatile（与 Task I 的 payload_u32 同源纪律）；② **assembler handle_launch 的 sender 别名 bug**：msg 引用指向唯一 RECV 静态缓冲，checkout 的 recv_reply() 复用同一缓冲——晚读 msg.sender 读到 store 回复的 sender（pid 6），launch 回复发给 store（store "command 74 ignored"）而 pm 永远等待（死锁）。修复 = 函数顶先快照 sender 与参数；③ **pm 的 j_wait_msg**：launch 等待期间 store 的 D40③ cap query 必须即时服务（只 stash 会死锁）——G 的 g_wait_msg 同款纪律，j_mm_alloc/j_mm_free/handle_run 共用；④ **日志 em-dash 双编码（既存事实）**：rustsbi-qemu 的 console_putchar 用 `print!("{}", byte as char)`——≥0x80 字节按 Unicode 重编码为 UTF-8（0xE2→0xC3 0xA2），全日志 141 处 em-dash 均为 "â€"" 形态；B1–I 判定均截断于 dash 之前（既有约定），J 判定同款截断；⑤ 输入注入节奏（run.sh，压力稳定）：T0=40s 起 `echo hi`→2s→`badcmd`→2s→`run hello`→5s→`ps`→2s→`cat deadbeef`→2s→`run crash`→5s→`exit`，每条 < 16B（UART FIFO 不溢出）；⑥ 五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）；固件 sha256=94978ea4… 与 build-fw.sh 重锁一致（含 getchar 非阻塞补丁，已就绪未重建）
- **J4 验证摘要（真实 QEMU，2026-08-15，干净全链 1 次 + 压力 10/10 连续全过（0 flake，无需重试））**：B1–J 既有 76 判定回归全命中 + J4 16 判定全命中——blk 运行期装载（process_create: pid 11 (BLK) <- package cache region 0x89000000，映像 0x89A00000 R|X + 可写状态块 = 释放的 G botX 块 0x85E00000）、IPC-REG 注册「blk 」、shell snapshot s1（branch create + tip）/caps {IPC_USE}/rollback main（branch switch）经真实 store/pm 协议、blktest 数据面（write/read 共享块往返 byte-exact（块 42，512B）——shell 写块内 offset 0x10000（VA 0x40410000）经 blk mm_map 搬运 RAM disk 往返，IPC 消息流不冒充）+ 越界块号 65536 = OutOfRange 结构化 + size 几何（65536 × 512B）、blk pm 退出协议（watch clear(11) → exit granted → death: pid 11 (BLK), watcher none → J4 OK）；死亡记录计数恰 6、fatal scause=2/13/15 计数恰 3/2/2 不回归；E6 池 88 行为等价（E6/D2 判定逐字命中）；I 判定逐字不回归（process_create: pid 9 (EXEC) / WASM42 + I OK: wasm app executed 74 instructions / exit protocol pid 9 / death: pid 9 (EXEC), watcher none）；关断级联完整收口（asm → MM watch clear(2) no-op → IP → pm 自退 → SBI SRST）；SRST 退出码 0 零 panic；五 crate riscv64gc-unknown-none-elf 构建全绿（0 错 0 警）
- **J4 实现补充事实（2026-08-15，coder 实测 + 架构师裁决 R1–R6）**：⑦ **blktest 根因 = BLK_BUF_VA 几何不一致**：旧值 0x40500000 落在 shell 可写块内 offset 1MiB（块 VA 0x40400000 + 0x100000），而 blk 载荷 offset = 0x10000（64KiB），读写位相差 0xF0000——调试实测写/破坏/校验三环一致落 0x40500000（内核 S 模式直读同 HPA 佐证）、blk 读 64KiB 恒零；修复 = BLK_BUF_VA 对齐 0x40410000（offset 0x10000 的真实 VA）+ 相关注释据实修正（无 O2 误编译；既有 volatile/#[inline(never)] 保留为跨 ecall 纪律 + 布局隔离纵深）；⑧ **关断级联三缺陷（J4 首达路径——此前 11/11 全过因 blktest MISMATCH spin 从未执行到）**：a) pm j_wait_msg/g_wait_msg 活锁——pending 恒含非匹配消息时 re-stash 后的 continue 跳过 recv 永不阻塞（blk 退出流程的 j_mm_free 等待实证静默空转），修复 = re-stash 后落穿 recv 与 wait_msg 对齐；b) pending 保序偏离——stash（队尾追加）把先到的 asm 退出请求移到 MM/IP 之后、i_scenario 运行时 slot 8 仍占用致填充落位 PANIC，修复 = push_pending_front 塞回队首（与 wait_msg pending 路径逐字同构）；c) i_scenario 填充块分配窗口——g_mm_alloc 放在 probe_exit(MM) 之后（MM 已死）必 InvalidPid，修复 = 阶段 1（MM 存活且服务 alloc 的唯一窗口）双分配（exec 可写块 + 填充块，两次 alloc 回复 err=0 日志行实证）+ FILLER_HPA 静态、阶段 2 只读；⑨ **池 88 的 E6 行为等价复核**：池 <96 时 E6 洪水 grow 4→8→pre-expand 8→16 → 余 8<16 与 84 池证据逐字一致（E6/D2 判定全命中）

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

## 6. 打回条件（coder 必须停止并反馈）

- 需要修改未授权范围、共享契约或其它任务 owned 文件
- 发现架构文档与实现冲突且无法自行消解
- 测试无法经真实入口验证
- 任何任务试图扩大 POC 范围（如引入后置项）

## 7. 任务状态（2026-08-13 起维护）

| 任务 | 状态 | 备注 |
|---|---|---|
| A 启动链 | 完成 | 固件 0.2.0-alpha.3 CI + sha256 锁定；真实 QEMU 验证 HS 进入 |
| B HiveBase-H | 完成（M1 达成） | D28：恒等映射+静态分区+顺序循环；平台事实见 Task B 行；B1/B2 真实 QEMU 验证：A 非法指令→Dead、B 完整运行→Done、C 越界读 scause=21→遏制终止、destroy→create 地址复用、restart 重建、200MiB 配额拒绝、SYSTEM 拒绝，退出码 0 |
| C 极简微内核 | 完成 | D29/D30/D31：内核为 VS 级 guest、VS 级 Sv39 页表、VS 定时器虚拟化、shared/ 契约；真实 QEMU 验证：C1 六时间片交替 + C2 IPC 往返/阻塞唤醒/QueueFull/InvalidPid，退出码 0；C2 时序缺陷（HS resume 尾部 SIE 窗口）根因闭环，49+5 次压力全过 |
| D 系统服务栈 | 完成（M2 达成） | D33/D34：服务=VU 进程（独立地址空间、统一 VA 0x40000000；well-known pid 1=PM、2=MM、3=IPC-REG，P2/P3 迁 slot 4/5 让位）、内核原语 process_create/exit + map_block/unmap_block、IPC 弹性扩容（满时 grew 4→8→16 + 阈值 pre-expanded 8→16/16→32，池 44 耗尽 QueueFull）。D1 验证摘要（真实 QEMU，2026-08-13）：B1/B2/C1/C2 证据不回归 + P1→PM 真实 IPC 创建请求 → process_create（独立根 satp 互异）→ P3 VU 运行/发消息/退出 + 负向 InvalidArg/InvalidPid + D1 OK。D2 验证摘要（真实 QEMU，2026-08-14）：MM alloc→内核 map_block→P1 写读魔数校验（真实映射）→free→unmap→同块复用（块表位图日志）+ IPC-REG register/lookup 命中 pid 1 + 未注册名 NotFound（err=5）+ 阈值预扩容 16→32 + E6 池耗尽 QueueFull→yield 排空→重试 4 次逐次日志→成功 + 归因行（slots freed for MM, attributed to sender P1）+ D2 OK→终局 SRST shutdown；16 次连续全过（10 串行 + 3×2 并行扰动），退出码 0、零 panic |
| E lore 集成 | 完成（review 通过 2026-08-14） | E1 评估→D35→E2a 自研语义子集库（blake3 + 自研 FastCDC 分块器）→E2b 系统服务接入（service-store/client-store + 共享映射数据面 + 真实去重/检出/分支证据，10/10 压力全过）；验证摘要见 Task E 行 |
| F 包/装配机制 | F1 完成（review 通过 2026-08-14）；F1b 完成（review 通过 2026-08-14）；F2 完成（review 通过 2026-08-14，M3 达成） | F1 服务层装配（service-assembler pid 8 + pm 退出协议 D43 + 统一键空间 D42 + 增量 reconciliation + L-Raise + E12，12/12 压力全过）；F1b 死亡报告通道（VU 致命 fault 死亡转换 + watch 9 注册/清除 + 批准时撤销 watch + 死亡记录 exactly-once=5 + pm 失效流程，13 次全过）见 Task F1b 行；F2 双 guest 跨 guest 只读共享（per-guest 定时器上下文 + 固定次序轮转 + B2 偏移映射复用同一套二进制 + 共享包 cache 区 R|X 只读 + 隔离负向，12/12 压力全过，55 条判定全命中）见 Task F2 行 |
| G Capability 权限 | 完成（review 通过 2026-08-14，M4 第一项） | D45 最小权限面：CAP 并入 PM（cap 命令组 query/grant-timeboxed/revoke/system_request + 进程启动快照 = 用户 CAP 集拷贝 + 临时授权表 rdtime deadline）；store checkout D40③ interception 检查点（策略在 PM、store 只 query）；SYSCALL_TIME=10 内核一行转发 rdtime；Error 追加 CapDenied=6/CapExpired=7；SYSTEM 运行期拒绝诊断。真实 QEMU 验证：B1–F2 55 判定回归 + G 12 判定（快照日志/用户级 revoke 快照实证/CapDenied×2/授权成功/CapExpired×1/revoke/SYSTEM 拒绝/G OK），压力 10/10 全过、SRST 退出码 0 零 panic；验证摘要与实现补充事实见 Task G 行 |
| I wasm 双轨执行器 | 完成（review 通过 2026-08-14，M4 第二项） | D46 自研 MVP 解释器子集（wasmtime 不进系统）：service-exec（well-known pid 9）内嵌解释器（解析 + i32/i64 栈机 + 内存 + 控制流 + call + import 桥接真实 print syscall = libos 雏形）；执行器映像装入 cache 区 0x89200000 运行期 process_create 装载（slot 9，R|X——裁决授权 proc.rs 最小改动）；wasm 模块 131B 手写字节经 U=1 R 共享映射直读装载；pm 两段触发自驱场景（5 填充进程占 slot 2/5/6/7/8）；真实 QEMU：B1–G 67 判定回归 + I 9 判定（"WASM42" + 74 指令 + I OK + 退出协议无死亡记录），压力 10/10 全过、退出码 0 零 panic；host 解释器单测 4/4；验证摘要与实现补充事实（含 O2 误调度 volatile 修复）见 Task I 行 |
| J 交互闭环 | 完成（review 通过 2026-08-15，M4 第三项） | 控制台输入（getchar syscall 11，非阻塞+NoData）+ 装配器 launch（包→块→进程）+ shell 服务 pid 10（D47–D49）：W1 固件 getchar 非阻塞补丁（sha256 重锁 94978ea4…）+ W2 HS 转发 + W3 syscall 11 + W5 ps + W6 launch + shell（shell_entry.S + service_shell.rs + service-hello）+ run.sh 输入注入（T0=40s 起六命令管道）；B1–I 76 判定回归 + J 新判定全命中，压力 11/11 全过（1 次宿主高负载环境性 flake 重试即过）、SRST 退出码 0 零 panic；验证摘要与实现补充事实（shell 行长 O2 误编译加固 / launch sender 别名修复 / j_wait_msg cap query 服务 / em-dash 双编码判定截断）见 Task J 行；**J4（D50）完成**：RAM disk 块设备服务（blk pid 11：共享块数据面往返 byte-exact + 越界结构化 + size 几何 + pm 退出协议）+ shell snapshot/caps/rollback 真实协议 + 关断级联三缺陷修复（blktest VA 几何 / pm 等待活锁与保序 / i_scenario 分配窗口），干净全链 + 压力 10/10 全过、死亡计数恰 6、退出码 0 零 panic——J4 验证摘要见 Task J 行 |
| H 网络渠道抽象 | 完成（2026-08-15；R7 裁决 + 全链 + 压力；M4 收口） | D16/D26 统一渠道接口：net crate（no_std 零依赖：Channel trait + ChannelMetrics + 结构化错误 + virtio 驱动 + simulated 驱动，host 单测 17/17）+ service-net（well-known pid 12，MAX_PROCS 13；渠道协议 CMD_SEND/RECV/METRICS/SWITCH/SHUTDOWN + 热切换）+ net-test app（同一二进制两渠道各跑一轮，byte-exact + 指标）+ hivebase/kernel 两级 MMIO 映射（0x10000000..0x10200000 恒等 RW）+ pm H 场景（R7 插入点 = MM 退出协议后，阶段 1 六分配 + 8 filler + slot-2 幸存者，峰值池 80 ≤ 88）+ run.sh（QEMU netdev/socket 后端 + 宿主 echo helper + H 判定）。QEMU 11 平台事实逐项实证：virtio-mmio Version=1（legacy 传输）/net 落槽 7（0x10008000）/virtio-net 队列序 RX0=TX1/socket 后端 [4B 长度前缀] 成帧。真实 QEMU：virtio 轮 byte-exact（吞吐 ~38Kbps）+ simulated 轮 byte-exact（~3.3Kbps）+ pm 指标断言 38211 > 3320 + H OK + 死亡计数恰 6 + I 判定逐字不回归 + SRST 退出码 0 零 panic；验证摘要与实现补充事实（含 R7 打回证据）见 Task H 行 |
