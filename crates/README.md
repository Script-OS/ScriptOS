# crates/ — Cargo workspace 代码目录

Cargo workspace 已初始化（Task A，2026-08-13）：共 10 个成员 crate（`boot` + `hivebase` + `sos-kernel` + `sos-services` + `lore-store` + `net` 已实现 + `shared` 已定义 + 3 个占位），
成员列表见根 `Cargo.toml`，目录与任务映射见 `../docs/PLAN.md` §1。

## 各 crate 状态

| crate | 状态 | 说明 |
|---|---|---|
| `boot` | 已实现（Task A；**K 扩展 2026-08-15：run.sh 启动模式字节 + interactive NORMAL 判定**） | HiveBase-H 进入点：rustsbi-qemu（M）→ boot（HS，链接 0x80200000）；hgatp CSR 实测验证 HS + 交接 hivebase；经真实 QEMU 启动链验证。**K 扩展**：run.sh 生成 shared-cache.bin 时写入模式字节（offset 0x20：'V' = VERIFY 默认 / interactive = 'N' NORMAL；F2 校验 word0/word1 不受影响）+ interactive 判定三条（提示符出现 + 零洪水行 grep -c = 0 + shell exit 级联 + 退出码 0）；管道验证（宿主 sleep 节奏注入命令序列） |
| `hivebase` | 已实现（Task B1/B2 review 通过，M1 达成；F2 双 guest 化 review 通过 2026-08-14） | H 扩展 hypervisor 基础（D28）：HS trap 入口/出口（stvec/hedeleg 为 HS 配置面；medeleg 为 M 级 CSR 归 rustsbi 配置，见 PLAN.md「B1 平台事实」）、guest 上下文、hgatp Sv39x4 恒等映射（GPA=HPA，叶 PTE 含 U 位）、顺序运行循环、SBI console 虚拟化（VS ecall → HS → M 转发）、崩溃隔离（A 非法指令仅 A 终止、B 继续）。B2：HPA 区域分配器（2MiB first-fit + 配额拒绝，0x84000000..0x8fe00000）、页表池分配器（8 组）、workspace 生命周期（create/destroy/restart，真实回收与重建）、G 阶段 fault 越界遏制（scause 20/21/23 显式分类）、SYSTEM 边界占位（类型级不可构造）。C1 扩展（D30）：TIME set_timer 与 SRST 转发、S-timer→ack→hvip.VSTIP→hideleg 注入、sie.STIE 每因使能位。全部经真实 QEMU 验证（A Dead/B Done/C 越界遏制/地址复用/重启/配额拒绝/SYSTEM 拒绝，退出码 0）。**F1b 扩展（架构师裁决 2026-08-14）**：hedeleg 加 bit2（VU illegal-instruction 委派 VS——F1b 死亡转换前提，实测无 bit2 则 VU 非法指令直达 HS 杀死整个 kernel guest）；B1 判定不回归（guest A 死亡机制改经 scause=2→VS→stvec=0→G 阶段 fault 遏制，「guest A = Dead」不变）。**F2 扩展（D44，review 通过 2026-08-14）**：双 guest 化——per-guest 定时器上下文（GuestContext 增 timer_deadline/saved_hvip；STIP 比较 mtime 与两个 deadline、向到期 guest 定向注入 VSTIP，saved_hvip 只存 bit6 + 读-改-写——QEMU 11 hvip 与 mip 共享存储实测）；guest 轮转运行循环（run_rotation：set_timer/STIP/终止/SRST 四类轮转点，固定次序 A↔B2，每轮恢复 hgatp/hvip/vstvec/vsie/vsscratch/上下文；console trap 恢复同一 guest 保证证据行连续）；第二 guest B2（区域 0x87000000..0x89000000 分配器预留 in-use；hgatp 把 GPA 0x85000000..0x87000000 偏移映射到 B 区——复用同一套 sos-kernel/服务二进制、内核代码零改动；轻量探针 guest_f2b.S 以 GPA 0x85E00000 真实 VS 运行 + 自带 VSTI handler）；共享包 cache 区（0x89000000..0x8A000000，两 guest G 阶段恒等 R|X 只读映射、配额豁免，公共内容 QEMU loader 装配期载入，A 侧校验经 HLV 读）；SRST 延迟到两 guest 证据收口。真实 QEMU 验证：B1–F1b 全链 48 判定回归 + F2 七判定（B2 启动/共享区双校验/轮转/per-guest 定向注入/B2 越界仅 B2 死/F2 OK），12/12 压力全过、退出码 0 零 panic。**J4 扩展（D50，2026-08-15）**：RAM disk 块设备区预留——分配器记录数组记录 4 改 0x8A000000..0x8C000000（32MiB，in-use 正常配额记账，任何 create 不可占用）+ A guest G 阶段本区恒等 RW leaf（V|R|W|U|A|D，无 X——块设备数据面）；RAMDISK_START/SIZE 常量与内核 mmu.rs 互指 + 静态断言。**H 扩展（D16/R7，2026-08-15）**：virtio MMIO 设备区 G 阶段映射——MMIO_START/SIZE（0x10000000..0x10200000，2MiB，恒等 RW，root 索引 0）+ build_mmio_map（追加同款、不零化表）；仅 A guest（kernel guest）hgatp 映射（设备归 guest A 的网络渠道服务；B2 无本区映射）；create_kernel_fixture 追加调用 + 静态断言（覆盖 QEMU virtio-mmio 槽区） |
| `sos-kernel` | 已实现（Task C1+C2 review 通过；D1/D2/F1 扩展已实现，review 通过） | 极简微内核（D29/D30，VS 级 guest，链接 0x85000000、QEMU loader 装入）：VS 级 Sv39 页表（内核 U=0/用户 U=1）、VU 进程（PIC 映像）、trap 入口（sepc 区间区分来源）与 syscall 分发、真实 VS 定时器时间片轮转（SBI set_timer → HS 注入 VSTI → 内核调度）、IPC（D31：send/recv + 阻塞唤醒 + 结构化错误）。经真实 QEMU 验证：C1 六时间片交替输出、C2 IPC 往返/QueueFull/InvalidPid、SRST shutdown 退出码 0。C2 时序缺陷根因闭环（HS resume 尾部 SIE=1 中断窗口，详见 PLAN.md Task C C2 行 + hivebase hs_entry.S 注释）；压力验证：修复后连续 49 次 + 3×`yes` 扰动负载 5 次全部退出码 0 且 C2 OK（修复前 ~1/8 失败）。**D1 扩展（D33/E5/E6）**：8 槽动态进程表、每进程独立 Sv39 根（satp 互异、内核区共享，E5 落地）、syscall 5-8（process_create/map_block/unmap_block/process_exit，2MiB 区块原语；分配策略在 MM 服务 D2）、IPC 队列弹性扩容（初始 4 起翻倍、内核池、池耗尽 QueueFull）、跨进程 uaccess 经目标进程根翻译（E5 独立地址空间的真实边界）。**D2 扩展（D34/E6）**：well-known pid 2=MM、3=IPC-REG（P2/P3 迁 slot 4/5）、IPC 阈值预扩容（count ≥ cap/2 且 cap ≥ 8 → "pre-expanded" 日志，与满时 "grew" 区分；4 槽队列保留满时扩容链使 D1 证据不回归）、E6 归因统计（每进程按 sender 计数池消耗，排空打印 "IPC pool reclaimed" 归因行）。**E2b 扩展（D36 裁决）**：IPC 池 44 → 64（核算见 proc.rs 常量注释：E6 洪水 MM 扩容 12 槽后真实耗尽 + 8 槽留 service-store/client-store；p1.S E6 填充 5→17，第 18 条 QueueFull）；槽 6/7 命名 P6/P7 供 E2b 两进程。**F1 扩展（D44 + 架构师裁决 2026-08-14）**：IPC 池 64 → 72（pm 常驻 +4、装配器预创建 slot 8 +4 后洪水起点空闲 12 与 64 池世界逐槽一致，D2 证据动力学不回归；核算注释在 proc.rs IPC_POOL_TOTAL）、进程表 8 → 12（slot 0–7 身份不变、slot 8 = service-assembler，D36 well-known pid 8）、MM 区块池 6 → 8（「死亡镜像复用」：CS 镜像 0x86400000 与 P3 镜像 0x86E00000；分配顺序纪律与静态断言见 mmu.rs）。**F1b 扩展（D43 + 用户裁决 2026-08-14「批准时撤销 watch」）**：VU 致命 fault 死亡转换（非法指令 scause=2/用户态 page fault 13/15/未知 syscall → 复用 exit_process + 结构化诊断行，其余进程继续）+ syscall 9 watch（a1=op：0 注册 watcher=调用者 / 1 清除仅 watcher==调用者生效，第三方 → InvalidArg、无 watcher → 幂等 Success；watcher 槽随进程槽复位 = exactly-once 基座）+ 死亡记录投递（MAGIC_DEATH + DeathCause，复用 ipc_send 同款入队/唤醒机制，池耗尽停机可见）。**G 扩展（D45）**：syscall 10 time 一行分发（`csr::rdtime()` → a0=低 32 位/a1=高 32 位；内核不承载权限语义——检查全部在服务层）。**I 扩展（D46，架构师裁决 2026-08-14）**：共享包 cache 区 VS 级只读映射（mmu.rs 内核中间表加 0x89000000..0x8A000000 U=1 R 八叶——执行器 VU 直读 cache VA 装载 wasm 模块的运行期数据路径）+ process_create 放行 cache 区 HPA 作镜像源（「运行期从存储装载程序」首次打通）+ cache 区来源映像以 **R|X** 映射（G 阶段对 cache 区无 W——R|X 使误写转 VU store fault → F1b 单进程死亡，而非 G 阶段 fault 杀死整个内核 guest）+ `PROC_NAMES[9]="EXEC"` + cache 区来源证据日志行。**J 扩展（D47/D49）**：syscall 11 getchar（非阻塞控制台输入——VS ecall a7=2 转发 HS→M rustsbi（固件补丁非阻塞：字符 0..=255 / -1 无数据）；-1 映射 Error::NoData=8、字符映射 Success+a1；内核不缓存，输入缓冲在 shell 层）+ IPC 池 72 → 84（J 场景 shell 落 slot 10 的池槽核算，D2 E6 洪水动力学不回归——核算与复核见 proc.rs IPC_POOL_TOTAL 注释）+ `PROC_NAMES[10]="SH"`（well-known pid 10 = service-shell，D49）。**J4 扩展（D50，2026-08-15）**：VS 根共享中间表加 RAM disk 区 U=1 RW 映射（0x8A000000..0x8C000000，16 叶——service-blk VU 直读直写的块设备数据面，RAMDISK_VBASE/VSIZE 常量与 hivebase RAMDISK_START/SIZE 互指 + 静态断言）+ IPC 池 84→88（blk +4 槽，E6 洪水动力学不回归——核算见 proc.rs IPC_POOL_TOTAL 注释）+ `PROC_NAMES[11]="BLK"`（well-known pid 11 = service-blk，D50）。**H 扩展（D16/R7，2026-08-15）**：virtio MMIO 设备区两级映射——共享中间表 KERNEL_MID_MMIO（root[0] → 本表，0x10000000..0x10200000 U=1 RW 单叶；init/init_proc_root 均挂 root[0]，全部 VU 进程可直访设备寄存器面——per-process 设备映射为 Deferred）+ MAX_PROCS 12 → 13 + `PROC_NAMES[12]="NET"`（well-known pid 12 = service-net；IPC 池保持 88——R7 打回裁决：net@slot12 的 BLK 插入点方案需 92 > 88 且 E6 封顶 ≤91 无解，改 MM 退出协议后插入点峰值 80 ≤ 88）。**K 扩展（Task K，2026-08-15）**：启动模式字节（shared-cache.bin offset 0x20，boot 时 Bare 直读 HPA 0x89000020 一次存静态；值非 'N' 一律 VERIFY 防御性默认）+ NORMAL 噪音日志 gate（timer tick/switch、IPC send/recv/queued/woken/Blocked/pool reclaimed、grew/pre-expanded、map/unmap_block、process_create 成功行、watch 常规行、C1/C2/D1/D2 场景行源头抑制——PANIC/fatal/死亡记录/boot 行/SRST 行与全部错误路径保持可见）+ p1.S/p2.S 读模式字节 NORMAL 下静默 yield（跳过 C2 前导与 1111/2222） |
| `shared` | 已定义（Task C2 契约 owner=sos-kernel；D1 追加 5-8；D2 追加 NotFound；F1b 追加 9；G 追加 10；J 追加 11 + NoData） | 公共契约（D31）：syscall 编号表（print/yield/ipc_send/ipc_recv 固化只可追加）、Error 枚举（Success/InvalidPid/QueueFull）、Message 结构（40 字节定长，sender@0/recver@4/payload@8）；只含契约不含实现；汇编测试进程按布局硬编码互指。D1 追加（不改 1-4 与既有取值/布局）：SYSCALL 5=process_create、6=map_block、7=unmap_block、8=process_exit + Error::NoFreeSlot/InvalidArg。D2 追加：Error::NotFound=5（IPC 注册服务 lookup 的可见性语义）。F1b 追加（编号 9，D33 追加路径；0–8 不动）：SYSCALL 9=watch（a1=op 注册/清除）+ MAGIC_DEATH/DeathCause/WATCH_OP_REGISTER/WATCH_OP_CLEAR（死亡记录载荷与 op 常量）。**G 追加（D45，0–9 不动）**：SYSCALL_TIME=10（rdtime 转发：a0=低 32 位、a1=高 32 位——VU 不可直接 rdtime，scounteren.TM 未使能；cap 时限语义的时钟源）+ Error::CapDenied=6/CapExpired=7（服务层 cap_query 结构化判定；0–5 语义不变） |
| `net` | 已实现（Task H，D16/D26，2026-08-15） | 网络渠道抽象 crate（no_std、零依赖；接口层规范 D26——后续变更需架构师确认）：`channel`（Channel trait：send/recv/poll/metrics + ChannelMetrics（tx/rx frames+bytes、elapsed、throughput_bps、avg_latency）+ 结构化错误 NotReady/BufferTooSmall/DeviceError——禁止空结果吞没；时间源 = 注入 clock fn 指针）、`virtio`（virtio-mmio legacy 驱动——QEMU 11 实测：槽扫描自定位、GuestPageSize+QueueAlign+QueuePFN 队列面、TX/RX 描述符/avail/used 环（legacy 连续排布 + 4KiB 对齐基址）、10B virtio_net_hdr 帧头（TX 预置/RX 剥除）、RX 预填 128 + used ring 无中断有界轮询、fence 内存序）、`simulated`（固定容量待发队列 + rdtime 截止 + token bucket 限速——真实延迟/限速/指标，禁止「返回成功」）。host `cargo test -p net` 17/17 绿（渠道语义/延迟/限速/指标单调/描述符环布局 + BufferTooSmall 不消费语义）；riscv64gc-unknown-none-elf 交叉 check 绿；真实设备往返经 service-net 在 QEMU 全链验证（virtio 轮 byte-exact + simulated 轮 byte-exact + 指标差异断言） |
| `sos-services` | 已实现（Task D1+D2+E2b+F1+F1b+G+I+J+J4+H，review 通过/待 H review） | 系统服务栈（D33/D34/D36/D42/D43/D45/D46/D47/D48/D49/D50/D16/R7）：service-pm（进程管理，well-known pid 1；D1 done 时预创建 store/client/assembler 占 slot 6/7/8；**F1 起常驻为唯一退出服务**——`exit_request` 协议：注销注册表条目 → 依赖者 withdraw+ack → MM 回收区块 → 批准 → 请求方内核 exit 为末步，D43）+ service-mm（Memory Manager，pid 2：8 块 × 2MiB 区块表（D44 死亡镜像复用）alloc/free/map 经真实 IPC → 内核 map_block/unmap_block；**F1 追加 owner/VA 追踪 + reclaim(pid) 退出回收**）+ service-ipc-reg（IPC 管理，pid 3：16 条名字注册表（D42 条目类型：进程 provider / 装配器条目 provider，库绑定随装配图条目存活）+ register/lookup/register-asm/dereg-asm/dereg-proc/bind-dep + NotFound 可见性；E2b/F1 编排门闩）+ client-test（P3，F1 起走 pm 退出协议）+ **service-store（pid 6：3 块 RAM 后端 `StoreBackend`，commit/checkout/branch/history 共享映射数据面；F1 起注册自身进程 provider「stor」= E12 系统级命中目标，done 后保留后端服务装配器；**G 追加：checkout 的 D40③ interception 检查点（访问点向 PM cap_query 请求者 CAP_STORE_READ——策略在 PM、store 只 query；无权限 CapDenied/授权过期 CapExpired 结构化拒绝）+ 批准等待期间继续服务 checkout/commit（D43 teardown 依赖可读 + G 场景）**）** + **client-store（pid 7：256KiB xorshift 内容 v1/v2/v3、去重证据、checkout R1 逐字节校验、分支独立校验；F1 起走 pm 退出协议）** + **service-assembler（F1 新 bin，well-known pid 8，D36：装配图解析/统一键空间绑定/增量 reconciliation/L-Raise/E12 系统级优先/收敛检查，自驱 F1 场景 G1-G5 + 退出级联）** + **service-exec（I 新 bin，well-known pid 9，D46：wasm MVP 解释器执行器——映像经 QEMU loader 装入共享 cache 区 0x89200000，pm 在 I 场景经 process_create(源=cache 区 HPA，R|X) 运行期创建；自研解释器子集（模块解析 + i32/i64 栈机 + 内存 + block/loop/br/br_if/call + import 桥接真实 print syscall = libos 雏形），可写状态（栈/值栈/线性内存）在独立 MM 区块（VA 0x40400000）；wasm 测试模块（131B 手写字节）经共享 U=1 R 映射从 cache VA 0x89400000 直读装载；输出 "WASM42" + 74 指令精确断言；经 pm 退出协议收尾）** + **service-net（H 新 bin，well-known pid 12，D16/R7：网络渠道服务——映像 cache 0x89C00000 R|X，可写块（栈/消息缓冲/驱动状态区）+ DMA 块（virtio 环/缓冲）+ 客户端块预映射（NET_SCRATCH_VA=0x40C00000，R7 帧数据面不经过 MM）三块 pm 映射；渠道协议 CMD_SEND/RECV/METRICS/SWITCH/SHUTDOWN（IPC payload 只带元数据；帧字节经预映射 VA 搬运）；GO 按渠道初始化驱动 + 证据行（virtio mmio/version/legacy flow/MAC）；CMD_SWITCH 热切换（app 零修改，D26）；boot 注册 IPC-REG「net 」；退出走 pm 协议）** + **net-test（H 新 bin：同一二进制两渠道各跑一轮——构造 8×1024B 帧（14B 以太头 + EtherType 0x88B5 + 确定性 pattern）→ 逐帧 CMD_SEND → NotReady 重试 CMD_RECV → byte-exact 校验 → CMD_METRICS → RESULT → pm 退出协议；GO 语义两轮相同）**。全部 VU 用户态、独立 Sv39 根、统一链接 VA 0x40000000，平铺二进制经 QEMU loader 装入固定 HPA。真实 IPC 调用链：P1 → PM 创建 P3 → P1 → MM alloc/free/复用 → P1 → IPC-REG 注册/查找/NotFound → 预扩容 → E6 池耗尽回收重试 → E2b store/client 共享映射提交/检出/分支 → F1 装配图 G1-G5 + 统一键空间 + 增量 reconciliation + 撤包顺序 + L-Raise + E12 + 收敛 + pm 退出协议全序列。经真实 QEMU 验证，D1 11 次 + D2 16 次 + E2b 10 次 + F1 12 次连续全过，退出码 0、零 panic（F1 验证含 B1–E2b 16 判定回归 + F1 12 判定）。**F1b 扩展（D43 + 用户裁决 2026-08-14）**：pm 对全部自建进程 watch 注册（P3/store/client/assembler + F1b 场景 rogue）；**批准 exit_request 前 watch 清除**（P3 特殊路径 exit_request→批准→bye→同片 exit 同覆盖；MM/IP 无 watcher → 内核幂等 no-op）→ 协议退出零死亡记录；死亡记录（绕协议 exit + VU 致命 fault 两类）→ 与协议退出同一失效流程（dereg-proc → 依赖者 withdraw+ack → MM reclaim）；F1b 场景自驱（5 分支 PIC 故障 blob rogue + 负向），13 次连续全过（12 压力 + 1 终稿复验）、SRST 退出码 0、零 panic。**G 扩展（D45，2026-08-14）**：CAP 能力并入 PM——cap 表（用户 CAP 集 boot 静态定义 + 进程快照表（handle_create/precreate 拷贝，D10 拷贝语义）+ 临时授权表 (目标, cap, rdtime deadline)）+ cap 命令组 4-7（cap_query / cap_grant_timeboxed / cap_revoke（pid 或 CAP_TARGET_USER 用户级）/ system_request 恒拒）+ G 场景自驱（接 F1b 后：两 checkout bot PIC blob 串行（bot X 快照实证后 DIE 退出释放池槽——池 72 已满；bot Y 复用 slot 5），覆盖未授权 CapDenied → 授权成功 → 真实过期 CapExpired → revoke CapDenied → SYSTEM 拒绝 → G OK），B1–F2 55 判定回归 + G 12 判定全命中、SRST 退出码 0 零 panic（压力 10/10）。**J 扩展（D47/D48/D49，2026-08-15）**：**service-shell（新 bin，well-known pid 10，D49）**——映像经 QEMU loader 装入共享 cache 区 0x89600000（pm 经 process_create 源=cache 区 HPA 运行期创建，R|X；shell_entry.S：sp=0x40404000 可写状态块（pm 经 map_block 映射：栈+读行缓冲 0x40404000..0x40404100+消息缓冲），首片 yield 竞态防护与 exec_entry.S 同款）；读行循环 = getchar syscall 11 非阻塞轮询 + yield + echo + backspace；命令表 help/echo/run/ps/cat/exit；**前台独占控制台**（run 后 ipc_send 存活探针等 app 死亡）；cat 走 store checkout → G 的 D40③ interception CapDenied 结构化错误（shell 快照经 G 用户级 revoke 无 STORE_READ）；exit 走 pm 退出协议。**service-hello（新 bin，D48）**：no_std 平铺二进制（entry.S + 统一链接 VA 0x40000000），打印 boot + "HELLO from package launch (D48)" 后走 pm 退出协议；内容由 assembler 在 J prep 阶段经内核共享 U=1 R 映射从 cache VA 0x89800000 直读提交到 service-store（hello 32KiB + crash 64 零字节全 unimp），`run hello` 时 assembler launch = store checkout 物化到空闲 MM 区块 → process_create(VA 0x40000000)（D46 运行期装载路径的包启动实例）；`run crash` → 非法指令 → F1b 死亡转换 → pm 失效流程 + 区块释放。**pm J 场景（j_scenario，store 的 exit_request 时自驱）**：归还 G 的 bot Y + data 两区块 → 3 填充进程占 slot 5/7/9 → shell 可写块 alloc → process_create 落 slot 10 → GO → 填充进程 DIE 退出；store 退出协议挂起至 shell exit（STORE_EXIT_PENDING）后恢复（"exit protocol pid 6: exit granted"）；ps 命令（pm 持有创建清单，零内核改动）+ run 命令（MM alloc → assembler CMD_LAUNCH → watch + launch 记录 → 回复 shell；app 死亡后区块 owner=pm 显式 free）；**j_wait_msg**（launch/MM 等待期间即时服务 store 的 cap_query——只 stash 会死锁，g_wait_msg 同款纪律）。真实 QEMU：B1–I 76 判定回归 + J 新判定全命中，压力 11/11 全过、SRST 退出码 0 零 panic；验证摘要与实现补充事实见 PLAN.md Task J 行。**J4 扩展（D50，2026-08-15）**：**service-blk（新 bin，well-known pid 11）**——RAM disk 块设备服务（D26 驱动分层第一个真实设备形态）：read/write/size 协议（512B 块号寻址 + 块内 offset 校验 + 越界块号 ERR_OUT_OF_RANGE 结构化），数据面 = MM map 客户端共享块 → SCRATCH_VA 逐字节搬运 RAM disk VA（内核 U=1 RW 共享映射，真实映射非 IPC 消息流）；boot 注册 IPC-REG「blk 」、shutdown 走 pm 退出协议。**service-shell J4 命令**：snapshot（store branch create + tip）/rollback（branch switch）/caps（pm cap_query 权限集行）/blktest（可写块内 offset 0x10000 写 512B 确定性模式 → blk write → 破坏 → blk read → 逐字节校验 + 越界 + size——真实数据面往返）。**pm J4**：blk shutdown/退出协议（watch clear(11) → exit granted → J4 OK）+ 关断级联修复（j_wait_msg/g_wait_msg 落穿 recv + push_pending_front 保序 + i_scenario 填充块阶段 1 双分配/FILLER_HPA——详见 PLAN.md Task J J4 实现补充事实）。真实 QEMU：B1–J 76 判定回归 + J4 16 判定全命中，干净全链 + 压力 10/10 全过、死亡计数恰 6、退出码 0 零 panic。**H 扩展（D16/R7，2026-08-15）**：**pm H 场景（h_scenario，R7 插入点 = MM 退出协议之后）**——阶段 1 六分配（I 双分配 + H 四分配：filler blob/net 可写/net DMA/app——MM 存活服务 alloc 的唯一窗口，err=0 逐条实证）→ probe_exit(MM) → 8 filler 占 slot 2/5/6/7/8/9/10/11 → net 落 slot 12（GO config=1 + 三块映射：可写/DMA/app 预映射 NET_SCRATCH_VA——帧数据面不经过 MM）→ DIE 7 filler + slot-2 幸存者（app 确定性落 slot 5 的占位）→ app1（slot 5）virtio 轮（byte-exact + 指标）→ CMD_SWITCH(2) 热切换 → app2（slot 5 复用）simulated 轮 → **指标断言 virtio > simulated（违反 PANIC）** → H 专属内联退出协议（dereg 经 IP ✓；MM reclaim 显式跳过——MM 已死 + slot-2 filler 拦截 CMD_RECLAIM 致 pm 永久等待，实测踩坑；区块不归还、账本 moot 与 I 的 exec W 块同款）→ H OK → 杀 slot-2 filler → 池回 44 → i_scenario 原样（I 判定逐字不回归）→ 终局 SRST 退出码 0。**K 扩展（Task K，2026-08-15）**：pm boot 读模式字节（VA 0x89000020 直读）——NORMAL 下全部场景钩子（F1b/G/J/I/H）mode gate 跳过、normal_boot 服务安静启动直达 shell（store→blk→net→assembler→shell：填充进程占位落 well-known slot、先分配后创建防首片 yield 竞态、go 同款 magic 零协议改动、区块池即借即还纪律）、NORMAL 关断级联（shell exit → blk → net → store → fabricated withdraw → assembler F1 terminal 链 → MM → asm → IP → pm 自退 → 内核 SRST，每步复用 exit_protocol_steps）；service-assembler NORMAL 服务主循环（go 后跳过装配场景、j_prep + CMD_LAUNCH + withdraw 处理、数据区块即借即还）；service-ipc-reg 主循环识别 MAGIC_STORE_READY（防 NORMAL 下 payload[0]=2 撞车 ping-pong，协议语义零改动） |
| `lore-store` | 已实现（Task E2a+E2b，2026-08-14） | lore 语义子集库（D35 修订：自研替代 lore 库集成）：blake3 内容寻址（域分离三种对象 Chunk/Manifest/Commit）+ 自研 FastCDC 分块器（gear 滚动哈希，min 16KiB/avg 64KiB/max 256KiB，规格溯源 ATC'16 论文）+ `StoreBackend` trait（get/put/has/stats，put 去重返回 + stats 去重计数；`MemBackend` 参考实现 + `BackendError::new` 外部后端构造入口）+ 不可变修订链（commit 地址只覆盖 parents+tree，seq 为链元数据）+ 轻量分支 + 检出全链路读回哈希校验。**no_std + alloc**（依赖仅 blake3 1.8.6 default-features=false；E1/E2a 打回事实与 D35 见 `../docs/PLAN.md` Task E）。验证：六条 host 测试全绿（去重/修订链/分支/检出+损坏检测/跨块边界去重/切块确定性边界）+ riscv64gc-unknown-none-elf 交叉 check 通过（rustup stable，RUSTC 咒语）。**E2b 消费**：service-store 直接依赖本 crate——`Repo<RamBackend>` 驱动 commit/checkout/branch/history，3×2MiB RAM 区块经 `StoreBackend` trait 接入（真实去重：v2/v3 提交 5/6 块 dedup，final stats deduplicated 10） |
| 其余 3 个 | 占位 | 仅空 `lib.rs`（文档注释，无任何公共 API），职责由对应任务定义（`../docs/PLAN.md` §3；packaging/security/runtime-wasm 的装配/CAP/wasm 语义已并入服务层与 net crate，crate 骨架留待后续任务） |

- 各 crate 职责与验证标准：见 `../docs/PLAN.md` §3
- 共享契约（syscall ABI、错误语义）owner：`sos-kernel`（`shared/` crate，Task C）
- boot 局部配置 riscv 目标（`boot/.cargo/config.toml`）；workspace 级不强制 target，
  其余 crate 保持 host 构建能力（如 lore-store 的 E1）

## boot 构建与运行（Task A + B1 + B2 + C1 + C2 + D1 + D2 + E2b + F1 + F1b + F2 + G + I + J + J4 + H 验证复现）

```sh
cd crates/boot
./build-fw.sh   # 下载并校验 rustsbi-qemu 固件（sha256 锁定；幂等；产物已锁定勿重建）
RUSTC="$(rustup which rustc --toolchain stable 2>/dev/null)" \
  "$(rustup which cargo --toolchain stable 2>/dev/null)" build --release

# 依赖镜像（各自目录构建；shared 由依赖自动编译）：
cd ../sos-kernel && RUSTC=… cargo build --release && cd ..
cd ../sos-services && RUSTC=… cargo build --release && cd ../boot

./run.sh        # 真实 QEMU 启动链；成功要求 QEMU 退出码 0 + 日志含
                # "HS mode CONFIRMED"（Task A）、"guest A = Dead, guest B = Done"（B1 回归）、
                # "[hivebase] B2 OK:"（Task B2 quota/lifecycle/isolation）、
                # "[sos-kernel] C1 done" / "[sos-kernel] C2 OK:"（Task C）、                # "[sos-kernel] IPC queue of P2 grew:"（D1 弹性扩容）、
                # "[sos-services] D1 OK:"（Task D1 服务栈）、
                # "[sos-kernel] IPC queue of P2 pre-expanded:"（D2 阈值预扩容）、
                # "[sos-kernel] IPC pool reclaimed:"（D2 E6 归因）、
                # "[sos-services] D2 OK:"（Task D2 服务栈）、
                # "[sos-services] service-store: boot"（E2b store boot）、
                # "[sos-services] client-store: dedup evidence"（E2b 去重）、
                # "[sos-services] client-store: checkout R1 verified"（E2b 检出）、
                # "[sos-services] client-store: branch independent"（E2b 分支）、
                # "[sos-services] E2b OK:"（E2b 场景收口）、
                # "[sos-services] service-store: E2b final stats"（E2b 终局）、
                # "[sos-services] service-assembler: boot"（F1 装配器 boot）、
                # "[sos-services] service-assembler: reconcile: subtree [entry app] re-assembled"（F1 增量）、
                # "[sos-services] service-assembler: withdraw: entry app stopped"（F1 撤包：依赖者先停）、
                # "[sos-services] service-assembler: entry lib: reclaimed"（F1 撤包：提供者后回收）、
                # "[sos-services] service-assembler: entry badp: FAILED"（F1 L-Raise）、
                # "[sos-services] service-assembler: entry badp: rolled back"（F1 回滚 + 不重试）、
                # "[sos-services] service-assembler: resolve: key 0x00000000726f7473 -> system provider (E12)"（F1 E12）、
                # "[sos-services] service-assembler: converged:"（F1 收敛）、
                # "[sos-services] F1 OK:"（F1 场景收口）、
                # "[sos-services] service-pm: exit protocol pid 6: exit granted"（F1 D43 退出协议）、
                # "[sos-services] service-pm: exit protocol pid 6: MM reclaim - 3 blocks freed"（F1 退出回收）、
                # "[sos-services] service-assembler: withdraw: binding 0x00000000726f7473"（F1 依赖者撤出 ack）、
                # "[sos-kernel] watch: pid "（F1b watch 注册）、
                # "[sos-kernel] fatal: pid ... scause=2/13/15"（F1b VU 致命 fault 死亡转换）、
                # "unknown syscall a7=0x00000000000005aa"（F1b 未知 syscall 死亡分支）、
                # "[sos-kernel] death record: pid "（F1b 死亡记录投递，恰 5 条 = exactly-once）、
                # "[sos-kernel] watch clear: pid "（F1b 批准时撤销 watch：P3 特殊路径 + MM/IP no-op）、
                # "death: pid 6 (P6), watcher none"（F1b 协议退出无死亡记录负向）、
                # "[sos-services] F1b OK:"（F1b 场景收口）、
                # "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {STORE_READ, IPC_USE}"
                #   （G 进程启动快照：用户 CAP 集拷贝入 PM 进程记录）、
                # "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {IPC_USE}"
                #   （G 用户级 revoke 后新进程仅得子集）、
                # "[sos-services] service-pm: G step: pid 5 checkout after user-level revoke -> Success"
                #   （G 快照实证：创建后改用户 CAP 不影响已建进程，D10）、
                # "[sos-services] service-store: checkout CapDenied: pid 5"（G D40③
                #   interception 拒绝，计数恰 2）、
                # "[sos-services] service-pm: cap grant STORE_READ -> pid 5, deadline now + 12 slices"
                #   （G timeboxed 授权，rdtime 基准）、
                # "[sos-services] service-store: checkout CapExpired: pid 5"（G 时限真实过期，
                #   计数恰 1）、
                # "[sos-services] service-pm: SYSTEM request DENIED"（G SYSTEM 仅开机入口）、
                # "[sos-services] G OK:"（G 场景收口）、
                # "[sos-kernel] process_create: pid 9 (EXEC) <- package cache region"（I 运行期
                #   从 cache 区装载执行器，D46）、
                # "[sos-services] service-exec: boot"（I 执行器 boot）、
                # "[sos-services] service-exec: module loaded from package cache VA 0x89400000"
                #   （I wasm 模块经共享 U=1 R 映射直读装载）、
                # "WASM42"（I wasm app 经 import print 的输出——"WASM" 四字符 + 6*7=42
                #   算术结果，6 次真实 print syscall 往返）、
                # "[sos-services] I OK: wasm app executed 74 instructions, syscall roundtrip
                #   via import print"（I 场景收口，精确指令数断言）、
                # "[sos-services] service-pm: exit protocol pid 9: exit granted"（I 执行器经
                #   pm 退出协议）、
                # "death: pid 9 (EXEC), watcher none"（I 协议退出无死亡记录）、
                # "process_create: pid 11 (BLK) <- package cache region"（J4 blk 运行期装载）、
                # "[sos-services] J4 OK: RAM disk block service pid 11"（J4 场景收口）、
                # "process_create: pid 12 (NET) <- package cache region"（H net 运行期装载，
                #   slot 12，R7）、
                # "[sos-services] service-net: virtio mmio 0x0000000010008000 magic 0x74726976"
                #   （H QEMU virtio-mmio 平台事实实证：实测槽 7、Version=1 legacy）、
                # "[sos-services] service-net: virtio legacy flow: GuestPageSize 4096 + QueueAlign
                #   + QueuePFN queues rx0/tx1 num 128, DRIVER_OK"（H legacy 初始化流）、
                # "[sos-services] service-net: registered provider 'net ' (pid 12)"（H D42 注册）、
                # "[sos-services] service-net: switch -> channel 2 (simulated) (hot driver swap, D26)"
                #   （H 渠道热切换——app 零修改）、
                # "[sos-services] net-test: round complete - 8 frames x 1024B byte-exact"
                #   （H 两轮 byte-exact，计数恰 2 = virtio + simulated）、
                # "[sos-services] service-pm: H metric assert: virtio throughput_bps ..."
                #   （H 指标差异机器验证：virtio > simulated，违反 PANIC）、
                # "[sos-services] service-pm: exit protocol pid 12: exit granted"（H net 经
                #   pm 退出协议）、
                # "death: pid 12 (NET), watcher none"（H 协议退出无死亡记录）、
                # "[sos-services] H OK: unified channel interface, same app, two channels,
                #   metrics differ (D16/D26)"（H 场景收口）

# Task K：NORMAL 启动形态（interactive）——服务安静启动直达 shell（约 10-20s，
# 提示符 "sos> "；无演示进程输出、无场景自驱、内核抑制噪音日志）。
# 输入直通终端/管道（管道需 sleep 节奏注入，UART RX FIFO 16B 不溢出）；
# 收尾判定三条 = 提示符出现 + 零洪水行（timer tick/1111/2222/IPC 噪音
# grep -c = 0）+ exit protocol pid 10: exit granted + 退出码 0：
./run.sh interactive   # 人工交互：敲 exit → 全链级联 → SRST 退出码 0
```

说明：

- 产物在 workspace 根 `target/riscv64gc-unknown-none-elf/release/boot`。
- 本机 PATH 中 Homebrew rustc 缺少 riscv bare-metal 目标，故上面用 `RUSTC` 环境变量
  指定 rustup stable 工具链的 rustc；若 PATH 中 rustc 自带该目标，直接
  `cargo build --release` 即可。
- 固件来源与治理（Unreleased CI 资产 + sha256 锁定、v0.2.0-alpha.2 否决原因、
  源码构建升级路径）见 `boot/build-fw.sh` 头部注释。
- QEMU 完整日志写入 `boot/target/boot.log`（由 `run.sh` 落盘并打印）。
