# ScriptOS (SOS) 权威架构文档

> 状态：**权威来源（单一事实）**。本文档由 2026-08-02 七轮架构问答整理而成，取代所有零碎设计文档的"目标架构"地位。
> 原设计文档一律视为**历史素材与思路参考**，仅在有明确标注时作为决策依据；本文档与旧文档冲突时，以本文档为准。
> 历史素材已于 2026-08-13 归档至 `docs/archive/`（原笔记区副本，不维护）。
> 旧文档阅读索引与状态标注见根目录 `README.md`。
> 本文档位于 `docs/`（归档规则见 §7）。

## 1. 项目定位

| 维度 | 决策 |
|---|---|
| 根本目标 | **研究/学习型探索**：验证架构想法优先，不追求完整可用，允许推倒重来 |
| 硬件平台 | **RISC-V，QEMU 起步**（利用 H 扩展 VU/VS/HS/M 四级特权；真机后置） |
| 技术栈 | **全 Rust**（主线内核/HiveBase/系统服务 + 分布式组网实验线均迁 Rust） |
| 实现策略 | **复用基础设施，自研核心**：rustsbi / QEMU / lore 等做底座；HiveBase、内核、workspace 模型、安全机制自研 |
| 后向兼容 | **默认不兼容**（研究型项目无兼容义务） |

## 2. 目标架构蓝图

### 2.1 分层结构

```
┌──────────────────────────────────────────────────────────┐
│ 用户层：Workspace 集合（应用空间）                          │
│   workspace = 统一抽象，隔离级别是属性                      │
│   隔离级别① 虚拟机级：VS 模式 guest（可跑 SoS 或 Linux）    │
│   隔离级别② 轻量沙盒级：进程组沙盒                          │
│   APP ── libos（进程内服务代理）                           │
├──────────────────────────────────────────────────────────┤
│ SoS 系统层（guest OS 内，用户态服务）：                    │
│   进程管理 / Memory Manager / IPC 管理服务 / FS /          │
│   驱动 / 网络 / 包/装配（装配器）/ shell /                │
│   Service Set（含 Posix adapter）                         │
│   极简微内核（VS 模式）：IPC + 调度 + 分页 + 中断           │
├──────────────────────────────────────────────────────────┤
│ HiveBase-H（HS 模式，实质 hypervisor，底座）：             │
│   workspace 页表切换（VS 页表）/ 资源调度 /                │
│   workspace 生命周期 / 内存配额 / 网络栈 / 计算调度         │
├──────────────────────────────────────────────────────────┤
│ HiveBase-M（M 模式）：BootROM 引导、M 态 trap、            │
│   切换到 VH/HS 模式启动 HiveBase-H                        │
└──────────────────────────────────────────────────────────┘
```

**默认二进制应用仓库（coreutils，2026-08-17 入档，Task M4/D53）**：用户层 `/bin` 应用以 `crates/apps` 为 ScriptOS 独有 coreutils 仓库（D52 第三层 ABI 的可执行体现；每个命令 = 链接 VA + 可写块 + GO + 退出协议 + argv 块的完整链）。仓库规范与路线图随 crate 独立演进（`crates/apps/COREUTILS.md` / `ROADMAP.md`）；对 OS 侧 ABI 的新需求仅在路线图「OS 依赖清单」标注、由 OS 侧（Task C/D 系列）单独分析立项，coreutils 侧只消费。

**shell 应用化（2026-08-17 入档，Task Shell-app/D54）**：交互 shell 由服务形态（D49，well-known pid 10）演进为 `/bin/shell` 用户态应用（crates/apps 第 14 命令，D52 第三层 ABI 的可执行体现）——**NORMAL（'N'/'D'）boot 默认 shell 由 pm 经 boot exec 链启动**（单块双角色：镜像 + 数据面，布局断言收紧 < 0x14000；pid 10 固定、退出级联/协议零改动）；**VERIFY（'V'）保留服务 shell 作 J 相位测试驱动**（测试归测试，K 原则）。架构决策 AD-1..AD-10 与 roadmap（env/历史/管道重定向/demo/嵌套 shell）见 `docs/SHELL-APP.md`。D49 对 NORMAL 模式被本决策取代，对 VERIFY 保留。

启动链：`BootROM → stage0 → HiveBase(M) → HiveBase-H(HS) → SoS Kernel(VS)`。
四级特权（RISC-V H 扩展）：VU-0 / VS-1 / HS-1 / M-3。
**资源治理语义（设计方向，§2.8 E1）**：sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 有权在空闲时冻结/缩减 workspace 资源投入远程计算；B2 已实现静态配额。**第一刀动态化 = MEM-1/5/6（2026-08-18）**：动态 guest 可 `ws grow`/`ws shrink` 相邻 2MiB（op 7/9）并用 `ws quota` 查 size（op 8）；kernel A / B2 仍静态。完整 sudo 鉴权 / 冻结 / 非相邻仍为下一层。

### 2.2 核心抽象：Workspace

- **统一抽象**：所有 workspace 是同一抽象，**隔离级别是属性**（虚拟机级 / 轻量沙盒级），HiveBase 按属性选择实现路径。
- **环境是装配出来的**：包管理器按装配图把只读软件包映射进 workspace（不占额外硬盘），用户数据与配置各自保存；支持任意版本组合；包管理器「系统级优先」策略见 §2.8 E12。
- **装配图与包格式（D39/D42）**：装配图 = 声明式配置树（实例化决策：包/版本/隔离域），本身为 lore 对象，增量 reconciliation 只重装配受影响子树；包 = 依赖声明 d + 提供声明 p + 内容 revision（peer-dependency 语义，依赖由环境供给而非打包自带）；依赖键空间与 IPC 服务名统一（一套解析、一套存活语义）。
- **版本键模型（D38）**：workspace 级 realm——同一依赖键每 workspace 内单 provider（Cordis 单一来源纪律），workspace 间版本差异经 realm 实现；同 workspace 内多版本并存为演进触发条件（§6）。
- **快照/热更新语义（D37）**：workspace 快照 = （装配图 revision, 数据 revision）；恢复 = 检出 + 干净重激活（进程从干净状态重启）；热更新 = 包级重装配（逆操作全恢复 + 新版本重激活）；进程内存状态迁移（DSU 式）为非目标。
- **两级混合隔离**：默认虚拟机级（强隔离、验证 H 扩展），轻量沙盒级用于 trusted/内部场景。
- **生命周期**：镜像创建、销毁、父子 workspace、快照/回滚（基于 lore 修订链）；镜像创建三类型（全镜像/软件镜像/文件镜像）、workspace 切换 freeze 语义见 §2.8 E4/E11。
- **数据空间**：workspace 内软件包数据分 data（工作区共用）/ safe（每包独立、更改需用户单独授权）/ temp（每软件独立）三层，见 §2.8 E3。
- **权限层级**：`GLOBAL > USER > WORKSPACE > PACKAGE`；USER 本质是标签（平级、无层级）。
- **SYSTEM workspace**：仅属 SYSTEM 用户，权限不可变。

### 2.3 存储与同步底座：lore

- **直接复用 [lore](https://github.com/EpicGames/lore) 引擎**（内容寻址 + Merkle 树 + 不可变修订链 + 分块去重 + 稀疏物化 + 轻量分支）。**POC 形态修正（D35）**：系统内为自研语义子集（blake3 + 自研 FastCDC 分块器），lore 本体经 CLI/server 二进制定位 host 侧（POC 二阶段同步服务器）。
- **统一底座**：软件包仓库与 workspace 数据同步**共用同一套 lore 存储原语**（去重、只读共享、按需物化天然满足"包只读共享不占额外硬盘"）。
- **shadow 是上层挂载模式**：workspace 可选择"实时影子视图"，底层仍由 lore 的链驱动；lore 是引擎、shadow 是模式，分层而非互斥。
- **同步语义**：默认 git 式异步版本化（可回溯、可冲突处理），shadow 实时同步为可选模式。
- **同步安全风险（§2.8 E7）**：同步机制可能被恶意软件利用蔓延；缓解 = 修订链可回溯 + 同步文件标记 API（D25）设计时考虑防御语义。
- **已知张力（演进触发条件）**：lore 是 centralized 服务端架构，与去中心化自组网愿景冲突。当前接受 centralized（POC 单机 local 模式起步），**当"无服务器组网"成为硬需求时**重新评估（届时接口已由引擎抽象隔离，可替换）。

### 2.4 安全模型

- **主模型：Capability 体系**（CAP = 用户配置 + UserID + Time 三元素）：
  - 二进制只有 RWX，无 CAP 属性；进程启动继承当前用户 CAP 子集（启动时快照，不影响已启动进程）。
  - 临时 CAP 必须可时限（有效期 / 启动后失效）。
  - 权限变更需向 SYSTEM 请求（计算机管理凭证，非 sudo/root 接管）。
- **场景补充**：永久只读区采用 BLP（不向上读、不向下写）等模型按需引入。
- **安全职责分层**：
  - HiveBase：workspace 边界（虚拟化隔离）、资源配额、生命周期权限。
  - SoS 服务层：进程/服务内 CAP 检查与审计。
- **SYSTEM 边界：仅开机/单用户模式入口**，正常运行无任何路径进入 SYSTEM（放弃运行时 sudo 式通道）。
- **双重安全机制（设计方向）**：分布式平行权限层（投票）+ 单点权限隔离（微内核强隔离、用户禁入内核）。

### 2.5 内核机制

- **极简微内核**（VS 模式特权组件仅）：IPC + 调度 + 分页 + 中断。其余全部用户态服务。
- **内存三层职责**（D13；页表形态见 §2.10 / D65）：
  - HiveBase：G 阶段页表（hgatp，workspace GPA 窗口 ↔ HPA 帧）+ 物理帧池 + 配额。
  - SoS 内核：VS 级 satp（进程 GVA ↔ GPA；分页原语，不含分配策略）。
  - 用户态 Memory Manager：分配策略（哪块 GPA 给谁）。用户态不向内核申请物理帧。
  - 设计方向（后置）：统一虚拟内存（CPU/GPU/外设）、可丢弃/不可丢弃分类、栈表（E9）。
- **IPC**：独立 IPC 管理服务（注册/查找/申请、可见性管控）+ 独立 IPC 池 + **弹性预扩容**（参考 HongMeng，池余量低于阈值时预先扩容）；与内存管理分离。补充语义（§2.8 E6）：IPC 池耗尽阻塞时的重复资源回收直到成功、IPC 消耗归因于初始调用者。**Task F 增量语义（D42/D43）**：注册表条目与提供者进程存活绑定（provided-by，进程亡则条目失效）；进程退出走 pm 服务协议（通知失效 → 依赖者撤出 → 区块回收 → 内核 exit），内核 exit 仅兜底页表回收；注册表支持装配器条目型 provider（库绑定）。
- **调度**：内核仅本地 CPU 调度（时间片轮转、idle 常驻）；异构算子队列（CPU/GPU 队列、负载评估）作为**用户态计算调度服务，设计后置**；本地队列是基础，分布式调度后续加入。**多 hart 调度演进（D56–D64，用户确认 2026-08-17）见 §2.9**——HS 层 guest 调度机制（pick_next 决策点/central→DSQ 形态）与多 hart 规则 R1–R11 为当前权威。

### 2.6 网络与分布式

- **网络渠道统一抽象：纳入 POC**。任何物理连接（以太网/wifi/蓝牙/i2c…）都是"网络渠道"，只分速率不分协议；OS 提供统一接口，应用只看网络性能指标。其他 OS 中表现为 tun 设备。
- **分布式推进顺序**：
  1. 跨 PC workspace 同步：直接部署 **lore server**（POC 第二阶段）。
  2. 自研组网（wireguard + PBFT 改进、无服务器、异构设备互联）：**独立实验线**（全 Rust），成熟后并入 HiveBase 网络栈；长期愿景，不阻塞主线。实验线范围（§2.8 E8）：设备入网双向认证（"好心人网络" + 物理 PIN）、网络能力播报与网关选举、同账号设备注意力机制。
  3. UB 网络（整个网络视为一台大计算机、网络内存≈Cache）：设计方向，后置。
- 存储一致性设计方向：按延迟分层存储、数据冗余、节点掉线本地可用、数据分叉由修订链解决。

### 2.7 进程模型

- 进程包装：进程粒度权限申请、行为监控、流量监控、全行为记录（范围见 POC 裁剪）。
- **进程与地址空间绑定（§2.8 E5）**：进程拥有独立地址空间 + 程序包装记录自己的区块表（内部看连续虚拟内存）；Task C POC 两进程共享内核页表为简化，Task D 演进。
- **指令执行注册表（§2.8 E2，设计方向）**：任何行为（执行/IPC/RPC）在系统指令表中按类型注册——如把创建 workspace 的 RPC 封装为指令而非新二进制；Task D/F 输入。
- 线程携带指令集 tag（异构支持）。
- libos：进程内服务代理（Linux 兼容层以 Service adapter / libos 形式提供，非核心）。

### 2.8 历史设计意图吸收清单（2026-08-13，源自 docs/archive/ 原始笔记）

原始笔记中的设计意图经重新整理后并入权威文档（D32）。本表是这些补充项的**单一权威来源**；各主小节只保留一行引用。已实现的语义以代码事实为准，与本表冲突时以实现为准并回写本表。

| # | 补充项 | 内容摘要 | 来源笔记 | 归属 |
|---|---|---|---|---|
| E1 | 资源治理语义 | sudo 式资源升级 = 鉴权后向 HiveBase 申请更多资源（非 root 接管）；HiveBase 可冻结/缩减空闲 workspace 资源投入远程计算；进程迁移时存储资源一并迁移；核间调度网络化的序列化安全问题 | HiveBase原始设计 | 设计方向；B2 静态配额之上演进。**MEM-1/5/6 起步**：动态 guest 相邻 grow/shrink + quota 查询（无鉴权/无冻结/无非相邻） |
| E2 | 指令执行注册表 | 任何行为（执行/IPC/RPC）在系统指令表中按类型注册；RPC 可封装为指令而非新二进制 | SOS基本哲学 | 设计方向；Task D/F 输入 |
| E3 | data/safe/temp 三层数据空间 | workspace 内软件包数据：data 工作区共用 / safe 每包独立需用户单独授权 / temp 每软件独立 | 原始设计文档 | §2.2；Task F1 输入 |
| E4 | workspace 切换 freeze 语义 | 切换 workspace 时 freeze 非 daemon 进程并设 timeout 时限；引入 daemon 概念 | 原始设计文档 | §2.2 生命周期；Task D/B 演进 |
| E5 | 进程与地址空间绑定 | 进程拥有独立地址空间；程序包装记录自己的区块表（内部看连续虚拟内存）；Task C 两进程共享内核页表为 POC 简化 | 系统组成讨论/内存管理草稿 | §2.7；Task D 输入 |
| E6 | IPC 耗尽回收与归因 | IPC 池 OOM 阻塞时重复资源回收直到成功；IPC 消耗归因于初始调用者；调用链开销为已知问题 | HongMeng 笔记/IPC设计文档 | §2.5 IPC 语义；Task D 输入 |
| E7 | 同步安全风险 | 同步机制可能被恶意软件利用蔓延；缓解 = 修订链可回溯 + 标记 API 防御语义 | 文件版本控制底层设计 | §2.3 风险项；E2 阶段实现 |
| E8 | 组网实验线范围 | 设备入网双向认证（好心人网络 + 物理 PIN）、能力播报与网关选举、同账号设备注意力机制 | 分布式组网实验 | §2.6 D17 实验线范围 |
| E9 | 栈表统一管理 | 栈是统一资源由系统调度；栈表管理专门栈区域（虚拟连续→物理不一定连续），不足时扩大区域 | 堆栈设计草稿 | 设计方向；§6 触发条件 |
| E10 | IR 检查点执行模型 | block 边界 checkpoint、caller 保存现场、block 参数进 IR、block 间 temp 隔离、不兼容现有调用约定 | IR可行性草稿 | 设计方向；Task I 输入 |
| E11 | 镜像创建三类型 | 全（部分）镜像 / 仅（部分）软件镜像 / 仅文件镜像 | 原始设计文档 | §2.2 生命周期；Task F1 输入（= 配置投影） |
| E12 | 包管理器系统级优先 | 系统包优先于第三方嵌套包（同名包默认调系统版）；第三方包管理器官方支持后的调用链关联度判定与撤包提示；指定第三方源安装 | 原始设计文档 | §2.2；Task F1 输入（= target 解析策略 + 撤出通知） |

**已被后续决策取代的原始想法（不再作为目标）**：「完全模块化 kernel（no kernel）」（D7 定极简微内核）、「内核提供 Linux 兼容层 syscall」（定为 Service adapter/libos 非核心）、「每 CPU 一个内核取全局共享队列」（D15 本地调度先行）。

### 2.9 调度机制与多 hart 演进（D56–D64，2026-08-17 用户确认）

**三层调度关系**（职责分离，互不替代）：① HS 层 guest 轮转（`run_rotation`，调度对象 = guest）；② HS 层前台输入路由（`ws switch`，调度对象 = 控制台输入归属，不改执行权）；③ VS 层进程调度（内核 `next_running`，调度对象 = VU 进程）。**共同不变量：切换只发生在 trap 边界**——这是诊断行原子性与验证锚点的根基。

**机制面稳定不变量**（多 hart 演进不可破坏）：
1. 轮转只在 trap 边界发生（每 hart 自己的 trap 边界）；
2. ctx 保存/恢复机器 hart 中立（`GuestContext` 为完整执行快照——guest 在 hart 间迁移 = 移交 ctx 指针，切换代码零改动）；
3. 默认策略恒为现 RR（固定次序轮转），VERIFY 恒选 RR；
4. VERIFY 判定锚点保持 `-smp 1` 逐字零回归（D63）。

**形态演进**（参考 scx/sched_ext 的机制/策略分离、DSQ、central scheduling；rCore-N SMP 与 K210 多核报告的启动协议、per-hart 锚定与单所有权教训）：
- **现状（单 hart）**：单个 `run_rotation` 固定次序扫描 ws 表 + 单 mtimecmp = min(全体 deadline)。
- **S2 central scheduling**：决策 hart（hart 0）独占全部共享状态（guest 表/分配器/调度决策/调度诊断行），执行 hart 只跑自己的 guest 集、在 trap 边界经**请求槽 + IPI** 请示（RPC）；每 hart 编程自己的 mtimecmp（覆盖自己 guest 集的 min deadline）。
- **S3 分层 DSQ（Deferred，演进触发条件见 §6）**：per-hart 本地队列（免锁）+ 全局队列（锁/原子）+ 空闲 hart 工作窃取（scx DSQ 模型）。
- **guest:hart 1:1 分区、guest 单 vCPU**（D58）——多 hart 改动集中在 hivebase/boot 层，sos-kernel 与服务栈零改动；单 guest 多 vCPU 为 Deferred（触发条件见 §6）。

**guest 状态机**（S1 起，D61）：`Ready / Running(hart) / Dead / Done` 四分；**单所有权不变量**：每个 guest 恰在 {某 hart 的 Running, Ready 集, Dead/Done} 之一（预防 K210 报告记载的「正在某核执行 + 仍在就绪队列 → 被另一核抢跑」bug 类）；切换时执行 hart 先放回 Ready 集再取下一个（对应 K210 `run_current_thread_later`）。

**策略面**：调度决策点 = `pick_next`（S1 抽象；**hart 中立契约**：输入 = 本 hart 视角的队列快照（值语义），不引用全局轮转迭代状态——S1 写出的策略代码多 hart 下零改动）。策略 = RR（默认）/ 前台优先（S4，D62：前台 guest 优先获得时间片、后台让路）/ EDF 相对截止期（设计方向，scx_lavd 思路，利用既有 per-guest deadline + VSTIP 机制）。

**多 hart 规则 R1–R11**（自 2026-08-17 起对所有相关任务生效）：
- R1 状态三分法：新状态只允许 (a) boot 后不可变 / (b) per-hart / (c) hart0 独占（其它 hart 经 trap/IPI 请求）；禁止新增「全局可变 + 单 hart 论证」第四形态。
- R2 pick_next hart 中立（见上）。
- R3 跨 hart 唤醒只经 `kick_hart(hart)` 边界（单 hart 下 no-op；多 hart = SBI IPI）；禁止直接写其它 hart 的状态。
- R4 调度/分配器诊断行由决策 hart 独占打印（central 形态 = hart 0）。
- R5 每 hart 定时器循环：mtimecmp 重编程以「该 hart 的 guest 集」为单位（现集合 = 全集，未来 = 分区）。
- R6 per-hart 执行环境自足：HOST_FRAME/CURRENT_GUEST/轮转 static/HS 栈全部 per-hart；boot 契约显式化——`rust_main(hartid)` 按 hartid 分流（hart 0 = 全局初始化 + send_ipi 唤醒；副 hart = per-hart 初始化），停靠协议兼作 .bss 安全屏障（副 hart 在 hart 0 完成初始化前不碰任何全局——K210 教训）。
- R7 控制台行原子性（D59）：record 级串行化，见下。
- R8 输入路径串行化：`uart_poke_rx` + getchar 序列只允许前台 guest 的宿主 hart 执行；后台 hart 只查 FOREGROUND 标志返回 NoData，不碰 UART 寄存器。
- R9 分配器永归决策 hart：REGIONS/PT_POOL/ws 表所有权不随形态演进转移（分配器上锁无限期推迟）。
- R10 多对象状态变更单线程化：create/destroy/switch/RPC 等一律经决策 hart 的 dispatch 路径串行执行，执行 hart 只做单对象无嵌套操作（按构造消除 WAIT_LOCK 类死锁）。
- R11 共享设备初始化一次性（hart 0），per-hart 资源各自初始化。

**控制台输出模型（D59，用户方案确认）**：锁的是一条 **record** 而非字符——per-hart 格式化缓冲 → `spin_lock_irqsave`（RISC-V AMO `.aq/.rl`；锁前关本 hart 中断防「持锁被同锁的 interrupt printk 抢占」自死锁）→ 整条 record 持锁输出 → unlock/restore。panic 路径：**panic owner hart 选举**（首个 panic 的 hart 独占输出）+ emergency 无锁 raw UART（liveness 优先于排版）。guest 侧输出经 HS 转发为字符粒度、不承诺 record 级——跨 guest 交错由**归一化锚点**（W2_FLAT 先例）容忍。演进三阶段：Phase 1 = 持锁整条输出（S2 起点，QEMU 模拟串口下持锁成本可忽略）；Phase 2 = 先格式化后持锁（per-hart buffer）；Phase 3 = record ring buffer + console owner（Deferred，触发条件见 §6）。

**空闲模型（D60）**：建 **UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 空闲的前提；guest 侧 getchar API 语义不变（轮询兼容——空闲层受益、guest 面零改动）；路由的 guest 面细节（保持轮询兼容 vs 阻塞式 getchar）待 S2 设计细化（§5 未决 7）。依赖固件升级（D57）。

**安全网**（吸收 scx watchdog/starvation）：per-guest 饥饿计数（连续 N 个轮转点未被选中 → 结构化诊断 + 强制调度一次，不静默不整机 halt）；`pick_next` 返回非法句柄/死 guest → 结构化错误 + 回退 RR（对应 scx「非法返回值即卸载」的静态等价物）；两者必须有可断言锚点（负向测试）。

### 2.10 页表与物理内存所有权（D65，2026-08-18）

> 目标：QEMU 只指定这块「硬件」有多少 RAM；虚实转换、帧分配、workspace 窗口全部由 ScriptOS 自管。不是移植 Linux mm，也不是 mimalloc。

**现状（要摆脱的写死）**：`run.sh -m 256M` 已给出 RAM，但系统把 `0x80000000..0x90000000` 与一批 HPA（内核 32MiB、B2、cache、ramdisk、MM 池 8×2MiB）写死在常量里。G 阶段几乎恒等（GPA=HPA，D28）；grow 只能吃紧邻空闲。换 `-m` 或非相邻空闲即失效。

**硬件事实（RISC-V H-ext + Tolaria）**：

| 层 | CSR | 翻译 | 所有者 |
|---|---|---|---|
| VS | satp Sv39 | GVA → GPA | sos-kernel |
| HS | hgatp Sv39x4 | GPA → HPA | hivebase |
| M | 无客户页表 | — | rustsbi |

这是硬件两级翻译（Tolaria《内存虚拟化》的 EPT/NPT 对应物）。**禁止影子页表**（VMM 再维护一套 GVA→HPA）：H 扩展就是为了不做这个。改 PTE 后必须 `sfence.vma` / `hfence.gvma`（Tolaria《页表遍历与 TLB 一致性》：TLB 软件失效）。缺页（scause 12/13/15 VS；20/21/23 G 阶段）按需建映射，不是启动时铺满恒等。G 阶段叶 **U=1**（QEMU 11 平台事实，与 VS 的 U 位语义不同）。

**ScriptOS 独有点（相对 Linux / 相对影子页表）**：

1. **Workspace-first GPA**：一个 workspace 对内看见连续 GPA 窗口；HPA 帧可散布。grow = 再要帧并接到窗口高地址，不必 HPA 紧邻。这是 MEM-6 Deferred「非相邻 grow」的架构解，不是搬 guest。
2. **三层不合并**：HiveBase 不管「哪个进程该得哪页」；内核不管「哪帧空闲」；MM 不管 PTE 位。Linux 把三件事揉进一个 mm_struct——我们刻意拆开（D13）。
3. **没有 VMA 树**：映射描述 = workspace 区记录 + 进程区块表（E5）。缺页查这两张表，不引入 maple-tree/vma。
4. **默认 2MiB 叶**：与现 G 阶段、MM 区块、ws grow 单位同构。4KiB 只在「单区块内再切」时 upgrade（E9 栈表 / 文件映射）。
5. **帧池来自发现的 RAM**：DTB `/memory` `reg` 减去保留（固件、HS、QEMU loader 镜像、MMIO）。页表页本身也从帧池出，淘汰写死 8 组 PT 池。
6. **装配镜像先保留**：`-device loader` 写入的 HPA 在发现后记 reserved，PT-1/2 不搬。运行期装载（cache / vfs 物化）走帧池。

**地址角色**（以后不再混用「物理」一词）：

```
QEMU -m N  ──►  Host RAM  ──►  HPA（真实机器页）
guest 以为的物理地址      ──►  GPA（workspace 窗口）
进程指针                  ──►  GVA（统一链接 0x40000000 + W 块 …）
```

**分批（PLAN Task PT；实现不得一次改完）**：

| 批 | 做什么 | 明确不做什么 |
|---|---|---|
| PT-1 | 发现 RAM（DTB `/memory` 或 opaque）；打印基址/长度；与现行 REGION_* 对照 | 不改任何映射 |
| PT-2 | HPA 帧池（2MiB）；现行静态区登记为 reserved；自由帧与 `region_alloc` 空闲同构 | 不改 hgatp 内容；不发帧 |
| PT-3 | 动态 guest 的 G 阶段按帧建映射（GPA 连续、HPA 可散）；grow 先紧邻、否则散帧 + `hfence.gvma` | 不改内核 satp；loader / id 0/1 仍恒等；create 默认 2MiB |
| PT-4 | 页表页从 2MiB 帧切组（64 组）；8 组写死池退役。slab 用 reserved 空隙帧，不抢自由 first-fit | 不改 syscall 0–12；不改 W1/C/D 起点 |
| PT-5 | 内核/MM 看见「GPA 区块」（`map_block` a2 / create 镜像源）；恒等窗口数值不变 | 不做 4KiB 通用页、不做换出；不改 MM 池地址 |

**明确拒绝**：影子页表；把 MM 策略搬进内核；把 G 阶段建表搬进 guest；Linux buddy/slab/VMA；PT-1 就改 `-device loader` 地址。

## 3. POC 范围（第一阶段验证主线）

**POC 追加验证线（D56–D64，Task SM）**：多 hart 调度演进——HS 层 guest 调度机制（pick_next 决策点 + 状态机四分 + 饥饿 watchdog）+ 多 hart central 形态（-smp 2 验证/-smp 4 验收）+ 前台优先策略（S4）；详细路线见 PLAN Task SM 系列与 §2.9。

**6 项验证主线**（其余机制仅设计不实现）：

1. **包/装配机制**（优先）：lore 底座 + 装配图 + 只读映射 + 版本多样化（Task F1 服务层装配 + F2 hivebase 双 guest 跨 guest 只读共享，见 PLAN）。
2. **两级隔离**：VS 虚拟机 workspace + 轻量沙盒 workspace，同抽象不同隔离级别。
3. **极简微内核 + 系统服务栈**：IPC/调度/分页/中断 + 用户态进程管理、Memory Manager、IPC 管理服务。
4. **Capability 权限**：CAP 继承链 + 时限授权 + SYSTEM 仅开机入口。
5. **快照回滚 / 分支**：基于 lore 修订链的 workspace 生命周期验证。
6. **网络渠道抽象**：OS 统一渠道接口（应用只看性能指标）。

**POC 追加验证线（D47–D49，Task J）**：「获取用户输入 → 启动基本 APP → shell」交互闭环——主线 1（包/装配）与主线 3（微内核+服务栈）的交互面收口：控制台输入链（getchar syscall 11，非阻塞 + NoData）+ 装配器 launch（包 → 块 → 进程）+ 独立 shell 服务（pid 10）。非目标：FS、argv/env、job control。

**POC 第二阶段（可选）**：lore server 跨机部署 + shadow 挂载模式。
**执行形态（双轨并行，D19）**：包格式支持两种载体——原生 RISC-V 二进制（rustc 静态链接）与 IR（wasm，经执行器 JIT/AOT）。原生为主路径，wasm 执行器为独立任务（可后置，不阻塞主线）。wasm 执行器任务的设计参考：archive IR 可行性草稿的检查点执行模型（block 边界 checkpoint、caller 保存现场、block 参数、block 间 temp 隔离）——自研 IR 执行模型为设计方向（§2.8 E10），不进入 POC。
**明确后置**：异构算子队列调度、统一虚拟内存、自研组网、UB 网络、进程行为审计全量实现、GUI（定位于用户层应用，见 D20）。

## 4. 已确认决策记录（ADR 摘要）

| # | 决策 | 理由 |
|---|---|---|
| D1 | 研究型探索，非产品 | 复杂度预算低，验证想法优先 |
| D2 | RISC-V + QEMU，H 扩展 | 与文档一致，虚拟化验证需要 |
| D3 | 全 Rust | 与 rustsbi/lore 一致，统一工具链 |
| D4 | 复用基础设施，自研核心 | 控制工作量，核心机制自研 |
| D5 | HiveBase=底座（HS），SoS=guest（VS） | 虚拟化分层，workspace 虚拟机化 |
| D6 | workspace 统一抽象，隔离级别是属性 | 模型优雅，两级实现可分别走通 |
| D7 | 极简微内核（IPC/调度/分页/中断） | 保持"内核回归 CPU 驱动"哲学 |
| D8 | lore 统一底座（包+同步共用），直接复用 | 内容寻址/去重/稀疏物化与设想天然契合 |
| D9 | shadow 是模式，lore 是引擎 | 分层解决 git/shadow 分歧 |
| D10 | Capability 主干 + 场景补充 | 文档主线，可完整验证 |
| D11 | 安全分层：HiveBase 边界，SoS 内权 | 与两级隔离自然对应 |
| D12 | SYSTEM 仅开机入口 | 与哲学一致，实现最简 |
| D13 | 内存三层职责 | 与两级隔离自洽（用户主动选择一步到位） |
| D14 | IPC 独立服务 + 弹性池 | 文档主线，弹性池值得验证 |
| D15 | 内核本地调度，异构队列后置 | 内核保持极简 |
| D16 | 网络渠道抽象纳入 POC | 用户明确要求（第 5 轮） |
| D17 | lore server 先行，自研组网独立实验线 | 跨机同步低成本先行 |
| D18 | POC 6 项验证主线 | 见第 3 节 |
| D19 | 双轨执行：原生二进制 + wasm 载体 | 用户明确选择；wasm 执行器独立任务可后置 |
| D20 | GUI 定位于用户层应用，POC 不做（默认） | 2023 遗留问题收口；workspace 内应用即可承载 |
| D21 | 补充模型按场景引入，其余不引入（默认） | 仅永久只读区等具体场景用 BLP |
| D22 | 进程包装：POC 仅 CAP 继承与检查，行为审计/流量监控只留接口（默认） | 控制服务栈范围 |
| D23 | 两级隔离共享同一套服务接口语义（默认） | IPC 可见性、配额语义一致，仅隔离机制不同 |
| D24 | lore server 拓扑：POC 二阶段单 server（默认） | 先验证基本跨机同步 |
| D25 | 同步文件标记 API 在 lore 集成时设计，二阶段实现（默认） | 不阻塞一阶段 |
| D26 | 驱动分层：接口层规范归 HiveBase，实现层独立驱动包；POC 用 virtio 验证（默认） | 治理机制按需演进 |
| D27 | 启动链承载映射：QEMU BootROM → rustsbi-qemu（=stage0+HiveBase-M，M 态 trap+SBI）→ `boot/` crate（=HiveBase-H 进入点，0x80200000 进入 HS）。Task B 起 HiveBase-H 核心实现位于 `hivebase/` crate，boot 仅保留启动进入与交接 | PLAN 禁自写 SBI；rustsbi-qemu 即 rustsbi 官方 QEMU 平台固件，与 D4"复用基础设施"一致；自研 M 态固件不增加 POC 验证价值（默认决策，可推翻） |
| D28 | Task B 验证配置：guest 恒等映射（GPA=HPA，hgatp Sv39x4，G 阶段翻译真实生效）+ 静态分区配额（配额=区域大小）+ HS 顺序运行循环（时间片调度归 Task C）。trap 委派：HS 自主配置面 = stvec/hedeleg；**medeleg/mideleg 归 M 态固件**（QEMU 11 实测 HS 读写 medeleg 均触发 illegal-instruction），委派覆盖由行为探针验证 | 验证"两级隔离"主线的最小必要复杂度；按需映射/超售与调度在对应演进触发条件出现时升级（默认决策，可推翻；medeleg 归属为平台实测修正） |
| D29 | SoS 内核运行形态：`sos-kernel` 作为 hivebase 的 **VS 级 guest** 运行（G 阶段恒等映射），其用户进程为 VU 模式；内核自建 VS 级 Sv39 页表（内核页 U=0、进程页 U=1）；内核 guest 区域静态固定（0x85000000..0x87000000，32MiB，链接=装载地址，免 PIC），内核镜像由 QEMU `-device loader` 在装配期装入（POC 装配机制，Task F 包机制取代） | ARCHITECTURE §2.1 SoS 系统层=guest OS 内 VS 微内核+用户态服务，与 HiveBase-H 分层自洽（默认决策，可推翻） |
| D30 | VS 定时器虚拟化路径：HS 转发 SBI TIME set_timer（VS ecall→HS→M，转发时清 hvip.VSTIP）；HS 使能 sstatus.SIE + **sie.STIE** 接收 M 侧委派的 STIP（rustsbi-qemu mideleg=全委派，已源码+实测确认）；HS 收到 S-timer 中断时**先应答**（sbi set_timer(MAX) 清 STIP 防重入）再置 hvip.VSTIP 经 hideleg(bit6) 注入 VS；内核（VS）须自开其虚拟 sie.STIE + SIE 才能接收 VSTIP。hedeleg 委派面（F1b 扩展）：VU 异常委派给 VS 内核自主处理（bit8 VU ecall、bit12/13/15 VS page fault、**bit2 illegal-instruction**——F1b 死亡转换前提，实测无 bit2 则 VU 非法指令直达 HS 杀死整个 guest）。时间片调度在内核，HS 不感知进程 | PLAN 验证"时间片轮转可见"需要真实定时器；这是 H 扩展定时器虚拟化的标准路径（含实测修正：每因使能位 + 重入应答 + VU 异常委派面，默认决策可推翻） |
| D31 | shared/ 公共契约（Task C 定义，owner=sos-kernel）：syscall ABI = VU ecall + a7 编号表（print/ipc_send/ipc_recv，编号固化后不可变）；错误语义 = 结构化枚举（Success/InvalidPid/QueueFull 等，禁空结果吞没）；IPC 消息 = 定长载荷 + sender/recver 标识；阻塞语义仅 recv（无消息→Blocked 不调度，消息投递唤醒），send 满队列返回 QueueFull（阻塞 send 属演进项）；测试进程为 PIC 汇编，按契约硬编码编号与布局（注释互指），Rust 用户进程未来直接依赖 shared/ | IPC 主线（POC 第 3 条验证线）的最小契约面；契约只含语义不变量，不含进程表/调度器内部实现（默认决策，可推翻） |
| D32 | 历史设计意图吸收：archive 原始笔记 12 项补充（§2.8 E1–E12）作为设计方向与任务输入并入权威文档；「no kernel / Linux 兼容进内核 / 每 CPU 一内核」三项已被 D7/D15 取代，不再作为目标 | 治理要求单一权威来源；吸收不推翻任何已决决策（默认决策，可推翻） |
| D33 | Task D 服务栈运行模型（E2/E5/E6 落地）：系统服务 = VU 进程（well-known pid：1=进程管理、2=Memory Manager、3=IPC 注册服务），Blocked-recv 空闲被调度器跳过（Xous 式「未工作进程休眠」）；**进程独立地址空间**（每进程独立 Sv39 根：内核区 U=0 共享、用户区 U=1 独立，全区统一链接 VA 0x40000000——E5 落地）；内核新增原语但不扩大特权组件：process_create/exit、map_block/unmap_block（2MiB 区块：页表操作在内核、分配策略在 MM 服务——D13 落地）；IPC 队列弹性扩容（初始 4、占满从内核池扩容、池耗尽按 E6 回收重试+归因初始调用者）；服务二进制由 QEMU loader 装配期装入（D29 同机制，Task F 包机制取代）；syscall 只追加编号 5+（D31 不可变不变量） | POC 第 3 条主线「微内核+服务栈」的最小服务模型；全部源自 §2.8 设计意图与 D13/D14（默认决策，可推翻） |
| D34 | Task D2 服务栈语义（E6 收口）：MM 服务（pid 2）持有 2MiB 区块表（固定 6 块池 @0x85600000..0x86200000，内核 guest 区域内），alloc/free 经真实 IPC → 调内核 map_block/unmap_block；IPC 管理服务（pid 3）持名字注册表（8 条 4 字节标签，register/lookup 经真实 IPC，未注册 → NotFound 结构化错误 = 最小可见性语义）；弹性池 = 满时扩容（D1 已有）+ **阈值预扩容**（入队后 count ≥ 容量一半且容量 ≥8 → 扩容，日志 "pre-expanded"；8 槽门槛保留 4→8 满时扩容证据，review 已裁决）；**E6**：池耗尽 → 发送方回收重试（yield 让接收方排空后重试 ≤N 次，逐次日志）+ 归因（内核按 Message.sender 统计池消耗，回收成功打印归因行） | POC 验证「弹性池预扩容触发」与 E6 语义的最小面（默认决策，可推翻） |
| D35 | lore 集成形态（E1/E2a 实测证据修正 D8 的 POC 路径）：**系统内（E2/F）= 自研 lore 语义子集**——blake3 内容寻址 + **自研 FastCDC 语义分块器**（gear 滚动哈希 + min/avg/max 切块，规格参照 FastCDC 论文；E2a 实测 fastcdc crates.io 全版本无 no_std，2.0.0 仅缺一行 `#![no_std]` 但 fork 违反不 vendor——故自研，约 150 行）+ 不可变修订链 + 轻量分支；依赖集 = **仅 blake3**（crates.io、no_std 已验证）；不 vendor、不提取 lore 代码；**lore 本体定位 host 侧，经 CLI/server 二进制使用**（POC 二阶段 D17 跨机同步路线不变）；「lore 作为库直接复用」放弃——两条硬事实：① Epic 私有 quinn-proto fork（0.11.13 版本号、`max_rtt`/`is_crypto` 无公开源）② MSRV ≥1.89；子集以 E1 四语义验证为规格，对象格式与 lore 的对齐性为演进项 | E1/E2a 实测证据（API diff、最小复现、全版本 grep、riscv 交叉构建）；自研分块器与 D4「自研核心」一致（默认决策，可推翻） |
| D36 | 包管理运行位置修订：装配图解析 / 版本策略 / reconciliation 为 SoS 层用户态编排服务（装配器，well-known pid 8，Task F1 起）；HiveBase-H 仅保留 workspace 生命周期与配额原语（B2 已有），映射经内核 map_block；§2.1 蓝图「包管理」自 HiveBase-H 移入 SoS 系统层 | D7 极简底座 + D11 检查在服务层；Cordis 实证：loader 全部为普通组件（group/include 无特权）；特权层承载纯装配逻辑无收益（用户确认 2026-08-14，可推翻） |
| D37 | 快照/回滚/热更新 = 干净重激活语义：workspace 快照 = （装配图 revision, 数据 revision）；恢复 = 检出 + 重激活，进程从干净状态重启；热更新 = 包级重装配（逆操作全恢复 + 新版本重激活）；进程内存状态迁移（DSU 式）为非目标 | 与 lore 修订链哲学一致、复杂度最低；Cordis §7.3 自认不迁移 in-memory state 并列为 future work（用户确认 2026-08-14，可推翻） |
| D38 | 版本键模型 = workspace 级 realm 起步：同一依赖键每 workspace 内单 provider（Cordis 单一来源纪律），workspace 间版本差异经 realm 实现；同 workspace 内多版本并存（per-package 子 realm / 命名空间键）为演进触发条件，键模型预留 realm 参数 | POC 验证目标「两个不同版本环境」= 两 workspace 各一版本，realm 已满足；多版本并存是次要矛盾（用户确认 2026-08-14，可推翻） |
| D39 | 依赖声明分工：装配图 = 实例化决策（装哪些包/版本/隔离域）；包格式带依赖声明（d = 运行时依赖键表、p = 提供键表，peer-dependency 语义——依赖由环境供给而非打包自带）；撤包提示/关联度判定（E12 后半）以运行时依赖边为准 | Cordis 组件 (d,p,e) 的 d/p 分工映射；只有装配图外置拿不到响应式 rewiring（用户确认 2026-08-14，可推翻） |
| D40 | Cordis 借鉴落地范围（全部为 Task F/G 设计输入，不回改已 review 的 Task D）：① 撤出顺序 + 存活绑定（注册表条目与提供者进程存活绑定，依赖者先撤、提供者后回收——provided-by 语义）；② L-Raise 失败语义（启动/运行失败 = 已装效应全恢复 + 记录在条目 + 不自动重试，重启为编排层决策）；③ interception 元数据承载 safe 授权与 CAP 时限（策略在 context、运行时可调，检查在 SoS 服务层——D11 不变）；**不引入**进程内 fiber 概念（进程 = 组件粒度） | 三者是 Cordis 借鉴中收益/成本比最高的；均无需新特权组件；论文核心机制（可逆效应/响应式 coeffect/收敛定理）以设计动机存于 docs/archive/cordis-分析笔记.md（用户确认 2026-08-14，可推翻） |
| D41 | 未决问题 6 收口：同一 workspace 属多个用户时权限不区分（维持 archive 暂定结论），自「未决问题」移入决策记录；与 workspace 级 realm 自洽（多用户共享同一 realm） | 研究项目最小面；per-user 细分授权粒度待真实需求出现再设计（用户确认 2026-08-14，可推翻） |
| D42 | 统一键空间：包依赖键 = IPC 服务名（一套解析、一套存活语义）；IPC 注册表增量扩展新条目类型（进程 provider / 装配器条目 provider，库绑定随装配图条目存活）；不推翻 D34 已 review 语义，sos-services 扩展列为 Task F1 授权面 | Cordis §6.2「服务 = 键背后的接口」；E2「RPC 封装为指令」方向的自然顺延（用户确认 2026-08-14，可推翻） |
| D43 | 进程死亡路径（修订 2026-08-14）：内核是权威死亡转换的拥有者——exit syscall 已有 Exited 转换（槽释放/根销毁/队列槽归还池）。**已实现（Task F1，55242fa）**：协议路径——pm exit_request 全服务迁移（注销 → 依赖者 withdraw+ack → MM 回收 → 批准 → 内核 exit 末步），teardown 期间依赖可读。**F1 后增量（Task F1b，已确认待立项）**：① VU 致命 fault（非法指令/用户态页错误/未知 syscall）从整机 halt 改为同一死亡转换 + 诊断行；② 新 syscall `watch`（编号 9，D33 追加路径，Task C 确认）注册 watcher（POC = pm），死亡转换时内核投递结构化死亡记录（死亡 pid + cause，复用 Message.sender 语义）——内核只报告自身对象事实（kernel reports），生命周期策略在 pm（userspace policy），不引入轮询。故障/绕协议路径依赖瞬间不可达，依赖者 teardown 必须容错。pm 自身死亡 = 系统退化，粗粒度兜底 = HiveBase guest restart（B2 已有），POC 不自动重启 | D40① 存活绑定的前置依赖：死亡事实已存在于内核权威状态转换中，缺口是观察通道而非检测协议——watch 报告通道补齐之（用户确认 2026-08-14，可推翻） |
| D44 | Task F 拆分与授权：F1 = 服务层包/装配机制（单 guest，先交付）；F2 = hivebase 双 guest 化 + 跨 guest 只读共享（独立立项、独立 review）——per-guest 定时器上下文（双 deadline、定向 VSTIP）、guest 轮转运行循环、第二 guest 区域（0x87000000..0x89000000）与配额、共享包 cache 区（0x89000000..0x8A000000 只读，两 guest G 阶段恒等映射、配额豁免，QEMU loader 装配期载入）；授权 sos-kernel 常量扩展：进程表 8→12（slot 0–7 身份不变）、MM 区块池 6→8、IPC 池 64→72（三者均已在 Task F1 落地）；watch syscall 编号 9 归 Task F1b | 双 guest 验证的是「workspace = VM 级」核心抽象的物理证据（跨 VM 只读共享 = 「base 系统 cache 零件」的物理形态）；hivebase 运行模型改造量 ≈ mini Task B3，必须独立 review（用户确认 2026-08-14，可推翻） |

| D45 | Task G Capability 最小落地（D10/D11/D40③）：CAP = (权限位集, UserID, 时限)；**CAP 能力并入 PM**（无新进程——A guest 16 个 2MiB 槽物理占满，独立权限服务无槽；且权限继承链本属进程创建语义，收口 archive「权限在内存管理还是进程管理」= 进程管理）；PM 新增 cap 命令组（query / grant-timeboxed / revoke）；**进程启动快照**：PM 创建进程时从当前用户 CAP 集取子集存入进程记录（检查在服务层，内核零改动）；**interception 检查（D40③）**：资源服务（store checkout 为验证面）在访问点向 PM query 请求者权限（策略在 context、访问时合并元数据）；**时限语义**：临时授权带 rdtime deadline（shared 追加 SYSCALL_TIME=10，内核一行转发），每次检查过期即拒（结构化错误）；**SYSTEM 边界**：运行期 SYSTEM 请求路径保持 B2 类型级不可构造 + 服务层拒绝诊断；用户 = 单用户标签（D41），CAP 集 boot 时静态定义 | POC 第 4 条主线的最小权限面；全部服务层语义，内核只加 time 一行（默认决策，可推翻） |

| D46 | Task I wasm 执行器形态（D19/E10/D35 落地）：**自研 wasm MVP 解释器子集**（用户态服务 service-exec，well-known pid 9）——wasmtime 为 std 重量级生态不可进系统（D35 同款原则，host 侧可用但 POC 不用）；支持子集 = 二进制模块解析 + i32/i64 算术/内存/控制流（block/loop/br/br_if）/call + **import 桥接 syscall**（libos 雏形）；**执行器映像装入包 cache 区**（0x89000000..0x8A000000，F2 共享只读区的首次真实使用 = 「运行期从存储装载程序」路径打通），内核 VS 页表加 cache 区只读映射（授权），assembler/PM 经 process_create 从 cache 区 HPA 创建执行器；验证 = wasm app 模块经执行器完成一次系统调用往返（print import → 真实 syscall）；E10 自研 IR 检查点模型仍为设计方向（本任务不实现） | POC 第 7 条双轨的 IR 载体验证最小面；解释器 ~数百行，与「自研核心」（D4）一致（默认决策，可推翻） |

| D47 | 控制台输入路径（Task J1）：UART → SBI legacy console_getchar → HS 转发 → 新 syscall getchar（**编号 11**，Task C 确认；10 已被 SYSCALL_TIME 占用，D45）；语义 = 非阻塞 + NoData 结构化错误（与 D31 一致，内核不缓存，输入缓冲在 shell 层）；HS 转发面 = hivebase ecall 转发表（F2 已合入，门禁解除）；固件支持待 W1 验证（rustsbi-qemu@b82151a console_getchar，缺失走 fw-patches 补丁 + sha256 重锁）；双 guest 共享 UART → 输入归属 guest A 独占（POC 默认） | 输入是交互闭环全链第一缺口；非阻塞语义避免内核等待队列新复杂度（用户确认 2026-08-14，可推翻） |
| D48 | APP 启动路径（Task J2）：装配器加 launch 命令——包内容 = 真实可执行平铺二进制（no_std、统一链接 VA 0x40000000，与 client-test 同构）；launch = store checkout 物化到空闲 MM 块 → process_create（复用 D46 已打通的「运行期从存储装载程序」路径）；app 退出走 pm 协议、崩溃由 F1b 死亡转换接管；pm 加 ps 命令（零内核改动，pm 已持有创建清单） | F1 只做绑定未做进程实例化；D46 已实证块/cache → process_create 可行（用户确认 2026-08-14，可推翻） |
| D49 | shell 形态（Task J3）：独立 shell 服务 **well-known pid 10**（slot 9 已被 service-exec 占用，D46）；读行循环（getchar 轮询 + yield、echo、backspace 0x7f/0x08）；命令表 help/echo/run/ps/cat/exit；前台独占控制台纪律（等 app 退出再读输入）；cat 走 store checkout（无 FS，须处理 G 的 CapDenied 结构化错误）；exit 走 pm 退出协议。非目标：FS、argv/env、job control、sleep syscall、输入重定向、双 guest 输入复用 | 「基本 APP + shell」的最小交互闭环（用户确认 2026-08-14，可推翻） |

| D50 | 存储演进第一步（FS 待用户详细设计）：**RAM disk 块设备层**（FS 无关地基）——专用区域 0x8A000000..0x8C000000（32MiB，hivebase 分配器预留 + A guest G 阶段恒等 RW 映射 + 内核 VS 根 U=1 映射），用户态块设备服务（well-known pid 11，块号寻址 512B 块，read/write/size 协议）；**shell 能力操作**（J4b）：`snapshot <name>`（store 分支创建）、`rollback <rev>`（store 检出切换）、`caps [pid]`（pm 权限快照查询）——ScriptOS 招牌能力暴露给人工操作；lore-store FsBackend 与 shell ls/cd 真实路径待用户 FS 设计后实施 | RAM disk 先行使 FS 语义地基就绪且不预设 FS 格式；块设备服务 = D26 驱动分层的第一个真实设备形态（用户确认 2026-08-15，可推翻） |

> D20–D46 为架构师默认决策，用户可随时推翻；推翻时更新本表并调整对应任务。
> D47–D49 为 2026-08-14 交互闭环（Task J）用户确认决策，同样可推翻。
> D36–D44 为 2026-08-14 clarify 会话用户确认决策（Cordis 借鉴落地与 Task F 拆分），同样可推翻。
> D50 为 2026-08-15 用户确认决策（RAM disk 先行；FS 详细设计待用户）。
> D51–D55 定义于 PLAN.md（FS-1、Task M 系列、Shell-app），本表自 D56 续。
> D51 方案 C 的实现拆解（2026-08-19 用户协同）= PLAN `FS-ARCH-0` + `docs/FS-ARCH.md`。正式 D 号未分配（不抢 D66）。

### 多 hart 调度演进决策（2026-08-17，用户逐项确认）

| # | 决策 | 理由 |
|---|---|---|
| D56 | 目标 hart 数 = **2 验证 / 4 验收**；路线 **S0→S1→S2→S4**（S0 规则与登记 → S1 机制面抽象 → S2 多 hart central → S4 前台优先策略）；S3 分层 DSQ 与 N5 等为 Deferred | -smp 2 覆盖「决策 hart + 执行 hart」关键场景，-smp 4 为验收目标；机制面先行保证 S2 时策略面与状态机已就位（用户确认 2026-08-17，可推翻） |
| D57 | **固件升级 rustsbi 0.4.1**（用户建议：已更新到 0.4.1）——S2 preflight 首项；升级后重验 B1/C1/D1 平台事实（SRST panic、getchar 非阻塞、aclint/nakedasm 补丁对应面、sha256 重锁）；若出现阻塞问题**回报用户再决策**，不自行回退补丁链或换版本 | 0.2.0-alpha.3 为历史锁定版本，0.4.1 具备更完整的 HSM/IPI/PLIC 能力面；历史 SRST panic 教训要求升级走 preflight 验证而非随 S2 混改（用户确认 2026-08-17，可推翻） |
| D58 | 多 hart 形态：**S2 = central scheduling**（hart 0 独占决策/共享状态/诊断行，执行 hart 经请求槽 + IPI RPC）+ **guest:hart 1:1 分区 + guest 单 vCPU**（内核/服务栈零改动）；S3 = per-hart 本地队列 + 全局队列 + 工作窃取（scx DSQ 模型） | central 形态让现有不变量（trap 边界轮转、诊断行原子、分配器无锁）最大程度存活；1:1 分区亲和无迁移（K210 实证）；scx_central→DSQ 演进历史压缩为我们的路线（用户确认 2026-08-17，可推翻） |
| D59 | 控制台输出模型 = **record 级 AMO 锁**（用户方案）：per-hart 格式化 → `spin_lock_irqsave`（AMO `.aq/.rl`、锁前关本 hart 中断）→ 整条 record 持锁输出；panic = owner hart 选举 + emergency 无锁 raw UART；guest 侧字符粒度输出由归一化锚点（W2_FLAT 先例）容忍；Phase 2/3（先格式化后持锁 / record ring buffer）Deferred | 「锁一条 record 而非一个字符」是用户给出的并发序列化原则；irq-save 防持锁自死锁；panic liveness 优先于排版（用户确认 2026-08-17，可推翻） |
| D60 | 空闲模型 = **建 UART RX 中断路由**（M 态固件 → HS → 唤醒前台宿主 hart + input-pending 标志）作为 WFI 前提；guest getchar API 语义不变（轮询兼容）；依赖 D57 固件升级 | 解决「WFI 空闲 vs 轮询控制台」冲突的正解；guest 面零改动使范围最小；路由细节（阻塞式 vs 轮询兼容）留 S2 设计（用户确认 2026-08-17，可推翻） |
| D61 | **guest 状态机四分（Ready/Running(hart)/Dead/Done）进 S1**，含单所有权不变量 | K210 报告记载「正在执行 + 仍在就绪队列 → 双跑」真实 bug 类的前瞻预防；单 hart 下零行为变化，S2 从重构变启用（用户确认 2026-08-17，可推翻） |
| D62 | S4 优先级策略语义 = **前台优先**（前台 guest 优先获得时间片、后台让路） | scx_rustland「交互优先」思路对应现有交互诉求；EDF 相对截止期为后续设计方向（用户确认 2026-08-17，可推翻） |
| D63 | 验证载体：**VERIFY 保持 -smp 1 逐字零回归 + 新增 verify-mp.sh** 承载多 hart 锚点 | 现有判定集是全部历史证据的回归基线，多 hart 化一次性迁移风险不可控；独立入口可证伪地验证新形态（用户确认 2026-08-17，可推翻） |
| D64 | per-hart 时间统计（N5，K210 ThreadTrace 思路）= **Deferred** | 不阻塞 S2；trigger = 需要测量 guest 亲和性/决策开销时立任务（用户确认 2026-08-17，可推翻） |
| D65 | **页表与物理内存所有权（ScriptOS 独有，非 Linux 移植）**：① QEMU 只声明硬件 RAM（`-m` + DTB `/memory`）；系统发现后自管。② 两级硬件翻译，**禁止影子页表**——VS satp = GVA→GPA，HS hgatp = GPA→HPA（RISC-V H-ext ≈ EPT/NPT，Tolaria《内存虚拟化》）。③ 三层职责不变（D13）：HiveBase 拥有 HPA 帧 + G 阶段；内核拥有 satp 操作；MM 拥有策略。④ 默认粒度为 **2MiB 大页**（与现 G 阶段叶、MM 区块、ws grow 同构）；4KiB 为 upgrade。⑤ workspace 身份 = **连续 GPA 窗口**；HPA 帧可散布（非相邻 grow 的正解，禁止搬 guest）。⑥ 无 Linux VMA/buddy/五层折叠；「vma」= workspace 区 + 进程区块表（E5）。⑦ 改页表后必须显式 `hfence.gvma` / `sfence.vma`（Tolaria：TLB 软件失效）。⑧ G 阶段叶 U=1（QEMU 11 平台事实）。⑨ 页表页本身从帧池分配（取代写死 8 组 PT 池）。⑩ loader 装入的镜像 HPA 在 PT-2 起记为保留帧，不在 PT-1 改映射。D28 恒等映射是验证用起步配置，被本决策在 PT-3 起局部取代（装配镜像区仍可恒等） | 用户 2026-08-18：摆脱写死 HPA、由系统自管虚实转换。素材 = Tolaria 页表/缺页/TLB/EPT + 既有 D13/D28/D29。默认决策，可推翻 |

## 5. 未决问题

1. **轻量沙盒级 workspace 的安全下限细节**：与虚拟机级共享接口语义已定（D23），具体隔离机制实现细节待任务中确认。
2. **驱动接口/实现分层的治理机制细节**：规范归属已定（D26），治理流程（注册/进主线标准）待驱动任务细化。
3. ~~lore 引擎集成的裁剪范围~~ → **已收口（2026-08-14，D35 + E1 评估）**：整 crate no_std 化不可行；系统内自研语义子集（blake3+fastcdc）、lore 本体 host 侧经 CLI/server。
4. **wasm 执行器的深度**：D19 定双轨，但 wasm 侧做到"能跑 hello world"还是"完整包语义"待执行器任务确认。
5. **同步文件标记 API 语义**：D25 定为设计方向，具体 API 形态待 lore 集成阶段产出。
6. **SYSTEM 的调度特权**：内核调度是否给予 SYSTEM 自由执行一定调度的能力（archive 遗留问题）；默认方向 = 否（D12 SYSTEM 仅开机入口的推论），待 Task D/C 演进时确认。
7. **UART RX 中断路由的 guest 面语义**（D60）：保持轮询兼容（中断只唤醒空闲 hart、getchar 语义不变）还是演进为阻塞式 getchar——待 S2 设计细化时定；POC 默认前者。

> 已通过默认决策收口的原问题（GUI 归属 D20、补充模型时机 D21、进程包装范围 D22、隔离语义 D23、server 拓扑 D24、标记 API D25、驱动分层 D26）不再列为未决。
> 多用户共享 workspace 权限（原未决 6）经 D41 收口，不再列为未决。

## 6. 演进触发条件

- lore centralized → 去中心化：当"无服务器组网"成为硬需求时重估（D8/D17）。
- 异构队列调度升级：当多核/异构设备成为主要矛盾时（D15）；多 hart **机制**演进已立项（D56–D64，§2.9），异构算子队列仍后置。
- central → 分层 DSQ（S3）：当 hart 数超过 4 或需要 hart 亲和/负载均衡时（D58）；届时分配器/全局队列引入锁与原子。
- 分配器/共享状态上锁：当所有权需要离开决策 hart 时（R9 维持期间无需）。
- 控制台 Phase 2/3（先格式化后持锁 → record ring buffer + console owner）：当真实硬件波特率下持锁输出成为可观测瓶颈时（D59；QEMU 模拟串口下 Phase 1 足够）。
- 运行时策略热切换：当 NORMAL 用户想现场对比调度策略时（boot 时选择 + 重启生效先行）。
- 用户态调度策略服务（scx_rustland 思路）：当策略需要动态状态或频繁实验时；upgrade = syscall 12 追加 op（沿既有转发链）。
- 进程级调度策略（优先级/截止期）：当 guest 内服务延迟/吞吐竞争成为主要矛盾时（S4 之后；内核 next_running 契约点已预留）。
- 单 guest 多 vCPU：当 guest 内并行成为硬需求时（届时 GuestContext 派生多 vCPU 上下文 + guest 内 IPI）。
- per-hart 时间统计（N5）：当需要测量 guest 亲和性/决策开销时（D64）。
- 恒等 GPA=HPA → 帧池 + 非恒等 G 阶段（D65）：当 QEMU `-m` 成为唯一硬件内存输入、写死 HPA 表成为主要矛盾时（Task PT 系列；本条件已触发，2026-08-18）。
- 统一虚拟内存升级：当真实异构内存（GPU/DPU）进入验证范围时（内存三层之上的第四层扩展）。
- 自研组网并入：当分布式组网实验线（Aware/PBFT，全 Rust）验证成熟时（D17）。
- 系统内存储子集 ↔ lore 对象格式桥接：当 POC 二阶段 lore server 跨机同步接入时评估（D35）。
- 动态资源申请/冻结（E1）：MEM-1/5/6 已落地相邻 grow/shrink + quota 查询（动态 guest、无鉴权）。完整 sudo 式升级 / 冻结 / 非相邻 / 远程算力调度仍后置。
- 进程独立地址空间（E5）：Task D 实现进程管理服务时（Task C 的共享页表简化随之替换）。
- 栈表统一管理（E9）：当轻量沙盒级 workspace 或高进程数场景出现栈资源冲突时。
- 同 workspace 内多版本并存（D38）：当单个 workspace 需同时装载同一依赖的不同版本时（届时键模型升级为 per-package 子 realm 或命名空间键 K×P）。
- 进程内细粒度组件 / fiber（D40 推论）：当出现进程内插件式组合需求（服务内多组件动态装卸）时（届时在服务进程内引入 fiber 层）。
- 进程状态迁移（DSU 式）：当「干净重激活」语义下的保活迁移成为硬需求时（D37）。
- 反应式语义全面推广：Task F1 落地撤出顺序 + 存活绑定后，若需推广到全部服务调用时（D40①）。
- 双 guest 输入复用：当多 guest 交互（guest B 输入 / 控制台切换）成为硬需求时（D47 当前 guest A 独占）。

## 7. 文档维护规则

- 本文档是目标架构的**单一权威来源**；新架构决策必须先更新本文档（含 ADR 表），再动实现。
- 旧文档仅作为历史素材与设计动机参考，不修改其内容（除非后续明确立项重写）。
- 涉及实现后，实现与本文档冲突时：实现正确则同步修正本文档，实现破坏约束则生成修正任务。
- 归档规则（2026-08-13 起）：除 README 外，架构、计划、契约、测试规范、性能基线等文档一律置于 `docs/`；根目录 `README.md` 仅保留项目简介与文档导航。
