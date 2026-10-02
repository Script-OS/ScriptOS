# 当前执行窗口：Closed-world 构建与一次切换（原 PLAN §15）

> 迁移说明（2026-08-21 docs 重组）：本文内容自原 `docs/PLAN.md` §15 迁入，正文未改写；
> 后续执行窗口的入口指针见 [`plan.md`](../plan.md)。

## 15. 当前执行窗口

当前唯一 ActiveBatch 是 `C4-ELEVEN-ROOT-PREPARATION`，当前执行为同一 C4 的审计修复与补验收；C3 已 exit。
最新验收输入：capacity 分类修复后的 signed formal gate attempt 4 RC=0；`qemu-capacity-new` 与同盘 `qemu-capacity-restart` 均 RC=0，完成十一根 Ready（最终 mask `0x7ff`）、Crypto deposit 与下一次 restore。原 mount 已观测 Open generation 19 → runtime RecoverOpen generation 20 → preparation Head sequence 22，Identity verified empty recovery；重启后原 mount的 `store-capacity-restart-after-raw` 与 `store-capacity-restart-after-assembler` 观察均完成，comparison显示prepHead/seq/bin与object/ref roots不变，anchor/session/unclean各递增1，`lastTransactionRecoverOpen`，Identity empty recovery不变。四新 root 死亡、PM 丢失、D90/D130 与 Audit reserve 的同链 runtime 故障矩阵、实际满盘 commit 仍未完成，故 C4 exit 未达，不能开 C5 apply，也不据此宣称长期任务 `VERIFIED`。4.1–4.5 设计门和 C3 七根 phase exit 已完成；带日期的旧 checkpoint 不覆盖上述当前状态。
当前状态见 [plan §2](../plan.md#2-当前任务账本与phase状态)，
可执行切片见 [tasks.md](../tasks.md)。P0-A 已完成，C1/C2 已到机制出口；
C3证据保持冻结；后续机制缺口只能随C4及以后真实消费者开窗，不按旧P1列表从头执行。

**生产切换规则（D112）**：production 不允许双 dispatcher、按服务 strangler、旧
PM/loader bridge、内核临时启动器或“用旧路径装载 new-ABI probe”。旧 POC 继续由
Git 保存；新闭包只能在 host/cross tests 和独立 test BootGeneration 中运行。下面的
阶段是构建/证据里程碑，不是七个可部署 runtime 版本：


## 15.1 Closed-world 构建与一次切换里程碑（2026-08-21 用户确认）

| 阶段 | 构建内容 | 出口锚点 |
|---|---|---|
| C1 机制闭包 | ABI-5、CORE-1、AUTH-1、WAIT-1、IPC-1、LIFE-1 全部 host/cross 可测；typed LaunchAuthority/StartPermit 取代 generic KernelPermit | 无旧 PID/地址输入的机制测试；Start/D90/IPC/wait 失败原子性闭合 |
| C2 资源与内存机制闭包 | DEV-1 single-pass DTB inventory substrate；MM-1、MM-2 minimal、PAGER-1、PAGER-2 anonymous/stack slice；全 DTB RAM ranges/hart/device identity 的有界、失败闭合 consumer；sealed-unbound AddressSpace、per-AS random layout、系统 stack、逐 fault pager | host/cross + resource-only QEMU harness 证明 D121 parser/inventory/authority 集合对账、全部 enabled hart online mechanism、RAM 账本与 remote shootdown；独立地址空间 PC/SP/W^X/guard/pager 负向全过；不要求尚不存在的正式 BootGeneration/normal workspace data plane |
| C3 引导、存储与七根 substrate 闭包 | raw boot slot、load-ready SoS kernel pair、HiveBase typed boot workspace/VS-Bare bootstrap、PM-first BOOT-1、把 Discovered inventory 绑定/冻结到 exact BootGeneration；先闭合D90 production caller和published/unpublished final closure，再完成Entropy真实root，最后生成`PM/MM/Audit/block/rng/raw-store/Entropy` exact七根profile、signed bundle和raw image；Audit 在 MM Ready 后、block/rng 启动前进入 `CollectingReady`，启动审计收集仅使用有界易失 spool（见 [`D131`](../../../../docs/decisions/D131-startup-audit-collection.md)）；C3 raw-store只mount/recovery，零client domain、零put staging | 七根test BootGeneration的kernel与roots均来自同一raw slot且只先PM；QEMU loader不供bytes；block完整合法LBA可达，raw-store重挂载/unclean recovery可验证，virtio-rng→Entropy Ready/CryptoReady有真实consumer；正常 C3 test generation 必须观察到 `CryptoReady` 后才结束，故障实验各自必须有明确的有界出口；不建立normal workspace |
| C4 十一根 machine generation 与无用户准备 | 新 generation 在 C3 七根后原子加入 Package Store、Identity、Credential、bootstrap assembler，同时 hard cut raw-store 四 domain/put staging、catalog digest 与 exact 十一根 profile；构建/验证普通 Native artifact 和装配输入 | 同一 signed input 的十一根启动，Identity/Credential 控制面恢复，Package Store catalog receipt 被 assembler 消费；空库保持无用户，不要求用户 admission、normal 用户环境激活或首个普通程序启动 |
| C5 用户闭包 | IDENTITY-1 首用户/认证、ASM-1/NATIVE-1 首次普通用户执行、trusted terminal integration、VFS-1/2/3/4 minimal、STREAM-1、TERM-1/SHELL-1 minimal、POWER-1/2/3 | test generation 到 `InteractiveGateReady` 后，空库先经 trusted seat/CryptoReady 建立首用户并返回登录，再以真实 credential 依次完成 exact workspace admission、assembly/env/namespace、detached TerminalSession、shell StartCommit、ControllerReady 与 seat attach；首次用户激活前必须已有覆盖启动审计的 durable checkpoint；递归 self-accounting 是独立硬门，不能以普通 IPC 通过替代或豁免；shell/env/cwd/symlink/容量/pipeline 可用，失败与 exit 回到 trusted login，凭据不随 snapshot 回滚，持久重启和 clean shutdown 可验证 |
| C6 Cutover rehearsal | 外部 harness 对完整 test BootGeneration 执行 T0–T4/T6 与 D121 `-m/-smp/block-size` 资源矩阵；debt scan 生成“切换删除清单” | 不依赖 production mode branch；DTB/input 与 inventory/authority 集合逐项相等；所有 cutover 输入/输出/rollback 都可重复 |
| C7 原子 production cutover | 同一变更启用 0/1/2 和新 BootGeneration，删除旧 0–12、Message、分散 DTB 解析、固定 RAM/hart 集猜测/virtio/capacity、固定地址/flat loader、FAT executable、NORMAL/VERIFY/A/V/D/N 分支与旧 harness | 只有一个 runtime 世界；M1 验收从正式启动路径全绿，debt 对应项为 0 |

C1–C6 可以按模块提交和 review；它们不得被宣称为可部署的“半新系统”。C7 可以是
一个预先排练的合并序列或单个 merge commit，但对可构建 release 的观察必须原子：
仓库不能长期保留一个同时接受旧 0–12 和 formal 0/1/2 的 release。若 C7 失败，回退
整个 Git 变更并继续修复 test generation，不在 runtime 中增加 compatibility switch。

root 的 Wired preparation 只绕开普通 pager 依赖，不绕开 MM-1 的 4KiB/PTE/W^X
机制；所以 BOOT-1 schema/host parser 可提前开发，QEMU root 启动证据必须等 C2。
QEMU 过程退出在 POWER-1 完成前由外部 harness timeout/terminate，不能因此把 direct
SRST 或 test exit mode 留进 production kernel。

`ABI-5` 的第一个提交必须是 host 可测试、riscv 可编译的真实公共契约；不能只增加 TODO 名字。C1–C6 的每个模块提交都必须有 closed-world consumer 或 harness，不能把“只定义结构体、没有任何消费者”的长期脚手架标为完成；但不得为了获得早期 QEMU 证据把它桥接到旧 production runtime。旧消费者和旁路集中在 C7 原子删除，计划与 debt scan 必须在此前列出 exact targets。

> **2026-08-23 更新**：P0 修复提交 `c581511`（撤回 STORE-DISK 生产接入 + 撤除 A-mode ABI probe）使架构债务门恢复绿色，已推送为 **P0 灾难恢复基线**（仅用于 C1–C6 方向错误的回退与历史对照；C7 正常回滚目标是 C6 全绿节点，见 §15.7）；§15.2–15.7 固化 C1–C6 前置门、D114 设计、probe 装配方式、旧断言覆盖映射与 C7 删除/回滚契约。行级债务明细不复制进本文，始终由 `crates/boot/check-architecture-debt.sh --details` 动态生成。

## 15.2 C1–C6 前置门与依赖（2026-08-23 固化）

| 阶段 | 入口（构建内容） | 前置门（可进入） | 出口锚点（完成门） | 强依赖 |
|---|---|---|---|---|
| C1 机制闭包 | ABI-5、CORE-1、AUTH-1、WAIT-1、IPC-1、LIFE-1 全部 host/cross 可测；typed LaunchAuthority/StartPermit 取代 generic KernelPermit | P0 绿色基线（`c581511`，债务门 exit 0）；历史 v4 机制证据仅可按适用边界复用；target wire 必须以 ABI-5/Received envelope v2 无兼容重建 | 无旧 PID/地址输入的机制测试；Start/D90/IPC/wait 失败原子性闭合；StartPermit 首次 staging coordinator pin、D90 闭包 abort 与最后 release hook 有对抗性证据 | P0-A/B/C |
| C2 资源与内存机制闭包 | DEV-1 single-pass DTB inventory substrate；MM-1、MM-2 minimal、PAGER-1、PAGER-2 anonymous/stack slice；全 DTB RAM ranges/hart/device identity 的有界、失败闭合 consumer；sealed-unbound AddressSpace、per-AS random layout、系统 stack、逐 fault pager；code mapping 先用 typed sealed fixture | C1 出口 | host/cross + resource-only QEMU harness 证明 D121 parser/inventory/authority 集合对账、全部 enabled hart online mechanism、RAM 账本与 remote shootdown；独立地址空间 PC/SP/W^X/guard/pager 负向全过；不要求尚不存在的正式 BootGeneration/normal workspace data plane | C1 |
| C3 引导、存储与七根 substrate 闭包 | D90 production caller/final closure→Entropy真实root→`PM/MM/Audit/block/rng/raw-store/Entropy` exact七根profile、formal kernel、signed bundle与raw image；Audit 在 MM Ready 后、block/rng 启动前进入 `CollectingReady`，启动审计收集仅使用有界易失 spool（见 [`D131`](../../../../docs/decisions/D131-startup-audit-collection.md)）；raw-store只mount/recovery，零client domain、零put staging | C2 出口 + ABI-5 hard-cut 机制门；root artifacts 使用当前唯一 Native6/RootImagePlan 输入；本阶段的 production/D90/ELF 当前缺口见 §15.2.1 | exact七根test BootGeneration均来自同一raw slot且只先PM；QEMU loader不供bytes；block数据面、raw-store mount/recovery和Entropy真实loop有QEMU证据；正常 C3 test generation 必须观察到 `CryptoReady` 后才结束，故障实验各自必须有明确的有界出口；不建立normal workspace | C2 + ABI-5 + DEV-1 + LIFE-1 production closure |
| C4 十一根 machine generation 与无用户准备 | Package/Identity/Credential/assembler、四 domain/staging、catalog 与普通 Native/装配输入 | C3 出口；D92 ordinary requirement schema/corpus hard cut 和 provenance roster/epoch 设计门闭合 | exact十一根无用户准备与 catalog receipt 消费有真实证据；不以默认用户、预置 credential 或 harness admission 代替后续 C5 | C3 |
| C5 用户闭包 | IDENTITY-1 首用户/认证、ASM-1/NATIVE-1 首次普通用户执行、trusted terminal integration、VFS-1/2/3/4 minimal、STREAM-1、TERM-1/SHELL-1 minimal、POWER-1/2/3 | C3 + C4 出口 | test generation 到 `InteractiveGateReady` 后，空库先经 trusted seat/CryptoReady 建立首用户并返回登录，再以真实 credential 依次完成 exact workspace admission、assembly/env/namespace、detached TerminalSession、shell StartCommit、ControllerReady 与 seat attach；首次用户激活前必须已有覆盖启动审计的 durable checkpoint；递归 self-accounting 是独立硬门，不能以普通 IPC 通过替代或豁免；失败与 exit 回到 trusted login，凭据不随 snapshot 回滚，持久重启和 clean shutdown 可验证 | C3 + C4；POWER 收口依赖 C5 其它项 |
| C6 Cutover rehearsal | 外部 harness 对完整 test BootGeneration 执行 T0–T4/T6 与 D121 资源矩阵；建立旧断言→新测试覆盖映射表；debt scan 生成“切换删除清单”；回滚演练 | C5 出口 | 不依赖 production mode branch；QEMU DTB/input 与 resource inventory/authority 集合相等；所有 cutover 输入/输出/rollback 都可重复；覆盖映射无缺口 | C1–C5 |

C7 前置门 = C6 出口全绿 + 覆盖映射无缺口 + 回滚演练通过 + 切换删除清单与待提交内容一致。
这里要求替代切片已 IMPLEMENTED 并通过 M1 适用的 test-generation 验收，不要求旧路径已删除的
完整 VERIFIED，也不要求 M1 外功能/T5 先完成。C7 删除并复验后按 plan §2.2 回填 M1 与长期状态。

C4/C5 边界按 2026-09-07 用户裁决与 D125/D128 修正：C4 不需要可信终端或 User admission，
只验证十根无用户准备；C5 用包含 Terminal Provider 的新 exact generation 完成首用户与首次执行。
运行期 handle/permit/身份不跨代继承，不能以 optional root 或默认 UserId 衔接两阶段。

### 15.2.1 当前 phase 游标（2026-10-02）

| 阶段 | 状态事实 | 证据边界 |
|---|---|---|
| C1 | **MECHANISM EXIT / ABI-5 HARD-CUT GATE COMPLETE** | 保留已完成的机制与 ABI hard-cut 证据；不表示当前全部 formal ELF gate 通过 |
| C2 | **EXIT REACHED** | 保留 4KiB/W^X/guard/pager、RAM extent 与 enabled/online/remote ACK 的 resource-only 证据；不等于 BootGeneration/QEMU 全链完成 |
| C3 | **EXIT REACHED** | C3 七根 phase exit 保持已达；此状态不表示长期 task `VERIFIED` 或 C7/M1 完成。C4 最新验收输入见下行，不回写为 C3 未完成。 |
| C4 | **ACTIVE REPAIR；EXIT NOT REACHED** | 唯一 ActiveBatch 仍是 `C4-ELEVEN-ROOT-PREPARATION`。capacity 分类修复后的 signed formal gate attempt 4 RC=0；`qemu-capacity-new` 与同盘 `qemu-capacity-restart` 均 RC=0，十一根 Ready（最终 mask `0x7ff`）、Crypto deposit 与下一次 restore 已观察。原 mount的Open gen19→runtime RecoverOpen gen20→preparation Head seq22与Identity verified empty recovery已观察；重启后raw与assembler两次原mount观察comparison确认prepHead/seq/bin和object/ref roots不变，anchor/session/unclean各+1并记录lastTransactionRecoverOpen，Identity empty recovery不变。四新 root 死亡、PM 丢失、D90/D130 与 Audit reserve 同链 runtime 故障矩阵、实际满盘 commit 仍缺。C5 apply 未开；不宣称长期 `VERIFIED`。 |

当前状态与下一切片以 plan §2.1 为准，本表只投影 phase；历史 checkpoint 不反向覆盖当前门。缩放事实交叉引用：§410 是 ×10，最终 ×100000 的用户授权在 §422/§438；只纠正文档引用，不更改授权常量。
C3已达到出口，C4原设计门已关闭；当前实施边界见[十一根设计](../c4-implementation-design.md)，不创建占位root。

这里的 `EXIT REACHED` 是本节定义的 closed-world **phase exit**，不是对应长期 task 的
`VERIFIED`，更不是可部署 runtime：production trap/driver/pager binding、normal workspace、
旧路径删除和 T3–T6 仍分别属于 C3–C7。C1/C2 机制 task 因此可以继续标 `ACTIVE`，但后续
改动只能作为 C3 composite consumer 收口，不得以“补 C1/C2”为名另开第二条 runtime。

> **C2 remote/resource closure**：kernel exact active/resident-hart ledger、标准 SBI
> RFENCE、HiveBase request/ACK transport 与 `-smp 1/2/4` exact target/translation/
> I-cache 对账已完成；single-pass inventory 的全 RAM range consumer 又通过
> `-m 512M/1024M` ledger 与 legacy boundary 以上 frame recovery。该证据满足 C2 的
> remote-shootdown/resource mechanism 项，不满足 C3 的 BootGeneration vCPU route、
> unique VMID、Bound/Frozen inventory 或 normal workspace scheduler；两者不得合并计数。

## 15.3 D114 PM-first 与 test BootGeneration 设计（2026-08-23 固化）

- **raw boot slot**：受保护 boot 区（persistent raw store 的一部分），承载不可变 boot bundle：
  全局唯一load-ready `KernelBootstrapPlan + KernelImageBytes`、`BootGenerationId`、不定长
  `RootProcessSpec`集与root plans/images。QEMU `-device loader`不提供kernel/root bytes；boot-only
  block reader只读该区、越界/写普通区域失败，正式block driver Ready后撤销。
- **kernel bootstrap**：HiveBase 从 D121 typed backing建立kernel resident、G-stage root、独占
  stack/guard与VS page-table arena，以bootstrap ABI v1.1从VS Bare进入；SoS独立复核同一kernel pair。
  HiveBase kernel receipt与SoS root materializer所有权分离，terminal digest再把二者绑定。
- **kernel boot verifier**：验证 bundle 后机械准备 Wired roots（pager-exempt 仅绕开普通 pager 依赖，**不绕开** MM-1 的 4KiB/PTE/W^X 机制），并**只先 StartCommit PM**（PM genesis commit）。
- **RootProcessSpec**：role、Wired AddressSpace/stack plan、grant/StartPermit 集、`StartAfter` DAG 边；root 数量不硬编码；root 失败 → generation unhealthy → 受控重启；原地 restart/role lease/multi-generation 后置。
- **PM genesis**：PM 的 InitialHandleTable 由 boot verifier 预 seal exact StartPermit（D113：scoped `LaunchAuthority` + 线性 Move-only `StartPermit`；`StartPrepare`/`StartStageHandles`/`StartCommit` 三 operation；AddressSpace `InitialLayoutSeal` + permit-internal `InitialThreadPlan`；`StartFact` digest 只进审计，不作为运行期授权）。PM 只按 DAG 消费其余 exact StartPermit：不扫描镜像、不填身份、不选择普通 provider。
- **M1 约束（D114）**：每次只激活一个exact machine generation；C3是headless七根
  substrate，C4以新的exact十一根generation加入Package Store等控制面并完成无用户准备；C5才在真实 admission 后激活 normal 用户环境。
  交互generation还必须包含Terminal Provider；root失败走unhealthy→受控重启，不做原地替换。

## 15.4 ABI probe 以普通 PackageRevision/Action 回归（2026-08-23 固化）

- **形态**：探针是普通 test `PackageRevision`（Native ELF 或探针 Action），由 **test BootGeneration** 的 AssemblyRevision 装配；不内嵌 production kernel、不占固定 HPA、无模式字节、无内核注入（ClockEpoch/mtime 快照不再由内核写入）。
- **运行**：随正式启动链（BOOT-1 → PM → assembler）作为普通 Action 启动；经公开 ABI（`cap_invoke`/`wait_control`/`current_execution`）执行并由外部 harness 观测。
- **证据**：旧 `ABI-S1 anchor` 文案不回归；改为 harness 对 formal 事件的结构化断言。C1/C2 期间 formal ABI 由 host/cross/ELF 门覆盖（P0 修复后已重新全绿）；C3/C4 的 root 闭包按其阶段门取 QEMU 证据；本节所述普通 PackageRevision/Action probe 从 C5 的真实用户执行路径取得 QEMU 证据。
- **提交纪律**：任何模块提交必须有 closed-world consumer 或 harness；不得为早期 QEMU 证据把 probe 或新组件桥接到旧 production runtime。

## 15.5 旧 VERIFY 断言 → 新测试覆盖映射（C6 建表，2026-08-23 固化框架）

旧判定集中在 `crates/boot/run.sh`（B1–W2 任务级断言组）。C6 必须产出**逐项对应表 + 缺口清单**，无缺口才放行 C7；本表只维护稳定分组映射：

| 旧判定组（run.sh） | 新 test BootGeneration 覆盖 | 替代任务 |
|---|---|---|
| C1/C2 片计数、timer tick、轮转证据行 | host 白盒测试验证 timer 编程 = min(时间片, 最早 formal wait deadline)；外部 harness 只观察 `wait_control`/`current_execution` 的结果、唤醒顺序与时间边界（不为此新增公开 kernel event stream） | C1 |
| D1/D2 服务栈（well-known PID 编排、退出级联、PM/MM/IPC-REG） | BootServiceSet root StartPermit DAG、D90 生命周期、PM 死亡事实（无 PID 路由） | C3（BOOT-1） |
| E2b/G/F1b/J/J4/H/FS/W1/W2 行为与故障判定 | 正式组件经 typed Endpoint/Buffer/DeviceHandle 的等价行为 + 结构化错误 + fault injection | C3/C4/C5（STORE/PKG/ASM/NATIVE/VFS/TERM/POWER） |
| SRST 退出码 0（旧关机路径） | POWER-1/2/3 MachineShutdownOperation + durable receipt + BootSessionClosed（外部 harness 观察） | C5 |
| 双 workspace close-out、T5 深层 SMP 竞争 | 正式多 workspace/多 Thread/focus 并发路径 | C5 后（T5 非 M1 门；D121 的单 workspace `-smp 1/2/4` 基本资源覆盖已在 C2/C6） |

## 15.6 C7 符号/模块级删除清单（2026-08-23 固化；稳定标识，行级明细由 debt scan 动态生成）

| 债务类别（c581511 快照计数） | 删除对象（文件/符号级） | 替代物（任务） | 删除条件 |
|---|---|---|---|
| `legacy_syscall`（84） | `shared::SYSCALL_PRINT..SYSCALL_WORKSPACE` 常量与旧 `Error`；`sos-services` syscall wrapper 模块（print/yield/ipc_send/recv/process_create/map_block/unmap_block/process_exit/watch/time/getchar/workspace）；`sos-kernel` trap.rs 旧 0–12 分支 | formal ABI（`cap_invoke`/`wait_control`/`current_execution`，`shared::kernel_abi`） | C7 原子切换（ABI-5 激活） |
| `pid_message_ipc`（812） | `shared::Message`（40-byte）；well-known `*_PID` 常量（PM/MM/IP/BLK/ST/VFS…）；pm/ipc_reg/blk/store/exec/net/vfs/shell/assembler 协议；`sos-kernel` 旧 IPC 队列与 `WaitingLegacyIpc` | EndpointHandle/Invocation/Reply（IPC-1）+ 正式 provider 协议 | C7 |
| `fixed_megapage`（236） | `MEGAPAGE`、`map_block`/`unmap_block`、用户 2MiB leaf、`0x200000` 布局（`sos-kernel/src/mmu.rs`） | MM-1 4KiB/ASID/W^X（仅用户映射 ABI/布局；**HiveBase 内部 2MiB G-stage extent 保留**） | C7（MM-1 于 C2 完成） |
| `raw_hpa_gpa`（610） | `sos-kernel` 固定 HPA/GPA 常量与地址核算、MM 池、cache 区、`main.rs` 镜像复制地址；单 RAM range/fallback/ceiling；`run.sh` loader 地址；服务内 HPA/GPA 契约 | D121 BootGeneration resource inventory + MM-2 每 AS 随机布局 + typed handle + `PagerBinding`（无 HPA/GPA 出 ABI；**内核/HiveBase 私有物理地址管理保留**） | C7 |
| `raw_console`（19） | `SYSCALL_PRINT`/`SYSCALL_GETCHAR`、`console_getchar` | TERM-1/STREAM-1：`ByteChannel` + UART adapter | C7 |
| `direct_srst`（88） | `ecall_shutdown`、`SBI_EXT_SRST`、`0x53525354`（guest kernel/PM 直连 SRST） | POWER-1/2/3：HiveBase 唯一 SRST + durable boundary | C7（POWER 于 C5 完成） |
| `qemu_exec_loader`（23） | `run.sh` 全部 `-device loader,file=…`（kernel/service/app） | BOOT-1 raw boot slot | C7（BOOT-1 于 C3 完成） |
| `raw_device_mapping`（37） | `MMIO_*`/`RAMDISK_*`/`SHARED_CACHE`/`CACHE_*` 常量、固定 virtio base/slot/capacity 与全 VU 共享映射 | D121 inventory + DEV-1 DeviceHandle/设备 config capacity 受控数据面（仅普通 VU 全局共享映射；**授权驱动经 `DeviceHandle` 解析设备物理资源保留**） | C7 |
| `cross_process_uaccess`（2） | `write_user_via`、`pending_recv_ptr` | IPC-1/WAIT-1 kernel-owned 结果（恢复时 copyout） | C7 |
| `production_verify`（204，冻结） | `service_pm` 等 `mode==VERIFY/NORMAL/quiet()` 分支、`'V'/'D'/'N'` 模式字节、`run.sh` 判定集文案 | 外部 harness + test BootGeneration | C7（C6 覆盖映射完成后） |
| `embedded_scenario`（16，冻结） | `f1b/g/i/j/fs/ws/h_scenario`、`exit_protocol_steps` 等自驱编排 | test BootGeneration 场景 | C7（同冻结集） |

规则：冻结类别在 C7 前只降不升，禁止为提前降数破坏旧 T3 回归闭环；上表计数与“104 个跨类别重叠行”均为 **`c581511` 快照**——C1–C6 可继续降低各计数，**C6 必须重新生成切换删除清单**，C7 不要求与快照数字相等，只要求与 C6 重新生成清单逐项一致（C6 自动比对）。

## 15.7 C7 失败回滚策略（2026-08-23 固化）

- **正常回滚目标**：C6 完成后记录 `pre-C7 rehearsal HEAD`（C6 全绿节点）；C7 失败时 revert 整个 C7 原子提交，返回该 C6 全绿节点，继续修复 test generation 后重试，**不丢弃已完成的 C1–C6**。
- **灾难恢复**：`c581511`（2026-08-23 P0 修复提交）仅用于发现 C1–C6 本身方向错误时的回退与历史对照，不是 C7 的正常回滚目标。
- **禁止**：runtime compatibility switch、双 dispatcher 长期留缝、旧/新双轨并存、per-service strangler、legacy↔new bridge。
- **观察原子性**：对可构建 release 的观察必须原子——仓库不得长期保留同时接受旧 0–12 和 formal 0/1/2 的 release；C7 可为预排练合并序列或单个 merge commit。
- **准备**：C6 rehearsal 必须包含回滚演练（cutover 输入/输出/回滚全程可重复）；覆盖映射无缺口；切换删除清单与 C7 提交一致。
