#!/bin/sh
# ScriptOS 启动链运行脚本（真实 QEMU 验证，Task A + B1 + B2 + C1 + C2 + D1 + D2 + E2b + F1 + F1b + F2 + G + I + J + J4 + H + K + FS-1 + N1 + M1）。
#
# 启动链（docs/decisions/index.md D27/D28/D29/D30/D33/D34/D35/D36/D42/D43/D44）：
#   QEMU BootROM → RustSBI Prototyper（rustsbi 0.4.1，M 态 trap + SBI）→ boot（HS，链接 0x80200000）
# boot 实测 hgatp 打印 HS 确认，交接 hivebase（Task B1/B2/C1/F2）：B1 回归
# （A 非法指令隔离终止、B 完整运行）→ B2 场景（C 越界遏制、destroy/reuse、
# restart、配额拒绝、SYSTEM 拒绝）→ F2 双 guest 轮转（内核 guest A + 第二
# guest B2）：A 侧共享区 HLV 校验 → B2 创建（B 区域 0x87000000..0x89000000
# 偏移映射——GPA 0x85000000..0x87000000 → HPA 0x87000000..0x89000000，复用
# 同一套 sos-kernel/服务二进制，QEMU loader 把同一批镜像装到 B 区对应偏移；
# 共享包 cache 区 0x89000000..0x8A000000 只读 R|X，两 guest G 阶段恒等映射，
# 公共内容 "SOSC0001..." 由本脚本生成并装配期装载）→ A/B2 固定次序轮转
# （per-guest 定时器上下文：双 deadline、定向 VSTIP 注入）→ B2 轻量场景
# （boot 行 + 共享区校验行 + VSTI 第二轮 + 越界隔离负向→仅 B2 死）→ A 完整
# F1 链不回归 → A 的 SRST 延迟到两 guest 收口 → F2 OK → 退出码 0。
# 内核 guest（sos-kernel，镜像由 -device loader 装入 0x85000000）→ VS 定时器
# 时间片轮转 → IPC/阻塞调度（C1/C2 证据）→ D1 服务栈（service-pm/client-test
# 平铺镜像由 loader 装入固定 HPA，内核 process_create 映射 VA 0x40000000 →
# P1 真实 IPC 请求创建 P3 → P3 独立地址空间运行）→ D2 服务栈（service-mm/
# service-ipc-reg 平铺镜像由 loader 装入 → P1 真实 IPC alloc/free/复用 +
# register/lookup/NotFound + 阈值预扩容 + E6 回收重试）→ E2b 存储服务
# （IPC-REG 编排创建 service-store/client-store：store 向 MM 申请 3 块 RAM
# 后端；client 经共享映射 commit/checkout/branch/history；去重/分支独立/
# 逐字节校验证据）→ F1 包/装配机制（service-assembler pid 8：装配图 G1-G5
# → 统一键空间绑定 → 增量 reconciliation → 撤包顺序 → L-Raise → E12 系统级
# 优先 → 收敛检查 → pm 退出协议全序列 → IPC-REG 终局 → pm 自退）→ F1b 死亡
# 报告通道（watch 9 + VU 致命 fault 死亡转换 + 死亡记录 exactly-once）→
# G Capability 权限（CAP 并入 PM：进程启动快照 + cap 命令组 + store checkout
# 的 D40③ interception 检查点 + rdtime timeboxed 授权 + SYSTEM 拒绝诊断；
# G 场景接 F1b 后自驱：bot X 快照实证 → 用户级 revoke → bot Y 未授权
# CapDenied → 授权成功 → 真实过期 CapExpired → revoke CapDenied → G OK）→
# I wasm 双轨执行器（D46：执行器映像/模块装入共享 cache 区 0x89200000/
# 0x89400000 → pm 在退出级联自驱 I 场景（MM 退出请求时分配可写状态块；
# IP 退出请求时先等 MM 死亡 → 5 个填充进程占 slot 2/5/6/7/8 →
# process_create(源=cache 区 HPA) 创建 service-exec slot 9 → 可写状态块映射
# → wasm 模块经 U=1 R 共享映射直读装载 → 解释执行（import print → 真实
# syscall 往返，输出 "WASM42"）→ I OK（74 指令精确断言）→ pm 退出协议）→
# J 交互闭环（D47/D48/D49：store 的 exit_request 时在 F1b/G 之后自驱 J 场景
# ——归还 G 的两区块、3 填充进程占 slot 5/7/9、process_create(源=cache 区
# 0x89600000) 创建 service-shell slot 10、可写状态块 0x40400000 映射、GO；
# store 退出协议挂起至 shell exit。宿主经 QEMU stdin 注入命令序列（sleep
# 节奏 + 管道，见下方输入注入）：echo hi（回显）→ badcmd（结构化错误）→
# run hello（装配器 launch：store checkout 物化 MM 块 → process_create →
# HELLO 输出 → pm 协议退出 → 区块释放）→ ps（pm 清单）→ cat deadbeef
# （G 的 D40③ interception → CapDenied——shell 快照经用户级 revoke 无
# STORE_READ）→ run crash（64 零字节 unimp → F1b 死亡转换 → 死亡记录 → pm
# 失效流程 + 区块释放）→ exit（shell pm 协议退出 → J OK → 挂起的 store
# 退出协议恢复 → 退出级联继续）→ 内核 SRST shutdown。
# J4 RAM disk 块设备 + shell 能力操作（D50：J 场景内创建 service-blk
# slot 11——填充进程 + shell 存活时确定性落位，池 88（架构师裁决
# 2026-08-15）；映像 cache 区 0x89A00000；可写状态块 = J 相位释放的 G
# botX 块。注入追加：snapshot s1（store branch create + tip 查询）→
# caps（pm cap_query 双位 → 权限集行）→ blktest（shell 共享块 512B 模式
# → blk write 块 42 → 缓冲破坏 → blk read → 逐字节校验 → 越界块号
# 结构化负向 → size 几何行）→ rollback main（store branch switch）→
# exit → 挂起 store 退出协议恢复前先 blk shutdown（pm 协议退出 + 区块
# 归还 + J4 OK）。
# Task M1 argv ABI 与启动契约（D52 第三层 ABI 首段）：echo 命令 app——
# apps crate 平铺镜像装入 RAM disk 0x8A400000 → assembler j_prep 直读提交
# store（echo 包内容 revision，HELLO 同款路径）→ `run echo <args...>`：
# shell 把 argv 字节（NUL 分隔）写自身可写块 SHELL_ARGV_OFF 0x1C000 →
# CMD_RUN 载荷 [4..8]=name tag、[8..12]=argv_len、[12..16]=argv_off →
# pm 读 shell 块（共享块数据面）校验（argc ≤ 16、区 ≤ 1KiB）并写 app 块
# ARGV_OFF 0x1F000（argc u32 + 绝对 VA 指针数组 + 字符串区，CMD_LAUNCH
# 之前；checkout 只写 [0, len) 两区不重叠）→ launch checkout 物化 +
# process_create → echo 逐字节回显 argv（禁止硬编码）→ pm 退出协议。
# NORMAL（interactive）判定追加：负向 `run echo` → "echo: argc=0"（计数
# 恰 1）+ 正向 `run echo hello world` → "echo: argc=2 argv[1]=hello
# argv[2]=world"（计数恰 1——证据行由 argv 逐字节产生）。VERIFY 判定
# 逐字不回归（hello/crash 判定不动；j_prep 追加 echo 提交行）。
# Task M2（D52）/bin 命令族 + PATH + exec + **BIN-LORE**：35 命令镜像
# 写入 FAT `/bin/<name>`（fatimg --from-dir target/fat-root），NORMAL boot
# 中 pm vfs READ `/disk/bin/<n>` → WRITE lorefs `/bin/<n>`。不再打包
# cache 槽 0x89810000。BIN_APPS 顺序与 sos-services lib.rs 互指 + 每镜像
# ≤ IMAGE_CAP（= FS_CONTENT_MAX）。shell 非内建经 vfs STAT → pm CMD_EXEC
# （vfs READ `/bin/<cmd>` 物化 + W 块 + process_create + argv + GO）。
# 判定 = populated from /disk/bin + exec 链 + 既有 app 证据行。VERIFY
# 不跑 /bin 填充。
# Task H 网络渠道抽象（D16/D26/R7：统一渠道接口——同一 app 二进制两渠道
# 各跑一轮，渠道切换 = 服务 CMD_SWITCH 热切换（app 零修改，GO 语义两轮
# 相同）；virtio 真实设备 + QEMU socket 后端 + 宿主 echo helper
# （net_echo.py，定长帧回显）逐字节往返、simulated 内部回环（rdtime
# 截止时间 + token bucket 限速）；pm 指标断言 virtio 吞吐 > simulated
# （违反 PANIC）。R7 插入点 = MM 退出协议之后（原 BLK 插入点方案池数学
# 92 > 88 打回——见 PLAN Task H 行）。H 判定见下方新增段。
# Task W2（2026-08-16）双 workspace 并存可见（架构裁决 A1-A6）：
# - **B-clone 装配**：target/b-clone.bin = SOSC 数据块复制 + 模式字节
#   **'D'**（interactive 纯净 NORMAL 下写 'N'——B 与 A 同款纯净，见下方
#   装配段）装入 HPA 0x8E000000；B workspace 的 G 阶段把 cache 首块
#   GPA 0x89000000..0x89200000 改指本区——B 的内核/pm 读同一 VA
#   0x89000020 得 'D'/'N' → 内核噪音 gate + pm normal_boot（B 绝不
#   执行 VERIFY 场景链）；A 侧 cache 8 块恒等共享不变。
# - **B-ramdisk 装配**：vfs 平铺镜像追加装入 HPA 0x8C200000（B-ramdisk
#   0x8C000000..0x8E000000 +0x200000）；B 的 G 阶段 GPA 0x8A000000..
#   0x8C000000 → B-ramdisk RW——B 的 vfs 藏匿/blk 数据面 per-workspace
#   隔离（共享 A 的 ramdisk = 跨 workspace 数据损坏）。
# - **B 区镜像表**：内核平铺 + 内核装配域（pm/mm/ipc-reg/store/assembler
#   ——内核 boot 与 pm normal_boot 的直接镜像源；main.rs/service_pm.rs
#   常量在授权面之外，必须保留）；client-store/client-test（VERIFY 演示
#   进程）移除——B 绝不创建它们；运行期服务（shell/blk/net/exec/vfs/
#   apps）全部来自共享 cache / B-ramdisk（A3 解释入档，PLAN Task W）。
# - **VERIFY**：B2（ws 1）= F2 探针（B1–J/F2 判定逐字回归；B 侧共享区
#   校验行等价迁移至 "HPA 0x8E000000 (B-clone)"——A1 声明）；B workspace
#   内核在 A 的 SRST 收口相位 boot（boot 行恰 2/[B]sos 提示符/vfs created
#   pid 13/op 6 self 2/同步收口行 = 静默 boot 证据 + SRST 双收口）。
# - **NORMAL**：ws 1 = B workspace 内核（A 的 shell 首个 op 6 触发创建，
#   boot 相位错开）；`ws switch 1`/`ws switch 0`（op 5 → HS 前台）往返 +
#   B 命令族（echo hi/ls/mkdir demo/run hello/ws list/run crash/ls）+
#   B 崩溃隔离（crash invalidation 恰 3 = A×2 + B×1；B 崩溃后 ls 仍执行）
#   + exit 双收口（W2 SRST 收口行）。判定迁移清单见 PLAN Task W 行。
# - **W2-FIX（2026-08-17，用户实测缺陷修复）**：探针 guest_w.S 模式门控
#   自杀移除——**20ms deadline + spin、零 VSTIP 机制**（'D'/'N' 下
#   `ws create` 后 Running、status 可见；三重根因链——spin 探针的 VSTI
#   应答链在 QEMU 11 存在实测不可靠面 + 远期 deadline 吞噬轮转干净进入槽
#   （内核 VU 饥饿 → 输入冻结）+ WFI 停摆虚拟时钟（chardev 自愈停摆），
#   根因链见 guest_w.S 头注释与 PLAN Task W 系列行）；`ws switch 2` =
#   HS 三重校验（在册/Running/交互）结构化拒绝 + 前台不变（'D' 注入恰 1
#   次计数判定；'N' 用户序列条件判定）；shell 空闲段（每 512 次 NoData
#   查一次 op 6）前台跳变检测 → switch 1/0 后 [B]/[A] 提示符立即重印
#   （顺序判定在 W2FIX_FLAT 归一化流上做，switch HS 行为原子锚点）。
# - **D57 固件升级（2026-08-17，S2 preflight 落地）**：rustsbi-qemu
#   0.2.0-alpha.3（b82151a + 4 补丁）→ **RustSBI Prototyper（rustsbi 0.4.1
#   系 @ b317b309，jump 模式，D57-A medeleg 单补丁）**；构建链 = build-fw.sh
#   （nightly 2026-05-11 + riscv64gc + -Zbuild-std + 仓库内 Cargo.lock +
#   产物 sha256 锁定，幂等）。
#   平台事实同步：① **em-dash 双编码消失**——新固件 console 输出干净
#   UTF-8（实测新固件日志 0 处 garble / 13+ 处干净 em-dash；旧固件全日志
#   百处级 "â€"" 形态）；既有判定均「截断于 dash 前」，
#   兼容零迁移（判定锚点与文案零改动）；② **`-smp 2` 下 boot hart 由
#   QEMU BootROM 竞速决定**（评估实测两次分别 hart 0 / hart 1；落地复验
#   8/8 次 hart 0——单机竞速倾向、非固件确定性；未启动副 hart 在 M 态
#   wfi 停靠零干扰）——S2 central boot 分流必须 hart 中立；③ **Sstc
#   契约**：hivebase configure_traps 写 stimecmp=MAX（HS 经 menvcfg.STCE=1
#   可写，见 hivebase trap.rs；旧固件无 Sstc，等价契约由 M 态 mtimecmp=MAX
#   承担）；④ SRST/getchar 上游原生（零补丁），B1 链实测不回归。
#
# 用法：./run.sh（可从任意目录调用；需先分别构建 boot / sos-kernel /
#   shared / sos-services；固件由 ./build-fw.sh 源码构建（D57-A 单补丁 +
#   locked dependency closure + sha256 锁定，幂等）；F2 需 riscv64-elf-objcopy
#   （Homebrew: riscv64-elf-binutils，用于 B 区内核平铺镜像））
#   ./run.sh interactive = 纯净 NORMAL（'N'，三模式 debug 分级 2026-08-17）：
#   构建检查/镜像装配/QEMU 参数/echo helper 生命周期与验证模式完全一致；
#   shared-cache.bin 模式字节写 'N'（offset 0x20）——零 debug 干扰：仅
#   用户可见输出（提示符/命令结果/文件内容/应用输出/help/feat/about/demo
#   引导行/banner）；内核只留 boot 行/SRST 行/PANIC/fatal（真实错误）、
#   服务只留用户可见面（exec 证据行/委托行/协议证据行全静默）。
#   ./run.sh interactive-debug = 应用级 debug（'D'）：模式字节写 'D'——
#   = 现 NORMAL 全部行为（无场景、服务协议步骤静默，但命令执行证据行
#   打印），承载现 NORMAL 全判定集（自动化验证面）。
#   输入侧直通终端/管道（无注入节奏），日志仍落盘 target/boot.log（另起
#   tail 实时回显终端）。提示符 "sos:/>" 出现前不要敲键盘（UART RX FIFO
#   16B、shell 未启动时输入会丢）；命令表见 shell help。敲 exit → 全链
#   级联 → SRST → QEMU 退出码 0。interactive-debug 判定 = 现 NORMAL 全判定
#   集（提示符/零洪水/exit granted/FS-1/M1/M2/N1/N2/N3/W1/W2——任一条失败
#   报错退出 1）；interactive 判定收窄 = 提示符出现 + 零洪水行 + **零噪音
#   扩展断言**（timer tick/IPC 噪音/process_exit/death watcher none/
#   exec 行/委托行/协议证据行计数全 0）+ banner 存在 + 退出码 0。
#   **Task N1**：服务级 NORMAL 静默（sos_services quiet() gate——协议
#   步骤日志源头抑制）+ run hello 三行断言（窗口内 [sos-services] 协议
#   步骤行 = 0、HELLO 恰 1、提示符出现——即 run hello 全程 = 命令回显 +
#   HELLO 输出 + 提示符三行）。**Task M1**：argv ABI 判定追加——`run echo`
#   （零 argv）→ "echo: argc=0" 恰 1 + `run echo hello world` →
#   "echo: argc=2 argv[1]=hello argv[2]=world" 恰 1（证据行由 argv 逐字节
#   产生，禁止硬编码）。管道验证（CI）：宿主以 sleep 节奏注入命令序列
#   （echo hi/ps/run echo/run echo hello world/run hello/snapshot s1/
#   caps/blktest/rollback main/exit 类）。
# 成功判定（验证模式；interactive-debug = 现 NORMAL 全判定集、interactive =
# 提示符 + banner + 零噪音扩展断言 + 退出码 0，见上方用法段）：QEMU 退出码为 0、日志含 "HS mode CONFIRMED"（Task A）、
# "guest A = Dead, guest B = Done"（B1 回归）、"[hivebase] B2 OK:"（Task B2）、
# "[sos-kernel] C1 done"（Task C1）、"[sos-kernel] C2 OK:"（Task C2）、
# "[sos-kernel] IPC queue of P2 grew:"（D1 弹性扩容）、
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
# "[sos-services] service-assembler: reconcile: subtree [entry app] re-assembled"
#   （F1 增量 reconciliation）、
# "[sos-services] service-assembler: withdraw: entry app stopped"（F1 撤包：
#   依赖者先停）、
# "[sos-services] service-assembler: entry lib: reclaimed"（F1 撤包：
#   提供者后回收）、
# "[sos-services] service-assembler: entry badp: FAILED"（F1 L-Raise 失败行）、
# "[sos-services] service-assembler: entry badp: rolled back"（F1 L-Raise 回滚 + 不重试行）、
# "[sos-services] service-assembler: resolve: key 0x726f7473 -> system provider (E12)"
#   （F1 E12 系统级优先）、
# "[sos-services] service-assembler: converged:"（F1 收敛检查）、
# "[sos-services] F1 OK:"（F1 场景收口）、
# "[sos-services] service-pm: exit protocol pid 6: exit granted"（F1 D43
#   退出协议全序列）、
# "[sos-kernel] watch: pid "（F1b watch 注册）、
# "[sos-kernel] fatal: pid "（F1b VU 致命 fault 诊断行，scause=2/13/15 +
#   unknown syscall a7=0x5aa 分支）、
# "[sos-kernel] death record: pid "（F1b 死亡记录投递；计数恰 5 = exactly-once，
#   仅 5 个 watched rogue——协议退出经「批准时撤销 watch」不产生记录）、
# "[sos-kernel] watch clear: pid "（F1b 用户裁决：pm 批准 exit_request 前
#   撤销 watch；含 P3 特殊路径与 MM/IP no-op 分支）、
# "[sos-kernel] death: pid " + "watcher none"（F1b 负向：未 watch 无投递 +
#   协议退出 pid 6/8 批准后清除 → 无死亡记录）、
# "[sos-services] service-pm: death invalidation pid "（F1b pm 失效流程）、
# "[sos-services] F1b OK:"（F1b 场景收口）、
# "[guest-B2] boot: offset-mapped VS guest"（F2 B guest 启动行——偏移映射下
#   VS 真实运行）、
# "[guest-B2] shared cache verify: GPA 0x89000000 -> HPA 0x89000000, word0=
#   0x43534f53 word1=0x31303030 (R|X) OK"（F2 共享区校验行，B 侧 VS 模式
#   真实读取；公共内容块 HPA 一致证据）、
# "[hivebase] shared cache verify via guest kernel hgatp (HLV): GPA
#   0x89000000 -> HPA 0x89000000 word0=0x0000000043534f53 word1=0x0000000031303030
#   (R|X) OK"（F2 共享区校验行，A 侧——HS 经 kernel guest 的 hgatp 用 HLV 读）、
# "[hivebase] rotate:"（F2 轮转行——A/B2 固定次序切换 + per-guest hgatp/hvip
#   恢复）、
# "[guest-B2] VSTI round 2: per-guest timer delivered"（F2 B2 per-guest
#   定时器上下文——B2 deadline 在 kernel guest 运行期间到期 → HS 定向注入）、
# "out-of-bounds GPA access contained: terminating guest B2 (state = Dead)"
#   （F2 隔离负向——B2 越界仅 B2 死，kernel guest 继续）、
# "[hivebase] F2 OK:"（F2 场景收口——两 guest 证据收口后 SRST）、
# "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {STORE_READ, IPC_USE}"
#   （G 进程启动快照——用户 CAP 集子集拷贝入 PM 进程记录，D45/D10）、
# "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {IPC_USE}"
#   （G 用户级 revoke 后新进程仅得子集）、
# "[sos-services] service-pm: G step: pid 5 checkout after user-level revoke -> Success"
#   （G 快照实证——创建后改用户 CAP 不影响已建进程，D10）、
# "[sos-services] service-store: checkout CapDenied: pid 5"（G D40③
#   interception 拒绝；计数恰 2 = 未授权 + revoke 后）、
# "[sos-services] service-pm: cap grant STORE_READ -> pid 5, deadline now + 12 slices"
#   （G timeboxed 授权，rdtime 基准；12 片 = 往返余量，见 G_GRANT_SLICES 论证）、
# "[sos-services] service-pm: G step: pid 5 checkout with grant -> Success"
#   （G 授权成功）、
# "[sos-services] service-store: checkout CapExpired: pid 5"（G 时限真实
#   过期；计数恰 1）、
# "[sos-services] service-pm: G step: pid 5 checkout after revoke -> CapDenied"
#   （G 撤销后拒绝）、
# "[sos-services] service-pm: SYSTEM request DENIED"（G SYSTEM 仅开机入口）、
# "[sos-services] G OK:"（G 场景收口）、
# "[sos-kernel] process_create: pid 9 (EXEC) <- package cache region"（I 运行期
#   从 cache 区装载执行器，D46）、
# "[sos-services] service-exec: boot"（I 执行器 boot）、
# "[sos-services] service-exec: module loaded from package cache VA 0x89400000"
#   （I wasm 模块经共享 U=1 R 映射直读装载）、
# "WASM42"（I wasm app 经 import print 的输出——"WASM" 四字符 + 6*7=42 算术
#   结果，6 次真实 print syscall 往返）、
# "[sos-services] I OK: wasm app executed 74 instructions, syscall roundtrip
#   via import print"（I 场景收口，精确指令数断言）、
# "[sos-services] service-pm: I exec result verified"（I pm 侧结果校验）、
# "[sos-kernel] map_block: pid 9, VA 0x0000000040400000"（I 执行器可写状态块映射）、
# "[sos-services] service-pm: exit protocol pid 9: exit granted"（I 执行器经
#   pm 退出协议）、
# "death: pid 9 (EXEC), watcher none"（I 协议退出无死亡记录）。
# 日志：完整 QEMU 输出写入 target/boot.log，结束时统一打印（保证失败路径也不丢日志）。
set -u
cd "$(dirname "$0")"

# 模式：无参数 = 验证模式（判定链/注入节奏/日志落盘与既往完全一致）；
# interactive = 纯净 NORMAL（'N'——零 debug 噪音，判定收窄为提示符 +
# banner + 零噪音扩展断言 + 退出码 0）；interactive-debug = 应用级 debug
# （'D'——承载现 NORMAL 全判定集，交互管道验证面）。
MODE="${1:-}"
case "$MODE" in
    ""|interactive|interactive-debug) ;;
    *) echo "用法: ./run.sh [interactive|interactive-debug]（无参数 = 完整验证模式；interactive = 纯净 NORMAL、interactive-debug = 应用级 debug）" >&2
       exit 1 ;;
esac

FW="target/fw/rustsbi-prototyper.bin"
LOG="target/boot.log"

# boot ELF 查找（相对 crates/boot，其距仓库根两层）：
# - 候选 1：仓库根 target/（cargo 对 workspace 成员统一使用根 target 目录，
#           实际产物位置）；crates/boot 距根两层，故为 ../../target。
# - 候选 2：crates/boot/target/（兼容非 workspace 或 CARGO_TARGET_DIR 等场景）。
ELF=""
for candidate in "../../target/riscv64gc-unknown-none-elf/release/boot" \
                 "target/riscv64gc-unknown-none-elf/release/boot"; do
    if [ -f "$candidate" ]; then
        ELF="$candidate"
        break
    fi
done

# ---- 前置检查（负向路径：报错清晰 + 非零退出） ----

if ! command -v qemu-system-riscv64 >/dev/null 2>&1; then
    echo "错误: 未找到 qemu-system-riscv64（需要 QEMU riscv64 支持）" >&2
    exit 1
fi
if [ ! -f "$FW" ]; then
    echo "错误: 未找到 RustSBI Prototyper 固件: $FW" >&2
    echo "请先运行: ./build-fw.sh" >&2
    exit 1
fi
if [ -z "$ELF" ]; then
    echo "错误: 未找到 boot ELF（../../target/riscv64gc-unknown-none-elf/release/boot，即仓库根 target 目录）" >&2
    echo "请在 crates/boot 下构建；本机 PATH 中 Homebrew rustc 缺少 riscv 目标时用如下写法:" >&2
    echo '  RUSTC="$(rustup which rustc --toolchain stable 2>/dev/null)" "$(rustup which cargo --toolchain stable 2>/dev/null)" build --release' >&2
    exit 1
fi

# D1/D2 服务镜像（平铺二进制，--oformat=binary；详见 sos-services/.cargo/config.toml）。
# 必须先构建 sos-kernel 与 sos-services（各自目录），再运行本脚本。
KERNEL_IMG="../../target/riscv64gc-unknown-none-elf/release/sos-kernel"
PM_IMG="../../target/riscv64gc-unknown-none-elf/release/service-pm"
P3_IMG="../../target/riscv64gc-unknown-none-elf/release/client-test"
MM_IMG="../../target/riscv64gc-unknown-none-elf/release/service-mm"
IP_IMG="../../target/riscv64gc-unknown-none-elf/release/service-ipc-reg"
ST_IMG="../../target/riscv64gc-unknown-none-elf/release/service-store"
CS_IMG="../../target/riscv64gc-unknown-none-elf/release/client-store"
ASM_IMG="../../target/riscv64gc-unknown-none-elf/release/service-assembler"
EXEC_IMG="../../target/riscv64gc-unknown-none-elf/release/service-exec"
SHELL_IMG="../../target/riscv64gc-unknown-none-elf/release/service-shell"
HELLO_IMG="../../target/riscv64gc-unknown-none-elf/release/service-hello"
BLK_IMG="../../target/riscv64gc-unknown-none-elf/release/service-blk"
NET_IMG="../../target/riscv64gc-unknown-none-elf/release/service-net"
APP_IMG="../../target/riscv64gc-unknown-none-elf/release/net-test"
VFS_IMG="../../target/riscv64gc-unknown-none-elf/release/service-vfs"
# Task M1（D52）：echo 命令 app 镜像（apps crate；装入 RAM disk 0x8A400000，
# assembler j_prep 直读提交 store）。
ECHO_IMG="../../target/riscv64gc-unknown-none-elf/release/echo"
# Task M2 / BIN-LORE：命令 app 镜像（apps crate；投递 = FAT /bin/<name>，
# 见下方 fat-root 段；BIN_APPS 顺序与 sos-services lib.rs 互指）。
LS_IMG="../../target/riscv64gc-unknown-none-elf/release/ls"
CAT_IMG="../../target/riscv64gc-unknown-none-elf/release/cat"
MKDIR_IMG="../../target/riscv64gc-unknown-none-elf/release/mkdir"
RM_IMG="../../target/riscv64gc-unknown-none-elf/release/rm"
WRITE_IMG="../../target/riscv64gc-unknown-none-elf/release/write"
PS_IMG="../../target/riscv64gc-unknown-none-elf/release/ps"
SNAP_IMG="../../target/riscv64gc-unknown-none-elf/release/snapshot"
ROLL_IMG="../../target/riscv64gc-unknown-none-elf/release/rollback"
CAPS_IMG="../../target/riscv64gc-unknown-none-elf/release/caps"
BLKT_IMG="../../target/riscv64gc-unknown-none-elf/release/blktest"
RUN_IMG="../../target/riscv64gc-unknown-none-elf/release/run"
# Task W1：ws 命令 app（第 13 槽；BIN_APPS 顺序与 sos-services lib.rs
# bin_protocol::BIN_APPS 互指，两处必须一致）。
WS_IMG="../../target/riscv64gc-unknown-none-elf/release/ws"
# Task Shell-app（D54）：/bin/shell 第 14 槽（与 SHELL_IMG=service-shell 区分——
# 后者仍是 VERIFY J 相位测试驱动，loader 装入 cache 0x89600000）。
SHELL_APP_IMG="../../target/riscv64gc-unknown-none-elf/release/shell"
# Task M5（D55）：wc 第 15 槽。
WC_IMG="../../target/riscv64gc-unknown-none-elf/release/wc"
# Task M6：P0 第 16–24 槽（rm 仍用既有 RM_IMG）。
TOUCH_IMG="../../target/riscv64gc-unknown-none-elf/release/touch"
PWD_IMG="../../target/riscv64gc-unknown-none-elf/release/pwd"
CLEAR_IMG="../../target/riscv64gc-unknown-none-elf/release/clear"
SLEEP_IMG="../../target/riscv64gc-unknown-none-elf/release/sleep"
CMP_IMG="../../target/riscv64gc-unknown-none-elf/release/cmp"
BLAKE3SUM_IMG="../../target/riscv64gc-unknown-none-elf/release/blake3sum"
FIND_IMG="../../target/riscv64gc-unknown-none-elf/release/find"
CP_IMG="../../target/riscv64gc-unknown-none-elf/release/cp"
MV_IMG="../../target/riscv64gc-unknown-none-elf/release/mv"
HEAD_IMG="../../target/riscv64gc-unknown-none-elf/release/head"
TAIL_IMG="../../target/riscv64gc-unknown-none-elf/release/tail"
GREP_IMG="../../target/riscv64gc-unknown-none-elf/release/grep"
TEST_IMG="../../target/riscv64gc-unknown-none-elf/release/test"
LORE_IMG="../../target/riscv64gc-unknown-none-elf/release/lore"
NETSTAT_IMG="../../target/riscv64gc-unknown-none-elf/release/netstat"
SORT_IMG="../../target/riscv64gc-unknown-none-elf/release/sort"
UNIQ_IMG="../../target/riscv64gc-unknown-none-elf/release/uniq"
DD_IMG="../../target/riscv64gc-unknown-none-elf/release/dd"
TR_IMG="../../target/riscv64gc-unknown-none-elf/release/tr"
CUT_IMG="../../target/riscv64gc-unknown-none-elf/release/cut"
for img in "$KERNEL_IMG" "$PM_IMG" "$P3_IMG" "$MM_IMG" "$IP_IMG" "$ST_IMG" "$CS_IMG" "$ASM_IMG" "$EXEC_IMG" "$SHELL_IMG" "$HELLO_IMG" "$BLK_IMG" "$NET_IMG" "$APP_IMG" "$VFS_IMG" "$ECHO_IMG" "$LS_IMG" "$CAT_IMG" "$MKDIR_IMG" "$RM_IMG" "$WRITE_IMG" "$PS_IMG" "$SNAP_IMG" "$ROLL_IMG" "$CAPS_IMG" "$BLKT_IMG" "$RUN_IMG" "$WS_IMG" "$SHELL_APP_IMG" "$WC_IMG" "$TOUCH_IMG" "$PWD_IMG" "$CLEAR_IMG" "$SLEEP_IMG" "$CMP_IMG" "$BLAKE3SUM_IMG" "$FIND_IMG" "$CP_IMG" "$MV_IMG" "$HEAD_IMG" "$TAIL_IMG" "$GREP_IMG" "$TEST_IMG" "$LORE_IMG" "$NETSTAT_IMG" "$SORT_IMG" "$UNIQ_IMG" "$DD_IMG" "$TR_IMG" "$CUT_IMG"; do
    if [ ! -f "$img" ]; then
        echo "错误: 未找到镜像 $img" >&2
        echo "请分别在 crates/sos-kernel 与 crates/sos-services 下构建（见上方 RUSTC 写法）" >&2
        exit 1
    fi
done

# Task J（D48）：hello 包内容以固定 HELLO_LEN（32KiB）提交（assembler 读
# cache VA 固定长度 + 尾部零填充）——flat 镜像必须小于该长度（否则内容截断）。
HELLO_LEN_BYTES=32768
HELLO_SIZE=$(wc -c < "$HELLO_IMG" | tr -d ' ')
if [ "$HELLO_SIZE" -ge "$HELLO_LEN_BYTES" ]; then
    echo "错误: service-hello 镜像 ${HELLO_SIZE} 字节 ≥ ${HELLO_LEN_BYTES}（HELLO_LEN），包内容提交会截断" >&2
    exit 1
fi

# Task FS-1（D51）：vfs 镜像大小校验（VFS_IMAGE_LEN = 0x40000 = 256KiB，
# pm 从 RAM disk 0x8A200000 复制上限字节物化到 MM 池块——超限 = 截断）。
VFS_LEN_BYTES=262144
VFS_SIZE=$(wc -c < "$VFS_IMG" | tr -d ' ')
if [ "$VFS_SIZE" -ge "$VFS_LEN_BYTES" ]; then
    echo "错误: service-vfs 镜像 ${VFS_SIZE} 字节 ≥ ${VFS_LEN_BYTES}（VFS_IMAGE_LEN），运行期物化会截断" >&2
    exit 1
fi

# Task M1（D52）：echo 镜像大小校验（ECHO_LEN = 64KiB——assembler j_prep
# 从 RAM disk 0x8A400000 直读固定长度提交到 store；超限 = 截断）。
ECHO_LEN_BYTES=65536
ECHO_SIZE=$(wc -c < "$ECHO_IMG" | tr -d ' ')
if [ "$ECHO_SIZE" -ge "$ECHO_LEN_BYTES" ]; then
    echo "错误: echo 镜像 ${ECHO_SIZE} 字节 ≥ ${ECHO_LEN_BYTES}（ECHO_LEN），包内容提交会截断" >&2
    exit 1
fi

# BIN-LORE：镜像 ≤ IMAGE_CAP = FS_CONTENT_MAX（STORE_IO 48KiB − 512）。
# 不再打 48KiB cache 槽 / 槽头。顺序与 BIN_APPS 互指。
IMAGE_CAP=48640
BIN_SPECS="\
echo:$ECHO_IMG ls:$LS_IMG cat:$CAT_IMG mkdir:$MKDIR_IMG \
rm:$RM_IMG write:$WRITE_IMG ps:$PS_IMG snapshot:$SNAP_IMG \
rollback:$ROLL_IMG caps:$CAPS_IMG blktest:$BLKT_IMG run:$RUN_IMG \
ws:$WS_IMG shell:$SHELL_APP_IMG wc:$WC_IMG \
touch:$TOUCH_IMG pwd:$PWD_IMG clear:$CLEAR_IMG sleep:$SLEEP_IMG \
cmp:$CMP_IMG blake3sum:$BLAKE3SUM_IMG find:$FIND_IMG cp:$CP_IMG \
mv:$MV_IMG head:$HEAD_IMG tail:$TAIL_IMG \
grep:$GREP_IMG test:$TEST_IMG \
lore:$LORE_IMG netstat:$NETSTAT_IMG \
sort:$SORT_IMG uniq:$UNIQ_IMG \
dd:$DD_IMG tr:$TR_IMG cut:$CUT_IMG"
BIN_COUNT=0
for spec in $BIN_SPECS; do
    name=${spec%%:*}
    img=${spec#*:}
    SIZE=$(wc -c < "$img" | tr -d ' ')
    if [ "$SIZE" -gt "$IMAGE_CAP" ]; then
        echo "错误: $img 镜像 ${SIZE} 字节 > IMAGE_CAP ${IMAGE_CAP}（FS_CONTENT_MAX）" >&2
        exit 1
    fi
    BIN_COUNT=$((BIN_COUNT + 1))
done
if [ "$BIN_COUNT" -ne 35 ]; then
    echo "错误: BIN_SPECS 计数 ${BIN_COUNT} ≠ 35（与 BIN_APPS 互指）" >&2
    exit 1
fi

mkdir -p target
: > "$LOG"

# F2 共享包 cache 区公共内容（装配期载入 0x89000000；word0="SOSC"=0x43534f53、
# word1="0001"=0x31303030——与 hivebase lib.rs SHARED_MAGIC0/1 及 guest_f2b.S
# 校验互指，三处必须一致）。
# Task K（2026-08-15）：offset 0x20（第 32 字节）承载**启动模式字节**——
# 三模式 debug 分级（2026-08-17 三元化）：
# - 'V' = VERIFY（默认，全部测试场景与证据行逐字回归）；
# - 'D' = interactive-debug（应用级 debug：K 噪音 gate 保持 + 命令执行
#   证据行打印，承载现 NORMAL 全判定集）；
# - 'N' = interactive（纯净 NORMAL：零 debug 干扰，仅用户可见输出）。
# 字节位置在文本 "pa<mode>che" 中段：F2 校验只读 word0/word1（offset 0/4），
# 本字节不影响 F2 判定。三读点（内核 rust_main 前 / p1.S/p2.S / service-pm）
# 各在启动时直读一次 VA 0x89000020（cache 区恒等映射）；值非三态一律
# 按 'V' 处理（防御性默认）。
MODE_BYTE="V"
if [ "$MODE" = "interactive" ]; then
    MODE_BYTE="N"
elif [ "$MODE" = "interactive-debug" ]; then
    MODE_BYTE="D"
fi
printf 'SOSC0001ScriptOS shared package ' > target/shared-cache.bin   # 前 32 字节（0x00..0x1F）
printf '%s' "$MODE_BYTE" >> target/shared-cache.bin                   # 模式字节 @ 0x20
printf 'ache v1 (F2)\n' >> target/shared-cache.bin                    # 尾 13 字节（0x21..0x2D）

# W2（A1）：B-clone 区镜像（装配到 HPA 0x8E000000；B workspace 的 G 阶段把
# cache 首块 GPA 0x89000000..0x89200000 改指本区）。内容 = SOSC 数据块复制
# + 模式字节——**'D'**（VERIFY/interactive-debug：B 侧证据行（vfs created
# pid 13/[B]sos/op 6）在 W2 判定仍需要；B 在 'D' 下无场景、证据齐全——
# 内核噪音 gate + pm normal_boot，B 绝不执行 VERIFY 场景链）。**纯净 NORMAL
# （interactive）下写 'N'**——B 与 A 同款纯净静默（零噪音扩展断言覆盖全
# 日志，B 的 'D' 噪音会打破计数；B 常驻背景 workspace 不向用户喷 debug 行）。
# word0/word1 与公共内容一致（B 侧 word0 校验指向 clone——F2 判定等价迁移，
# 见 PLAN Task W A1 与 guest_f2b.S 头注释）。
cp target/shared-cache.bin target/b-clone.bin
B_CLONE_BYTE="D"
if [ "$MODE" = "interactive" ]; then
    B_CLONE_BYTE="N"
fi
printf '%s' "$B_CLONE_BYTE" | dd of=target/b-clone.bin bs=1 seek=32 conv=notrunc 2>/dev/null

# Task I（D46）：wasm 测试模块（手工构造字节，**逐字段注释**；QEMU loader
# 装入共享 cache 区偏移 +0x400000 = 0x89400000，service-exec 经内核共享
# 中间表 U=1 R 只读映射直读装载——「运行期从存储装载程序」数据路径）。
# 功能：import env.print(i32) → 循环 i32.load8_u 打印线性内存 "WASM" 四字符
# （数据段 @0）→ i32 算术 6*7=42 → div_u/rem_u 打印 "42"（共 6 次 print
# syscall 往返）。解释器执行指令数 = 74（service-exec 断言精确值；与
# sos-services src/wasm.rs host 测试 fixture 及 exec_protocol 常量互指，
# 勿单独改一边）。
# 模块结构（webassembly 1.0，131 字节）：
#   00 61 73 6D                 magic \0asm
#   01 00 00 00                 version 1
#   01 08 02 60 01 7F 00 60 00 00
#                               type 段：2 个函数类型——(i32)->() 为 import
#                               print 签名；()->() 为 run 签名
#   02 0D 01 03 65 6E 76 05 70 72 69 6E 74 00 00
#                               import 段：1 个 import——"env"."print"，
#                               kind=func，type 0
#   03 02 01 01                 function 段：1 个定义函数，type 1（()->()）
#   05 03 01 00 01              memory 段：1 个内存，min 1 页（64KiB）
#   07 07 01 03 72 75 6E 00 01  export 段："run" = func idx 1
#   0A 42 01 40 01 01 7F ...    code 段：1 个函数体（64B；locals：1×i32；
#                               指令序列见下）
#   0B 0A 01 00 41 00 0B 04 57 41 53 4D
#                               data 段：1 个数据段 @ i32.const 0 = "WASM"
# code 段指令序列（61 字节）：
#   41 00       i32.const 0
#   21 00       local.set 0（i=0）
#   02 40       block
#   03 40       loop
#   20 00       local.get 0
#   41 04       i32.const 4
#   4F          i32.ge_u（i>=4?）
#   0D 01       br_if 1（真 → 出 block）
#   20 00       local.get 0
#   2D 00 00    i32.load8_u 0(i)（线性内存读字符）
#   10 00       call 0（import print）
#   20 00 41 01 6A 21 00
#               local.get 0; i32.const 1; i32.add; local.set 0（i++）
#   0C 00       br 0（回 loop）
#   0B 0B       end loop; end block
#   41 06 41 07 6C 21 00
#               i32.const 6; i32.const 7; i32.mul（42）; local.set 0
#   20 00 41 0A 6E 41 30 6A 10 00
#               x/10+48 → print（'4'）
#   20 00 41 0A 6F 41 30 6A 10 00
#               x%10+48 → print（'2'）
#   0B          end func
printf '\x00\x61\x73\x6D\x01\x00\x00\x00\x01\x08\x02\x60\x01\x7F\x00\x60\x00\x00\x02\x0D\x01\x03\x65\x6E\x76\x05\x70\x72\x69\x6E\x74\x00\x00\x03\x02\x01\x01\x05\x03\x01\x00\x01\x07\x07\x01\x03\x72\x75\x6E\x00\x01\x0A\x42\x01\x40\x01\x01\x7F\x41\x00\x21\x00\x02\x40\x03\x40\x20\x00\x41\x04\x4F\x0D\x01\x20\x00\x2D\x00\x00\x10\x00\x20\x00\x41\x01\x6A\x21\x00\x0C\x00\x0B\x0B\x41\x06\x41\x07\x6C\x21\x00\x20\x00\x41\x0A\x6E\x41\x30\x6A\x10\x00\x20\x00\x41\x0A\x6F\x41\x30\x6A\x10\x00\x0B\x0B\x0A\x01\x00\x41\x00\x0B\x04\x57\x41\x53\x4D' > target/wasm-app.wasm
WASM_LEN=$(wc -c < target/wasm-app.wasm | tr -d ' ')
if [ "$WASM_LEN" != "131" ]; then
    echo "错误: wasm-app.wasm 长度 ${WASM_LEN}（期望 131），模块生成有误" >&2
    exit 1
fi

# F2：B 区内核镜像 = 同一 sos-kernel 的平铺二进制（sos-kernel 是 ELF；QEMU
# generic loader 对 ELF 忽略 addr 参数、按 program header 地址装载，无法
# 偏移装入 B 区——objcopy -O binary 后字节 0 即链接基址 0x85000000 的内容，
# 装入 HPA 0x87000000 与 B2 hgatp 的偏移映射（GPA 0x85000000..0x87000000 →
# HPA 0x87000000..0x89000000）逐字节对齐，内核代码零改动）
if command -v riscv64-elf-objcopy >/dev/null 2>&1; then
    riscv64-elf-objcopy -O binary ../../target/riscv64gc-unknown-none-elf/release/sos-kernel target/sos-kernel-b.bin
else
    echo "错误: 未找到 riscv64-elf-objcopy（F2 B 区内核平铺镜像需要；Homebrew: brew install riscv64-elf-binutils）" >&2
    exit 1
fi

# Task H（D16）：宿主 echo helper（QEMU socket 后端对端）。QEMU `listen`
# 模式（helper 主动连接、失败循环重试）——先于 QEMU 启动；QEMU 结束后
# 终止并打印其日志。
if ! command -v python3 >/dev/null 2>&1; then
    echo "错误: 未找到 python3（Task H 宿主 echo helper 需要）" >&2
    exit 1
fi
NET_ECHO_LOG="target/net-echo.log"
: > "$NET_ECHO_LOG"
ECHO_PID=
TAIL_PID=
QEMU_PID=
TIMER_PID=
INJECT_PID=
INPUT_DIR=
INPUT_FIFO=
stop_owned_child() {
    owned_pid=$1
    [ -n "$owned_pid" ] || return 0
    if owned_child_is_running "$owned_pid"; then
        kill "$owned_pid" 2>/dev/null || :
    fi
    wait "$owned_pid" 2>/dev/null || :
}
owned_child_is_running() {
    owned_pid=$1
    [ -n "$owned_pid" ] || return 1
    case "
$(jobs -pr)
" in
        *"
$owned_pid
"*) return 0 ;;
        *) return 1 ;;
    esac
}
stop_owned_qemu() {
    [ -n "$QEMU_PID" ] || return 0
    if owned_child_is_running "$QEMU_PID"; then
        kill -TERM "$QEMU_PID" 2>/dev/null || :
        kill -KILL "$QEMU_PID" 2>/dev/null || :
    fi
    wait "$QEMU_PID" 2>/dev/null || :
}
cleanup_owned_children() {
    trap - 0 HUP INT TERM USR1
    stop_owned_child "$TIMER_PID"
    stop_owned_qemu
    stop_owned_child "$INJECT_PID"
    stop_owned_child "$TAIL_PID"
    stop_owned_child "$ECHO_PID"
    if [ -n "$INPUT_DIR" ]; then
        [ ! -e "$INPUT_FIFO" ] || rm -f "$INPUT_FIFO"
        rmdir "$INPUT_DIR" 2>/dev/null || :
    fi
}
trap cleanup_owned_children 0
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
python3 net_echo.py 2>> "$NET_ECHO_LOG" &
ECHO_PID=$!

echo "启动真实启动链: QEMU BootROM -> RustSBI Prototyper (rustsbi 0.4.1, M) -> boot(HS)..."
echo "固件: $FW"
echo "内核: $ELF"
echo "服务镜像: PM 0x86C00000, P3 0x86E00000, MM 0x8F600000, IPC-REG 0x8F800000, STORE 0x86200000, CLIENT-STORE 0x86400000, ASSEMBLER 0x86600000"
echo "F2: B 区镜像 = 内核平铺 + 内核装配域（pm/mm/ipc-reg/store/assembler）装到 0x87000000 起偏移（+0x02000000），共享 cache 0x89000000（R|X 只读）"
echo "W2: B workspace = ws 1 真实内核（NORMAL；VERIFY 为 F2 探针 + SRST 收口相位 boot）；B-clone 0x8E000000（cache 首块改指，模式字节 'N'）+ B-ramdisk 0x8C000000（vfs 镜像 0x8C200000，32MiB per-workspace 数据面）"
echo "I: 执行器映像 cache+0x200000 = 0x89200000（运行期 process_create 装载），wasm 模块 cache+0x400000 = 0x89400000"
echo "J: shell 映像 cache+0x600000 = 0x89600000（运行期 process_create 装载，R|X），hello 包内容 cache+0x800000 = 0x89800000（assembler 提交到 store）"
echo "J4: blk 映像 cache+0xA00000 = 0x89A00000（运行期 process_create 装载，R|X，D50）；RAM disk 0x8A000000..0x8C000000（32MiB，A guest G 阶段 RW + 内核 VS 根 U=1 RW）"
echo "FS-1: vfs 镜像装入 RAM disk 0x8A200000（blktest 仅用块 42 无冲突；pm 运行期复制进 MM 池块后 process_create RWX——运行期从存储装载程序 + RAM disk 数据面组合，D51）"
echo "M1: echo 命令 app 镜像装入 RAM disk 0x8A400000（assembler j_prep 直读提交 store；argv ABI 命令 app，D52）"

# FS-FAT-W + BIN-LORE：测试文件在宿主 fat-test/；命令镜像进 fat-root/bin/。
# vvfat 直挂 virtio = ~500MiB MBR 盘，按扇区 IPC 扫 FAT 楔死 VERIFY，不用。
# fatimg --from-dir 打进 64MiB FAT32 raw（superfloppy，含 /bin/<name>）。
# 可覆盖：FAT_TEST_DIR=… DISK_IMG=…
: "${FAT_TEST_DIR:=fat-test}"
: "${DISK_IMG:=target/disk.img}"
FATIMG=""
for c in ../../target/release/fatimg ../../target/debug/fatimg; do
    if [ -x "$c" ]; then
        FATIMG="$c"
        break
    fi
done
if [ -z "$FATIMG" ]; then
    echo "错误: 未找到 fatimg（cargo build -p fs --features fatimg --bin fatimg）" >&2
    exit 1
fi
if [ ! -d "$FAT_TEST_DIR" ]; then
    echo "错误: 未找到测试目录 $FAT_TEST_DIR" >&2
    exit 1
fi
FAT_ROOT=target/fat-root
rm -rf "$FAT_ROOT"
mkdir -p "$FAT_ROOT/bin"
# Test files (README / LFN) then overlay BIN_APPS images at bin/<name>.
for f in "$FAT_TEST_DIR"/*; do
    [ -f "$f" ] || continue
    base=$(basename "$f")
    case "$base" in .*) continue ;; esac
    cp "$f" "$FAT_ROOT/"
done
for spec in $BIN_SPECS; do
    name=${spec%%:*}
    img=${spec#*:}
    cp "$img" "$FAT_ROOT/bin/$name"
done
"$FATIMG" --from-dir "$FAT_ROOT" "$DISK_IMG"
echo "FS-FAT: virtio-blk raw $DISK_IMG from host $FAT_TEST_DIR + /bin ($BIN_COUNT apps) (device after virtio-net)"

VFS_FLAT="../../target/riscv64gc-unknown-none-elf/release/service-vfs"
if [ -f "$VFS_FLAT" ]; then
    VFS_SZ=$(wc -c < "$VFS_FLAT" | tr -d ' ')
    echo "FS-FAT: service-vfs flat ${VFS_SZ}B (budget 180KiB unicode-off / hard 256KiB)"
    if [ "$VFS_SZ" -gt 262144 ]; then
        echo "错误: service-vfs ${VFS_SZ} > VFS_IMAGE_LEN 256KiB" >&2
        exit 1
    fi
    if [ "$VFS_SZ" -gt 184320 ]; then
        echo "错误: service-vfs ${VFS_SZ} > 180KiB（开 unicode 前门）" >&2
        exit 1
    fi
fi

# QEMU 命令行：验证/交互两模式共享（勿复制维护——交互模式同一参数集）。
# 参数不含空格/通配符，展开依赖 word-splitting；若未来路径引入空格，
# 须改为逐参数写入两处调用。
QEMU_CMD="qemu-system-riscv64 \
    -M virt \
    -cpu rv64 \
    -m 256M \
    -nographic \
    -bios $FW \
    -kernel $ELF \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/sos-kernel,addr=0x85000000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-pm,addr=0x86C00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/client-test,addr=0x86E00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-mm,addr=0x8F600000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-ipc-reg,addr=0x8F800000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-store,addr=0x86200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/client-store,addr=0x86400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-assembler,addr=0x86600000 \
    -device loader,file=target/sos-kernel-b.bin,addr=0x87000000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-mm,addr=0x8FA00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-ipc-reg,addr=0x8FC00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-store,addr=0x88200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-assembler,addr=0x88600000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-pm,addr=0x88C00000 \
    -device loader,file=target/shared-cache.bin,addr=0x89000000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-exec,addr=0x89200000 \
    -device loader,file=target/wasm-app.wasm,addr=0x89400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-shell,addr=0x89600000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-hello,addr=0x89800000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-blk,addr=0x89A00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-net,addr=0x89C00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/net-test,addr=0x89E00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-vfs,addr=0x8A200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-vfs,addr=0x8C200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/echo,addr=0x8A400000 \
    -device loader,file=target/b-clone.bin,addr=0x8E000000 \
    -netdev socket,id=n1,listen=:18001 \
    -device virtio-net-device,netdev=n1 \
    -drive if=none,file=$DISK_IMG,format=raw,id=fatdisk \
    -device virtio-blk-device,drive=fatdisk"

# 交互模式（./run.sh interactive / interactive-debug）= Task K NORMAL 启动
# 形态（三模式 debug 分级 2026-08-17）：与验证模式同一构建检查/镜像装配/
# echo helper 生命周期/QEMU 命令行；shared-cache.bin 模式字节在上方生成处
# 写入——interactive = 'N'（纯净 NORMAL：零 debug 噪音，仅用户可见输出）、
# interactive-debug = 'D'（应用级 debug：命令执行证据行保留，承载现 NORMAL
# 全判定集）。系统服务安静启动直达 shell（无演示进程输出、无场景自驱、
# 内核抑制噪音日志）。仅输入侧不做注入管道（QEMU stdin 直接继承终端或
# 宿主管道，键盘直通 UART）。输出仍落盘 $LOG；另起 tail -f 把日志实时
# 回显终端（人工使用必需）。交互模式不设 180s 兜底超时：人工会话时长不定，
# 结束 = 用户敲 exit（级联收口 → SRST，退出码 0）或 Ctrl-C/kill（QEMU 非 0，
# 报错说明）。管道验证（CI）：宿主以 sleep 节奏向 stdin 注入命令序列
# （每条 < 16 字节——UART RX FIFO 16B 不溢出），提示符 "sos:/>" 出现后
# 开始注入。
if [ "$MODE" = "interactive" ] || [ "$MODE" = "interactive-debug" ]; then
    if [ "$MODE" = "interactive" ]; then
        echo "纯净 NORMAL 模式（'N'）: 零 debug 噪音——仅提示符/命令输出/banner 可见；敲 exit → 全链级联 → SRST → QEMU 退出码 0"
    else
        echo "interactive-debug 模式（'D'）: 应用级 debug——命令执行证据行打印（exec 链/退出与死亡转换行）；判定 = 现 NORMAL 全判定集；敲 exit → 全链级联 → SRST → QEMU 退出码 0"
    fi
    # 后台命令默认 stdin=/dev/null；显式复制本轮 stdin 给 QEMU，保持
    # 终端/管道到 UART 的直通，并让本脚本持有可等待的 QEMU child 身份。
    tail -f "$LOG" &
    TAIL_PID=$!
    exec 3<&0
    $QEMU_CMD <&3 > "$LOG" 2>&1 &
    QEMU_PID=$!
    exec 3<&-
    wait "$QEMU_PID"
    QEMU_STATUS=$?
    QEMU_PID=
    stop_owned_child "$TAIL_PID"
    TAIL_PID=
    # Task H：QEMU 结束后终止 echo helper（生命周期与验证模式一致）
    stop_owned_child "$ECHO_PID"
    ECHO_PID=
    if [ "$QEMU_STATUS" -ne 0 ]; then
        echo "" >&2
        echo "错误: QEMU 退出码 ${QEMU_STATUS}（交互模式期望 0 = shell exit → 级联收口 → SRST 正常关机；非 0 = QEMU 被 kill/异常退出）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- interactive-debug（'D'）：承载现 NORMAL 全判定集（整段迁移零文案
    # 改动——Task K/FS-1/M1/M2/N1/N2/N3/W1/W2 判定锚点与错误文案逐字不动；
    # 本 if 与块尾 fi 是唯一新增包裹行）----
    if [ "$MODE" = "interactive-debug" ]; then
    # ---- Task K（NORMAL）判定三条：提示符出现 + 零洪水行 + shell exit 级联 ----
    # M3（2026-08-16）：提示符带 cwd（boot 后 cwd = / → "sos:/>"）。
    if ! grep -qF "sos:/>" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 shell 提示符 'sos:/>'，NORMAL 模式未进入交互状态" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-1 ram:" "$LOG" || ! grep -qF "(256 MiB) via " "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-1 ram: … (256 MiB)'，Task PT-1（发现硬件 RAM）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-2 frames:" "$LOG" || ! grep -qF "128 total" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-2 frames: … 128 total'，Task PT-2（HPA 帧池）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-3 pool:" "$LOG" || ! grep -qF "(count restored)" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-3 pool: … (count restored)'，Task PT-3（帧池取还）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-3 pte:" "$LOG" || ! grep -qF "(scatter leaf ok)" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-3 pte: … (scatter leaf ok)'，Task PT-3（散帧叶）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-4 slab:" "$LOG" || ! grep -qF "64 groups" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-4 slab: … 64 groups'，Task PT-4（页表帧 slab）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] PT-5: map_block a2 is GPA" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] PT-5: map_block a2 is GPA'，Task PT-5（内核/MM GPA）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if grep -qE "out of memory|heap exhausted|allocation failed" "$LOG"; then
        echo "" >&2
        echo "错误: 日志出现堆 OOM（MEM-8 1MiB page heap 在 'D' 会话不得耗尽）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # 零洪水断言：内核噪音类在 NORMAL 下被源头抑制（非日志过滤——内核
    # gate 在输出点），任何残留行都意味着 gate 漏网或演示进程泄漏。
    # "1111/2222" 排除 MM 区块表位图行（"block table free=01111111" 的
    # 连续 1 位是合法启动行，非 P1/P2 演示输出）——F2 轮转可能把该行
    # 切在任意字节处，故按 "free="/"1=free"/"=free" 三种片段形态排除
    # （含未切行）。
    FLOOD=$(grep -E "\[sos-kernel\] timer tick|\[sos-kernel\] IPC: send .*queued|woken by message from|empty queue -> Blocked|\[sos-kernel\] IPC pool reclaimed|recv <- message from|\[sos-kernel\] IPC queue of|1111|2222" "$LOG" | grep -vcE "free=|1=free|=free")
    if [ "$FLOOD" -ne 0 ]; then
        echo "" >&2
        echo "错误: NORMAL 模式洪水行计数 = ${FLOOD}（期望 0 = 零 timer tick/1111/2222/IPC 噪音；源头抑制失效）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi

    # ---- F2 轮转切行碎片归一化（FS-1/M2/W1 判定用）----
    # 证据行可在任意字节处被切成两片：抢占源 = HS（[hivebase] 行）、
    # guest B2（[guest-B2] 行）、W1 动态 guest（[guest-W] 行——`ws create`
    # 后 W2 加入轮转、其 boot 行可切分其它证据行）、guest A 内核的错误
    # 路径行（[sos-kernel] 的 IPC InvalidPid 等——错误保留面，交互期探针
    # 噪声）——抢占方整行打印、自身不被切。删除前缀行 + 拼接即复原被切
    # 行。镜像布局变化会移动切点（实测：/bin 打包使 vfs created 行切点
    # 漂移），存在性判定一律经归一化流重查（锚点与判定语义不变，仅容忍
    # 碎片）。[sos-kernel] 行仅剔除协议/探针噪音（IPC/process_exit/map
    # 等），death:/fatal: 死亡记录保留面不剔（"death: pid 13 (VFS), watcher
    # none" 判定锚点）；被切行的碎片经拼接复原（碎片行含 death:/fatal:
    # 子串时同样保留）。
    # **W2（2026-08-17）嵌入式切分修复**：轮转行可**嵌入**guest 行的
    # 同一物理行内（HS putstr 打断 guest putstr 中途，行尾衔接——awk
    # 行首剥离看不到），B workspace 常驻后暴露频率升至全期——先以 sed
    # 剥离 rotate 行的精确文案（行首与嵌入同款处理），再走既有前缀
    # 剔除。rotate 文案 = "[hivebase] rotate: entering guest <名>: hgatp
    # = 0x…, hvip = 0x… (per-guest restore)"（guest 名无空格）。
    LOG_FLAT=$(sed -E 's/\[hivebase\] rotate: entering guest [^:]+: hgatp = 0x[0-9a-f]+, hvip = 0x[0-9a-f]+ \(per-guest restore\)//g' "$LOG" | awk '!/^\[hivebase\]/ && !/^\[guest-B2\]/ && !/^\[guest-W\]/ && !(/^\[sos-kernel\]/ && $0 !~ /death:|fatal:/)' | tr -d '\n')

    # 双锚点存在性判定（单次切分容错）：证据行可被轮转在任意字节处切分、
    # 中间夹入完整其它行（含其它服务行——实测 vfs boot 行夹入 pm vfs
    # created 行两片之间）；一对分列行首/行尾的锚点同时命中 = 行存在
    # （单个切分点至多破坏其一）。
    check_line() {
        # -Fe：锚点以 "-" 开头（如 "-> pid 5 …"）时 -F 会把其当选项——
        # 一律经 -e 显式声明 pattern。**OR 语义**：单次切分点至多落入
        # 一个锚点（两锚点分列行首/行尾、互不重叠）——另一锚点完整命中
        # 即证明该行打印过；锚点均取行内唯一子串（防跨行误匹配）。
        printf '%s' "$LOG_FLAT" | grep -qFe "$1" || printf '%s' "$LOG_FLAT" | grep -qFe "$2"
    }

    # Task K 判定（迁至归一化流 + 双锚点——长行切分容错）：shell exit
    # 级联收口（exit protocol pid 10: exit granted）。
    if ! check_line "exit protocol pid 10" "pid 10: exit granted"; then
        echo "" >&2
        echo "错误: 日志中未找到 'exit protocol pid 10: exit granted'，NORMAL 退出级联未收口" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- FS-1（D51）NORMAL 判定：vfs 服务启动/授权/文件命令/关断级联 ----
    if ! check_line "[sos-services] service-pm: FS vfs service" "created pid 13 (image materialized"; then
        echo "" >&2
        echo "错误: 日志中未找到 'FS vfs service created pid 13'，FS-1（NORMAL vfs 创建——6 filler 占位后确定性落 slot 13，net 不常驻）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "service-vfs: boot at VA 0x40000000" "no separate MM block, D51/D52)"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[sos-services] service-vfs: boot'，FS-1（NORMAL vfs 服务 boot）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "service-vfs: registered provider 'vfs '" "unified key space, D42)"; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 注册行（pid 13），FS-1（NORMAL D42 统一键空间条目）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "cap grant FS_READ|FS_WRITE" "timeboxed rdtime deadline)"; then
        echo "" >&2
        echo "错误: 日志中未找到 shell 的 FS_READ|FS_WRITE 授权行，FS-1（NORMAL 文件命令 + snapshot/rollback 经 vfs 的权限来源）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] apps-shell: cd -> ok (cwd = /tmp)"; then
        echo "" >&2
        echo "错误: 日志中未找到 'apps-shell: cd -> ok (cwd = /tmp)'，FS-1/D54（NORMAL cd 经 vfs STAT 校验 + cwd 状态更新——委托行前缀迁 apps-shell）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-vfs: mkdir /tmp/demo -> ok (tmpfs)"; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 的 tmpfs mkdir 行，FS-1（NORMAL mkdir 相对路径解析 → 绝对路径 → vfs）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-vfs: write /tmp/note.txt -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 的 tmpfs write 行，FS-1（NORMAL write 内容经共享块数据面）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-vfs: read /tmp/note.txt -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 的 tmpfs read 行，FS-1（NORMAL cat 内容经共享块数据面读回）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-vfs: rm /tmp/note.txt -> ok (tmpfs)"; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 的 tmpfs rm 行，FS-1（NORMAL rm 结构化删除）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-vfs: ls /tmp -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 vfs 的 tmpfs ls 行，FS-1（NORMAL ls 目录列举）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # Task M5（D55）：wc 四证据（-l / -c / 未知选项 / ENOENT）计数恰 1。
    WC_L=$(printf '%s' "$LOG_FLAT" | grep -cF "wc /tmp/note.txt -> 0 lines")
    if [ "$WC_L" -ne 1 ]; then
        echo "" >&2
        echo "错误: wc -l 证据行计数 = ${WC_L}（期望 1 = 'wc /tmp/note.txt -> 0 lines'），Task M5（D55 wc -l）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    WC_C=$(printf '%s' "$LOG_FLAT" | grep -cF "wc /tmp/note.txt -> 5 bytes")
    if [ "$WC_C" -ne 1 ]; then
        echo "" >&2
        echo "错误: wc -c 证据行计数 = ${WC_C}（期望 1 = 'wc /tmp/note.txt -> 5 bytes'），Task M5（D55 wc -c）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    WC_X=$(printf '%s' "$LOG_FLAT" | grep -cF "wc: unknown option -x")
    if [ "$WC_X" -ne 1 ]; then
        echo "" >&2
        echo "错误: wc 未知选项证据行计数 = ${WC_X}（期望 1），Task M5（D55 wc -x 负向）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    WC_E=$(printf '%s' "$LOG_FLAT" | grep -cF "wc /nosuchfile -> ENOENT")
    if [ "$WC_E" -ne 1 ]; then
        echo "" >&2
        echo "错误: wc ENOENT 证据行计数 = ${WC_E}（期望 1），Task M5（D55 wc /nosuchfile 负向）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # RESULT-1：echo hi → last_status 0；wc 失败路径 → last_status 1。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "last_status 0"; then
        echo "" >&2
        echo "错误: 日志中未找到 'last_status 0'，Task RESULT-1（echo 成功退出码）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "last_status 1"; then
        echo "" >&2
        echo "错误: 日志中未找到 'last_status 1'，Task RESULT-1（wc ENOENT/usage 失败退出码）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "wc [-c|-l] <path>"; then
        echo "" >&2
        echo "错误: 日志中未找到 help 含 'wc [-c|-l] <path>'，Task M5（D55 help 分组）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # Task M6：P0 命令证据行（计数恰 1；注入见 normal_retry.sh wc 块之后）。
    TOUCH_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "touch /tmp/t -> ok")
    if [ "$TOUCH_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: touch 证据行计数 = ${TOUCH_OK}（期望 1 = 'touch /tmp/t -> ok'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    PWD_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "pwd -> /tmp")
    if [ "$PWD_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: pwd 证据行计数 = ${PWD_OK}（期望 1 = 'pwd -> /tmp'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    CLEAR_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "clear -> ok")
    if [ "$CLEAR_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: clear 证据行计数 = ${CLEAR_OK}（期望 1 = 'clear -> ok'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    SLEEP_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "sleep 0 -> ok")
    if [ "$SLEEP_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: sleep 证据行计数 = ${SLEEP_OK}（期望 1 = 'sleep 0 -> ok'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    CMP_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "cmp /tmp/note.txt /tmp/note.txt -> identical")
    if [ "$CMP_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: cmp 证据行计数 = ${CMP_OK}（期望 1 = identical），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    B3_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "blake3sum /tmp/note.txt -> ")
    if [ "$B3_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: blake3sum 证据行计数 = ${B3_OK}（期望 1），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    FIND_HIT=$(printf '%s' "$LOG_FLAT" | grep -cF "find: /tmp/t")
    if [ "$FIND_HIT" -ne 1 ]; then
        echo "" >&2
        echo "错误: find 命中行计数 = ${FIND_HIT}（期望 1 = 'find: /tmp/t'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # HIST-2：`/tmp/.history` 名含 `t`（find 子串语义）→ 3 = note.txt + t + .history
    FIND_SUM=$(printf '%s' "$LOG_FLAT" | grep -cF "find /tmp -> 3 matches")
    if [ "$FIND_SUM" -ne 1 ]; then
        echo "" >&2
        echo "错误: find 摘要行计数 = ${FIND_SUM}（期望 1 = 'find /tmp -> 3 matches'，含 HIST-2 .history），Task M6/HIST-2 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "find: /tmp/rd/f"; then
        echo "" >&2
        echo "错误: 日志中未找到 'find: /tmp/rd/f'，Task FIND-1（-newer）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "find /tmp/rd -> 1 matches"; then
        echo "" >&2
        echo "错误: 日志中未找到 'find /tmp/rd -> 1 matches'，Task FIND-1（-newer）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    CP_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "cp /tmp/t /tmp/u -> ok")
    if [ "$CP_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: cp 证据行计数 = ${CP_OK}（期望 1），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    MV_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "mv /tmp/u /tmp/v -> ok")
    if [ "$MV_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: mv 证据行计数 = ${MV_OK}（期望 1），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    RMR_OK=$(printf '%s' "$LOG_FLAT" | grep -cF "rm -r /tmp/rd -> ok")
    if [ "$RMR_OK" -ne 1 ]; then
        echo "" >&2
        echo "错误: rm -r 证据行计数 = ${RMR_OK}（期望 1 = 'rm -r /tmp/rd -> ok'），Task M6 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ENV-1：export / printenv / $VAR 展开（唯一值 envok1，不扰动 echo hi 计数）。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "export ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 'export ok'，Task ENV-1（export 内建）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "echo: argc=1 argv[1]=envok1"; then
        echo "" >&2
        echo "错误: 日志中未找到 'echo: argc=1 argv[1]=envok1'，Task ENV-1（\$VAR 展开）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # PIPE-1：> 重定向 + | 顺序交接。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "echo: argc=1 argv[1]=redir"; then
        echo "" >&2
        echo "错误: 日志中未找到 'echo: argc=1 argv[1]=redir'，Task PIPE-1（> /tmp/o + cat）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "cat /tmp/o -> 27 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'cat /tmp/o -> 27 bytes'，Task PIPE-1（重定向内容长度）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "wc /tmp/.pipe -> 1 lines"; then
        echo "" >&2
        echo "错误: 日志中未找到 'wc /tmp/.pipe -> 1 lines'，Task PIPE-1（echo | wc -l）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # M8-1：head/tail FS-2 部分读 + 行切片。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "head /tmp/note.txt -> 2 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'head /tmp/note.txt -> 2 bytes'，Task M8-1（head -c）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "tail /tmp/note.txt -> 3 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'tail /tmp/note.txt -> 3 bytes'，Task M8-1（tail -c）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    HEAD5=$(printf '%s' "$LOG_FLAT" | grep -cF "head /tmp/note.txt -> 5 bytes")
    if [ "$HEAD5" -ne 1 ]; then
        echo "" >&2
        echo "错误: 'head /tmp/note.txt -> 5 bytes' 计数 = ${HEAD5}（期望 1 = head -n 1），Task M8-1 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "head: unknown option -x"; then
        echo "" >&2
        echo "错误: 日志中未找到 'head: unknown option -x'，Task M8-1 负向验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "head /nosuchfile -> ENOENT"; then
        echo "" >&2
        echo "错误: 日志中未找到 'head /nosuchfile -> ENOENT'，Task M8-1 ENOENT 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "f 5 note.txt"; then
        echo "" >&2
        echo "错误: 日志中未找到 'f 5 note.txt'，Task M8-2（ls -l STAT size）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qE "f 5 note.txt @[1-9]"; then
        echo "" >&2
        echo "错误: 日志中未找到 'f 5 note.txt @<nonzero>'，Task CLOCK-1b（tmpfs mtime）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "ls -l /tmp -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 'ls -l /tmp -> '，Task M8-2 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qE "d 0 bin @[1-9]"; then
        echo "" >&2
        echo "错误: 日志中未找到 'd 0 bin @<nonzero>'，Task CLOCK-2（lorefs 树 mtime）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "ls -l / -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 'ls -l / -> '，Task CLOCK-2 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "grep ell /tmp/note.txt -> 1 matches"; then
        echo "" >&2
        echo "错误: 日志中未找到 'grep ell /tmp/note.txt -> 1 matches'，Task M8-3 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "grep piped /tmp/.pipe -> 1 matches"; then
        echo "" >&2
        echo "错误: 日志中未找到 'grep piped /tmp/.pipe -> 1 matches'，Task M8-3（管道交接）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "test -f /tmp/note.txt -> 0"; then
        echo "" >&2
        echo "错误: 日志中未找到 'test -f /tmp/note.txt -> 0'，Task M8-3 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "test -f /nosuchfile -> 1"; then
        echo "" >&2
        echo "错误: 日志中未找到 'test -f /nosuchfile -> 1'，Task M8-3 负向验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "test hello = hello -> 0"; then
        echo "" >&2
        echo "错误: 日志中未找到 'test hello = hello -> 0'，Task M8-3 字符串相等验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "lore status -> / = lorefs, /tmp = tmpfs"; then
        echo "" >&2
        echo "错误: 日志中未找到 'lore status -> / = lorefs, /tmp = tmpfs'，Task M7 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "/disk = fatfs"; then
        echo "" >&2
        echo "错误: 日志中未找到 '/disk = fatfs'，Task FS-FAT（lore status 名字列表）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "ScriptOS /disk FAT32 sample"; then
        echo "" >&2
        echo "错误: 日志中未找到 /disk/README.TXT 内容，Task FS-FAT 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "write /disk/x -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 write /disk/x，Task FS-FAT-W（guest FAT 写）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "cat /disk/x -> 1 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 cat /disk/x -> 1 bytes，Task FS-FAT-W 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "lore log main -> tip seq"; then
        echo "" >&2
        echo "错误: 日志中未找到 'lore log main -> tip seq'，Task M7（store branch-tip）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "lore checkout main -> ok (branch switched)"; then
        echo "" >&2
        echo "错误: 日志中未找到 'lore checkout main -> ok'，Task M7 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "netstat -> not running"; then
        echo "" >&2
        echo "错误: 日志中未找到 'netstat -> not running'，Task M7（net 按需未常驻）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "sort /tmp/note.txt -> 1 lines"; then
        echo "" >&2
        echo "错误: 日志中未找到 'sort /tmp/note.txt -> 1 lines'，Task M8-4 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "sort /tmp/.pipe -> 1 lines"; then
        echo "" >&2
        echo "错误: 日志中未找到 'sort /tmp/.pipe -> 1 lines'，Task M8-4（管道交接）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "uniq /tmp/dup.txt -> 1 lines"; then
        echo "" >&2
        echo "错误: 日志中未找到 'uniq /tmp/dup.txt -> 1 lines'，Task M8-4（相邻去重）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "dd if=/tmp/note.txt of=/tmp/d.out -> 5 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'dd if=/tmp/note.txt of=/tmp/d.out -> 5 bytes'，Task M8-5 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "tr ac xz /tmp/tr.in -> 3 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'tr ac xz /tmp/tr.in -> 3 bytes'，Task M8-6（tr）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "cut /tmp/cut.in -> 1 lines"; then
        echo "" >&2
        echo "错误: 日志中未找到 'cut /tmp/cut.in -> 1 lines'，Task M8-6（cut）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-store: branch create s1 -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 store 分支创建行，FS-1（NORMAL snapshot s1 经 vfs → store 分支操作）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-store: branch switch main -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 store 分支切换行，FS-1（NORMAL rollback main 经 vfs → store 分支操作）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # Task M2（D52）判定等价迁移（2026-08-16）：caps/blktest 的客户端侧
    # 证据行自 shell 内建迁至 /bin 命令 app 输出（旧行「service-shell:
    # caps 10 -> ...」随 NORMAL 内建分流消失；shell pid 10 仍为查询目标）。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "caps 10 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)"; then
        echo "" >&2
        echo "错误: 日志中未找到 app-caps 权限行（含 FS_READ/FS_WRITE——NORMAL 授权如实展示），FS-1/M2（caps 判定等价迁移 → /bin/caps 查询行）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "blktest -> read/write roundtrip byte-exact"; then
        echo "" >&2
        echo "错误: 日志中未找到 app-blktest 往返校验行，FS-1/M2（blktest 判定等价迁移 → /bin/blktest 行）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "[sos-services] service-pm: ps: pid 13 (vfs) running"; then
        echo "" >&2
        echo "错误: 日志中未找到 ps 的 vfs 条目行，FS-1（NORMAL ps 静态知识面清单含 vfs）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "[sos-services] service-pm: exit protocol pid 13" "exit granted (kernel exit follows)"; then
        echo "" >&2
        echo "错误: 日志中未找到 'exit protocol pid 13: exit granted'，FS-1（NORMAL 关断级联 vfs 步）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "death: pid 13" "(VFS), watcher none"; then
        echo "" >&2
        echo "错误: 日志中未找到 'death: pid 13 (VFS), watcher none'，FS-1（NORMAL vfs 协议退出无死亡记录）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task N1（服务级 NORMAL 静默）三行断言：run hello 全程 = 命令回显 +
    # HELLO 应用输出 + 提示符。窗口 = 回显行（含 "run hello"、不含 "echo"、
    # 且非 [sos-services] 前缀——shell 回显是原样字符；"echo" 排除防
    # `echo run hello` 类文本误匹配）之后、下一个 **A 的**提示符行
    # （行首 "[A]sos:"——W2 起 NORMAL 提示符带 workspace 身份前缀 [A]/[B]；
    # 首窗在 A 的 run hello 后收口、awk exit——B 侧后续 run hello 不进入
    # 本窗口）为止。断言三项：① 窗口内
    # [sos-services] 协议步骤行 = 0（quiet() 源头抑制，非日志过滤——任何
    # 漏网服务行即失败）；② HELLO 行恰 1；③ 提示符已出现（= 回显 +
    # HELLO + 提示符三行）。内核/hivebase/guest 行（process_exit/death/
    # IPC err——保留语义）与 F2 轮转切行碎片不参与计数（Task K 洪水判定
    # 同款前缀排除风格）。
    RUN_HELLO_WINDOW=$(awk '
        BEGIN { svc = 0; hello = 0; prompt = 0 }
        !in_win && /run hello/ && $0 !~ /echo/ && $0 !~ /^\[sos-services\]/ { in_win = 1; next }
        in_win && /HELLO/ { hello++; next }
        in_win && /^\[A\]sos:/ { prompt = 1; exit }
        # RESULT-1：last_status 是 'D' 用户可见证据行（clean gate），不是
        # quiet() 应抑制的协议步骤。
        in_win && /^\[sos-services\]/ && $0 !~ /last_status / { svc++ }
        END {
            if (!prompt) { print "NO_PROMPT"; exit }
            if (hello != 1) { print "BAD_HELLO"; exit }
            print svc
        }
    ' "$LOG")
    if [ "$RUN_HELLO_WINDOW" != "0" ]; then
        echo "" >&2
        echo "错误: run hello 窗口断言失败 = ${RUN_HELLO_WINDOW}（期望 0 = 窗口内 [sos-services] 协议步骤行全静默；NO_PROMPT/BAD_HELLO = 窗口未成立或 HELLO 行数异常），Task N1（服务级 NORMAL 静默：run hello 全程 = 命令回显 + HELLO 输出 + 提示符三行）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task M1（D52）argv ABI 判定：负向 `run echo`（零 argv → argc=0
    # 结构化行）+ 正向 `run echo hello world`（echo 逐字节回显 argv——
    # 禁止硬编码，证据行由 argv 产生；计数恰 1 证明来自注入序列而非
    # 他处误匹配）----
    ECHO_ARGV0=$(printf '%s' "$LOG_FLAT" | grep -cF "echo: argc=0")
    if [ "$ECHO_ARGV0" -ne 1 ]; then
        echo "" >&2
        echo "错误: 'echo: argc=0' 行计数 = ${ECHO_ARGV0}（期望 1 = run echo 零 argv → 结构化 argc=0 行），Task M1（argv ABI 负向）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    ECHO_ARGV=$(printf '%s' "$LOG_FLAT" | grep -cF "echo: argc=2 argv[1]=hello argv[2]=world")
    if [ "$ECHO_ARGV" -ne 1 ]; then
        echo "" >&2
        echo "错误: echo argv 证据行计数 = ${ECHO_ARGV}（期望 1 = run echo hello world → 'echo: argc=2 argv[1]=hello argv[2]=world'——echo 输出由 argv 逐字节产生，禁止硬编码），Task M1（D52 argv ABI 透传）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task M2（D52）/bin 命令族 + PATH + exec 判定 ----
    # ① /bin 填充证据（NORMAL boot，vfs GO 之后——14 命令经 vfs WRITE
    #    进 lorefs CoW 树；M2 12 + W1 ws + D54 shell）。
    if ! check_line "FS /bin populated: 35 commands" "via vfs WRITE -> lorefs CoW tree"; then
        echo "" >&2
        echo "错误: 日志中未找到 'FS /bin populated: 35 commands'，Task BIN-LORE（/bin 填充——READ /disk/bin → vfs WRITE → lorefs 树）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ①′ boot shell exec 证据（'D' 打印——AD-2 链，pid 10 固定）。
    if ! check_line "NORMAL boot shell: exec /bin/shell" "-> pid 10 (vfs READ->block"; then
        echo "" >&2
        echo "错误: 日志中未找到 'NORMAL boot shell: exec /bin/shell -> pid 10'，Task Shell-app（AD-2 boot exec 链）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ② exec 全链证据行（pm 侧：vfs READ → 块 → create → argv → W-map →
    #    GO；/bin/run 除外——其 exec 行落在 run hello 三行断言窗口内）。
    if ! check_line "[sos-services] service-pm: exec /bin/ls" "-> pid 5 (vfs STAT->READ"; then
        echo "" >&2
        echo "错误: 日志中未找到 'exec /bin/ls -> pid 5'，Task M2（命令族 exec 链——首个空闲槽 5 串行复用）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "[sos-services] service-pm: exec /bin/echo" "-> pid 5 (vfs STAT->READ"; then
        echo "" >&2
        echo "错误: 日志中未找到 'exec /bin/echo -> pid 5'，Task M2（echo 经 /bin PATH exec）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③ 命令族 app 证据行（判定等价迁移——旧 shell 内建行 → app 输出；
    #    路径参数已由 shell 解析为绝对路径 = cwd 拼接证据）。
    # **W2 计数迁移**：B 侧命令族（switch 1 之后）同样注入 `echo hi`（B 的
    # /bin/echo exec 链）→ 期望 1 → 2（A + B 各一条；B 侧相位 A 静默空转、
    # LOG_FLAT 无切分污染）。**计数构造**：LOG_FLAT 为单行拼接流——
    # `grep -c` 数行恒 0/1，多出现次数必须 `grep -oF | wc -l`。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "cat /tmp/.history ->"; then
        echo "" >&2
        echo "错误: 日志中未找到 'cat /tmp/.history ->'，Task HIST-2（落盘）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "echo zhist"; then
        echo "" >&2
        echo "错误: 日志中未找到历史文件内容 'echo zhist'，Task HIST-2 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    HISTOK=$(printf '%s' "$LOG_FLAT" | grep -oF "echo: argc=1 argv[1]=zhist" | wc -l | tr -d ' ')
    if [ "$HISTOK" -ne 2 ]; then
        echo "" >&2
        echo "错误: 'echo: argc=1 argv[1]=zhist' 计数 = ${HISTOK}（期望 2 = 首敲 + Up/Enter 重放），Task HIST-1 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    ECHO_HI=$(printf '%s' "$LOG_FLAT" | grep -oF "echo: argc=1 argv[1]=hi" | wc -l | tr -d ' ')
    if [ "$ECHO_HI" -ne 2 ]; then
        echo "" >&2
        echo "错误: 'echo: argc=1 argv[1]=hi' 行计数 = ${ECHO_HI}（期望 2 = A 的 echo hi + B workspace 的 echo hi 各经 /bin/echo PATH exec），Task M2/W2（echo 命令族 + B 侧命令实测）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "mkdir /tmp/demo -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 'mkdir /tmp/demo -> ok'，Task M2（/bin/mkdir——相对路径由 shell 按 cwd 解析为绝对路径后传 app）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "write /tmp/note.txt -> ok (5 bytes)"; then
        echo "" >&2
        echo "错误: 日志中未找到 'write /tmp/note.txt -> ok (5 bytes)'，Task M2（/bin/write——内容经共享块数据面）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "cat /tmp/note.txt -> 5 bytes"; then
        echo "" >&2
        echo "错误: 日志中未找到 'cat /tmp/note.txt -> 5 bytes'，Task M2（/bin/cat——内容经共享块数据面读回）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    LS_APP=$(printf '%s' "$LOG_FLAT" | grep -oF "ls -> " | wc -l | tr -d ' ')
    if [ "$LS_APP" -lt 3 ]; then
        echo "" >&2
        echo "错误: app-ls 结果行计数 = ${LS_APP}（期望 ≥3 = A 的 ls + B workspace 的 ls ×2——B 的 run crash 之后 `ls` 仍执行 = B 崩溃隔离证据），Task M2/W2（/bin/ls 目录列举 + B 崩溃后继续）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "rm /tmp/note.txt -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 'rm /tmp/note.txt -> ok'，Task M2（/bin/rm 结构化删除）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "ps -> "; then
        echo "" >&2
        echo "错误: 日志中未找到 app-ps 结果行，Task M2（/bin/ps 经 pm 协议）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "snapshot s1 -> ok (branch created, tip seq"; then
        echo "" >&2
        echo "错误: 日志中未找到 app-snapshot 结果行，Task M2（/bin/snapshot 经 vfs → store 分支操作）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! printf '%s' "$LOG_FLAT" | grep -qF "rollback main -> ok (branch switched)"; then
        echo "" >&2
        echo "错误: 日志中未找到 app-rollback 结果行，Task M2（/bin/rollback 经 vfs → store 分支操作）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ④ 负向：nosuchcmd → PATH 查找失败结构化行（vfs STAT ENOENT）。
    if ! check_line "unknown command: nosuchcmd" "PATH lookup failed)"; then
        echo "" >&2
        echo "错误: 日志中未找到 'unknown command: nosuchcmd (not in /bin'，Task M2（PATH 查找失败结构化负向）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑤ 崩溃接管：run crash → F1b 死亡记录 → pm 失效（非 gate 保留面）+
    #    shell 继续（后续命令 rollback main 仍执行——其 app 行已在 ③ 判定）。
    if ! check_line "J app pid 7 (crash) death invalidation" "shell continues (M2/D52)"; then
        echo "" >&2
        echo "错误: 日志中未找到 crash 的 pm 死亡失效 + 区块回收行，Task M2（run crash → F1b 死亡接管 + shell 继续）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # **W2 计数判定 / D54 重基线**：demo crash 删除后同一文案恰 2
    # （A 的 run crash + B workspace 的 run crash）。
    CRASH_INVAL=$(printf '%s' "$LOG_FLAT" | grep -oF "J app pid 7 (crash) death invalidation" | wc -l | tr -d ' ')
    if [ "$CRASH_INVAL" -ne 2 ]; then
        echo "" >&2
        echo "错误: 'J app pid 7 (crash) death invalidation' 计数 = ${CRASH_INVAL}（期望 2 = A 的 run crash + B workspace 的 run crash——D54 扣除 demo crash），Task W2（B 内崩溃不影响 B 自身/A 的隔离证据）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # B 的 run hello：HELLO 输出恰 2（A + B——B 的 assembler/store 全链真实）。
    HELLO_TOTAL=$(printf '%s' "$LOG_FLAT" | grep -oF "HELLO from package launch" | wc -l | tr -d ' ')
    if [ "$HELLO_TOTAL" -ne 2 ]; then
        echo "" >&2
        echo "错误: 'HELLO from package launch' 计数 = ${HELLO_TOTAL}（期望 2 = A + B workspace 的 run hello——B 的独立 store/assembler/launch 全链），Task W2（B 侧命令实测）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task W1（D28）NORMAL 判定：/bin/ws exec 链 + syscall 12 往返 +
    #   生命周期 + 固定序列中的地址复用观察（注入序列见 normal_retry.sh：ws list → ws
    #   create → ws status 2 → ws destroy 2 → ws create → ws restart 2 →
    #   ws destroy 2 → ws list）。**计数锚点一律用 hivebase 侧行（HS putstr
    #   单 trap 执行流内完成、轮转只在 trap 边界发生——HS 行原子不可切分，
    #   架构师 review 2026-08-16 实测修正）；app（VU）侧 putstr 可被轮转在
    #   任意字节切分——app 行只作辅助存在性判定（双锚点 check_line），
    #   不做计数**。
    # ① 初始/收口 list（HS 侧 list 证据行——count == 2、位图
    #    0x0000000000000003 = ws 0 kernel A + ws 1 B2）。**D54 重基线**：
    #    扣除 demo ws 两次 list → 期望 3 = W1 初始+净零收口 + B 侧 ws list。
    WS_LIST2=$(grep -cF "[hivebase] ws op: list -> 2 guests, bitmap 0x0000000000000003" "$LOG")
    if [ "$WS_LIST2" -ne 3 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: list -> 2 guests, bitmap 0x…03' 计数 = ${WS_LIST2}（期望 3 = W1 初始+净零收口 + B 侧 ws list——D54 扣除 demo ws），Task W1/W2（NORMAL ws list 经 syscall 12 往返）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ①′ app 侧 list 行辅助存在性（计数判定在 HS 侧——app 行可被轮转切分）。
    if ! check_line "ws: 2 guests, bitmap 0x03" "guests, bitmap 0x03"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: 2 guests, bitmap 0x03'，Task W1（/bin/ws list 输出证据）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ② 固定 NORMAL fixture 下 create 同区域（地址复用观察——HS 侧 create 行原子计数：
    #    region 0x000000008e200000 = 分配器 first-fit 记录序确定性区域
    #    （**W2 判定等价迁移**：B-ramdisk（0x8C000000..0x8E000000）与
    #    B-clone（0x8E000000..0x8E200000）in-use 预留把 first-fit 起点自
    #    0x8c000000 迁至 0x8e200000；行级核算见 hivebase workspace.rs）；
    #    W1 块 = 显式 create ×2 + restart 内部 create ×1 = 3。低位无空洞的
    #    受控序列观察到同 id/HPA；这不构成一般 destroy/restart 保证。
    #    **D54 重基线**：扣除 demo ws → 断言 ≥2 = W1 两次 destroy 后
    #    create 在此固定 fixture 同 HPA 的观察证据。
    WS_CREATE2=$(grep -cF "[hivebase] ws op: create -> ws id 2 (guest 'W2', handle 5), region 0x000000008e200000" "$LOG")
    if [ "$WS_CREATE2" -lt 2 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: create -> ws id 2 … region 0x000000008e200000' 计数 = ${WS_CREATE2}（期望 ≥2 = W1 两次 create 同 HPA——D54 扣除 demo ws），Task W1/W2（NORMAL ws create 真实回收 + 复用）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ②′ app 侧 create 行辅助存在性（计数判定在 HS 侧）。
    if ! check_line "ws: created id 2," "region 0x8e200000"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: created id 2, region 0x8e200000'，Task W1/W2（/bin/ws create 输出证据——region 判定等价迁移）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③ status 证据行（辅助存在性——**W2-FIX（2026-08-17）迁移**：NORMAL
    #    探针自 W1 的「即刻终止（Dead）」改回恒 spin → 状态恒 Running；
    #    锚点本就不含状态（region 判定等价迁移不受状态值影响），文案注释
    #    随事实更新、判定零改动）。
    if ! check_line "ws: id 2: state" ", region 0x8e200000"; then
        echo "" >&2
        echo "错误: 日志中未找到 'ws: id 2: state …, region 0x8e200000'，Task W1/W2（NORMAL ws status 往返——region 判定等价迁移；W2-FIX 起探针恒 spin 状态 Running）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③′ MEM-1 grow：HS 原子行（size 4 MiB）+ app 辅助存在性。create
    #    仍 2MiB、region start 0x8e200000 不迁移。
    if ! grep -qF "[hivebase] ws op: grow -> ws id 2, region 0x000000008e200000 size 4 MiB" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: grow -> ws id 2 … size 4 MiB'，Task MEM-1（workspace 相邻 2MiB 动态扩展）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "ws: grew id 2," "size 4 MiB"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: grew id 2, size 4 MiB'，Task MEM-1（/bin/ws grow 输出证据）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③″ MEM-5 quota：grow 后查 size（独立 op，不改 status 打包）。
    if ! grep -qF "[hivebase] ws op: quota -> ws id 2, size 4 MiB" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: quota -> ws id 2, size 4 MiB'，Task MEM-5（配额查询）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "ws: id 2, size" "4 MiB"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: id 2, size 4 MiB'，Task MEM-5（/bin/ws quota）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③‴ MEM-6 shrink：grow 后削回 2MiB，二次 quota 证实。
    if ! grep -qF "[hivebase] ws op: shrink -> ws id 2, region 0x000000008e200000 size 2 MiB" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: shrink -> ws id 2 … size 2 MiB'，Task MEM-6（workspace 高地址收回）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "ws: shrunk id 2," "size 2 MiB"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: shrunk id 2, size 2 MiB'，Task MEM-6（/bin/ws shrink）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] ws op: quota -> ws id 2, size 2 MiB" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: quota -> ws id 2, size 2 MiB'，Task MEM-6（shrink 后配额）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③⁗ MEM-7 coalesce：高端 8MiB 固定镜像预留后，空闲并回 20MiB。
    if ! grep -qF "[hivebase] region coalesce: 1 merge(s), largest free 20 MiB @ 0x000000008e200000" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] region coalesce: 1 merge(s), largest free 20 MiB @ 0x8e200000'，Task MEM-7（相邻空闲合并）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ④ 显式 destroy（HS 侧 destroy 行原子计数——restart 内部 destroy
    #    走无日志 impl，不计入）。**D54 重基线**：扣除 demo ws 两轮 → 期望 2。
    WS_DESTROY2=$(grep -cF "[hivebase] ws op: destroy -> ws id 2 reclaimed (region freed, reusable)" "$LOG")
    if [ "$WS_DESTROY2" -ne 2 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: destroy -> ws id 2 reclaimed' 计数 = ${WS_DESTROY2}（期望 2 = W1 两轮显式 destroy——D54 扣除 demo ws），Task W1（NORMAL ws destroy 真实回收）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ④′ app 侧 destroy 行辅助存在性（计数判定在 HS 侧）。
    if ! check_line "ws: destroyed id 2" "destroyed id 2"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: destroyed id 2'，Task W1（/bin/ws destroy 输出证据）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑤ restart 固定 fixture 的地址观察（destroy+create 后 region 再现——
    #    HS 侧行原子，单锚点即足；不构成通用同区合同）。
    if ! grep -qF "[hivebase] ws op: restart -> ws id 2 recreated (destroy + create), region 0x000000008e200000" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: restart -> ws id 2 recreated (destroy + create), region 0x000000008e200000'，Task W1/W2（NORMAL ws restart 同区重建——region 判定等价迁移）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑤′ app 侧 restart 行辅助存在性。
    if ! check_line "ws: restarted id 2," "region 0x8e200000"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: restarted id 2, region 0x8e200000'，Task W1/W2（/bin/ws restart 输出证据——region 判定等价迁移）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑥ 动态 guest 真实进入轮转（hivebase rotate 行——guest W2 加入轮转集）。
    if ! grep -qF "[hivebase] rotate: entering guest W2" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] rotate: entering guest W2'，Task W1（NORMAL 动态 guest 真实接入轮转）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # S4（D62）：NORMAL 面前台优先策略激活行（VERIFY 恒 RR，不得出现）。
    if ! grep -qF "[hivebase] S4 pick_next: foreground-first (ws id " "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] S4 pick_next: foreground-first'，Task S4（NORMAL 面前台优先策略激活）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task W2（2026-08-16）NORMAL 判定：双 workspace 并存 + 前台切换 +
    #   per-workspace 输入路由 + 隔离 + SRST 双收口 ----
    # ① B workspace 创建（A 的 shell 首个 op 6 → HS 创建 B 内核 guest；HS
    #    行原子；锚点截断于 em-dash 前——J ④ 双编码纪律）。
    if ! grep -qF "[hivebase] W2: A workspace boot complete (shell identity op 6)" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 W2 B workspace 创建行（A boot 完成 → op 6 触发 → B 内核 guest 装配），Task W2（B workspace 自驱启动）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ② B 加入轮转（hivebase rotate 行——B workspace 真实进入轮转集）。
    if ! grep -qF "[hivebase] rotate: entering guest B2" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] rotate: entering guest B2'（B workspace 内核），Task W2（B 真实接入轮转）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ③ B 的 identity 查询（op 6——B 的 shell GO 真实通路；HS 行原子）。
    if ! grep -qF "[hivebase] ws op: self -> ws id 1" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 '[hivebase] ws op: self -> ws id 1'，Task W2（B 的 shell op 6 identity——提示符 [B] 身份来源）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ④ B 提示符 [B]sos:/>（双锚点——B 的提示符可被 A 的静默片切分）。
    if ! check_line "[B]sos:" "> "; then
        echo "" >&2
        echo "错误: 日志中未找到 B workspace 的 shell 提示符 '[B]sos:/>'，Task W2（B shell 提示符出现——双 workspace 并存可见）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑤ A 提示符带身份前缀 [A]（check_line 双锚点）。
    if ! check_line "[A]sos:" "> "; then
        echo "" >&2
        echo "错误: 日志中未找到 A workspace 的 shell 提示符 '[A]sos:/>'，Task W2（A 提示符身份前缀）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑥ 前台切换往返（HS 侧 switch 行原子计数——各恰 1；`ws switch 1`
    #    = B 前台、`ws switch 0` = 回 A）。
    SWITCH1=$(grep -cF "[hivebase] ws op: switch -> foreground ws id 1 (guest 'B2')" "$LOG")
    if [ "$SWITCH1" -ne 1 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: switch -> foreground ws id 1 (guest 'B2')' 计数 = ${SWITCH1}（期望 1 = ws switch 1 经 syscall 12 op 5 真实通路），Task W2（前台切换 → B）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    SWITCH0=$(grep -cF "[hivebase] ws op: switch -> foreground ws id 0 (guest 'kernel')" "$LOG")
    if [ "$SWITCH0" -ne 1 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: switch -> foreground ws id 0 (guest 'kernel')' 计数 = ${SWITCH0}（期望 1 = ws switch 0 回 A），Task W2（前台切换 → A）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑦ app 侧 switch 行辅助存在性（计数判定在 HS 侧）。
    if ! check_line "ws: foreground switched to ws id 1" "switched to ws id 1"; then
        echo "" >&2
        echo "错误: 日志中未找到 app 侧 'ws: foreground switched to ws id 1'，Task W2（/bin/ws switch 输出证据）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- W2-FIX（2026-08-17）用户实测缺陷修复判定：switch 三重校验的结构
    #    化拒绝 + 前台不变 + 切换后提示符立即重印（无需回车）----
    # ① `ws switch 2` 拒绝（HS 侧原子行计数恰 1——normal_retry 在 ws
    #    status 2 之后注入一次；探针恒 spin 为 Running 但非交互 → DENIED
    #    not interactive；前台不变由后续 A 命令继续执行承载）。
    SWITCH2_DENY=$(grep -cF "[hivebase] ws op: switch id 2 DENIED: guest not interactive" "$LOG")
    if [ "$SWITCH2_DENY" -ne 1 ]; then
        echo "" >&2
        echo "错误: '[hivebase] ws op: switch id 2 DENIED: guest not interactive' 计数 = ${SWITCH2_DENY}（期望 1 = ws switch 2 结构化拒绝——非交互动态探针不可为前台），Task W2-FIX（switch 三重校验 + 前台不变）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ② 切换后提示符立即出现（顺序断言——顺序判定在专用归一化流上做：
    #    与 LOG_FLAT 同款切分容错、但**保留** [hivebase] ws op 行作为
    #    顺序锚点；switch HS 行单 trap 原子不可切分）。`ws switch 1` 行
    #    之后 [B]sos 出现 = B 的 shell 空闲段跳变检测重印（无需注入回车；
    #    boot 期 [B]sos 在 switch 行之前，顺序锚定证明切换后的重印）。
    W2FIX_FLAT=$(sed -E 's/\[hivebase\] rotate: entering guest [^:]+: hgatp = 0x[0-9a-f]+, hvip = 0x[0-9a-f]+ \(per-guest restore\)//g' "$LOG" | awk '!/^\[guest-B2\]/ && !/^\[guest-W\]/ && !(/^\[sos-kernel\]/ && $0 !~ /death:|fatal:/)' | tr -d '\n')
    SW1_IDX=$(printf '%s' "$W2FIX_FLAT" | grep -boF "[hivebase] ws op: switch -> foreground ws id 1 (guest 'B2')" | head -1 | cut -d: -f1)
    if [ -n "$SW1_IDX" ]; then
        SW1_REST=$(printf '%s' "$W2FIX_FLAT" | cut -c"$((SW1_IDX + 1))"-)
        if ! printf '%s' "$SW1_REST" | grep -qF "[B]sos"; then
            echo "" >&2
            echo "错误: 'ws switch 1' 行之后未出现 [B]sos 提示符，Task W2-FIX（切换后 B 提示符立即重印——shell 空闲段前台跳变检测）验证未通过" >&2
            echo "完整日志: $LOG" >&2
            exit 1
        fi
    fi
    # ③ `ws switch 0` 行之后 [A]sos 出现 = A 的 shell 同款跳变检测重印
    #    （回 A 无需回车）。
    SW0_IDX=$(printf '%s' "$W2FIX_FLAT" | grep -boF "[hivebase] ws op: switch -> foreground ws id 0 (guest 'kernel')" | head -1 | cut -d: -f1)
    if [ -n "$SW0_IDX" ]; then
        SW0_REST=$(printf '%s' "$W2FIX_FLAT" | cut -c"$((SW0_IDX + 1))"-)
        if ! printf '%s' "$SW0_REST" | grep -qF "[A]sos"; then
            echo "" >&2
            echo "错误: 'ws switch 0' 行之后未出现 [A]sos 提示符，Task W2-FIX（回 A 后 A 提示符立即重印）验证未通过" >&2
            echo "完整日志: $LOG" >&2
            exit 1
        fi
    fi
    # ⑧ B 侧命令族证据：B 的独立 vfs 树（cwd=/ 下 mkdir demo → /demo）。
    #    D54：lorefs 成功行 quiet() gate（'D' 不打印 service-vfs lorefs
    #    行）；证据迁至 /bin/mkdir 用户可见行。A 侧是 /tmp/demo（tmpfs），
    #    `/demo` 为 B 专属。
    if ! printf '%s' "$LOG_FLAT" | grep -qF "mkdir /demo -> ok"; then
        echo "" >&2
        echo "错误: 日志中未找到 B workspace 的 'mkdir /demo -> ok'，Task W2/D54（B 的独立 /bin/vfs 全链——apps-mkdir 用户可见行）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ⑨ B 崩溃后继续：B 的 run crash 之后 `ls` 仍执行——由上方 LS_APP
    #    ≥3 计数判定承载（A 1 + B 2，其中 B 的第二次 ls 紧随 run crash）。
    # ⑩ SRST 双收口（HS 行原子；A 的 exit → B 侧同步关机 → F2 OK；锚点
    #    截断于 em-dash 前）。
    if ! grep -qF "[hivebase] W2: SRST request" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 W2 SRST 双收口行（A 的 exit → 全系统收口含 B），Task W2（SRST 双收口）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task N2（2026-08-16）boot banner 判定：banner 一行（版本 + 模式
    #    NORMAL + 特性提示；shell GO 后打印——仅 NORMAL，VERIFY 逐字不回归）。
    if ! check_line "ScriptOS v0.1-alpha" "net-on-demand; try 'help'"; then
        echo "" >&2
        echo "错误: 日志中未找到 boot banner 行（'ScriptOS v0.1-alpha - NORMAL mode …'），Task N2（boot banner 一行）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task M3（2026-08-16）cwd 提示符判定：cd /tmp 之后提示符带 cwd
    #    （sos:/tmp> 存在性；双锚点——提示符短行可被轮转切分）。
    if ! check_line "sos:/tmp" "/tmp> "; then
        echo "" >&2
        echo "错误: 日志中未找到 cwd 提示符 'sos:/tmp>'，Task M3（NORMAL 提示符带 cwd——cd /tmp 后拼接 cwd 状态）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task N3 保留段 + D54：help/about/feat 存在性（demo ×7 删除 → roadmap）。
    # M3 help 分组（apps-shell：四组——file/system/builtins/ScriptOS features；
    # 命令面已去掉 demo 列表，第二锚点迁至实际分组行）。
    if ! check_line "help - command groups:" "feat (list) / about (system intro)"; then
        echo "" >&2
        echo "错误: 日志中未找到 help 分组行，Task M3/D54（NORMAL help 分组——文件/系统/内建/ScriptOS 特性）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "a RISC-V microkernel research OS" "demo <feat>' (guided stories)"; then
        echo "" >&2
        echo "错误: 日志中未找到 about 系统简介行，Task N3（shell 内建 about）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! check_line "ScriptOS features:" "ws:      ws list/create/status/destroy/restart"; then
        echo "" >&2
        echo "错误: 日志中未找到 feat 特性清单行，Task N3（shell 内建 feat 分组清单）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # D54 重基线：demo net 删除后 "death: pid 12 (NET), watcher none" 恰 2
    # = A 的 boot 期 slot-12 filler + B workspace 的 boot 期 slot-12 filler。
    NET_DEATH_REC=$(grep -cF "death record: pid 12" "$LOG")
    if [ "$NET_DEATH_REC" -ne 0 ]; then
        echo "" >&2
        echo "错误: 'death record: pid 12' 计数 = ${NET_DEATH_REC}（期望 0 = 无 net 非协议死亡记录），Task N3/D54 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    NET_DEATH_NONE=$(grep -cF "death: pid 12 (NET), watcher none" "$LOG")
    if [ "$NET_DEATH_NONE" -ne 2 ]; then
        echo "" >&2
        echo "错误: 'death: pid 12 (NET), watcher none' 计数 = ${NET_DEATH_NONE}（期望 2 = A boot slot-12 filler + B boot slot-12 filler——D54 扣除 demo net），Task W2/D54 验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    echo "NORMAL 模式: 提示符出现（sos:/> 带 cwd）+ 零洪水行 + shell exit 级联 + boot banner + FS-1 vfs 全命令链 + M2 /bin 命令族 + PATH exec + nosuchcmd 结构化负向 + run crash F1b 死亡接管 + N1 run hello 三行静默 + M1 echo argv ABI + W1 ws 命令族 + M3 cwd 提示符 + N2 banner + N3 help/about/feat（demo ×7 已删）+ D54 boot shell exec + W2-FIX + SRST 正常关机（退出码 0）；完整日志: $LOG"
    exit 0
fi

    # ---- interactive（'N'）纯净 NORMAL：新判定集（三模式 debug 分级
    # 2026-08-17）——提示符出现 + 零洪水行 + 零噪音扩展断言 + banner 存在
    # + 退出码 0（上方 QEMU_STATUS 检查）。**零噪音扩展断言**（源头 gate
    # 验证，非日志过滤——任何漏网行即失败）：
    # ① K_NOISE（内核 clean gate 面）：process_exit 成功行 / death
    #    watcher-none 行 / IPC InvalidPid 行（含 shell 前台探针良性竞态）
    #    ——'N' 下静默；
    # ② SVC_NOISE（服务 clean gate 面）：pm exec 证据行、shell 委托行
    #    （cd -> ok）、N1 例外协议证据行（FS vfs created / cap grant /
    #    vfs boot / registered / tmpfs per-command / store branch /
    #    exit protocol pid 10/13）——'N' 下静默（'D' 判定锚点保持）。
    # 保留面（不计数）：内核 boot 行/SRST 行/PANIC/fatal/死亡记录投递行、
    # banner/提示符/命令结果/结构化错误行。
    # **B workspace 同款纯净**（B-clone 写 'N'，见上方装配段）——全日志
    # 计数 0 覆盖 A+B 双栈。
    if ! grep -qF "sos:/>" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 shell 提示符 'sos:/>'，NORMAL 纯净模式未进入交互状态" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # 零洪水断言（与 interactive-debug 同款；内核 K gate 面）。
    FLOOD=$(grep -E "\[sos-kernel\] timer tick|\[sos-kernel\] IPC: send .*queued|woken by message from|empty queue -> Blocked|\[sos-kernel\] IPC pool reclaimed|recv <- message from|\[sos-kernel\] IPC queue of|1111|2222" "$LOG" | grep -vcE "free=|1=free|=free")
    if [ "$FLOOD" -ne 0 ]; then
        echo "" >&2
        echo "错误: 纯净 NORMAL 洪水行计数 = ${FLOOD}（期望 0 = 零 timer tick/1111/2222/IPC 噪音；源头抑制失效）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    K_NOISE=$(grep -cE "\[sos-kernel\] process_exit: pid |\[sos-kernel\] death: pid [0-9]+ .*watcher none|\[sos-kernel\] IPC: send .*InvalidPid" "$LOG")
    if [ "$K_NOISE" -ne 0 ]; then
        echo "" >&2
        echo "错误: 纯净 NORMAL 内核 debug 行计数 = ${K_NOISE}（期望 0 = 零 process_exit/death watcher none/IPC InvalidPid——clean gate 漏网；真实错误面 fatal/PANIC/死亡记录投递行不在计数内）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    SVC_NOISE=$(grep -cE "exec /bin/|service-shell: cd -> ok|apps-shell: cd -> ok|FS vfs service created|cap grant FS_READ\|FS_WRITE|service-vfs: boot|registered provider 'vfs '|service-vfs: (mkdir|write|read|rm|ls) /tmp|service-store: branch |exit protocol pid 10|exit protocol pid 13" "$LOG")
    if [ "$SVC_NOISE" -ne 0 ]; then
        echo "" >&2
        echo "错误: 纯净 NORMAL 服务证据行计数 = ${SVC_NOISE}（期望 0 = 零 exec 行/委托行/N1 例外协议证据行——clean gate 漏网；banner/提示符/命令结果/结构化错误行不在计数内）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # F2 轮转切行碎片归一化（banner 长行可被 B 侧轮转切分——与
    # interactive-debug 判定同款容错）。
    LOG_FLAT=$(sed -E 's/\[hivebase\] rotate: entering guest [^:]+: hgatp = 0x[0-9a-f]+, hvip = 0x[0-9a-f]+ \(per-guest restore\)//g' "$LOG" | awk '!/^\[hivebase\]/ && !/^\[guest-B2\]/ && !/^\[guest-W\]/ && !(/^\[sos-kernel\]/ && $0 !~ /death:|fatal:/)' | tr -d '\n')
    check_line() {
        printf '%s' "$LOG_FLAT" | grep -qFe "$1" || printf '%s' "$LOG_FLAT" | grep -qFe "$2"
    }
    # ---- Task N2 banner 判定（banner = 用户可见特性，不得 gate）----
    if ! check_line "ScriptOS v0.1-alpha" "net-on-demand; try 'help'"; then
        echo "" >&2
        echo "错误: 日志中未找到 boot banner 行（'ScriptOS v0.1-alpha - NORMAL mode …'），Task N2（banner 在纯净 NORMAL 保留——用户可见特性不得 gate）验证未通过" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- W2-FIX（2026-08-17）用户实测序列判定（条件执行）：switch 1
    # 成功行存在 = 注入序列含前台切换（用户实测序列）→ 验证 switch 2
    # 结构化拒绝 + [B]/[A] 提示符切换后即时重印（shell 空闲段跳变检测，
    # 无需回车）；无 switch 的序列（verify-normal.sh 旧序列）跳过——
    # 纯净判定集本身不依赖注入内容。诊断行/重印提示符均为用户可见面，
    # 不在零噪音断言集内（switch 拒绝的 HS 诊断行 = [hivebase] 行——
    # K_NOISE/SVC_NOISE 均不计数）。
    # 纯净面不再打 HS switch 成功行——用用户可见 [B]sos 作「发生过切 B」。
    if grep -qF "[B]sos" "$LOG" || grep -qF "[hivebase] ws op: switch -> foreground ws id 1" "$LOG"; then
        # ① switch 2 拒绝（探针恒 spin 为 Running 但非交互 → DENIED；
        #    前台不变由后续 A 命令继续执行承载）。
        if ! grep -qF "[hivebase] ws op: switch id 2 DENIED: guest not interactive" "$LOG"; then
            echo "" >&2
            echo "错误: 注入序列含 switch 1 但未找到 '[hivebase] ws op: switch id 2 DENIED: guest not interactive'，Task W2-FIX（ws switch 2 结构化拒绝 + 前台不变）验证未通过" >&2
            echo "完整日志: $LOG" >&2
            exit 1
        fi
        # ② 顺序判定（专用归一化流：与 LOG_FLAT 同款切分容错、保留
        #    [hivebase] ws op 行作顺序锚点——switch HS 行单 trap 原子）。
        W2FIX_FLAT=$(sed -E 's/\[hivebase\] rotate: entering guest [^:]+: hgatp = 0x[0-9a-f]+, hvip = 0x[0-9a-f]+ \(per-guest restore\)//g' "$LOG" | awk '!/^\[guest-B2\]/ && !/^\[guest-W\]/ && !(/^\[sos-kernel\]/ && $0 !~ /death:|fatal:/)' | tr -d '\n')
        SW1_IDX=$(printf '%s' "$W2FIX_FLAT" | grep -boF "[hivebase] ws op: switch -> foreground ws id 1 (guest 'B2')" | head -1 | cut -d: -f1)
        if [ -z "$SW1_IDX" ]; then
            echo "" >&2
            echo "错误: switch 1 行在归一化流中不可定位（异常），Task W2-FIX（顺序判定锚点）验证未通过" >&2
            echo "完整日志: $LOG" >&2
            exit 1
        fi
        SW1_REST=$(printf '%s' "$W2FIX_FLAT" | cut -c"$((SW1_IDX + 1))"-)
        if ! printf '%s' "$SW1_REST" | grep -qF "[B]sos"; then
            echo "" >&2
            echo "错误: 'ws switch 1' 行之后未出现 [B]sos 提示符，Task W2-FIX（切换后 B 提示符立即重印——无需回车）验证未通过" >&2
            echo "完整日志: $LOG" >&2
            exit 1
        fi
        SW0_IDX=$(printf '%s' "$W2FIX_FLAT" | grep -boF "[hivebase] ws op: switch -> foreground ws id 0 (guest 'kernel')" | head -1 | cut -d: -f1)
        if [ -n "$SW0_IDX" ]; then
            SW0_REST=$(printf '%s' "$W2FIX_FLAT" | cut -c"$((SW0_IDX + 1))"-)
            if ! printf '%s' "$SW0_REST" | grep -qF "[A]sos"; then
                echo "" >&2
                echo "错误: 'ws switch 0' 行之后未出现 [A]sos 提示符，Task W2-FIX（回 A 后 A 提示符立即重印）验证未通过" >&2
                echo "完整日志: $LOG" >&2
                exit 1
            fi
        fi
    fi
    echo "纯净 NORMAL 模式: 提示符出现（sos:/> 带 cwd）+ 零洪水行 + 零内核 debug 行（process_exit/death watcher none/IPC InvalidPid）+ 零服务证据行（exec/委托/N1 例外协议证据）+ banner + W2-FIX 用户实测序列判定（switch 2 结构化拒绝 + switch 1/0 后 [B]/[A] 提示符立即重印；无 switch 序列时跳过）+ SRST 正常关机（退出码 0）——仅用户可见输出；完整日志: $LOG"
    exit 0
fi

# Task J（D47）输入注入：QEMU -nographic 下宿主 stdin 即 UART 输入。以
# sleep 节奏经管道逐条注入（每条 < 16 字节——UART RX FIFO 16B 不溢出；
# 2-5s 间隔覆盖命令处理时间）。T0=40s：shell 于 ~tick 450（~23s）进入
# 读行循环，40s 时注入首条——留 ~17s 裕量（压力复验稳定；判定基于日志
# 行存在性，不依赖精确时序）。输入侧和 QEMU 各由本脚本单独持有并回收。
# J4（D50）：在 run crash 之后追加 snapshot/caps/blktest/rollback 四命令
# （各 2s 间隔；全部 < 16B）。
INPUT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/scriptos-verify-input.XXXXXX") || exit 1
INPUT_FIFO="$INPUT_DIR/input"
mkfifo "$INPUT_FIFO" || exit 1
( producer_sleep_pid=
  producer_stop() {
    trap - HUP INT TERM
    [ -z "$producer_sleep_pid" ] || {
      kill "$producer_sleep_pid" 2>/dev/null || :
      wait "$producer_sleep_pid" 2>/dev/null || :
    }
    exit 143
  }
  trap producer_stop HUP INT TERM
  sleep() {
    command sleep "$@" &
    producer_sleep_pid=$!
    wait "$producer_sleep_pid"
    sleep_status=$?
    producer_sleep_pid=
    return "$sleep_status"
  }
  sleep 40
  printf 'echo hi\n'
  sleep 2
  printf 'badcmd\n'
  sleep 2
  printf 'run hello\n'
  sleep 5
  printf 'ps\n'
  sleep 2
  printf 'cat deadbeef\n'
  sleep 2
  printf 'run crash\n'
  sleep 5
  printf 'snapshot s1\n'
  sleep 2
  printf 'caps\n'
  sleep 2
  printf 'blktest\n'
  sleep 2
  printf 'rollback main\n'
  sleep 2
  printf 'exit\n'
) > "$INPUT_FIFO" &
INJECT_PID=$!
$QEMU_CMD < "$INPUT_FIFO" > "$LOG" 2>&1 &
QEMU_PID=$!

# 兜底超时 180s：哨兵仅通知本轮脚本，脚本自身负责关闭并回收子进程；
# 不让哨兵在 QEMU 已回收后继续持有可能复用的 PID。
RUN_SH_PID=$$
TIMED_OUT=0
watchdog_timeout() {
    if owned_child_is_running "$QEMU_PID"; then
        TIMED_OUT=1
    fi
}
trap watchdog_timeout USR1
( sleep 180 &
  sleep_pid=$!
  trap 'kill "$sleep_pid" 2>/dev/null || :; wait "$sleep_pid" 2>/dev/null || :; exit 0' TERM
  wait "$sleep_pid" || exit 0
  kill -USR1 "$RUN_SH_PID" 2>/dev/null
) &
TIMER_PID=$!

wait "$QEMU_PID"
QEMU_STATUS=$?
if [ "$TIMED_OUT" -eq 1 ]; then
    stop_owned_qemu
    QEMU_STATUS=124
fi
QEMU_PID=
stop_owned_child "$TIMER_PID"
TIMER_PID=
stop_owned_child "$INJECT_PID"
INJECT_PID=
[ ! -e "$INPUT_FIFO" ] || rm -f "$INPUT_FIFO"
rmdir "$INPUT_DIR" 2>/dev/null || :
INPUT_DIR=
INPUT_FIFO=

# Task H：QEMU 结束后终止 echo helper 并打印其日志（判定证据的一部分）
stop_owned_child "$ECHO_PID"
ECHO_PID=
echo "---- net-echo helper log ----"
cat "$NET_ECHO_LOG"

# 统一打印完整日志（无论成功失败）
cat "$LOG"

if [ "$QEMU_STATUS" -ne 0 ]; then
    echo "" >&2
    echo "错误: QEMU 退出码 ${QEMU_STATUS}（期望 0；被 180s 兜底超时终止同样视为失败）" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "HS mode CONFIRMED" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'HS mode CONFIRMED'，HS 实测验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-1 ram:" "$LOG" || ! grep -qF "(256 MiB) via " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-1 ram: … (256 MiB)'，Task PT-1（发现硬件 RAM）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-2 frames:" "$LOG" || ! grep -qF "128 total" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-2 frames: … 128 total'，Task PT-2（HPA 帧池）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-3 pool:" "$LOG" || ! grep -qF "(count restored)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-3 pool: … (count restored)'，Task PT-3（帧池取还）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-3 pte:" "$LOG" || ! grep -qF "(scatter leaf ok)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-3 pte: … (scatter leaf ok)'，Task PT-3（散帧叶）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-4 slab:" "$LOG" || ! grep -qF "64 groups" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-4 slab: … 64 groups'，Task PT-4（页表帧 slab）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] PT-5: map_block a2 is GPA" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] PT-5: map_block a2 is GPA'，Task PT-5（内核/MM GPA）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "guest A = Dead, guest B = Done" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'guest A = Dead, guest B = Done'，Task B1 崩溃隔离验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] B2 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] B2 OK:'，Task B2（配额/生命周期/隔离）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] C1 done" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] C1 done'，Task C1（VS 定时器时间片轮转）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if grep -qF "[P1] GPR31_BAD" "$LOG" || ! grep -qF "GPR31_OK" "$LOG"; then
    echo "" >&2
    echo "错误: P1 未证明 x1..x31 经 yield/trap/schedule 往返逐字保持，CORE-1 register canary 未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] C2 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] C2 OK:'，Task C2（IPC/阻塞调度/契约语义）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# UART putstr 可在任意字符被 VSTI/HiveBase 输出切开。完整行优先；split
# fallback 同时要求本次实测的 exact 前缀和 exact 唯一后缀，不能只凭泛化的
# "grew" 判断 D1 成功。
if ! grep -qF "[sos-kernel] IPC queue of P2 grew:" "$LOG" \
    && { ! grep -qF "[sos-kernel] IPC queue of P" "$LOG" \
         || ! grep -qF "2 grew: 4 -> 8 (elastic pool)" "$LOG"; }; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] IPC queue of P2 grew:'，Task D1（IPC 弹性扩容）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# UART putstr 可在任意字符被 VSTI 分裂；本次实测前缀成为上一行末尾的
# "[s"，余下唯一片段从 "os-services] D1 OK:" 开始。接受完整行或该唯一
# 后缀，但仍要求完整 D1 语义尾部，不能只搜泛化的 "D1 OK"。
if ! grep -qF "[sos-services] D1 OK:" "$LOG" \
    && ! grep -qF "os-services] D1 OK: process-create via real IPC + per-process Sv39 roots + elastic IPC growth + service lifecycle verified" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] D1 OK:'，Task D1（服务栈：真实 IPC 进程创建）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] IPC queue of P2 pre-expanded:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] IPC queue of P2 pre-expanded:'，Task D2（阈值预扩容）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] IPC pool reclaimed:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] IPC pool reclaimed:'，Task D2（E6 回收归因）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] D2 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] D2 OK:'，Task D2（服务栈：MM/IPC 注册服务）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-store: boot'，Task E2b（store 服务 boot）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] client-store: dedup evidence" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] client-store: dedup evidence'，Task E2b（内容寻址去重）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] client-store: checkout R1 verified" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] client-store: checkout R1 verified'，Task E2b（检出逐字节校验）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] client-store: branch independent" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] client-store: branch independent'，Task E2b（分支独立）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] E2b OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] E2b OK:'，Task E2b（客户端场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: E2b final stats" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-store: E2b final stats'，Task E2b（store 终局）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- F1 判定（包/装配机制，D36/D39/D42/D43）----
if ! grep -qF "[sos-services] service-assembler: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-assembler: boot'，Task F1（装配器 pid 8 boot）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: reconcile: subtree [entry app] re-assembled" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'reconcile: subtree [entry app] re-assembled'，Task F1（增量 reconciliation）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: withdraw: entry app stopped" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'withdraw: entry app stopped'，Task F1（撤包：依赖者先停，D40①）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: entry lib: reclaimed" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'entry lib: reclaimed'，Task F1（撤包：提供者后回收，D40①）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: entry badp: FAILED" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'entry badp: FAILED'，Task F1（L-Raise 失败记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: entry badp: rolled back" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'entry badp: rolled back'，Task F1（L-Raise 回滚 + 不自动重试）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: resolve: key 0x00000000726f7473 -> system provider (E12)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'resolve: key 0x00000000726f7473 -> system provider (E12)'，Task F1（E12 系统级优先）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: converged:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-assembler: converged:'，Task F1（收敛检查）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] F1 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] F1 OK:'，Task F1（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 6: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 6: exit granted'，Task F1（D43 退出协议全序列）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 6: MM reclaim - 3 blocks freed" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 6: MM reclaim - 3 blocks freed'，Task F1（退出流程区块回收）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: withdraw: binding 0x00000000726f7473" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'withdraw: binding 0x00000000726f7473'，Task F1（依赖者撤出 ack 序列）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- F1b 判定（死亡报告通道，D43 watch syscall 编号 9）----
if ! grep -qF "[sos-kernel] watch: pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] watch: pid '，Task F1b（watch 注册）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] fatal: pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] fatal: pid '，Task F1b（VU 致命 fault 诊断行）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "fatal: pid .* scause=2," "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 fatal scause=2 诊断行，Task F1b（非法指令死亡分支，hedeleg bit2 委派）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "fatal: pid .* scause=13" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 fatal scause=13 诊断行，Task F1b（load page fault 死亡分支）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "fatal: pid .* scause=15" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 fatal scause=15 诊断行，Task F1b（store page fault 死亡分支）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "unknown syscall a7=0x00000000000005aa" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 unknown syscall a7 诊断行，Task F1b（未知 syscall 死亡分支）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] death record: pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] death record: pid '，Task F1b（死亡记录投递）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "no death record delivered" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'no death record delivered'，Task F1b（负向：未 watch 无投递）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: death record from pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'service-pm: death record from pid '，Task F1b（pm 收到死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: death invalidation pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'service-pm: death invalidation pid '，Task F1b（pm 失效流程）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: F1b post-death lookup 'rog1' -> NotFound" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 F1b post-death lookup NotFound 行，Task F1b（provided-by 条目随死亡清理）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: F1b negative rogue: unwatched create" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'F1b negative rogue: unwatched create'，Task F1b（负向场景）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] F1b OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] F1b OK:'，Task F1b（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# ---- F1b 用户裁决「批准时撤销 watch」（2026-08-14）----
if ! grep -qF "[sos-kernel] watch clear: pid " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] watch clear: pid '，Task F1b（批准时撤销 watch）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] watch clear: pid 5 (P3) by watcher 1 (PM)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 P3 的 watch clear 行，Task F1b（P3 特殊路径 exit_request→批准→bye→同片 exit 同样撤销）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] watch clear: pid 2 (MM)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 MM 的 watch clear 行，Task F1b（非 pm 创建进程批准路径 no-op 清除）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] watch: pid 999, op 7 = InvalidArg" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 op 非法结构化拒绝行，Task F1b（watch a1=op 契约负向）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 6 (P6), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 6 (P6), watcher none'，Task F1b（store 协议退出无死亡记录负向）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 8 (ASM), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 8 (ASM), watcher none'，Task F1b（assembler 协议退出无死亡记录负向）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# exactly-once + 协议退出无记录：死亡记录投递计数恰 6（5 个 watched
# 流氓进程 + 1 个 J 崩溃 app；协议退出 P3/client/store/assembler/hello/
# shell 经批准时撤销 watch = 0 投递；未 watch 流氓与 J 填充进程 0 投递；
# 无重复）。计数 >6 即协议退出产生了记录或重复投递。
DEATH_RECORDS=$(grep -c "\[sos-kernel\] death record: pid " "$LOG")
if [ "$DEATH_RECORDS" -ne 6 ]; then
    echo "" >&2
    echo "错误: 死亡记录投递计数 = ${DEATH_RECORDS}（期望 6 = 5 F1b rogues + 1 J crash app），Task F1b/J（exactly-once + 协议退出无死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- F2 判定（hivebase 双 guest + 跨 guest 只读共享，D44）----
if ! grep -qF "[guest-B2] boot: offset-mapped VS guest" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[guest-B2] boot: offset-mapped VS guest'，Task F2（B guest 启动行——偏移映射下 VS 真实运行）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[guest-B2] shared cache verify: GPA 0x89000000 -> HPA 0x8E000000 (B-clone), word0=0x43534f53 word1=0x31303030 (R|X) OK" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 B 侧共享区校验行（W2 A1 等价迁移：GPA 0x89000000 -> HPA 0x8E000000 (B-clone)），Task F2/W2（共享区校验——B 在 VS 模式经 G 阶段真实读取 B-clone；内容与公共块一致）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] shared cache verify via guest kernel hgatp (HLV): GPA 0x0000000089000000 -> HPA 0x0000000089000000 word0=0x0000000043534f53 word1=0x0000000031303030 (R|X) OK" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 A 侧共享区校验行，Task F2（共享区校验——HS 经 kernel guest 的 hgatp 用 HLV 读同一 HPA；公共内容块 HPA 一致）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] rotate:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] rotate:'，Task F2（guest 轮转运行循环——A/B2 固定次序切换 + per-guest hgatp/hvip 恢复）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# S4：VERIFY 恒 RR——前台优先激活行不得出现。
if grep -qF "[hivebase] S4 pick_next: foreground-first" "$LOG"; then
    echo "" >&2
    echo "错误: VERIFY 日志出现 S4 前台优先行（必须恒 RR），Task S4（VERIFY 零回归）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[guest-B2] VSTI round 2: per-guest timer delivered" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[guest-B2] VSTI round 2'，Task F2（B2 per-guest 定时器上下文——B2 deadline 在 kernel guest 运行期间到期 → HS 定向注入 VSTIP）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "out-of-bounds GPA access contained: terminating guest B2 (state = Dead)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 B2 越界遏制行，Task F2（隔离负向——B2 越界仅 B2 死，kernel guest 继续）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] F2 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] F2 OK:'，Task F2（双 guest 证据收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- G 判定（Capability 权限，D45/D40③/D10/D12）----
if ! grep -qF "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {STORE_READ, IPC_USE}, subset of user set" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 bot X 的快照行（user caps {STORE_READ, IPC_USE}），Task G（进程启动快照）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: cap snapshot: pid 5 <- user caps {IPC_USE}, subset of user set" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 bot Y 的快照行（user caps {IPC_USE}），Task G（用户级 revoke 后新进程仅得子集）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: cap user set: cap 0x0000000000000001 revoked" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到用户级 revoke 行，Task G（用户 CAP 集运行期收窄）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: G step: pid 5 checkout after user-level revoke -> Success (snapshot retained, D10 snapshot semantics)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到快照保留实证行，Task G（创建后改用户 CAP 不影响已建进程，D10）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
CAP_DENIED=$(grep -cF "[sos-services] service-store: checkout CapDenied: pid 5" "$LOG")
if [ "$CAP_DENIED" -ne 2 ]; then
    echo "" >&2
    echo "错误: store checkout CapDenied 行计数 = ${CAP_DENIED}（期望 2：未授权 + revoke 后），Task G（D40③ interception 拒绝）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: cap grant STORE_READ -> pid 5, deadline now + 12 slices (timeboxed, rdtime-based)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 timeboxed 授权行（now + 12 片），Task G（时限授权）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: G step: pid 5 checkout with grant -> Success (timeboxed grant active)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到授权成功行，Task G（授权后 checkout 成功）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
CAP_EXPIRED=$(grep -cF "[sos-services] service-store: checkout CapExpired: pid 5" "$LOG")
if [ "$CAP_EXPIRED" -ne 1 ]; then
    echo "" >&2
    echo "错误: store checkout CapExpired 行计数 = ${CAP_EXPIRED}（期望 1），Task G（rdtime deadline 真实过期）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: cap revoke cap 0x0000000000000001 from pid 5" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 revoke 行，Task G（临时授权撤销）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: G step: pid 5 checkout after revoke -> CapDenied (timeboxed grant revoked)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 revoke 后 CapDenied 行，Task G（撤销后拒绝）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: SYSTEM request DENIED - no runtime SYSTEM path" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 SYSTEM 拒绝行，Task G（SYSTEM 仅开机入口，D12）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] G OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] G OK:'，Task G（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- I 判定（wasm 双轨执行器，D46）----
if ! grep -qF "[sos-kernel] process_create: pid 9 (EXEC) <- package cache region" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'process_create: pid 9 (EXEC) <- package cache region'，Task I（运行期从 cache 区装载执行器）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-exec: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-exec: boot'，Task I（执行器 boot）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-exec: module loaded from package cache VA 0x89400000" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到执行器模块装载行，Task I（wasm 模块经共享只读映射直读装载）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "WASM42" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'WASM42'，Task I（wasm app 经 import print 输出）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] I OK: wasm app executed 74 instructions, syscall roundtrip via import print" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'I OK: wasm app executed 74 instructions, syscall roundtrip via import print'，Task I（syscall 往返 + 精确指令数）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: I exec result verified" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'I exec result verified'，Task I（pm 侧结果校验）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] map_block: pid 9, VA 0x0000000040400000" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'map_block: pid 9, VA 0x0000000040400000'，Task I（执行器可写状态块映射）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 9: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 9: exit granted'，Task I（执行器经 pm 退出协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 9 (EXEC), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 9 (EXEC), watcher none'，Task I（协议退出无死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# 注（Task J）：J 场景的 slot 9 填充进程（未 watch）死亡时同样打印
# 「death: pid 9 (EXEC), watcher none」——本判定行出现两次（J 填充 + I exec
# 协议退出），语义上两处均无死亡记录；exec 自身的行在 I 场景段（顺序上
# 晚于 J 填充行），死亡记录计数判定（恰 6）保证无多余投递。

# ---- J 判定（交互闭环，D47/D48/D49）----
if ! grep -qF "[sos-kernel] process_create: pid 10 (SH) <- package cache region" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'process_create: pid 10 (SH) <- package cache region'，Task J（shell 运行期从 cache 区装载，slot 10）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-shell: boot'，Task J（shell 服务 boot，pid 10）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "echo hi" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到回显的 'echo hi'，Task J（输入注入 → UART → getchar syscall 11 → shell 回显全链）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: unknown command: badcmd" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'unknown command: badcmd'，Task J（bad command 结构化错误行）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-assembler: J prep: hello content committed" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'J prep: hello content committed'，Task J（包内容提交到 store，launch 前提）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# FS-1（D51）判定等价迁移（2026-08-16）：vfs 落首个空闲槽 5（架构裁决⑤）
# → J 相位的 app 槽位从 5 迁至 7（vfs 之后的下一个空闲槽）。
if ! grep -qF "[sos-services] service-pm: J run: app 'hello' launched pid 7" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 "J run: app 'hello' launched pid 7"，Task J（run hello → launch → app 启动；FS-1 起 vfs 占 slot 5）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-hello: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-hello: boot'，Task J（hello app 启动）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "HELLO from package launch (D48)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'HELLO from package launch (D48)'，Task J（app 启动打印）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: J app pid 7 (hello) exit protocol (pm protocol exit)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 hello 的协议退出 + 区块释放行，Task J（app 退出回收证据，pm 协议序列；FS-1 起 app 落 slot 7）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: ps: pid 10 (SH) running" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'ps: pid 10 (SH) running'，Task J（ps 清单：pid/name/state）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: ps: app pid 7 (hello) exited (J launch record)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 ps 的 app 记录行，Task J（ps 含 launch 清单记录；FS-1 起 app 落 slot 7）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: cat deadbeef -> CapDenied" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'cat deadbeef -> CapDenied'，Task J（cat 的 D40③ 同款拦截结构化拒绝——FS-1 起拦截点迁至 vfs read，G 语义不绕过）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# FS-1（D51）判定等价迁移（2026-08-16）：cat deadbeef 现在经 vfs 而非
# store 直连——CapDenied 证据行由 vfs 的 D40③ 同款 interception 打印
# （sender pid 10 = shell 快照无 FS_READ；旧行「checkout CapDenied: pid 10」
# 随 store 直连路径消失）。语义等价：拦截点从 store checkout 迁至 vfs read。
if ! grep -qF "[sos-services] service-vfs: read CapDenied: pid 10" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'read CapDenied: pid 10'，Task FS-1（cat 的 interception 迁至 vfs——shell 快照无 FS_READ，D40③ 同款）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# 崩溃 app：scause=2 的 fatal 行计数恰 3（F1b 流氓 2 条 scause=2 + J 崩溃
# app 1 条；F1b 的 5 分支 rogue 中非法指令分支出现两次——首尾各一）；
# 死亡记录总数见上方计数判定（6）。
FATAL_SCAUSE2=$(grep -c "fatal: pid .* scause=2," "$LOG")
if [ "$FATAL_SCAUSE2" -ne 3 ]; then
    echo "" >&2
    echo "错误: fatal scause=2 行计数 = ${FATAL_SCAUSE2}（期望 3 = F1b 流氓 2 + J 崩溃 app 1），Task J（崩溃 app → F1b 死亡转换接管）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: J app pid 7 (crash) death invalidation (F1b death record path)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到崩溃 app 的死亡失效 + 区块释放行，Task J（F1b death record 接管 + 系统继续；FS-1 起 app 落 slot 7）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 10: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 10: exit granted'，Task J（shell exit 走 pm 协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 10 (SH), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 10 (SH), watcher none'，Task J（shell 协议退出无死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] J OK: console input" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'J OK: console input'，Task J（交互闭环收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- J4 判定（RAM disk 块设备服务 + shell 能力操作，D50）----
if ! grep -qF "[sos-kernel] process_create: pid 11 (BLK) <- package cache region" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'process_create: pid 11 (BLK) <- package cache region'，Task J4（blk 运行期从 cache 区装载，slot 11，D50）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-blk: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-blk: boot'，Task J4（块设备服务 boot，pid 11）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-blk: registered provider 'blk ' (pid 11)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 blk 的 IPC-REG 注册行，Task J4（D42 统一键空间条目）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: snapshot s1 -> ok (branch created, tip seq" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 snapshot 结果行（分支创建 + tip 打印），Task J4（snapshot 经真实 store 协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: branch create s1 -> ok" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 store 分支创建行，Task J4（snapshot 真实分支操作证据）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: caps 10 -> {IPC_USE, FS_WRITE} (pm cap_query, D45)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 caps 权限行（shell 快照 {IPC_USE} + FS_WRITE 授权），Task J4（caps 经真实 pm 协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-blk: write block 42 <- shared block 512B (data plane via MM map)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 blk write 证据行，Task J4（共享块数据面搬运）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-blk: read block 42 -> shared block 512B (data plane via MM map)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 blk read 证据行，Task J4（共享块数据面搬运）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: blktest -> read/write roundtrip byte-exact (block 42, 512B via service-blk shared-block data plane)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 blktest 往返校验行，Task J4（块设备往返逐字节校验）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: blktest -> out-of-range block 65536 = structured OutOfRange" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到越界块号结构化负向行，Task J4（OutOfRange 结构化错误）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qE 'service-blk: virtio-blk mmio 0x[0-9a-f]+ DeviceID 2 DRIVER_OK, capacity [1-9][0-9]* sectors' "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 virtio-blk DRIVER_OK + capacity 证据行，Task FS-BLK（disk_id=1 第二盘）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-blk: size -> 65536 blocks x 512B (32MiB ramdisk" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 blk size 几何行，Task J4（65536 块 × 512B）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: rollback main -> ok (branch switched)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 rollback 切换行，Task J4（rollback 经真实 store 协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: branch switch main -> ok" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 store 分支切换行，Task J4（rollback 真实分支操作证据）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 11: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 11: exit granted'，Task J4（blk 走 pm 退出协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 11 (BLK), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 11 (BLK), watcher none'，Task J4（blk 协议退出无死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] J4 OK: RAM disk block service pid 11" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'J4 OK: RAM disk block service pid 11'，Task J4（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# blk 经 pm 退出协议（批准时撤销 watch）→ 死亡记录计数仍恰 6 不回归
#（上方既有计数判定覆盖）。J 的 shell 快照 {IPC_USE} 亦经 caps 命令实证。

# ---- FS-1 判定（文件系统核心，D51/D52）----
# vfs 于 J 相位末尾创建（填充进程 DIE 后首个空闲槽 = 5——VERIFY 下 vfs
# 落 slot 5 非 VFS_PID=13，own_pid() 注册真实 pid；镜像物化自 RAM disk
# stash 0x8A200000）。
if ! grep -qF "[sos-services] service-pm: FS vfs service created pid 5" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'FS vfs service created pid 5'，Task FS-1（vfs 创建——首个空闲槽 5，镜像自 RAM disk stash 物化）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-vfs: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-vfs: boot'，Task FS-1（vfs 服务 boot）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-vfs: registered provider 'vfs ' pid 5" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 vfs 的 IPC-REG 注册行（pid 5 = own_pid() 真实落位），Task FS-1（D42 统一键空间条目）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# 串口 putstr 不是调度原子操作；VSTI 可以把同一服务行切成
# "... -> p[sos-kernel] timer tick ..." 与后续 "id 10, ..."。完整行优先，
# split fallback 同时要求唯一前缀和唯一后缀，避免把合法抢占误判为语义缺失。
if ! grep -qF "[sos-services] service-pm: cap grant FS_WRITE -> pid 10" "$LOG" \
    && { ! grep -qF "[sos-services] service-pm: cap grant FS_WRITE -> p" "$LOG" \
         || ! grep -qF "id 10, deadline now + 2000 slices (FS-1:" "$LOG"; }; then
    echo "" >&2
    echo "错误: 日志中未找到 VERIFY shell 的 FS_WRITE 授权行（snapshot/rollback 经 vfs 的权限来源；FS_READ 刻意不授——cat CapDenied 判定保持），Task FS-1 验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# FS 场景（shell exit 的 J OK 行之后、store 退出协议之前——store 彼时在
# wait_exit_approval 继续服务，lorefs 全部操作可用）。
if ! grep -qF "[sos-services] service-pm: FS lorefs roundtrip ok: mkdir/write/ls/read byte-exact/overwrite CoW/rm -> ENOENT" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'FS lorefs roundtrip ok'，Task FS-1（lorefs CoW 树编辑/读逐字节/覆盖写/rm 经 store 既有 IPC 命令）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-vfs: tmpfs write ENOSPC: arena" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 tmpfs ENOSPC 结构化行，Task FS-1（arena 8KiB 有界 ENOSPC）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: FS tmpfs roundtrip ok:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'FS tmpfs roundtrip ok'，Task FS-1（tmpfs mkdir/write/read/ls/rm + ENOSPC 结构化）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: branch create fs1 -> ok" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'branch create fs1 -> ok'，Task FS-1（snapshot 经 vfs → store 分支操作证据）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: FS snapshot/rollback roundtrip ok:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'FS snapshot/rollback roundtrip ok'，Task FS-1（snapshot fs1 → 写新文件 → rollback main → 新文件消失 + 旧文件逐字节复原）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-vfs: read CapDenied: pid 7" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'read CapDenied: pid 7'，Task FS-1（无 cap rogue 的拦截证据——sender pid 可见）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: FS interception evidence: rogue pid 7 READ -> vfs CapDenied err 7" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 FS 拦截证据行，Task FS-1（rogue 无 cap → vfs interception 结构化拒绝）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 5: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 5: exit granted'，Task FS-1（vfs 走 pm 退出协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: FS vfs image block freed (owner = pm)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 vfs 镜像块归还行，Task FS-1（owner=pm 显式归还池）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] FS OK: vfs full semantics verified" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'FS OK: vfs full semantics verified'，Task FS-1（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: FS fatfs RW ok:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 fatfs RW 证据行，Task FS-FAT-W（/disk README + write/read x）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
HOST_X=$("$FATIMG" --cat "$DISK_IMG" x 2>/dev/null || true)
if [ "$HOST_X" != "x" ]; then
    echo "" >&2
    echo "错误: 宿主 fatimg --cat $DISK_IMG x = '${HOST_X}'（期望 x），Task FS-FAT-W 互通失败" >&2
    exit 1
fi
# vfs 经 pm 退出协议（批准时撤销 watch → 无死亡记录）：vfs 落 slot 5 →
# 其死亡行进程名为静态槽名 P3（PROC_NAMES per-slot），与 F1b rogue/G
# bot/J filler 的 slot-5 复用者同形（历史已多次出现）——不做计数判定；
# 「零新增死亡记录」语义由上方死亡记录投递计数恰 6 判定覆盖（watch 批准
# 前清除路径 = F1b 用户裁决）。exit granted 行（上方）为退出协议证据。
# fatal scause 计数不回归：FS 场景零 rogue fault（rogue 只发 IPC 经 DIE
# 退出）；fatal scause=2/13/15 恰 3/1/1 由 J 段既有判定覆盖。

# ---- W1 判定（workspace 管理通路与生命周期，syscall 12 + hivebase 动态 guest）----
# ws_scenario 在 FS 场景之后、store 退出协议之前（pm 直调 syscall 12；
# 动态 guest W2 经真实 ecall 通路 → hivebase guest 表 + 轮转接入）。
if ! grep -qF "[sos-services] service-pm: W1 ws list -> 2 guests, bitmap 0x03" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws list -> 2 guests, bitmap 0x03'，Task W1（初始 ws 集 = kernel A + B2 Dead）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws status: id 0 = Running, id 1 = Dead" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws status: id 0 = Running, id 1 = Dead'，Task W1（status 语义 + B2 F2 隔离负向后状态）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws destroy id 0 DENIED (InvalidArg" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws destroy id 0 DENIED'，Task W1（kernel guest 不可 destroy → 结构化 InvalidArg）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws status id 7 / destroy id 9 -> InvalidArg" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws status id 7 / destroy id 9 -> InvalidArg'，Task W1（越界/不在位 id 结构化拒绝）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws create -> id 2, region 0x8e200000" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws create -> id 2, region 0x8e200000'，Task W1/W2（动态 guest 创建 + 分配器区域证据——W2 的 B-ramdisk/B-clone 预留把 first-fit 起点自 0x8c000000 迁至 0x8e200000，判定等价迁移）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws list -> 3 guests, bitmap 0x07" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws list -> 3 guests, bitmap 0x07'，Task W1（create 后 ws 集 3）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws status: id 2 = Running, region 0x8e200000" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws status: id 2 = Running'，Task W1/W2（新 guest Running 状态——region 0x8e200000 判定等价迁移）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws destroy -> id 2 reclaimed" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws destroy -> id 2 reclaimed'，Task W1（真实回收）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws create (after destroy) -> id 2, region 0x8e200000 == previous 0x8e200000" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'address reuse confirmed'，Task W1/W2（destroy 后 create 同 HPA——地址复用证据；region 0x8e200000 判定等价迁移）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws restart -> id 2, region 0x8e200000 reproduced" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws restart -> id 2, region 0x8e200000 reproduced'，Task W1/W2（restart = destroy+create 同区，region 再现；判定等价迁移）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: W1 ws list -> 2 guests, bitmap 0x03 (net zero" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 ws list -> 2 guests, bitmap 0x03 (net zero'，Task W1（净零后 ws 集回落 2）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] W1 OK: workspace lifecycle via syscall 12" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'W1 OK: workspace lifecycle via syscall 12'，Task W1（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[guest-W] ws probe boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[guest-W] ws probe boot'，Task W1（动态 guest 真实运行——恒等映射探针在分配器区域执行）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] rotate: entering guest W2" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[hivebase] rotate: entering guest W2'，Task W1（动态 guest 真实接入 hivebase 轮转——F2 固定次序扩为动态集）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# ws guest = VS 级 guest（HS 表操作销毁）→ 无 VU 死亡记录、不占进程槽/
# MM 区块/IPC 池：死亡计数恰 6、fatal scause 计数 3/1/1 由上方既有判定
# 覆盖（不回归）。

# ---- W2 判定（B workspace 静默 boot + SRST 双收口，2026-08-16）----
# VERIFY 的 B 侧装配：B2（ws 1）= F2 探针（上方 F2 判定逐字回归——B 侧
# 共享区校验指向 B-clone 为 A1 声明的等价迁移）；B workspace 内核在 A 的
# SRST 收口相位 boot（B-clone 模式字节 'D' → 内核噪音 gate + pm normal_boot
# 静默启动——B 绝不执行 VERIFY 场景链，A 的计数判定零污染）。
# **2026-08-17 架构师修正**：B 的 VU/S 证据行可被 A 的轮转输出在任意字节
# 切分（复验实测：B 的 [B]sos 提示符被 HS rotate 行切入、原始行内
# '[B]sos:' 不连续）——判定一律经 W2_FLAT 归一化流（剔除 HS 轮转/guest
# 行后拼接，与 NORMAL 的 LOG_FLAT 同款容错）；行内唯一长锚点防误拼。
W2_FLAT=$(sed -E 's/\[hivebase\] rotate: entering guest [^:]+: hgatp = 0x[0-9a-f]+, hvip = 0x[0-9a-f]+ \(per-guest restore\)//g' "$LOG" | awk '!/^\[hivebase\]/ && !/^\[guest-B2\]/ && !/^\[guest-W\]/' | tr -d '\n')
# ① B 内核 boot 证据：boot 行出现次数恰 2（A + B——归一化流计数，
#    切分拼接后与原始行计数等价）。
if ! grep -qF "[hivebase] W2: SRST from guest kernel A" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 W2 SRST 收口起始行（A 的 SRST → A 收口 → boot B workspace），Task W2（VERIFY SRST 双收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
B_BOOT_COUNT=$(printf '%s' "$W2_FLAT" | grep -oF "[sos-kernel] boot: VS-mode kernel" | wc -l | tr -d ' ')
if [ "$B_BOOT_COUNT" -ne 2 ]; then
    echo "" >&2
    echo "错误: '[sos-kernel] boot: VS-mode kernel' 出现次数 = ${B_BOOT_COUNT}（期望 2 = kernel A + B workspace 内核——B 区偏移映射下第二套内核真实启动），Task W2（B 静默 boot 证据：B 内核 boot）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# ② B 服务静默启动证据：B 的 pm normal_boot 走 NORMAL 路径——'FS vfs
#    service created pid 13' 行只由 B 打印（A 在 VERIFY 下走 FS 场景的
#    vfs 创建路径，文案不同）。
if ! printf '%s' "$W2_FLAT" | grep -qF "[sos-services] service-pm: FS vfs service created pid 13"; then
    echo "" >&2
    echo "错误: 日志中未找到 B 的 'FS vfs service created pid 13'，Task W2（B 服务静默启动——B 的 pm normal_boot 全链证据）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# ③ B shell 提示符出现（归一化流——提示符可被轮转切分，2026-08-17 修正）。
if ! printf '%s' "$W2_FLAT" | grep -qF "[B]sos:"; then
    echo "" >&2
    echo "错误: 日志中未找到 B 的 shell 提示符 '[B]sos:'，Task W2（B 静默 boot 证据：B shell 提示符出现）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# ④ SRST 双收口：B 静默 boot 完成（op 6 identity）+ 同步收口 + F2 OK。
if ! grep -qF "[hivebase] ws op: self -> ws id 2" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 B 的 identity 查询行（ws op: self -> ws id 2），Task W2（B 静默 boot 完成信号——op 6 真实通路）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] W2: B workspace boot complete (shell identity op 6)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 W2 收口行（B workspace boot complete → sync shutdown），Task W2（SRST 双收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi

# ---- H 判定（网络渠道抽象，D16/D26/R7）----
if ! grep -qF "[sos-kernel] process_create: pid 12 (NET) <- package cache region" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'process_create: pid 12 (NET) <- package cache region'，Task H（net 运行期从 cache 区装载，slot 12，R7）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-net: boot" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-services] service-net: boot'，Task H（渠道服务 boot，pid 12）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-net: virtio mmio 0x0000000010008000 magic 0x74726976" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 virtio magic 证据行（实测设备槽 0x10008000），Task H（QEMU virtio-mmio 平台事实实证：magic 0x74726976）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-net: virtio legacy flow: GuestPageSize 4096 + QueueAlign + QueuePFN queues rx0/tx1 num 128, DRIVER_OK" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 legacy 流证据行，Task H（QEMU 11 实测 Version=1：GuestPageSize + QueuePFN + DRIVER_OK——平台事实按实测处理）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-net: registered provider 'net ' (pid 12)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 net 的 IPC-REG 注册行，Task H（D42 统一键空间条目）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-net: switch -> channel 2 (simulated) (hot driver swap, D26)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 CMD_SWITCH 热切换行，Task H（渠道切换 = 服务热切换，app 零修改）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] net-test: round complete - 8 frames x 1024B byte-exact" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 net-test 轮次校验行，Task H（帧往返 byte-exact）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
NET_ROUNDS=$(grep -cF "[sos-services] net-test: round complete" "$LOG")
if [ "$NET_ROUNDS" -ne 2 ]; then
    echo "" >&2
    echo "错误: net-test 轮次行计数 = ${NET_ROUNDS}（期望 2 = virtio 轮 + simulated 轮），Task H（同一 app 二进制两渠道各跑一轮）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: H metric assert: virtio throughput_bps " "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 pm 指标断言行，Task H（virtio 吞吐 > simulated 吞吐的机器验证）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: exit protocol pid 12: exit granted" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'exit protocol pid 12: exit granted'，Task H（net 走 pm 退出协议）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "death: pid 12 (NET), watcher none" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'death: pid 12 (NET), watcher none'，Task H（net 协议退出无死亡记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] H OK: unified channel interface, same app, two channels, metrics differ (D16/D26)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'H OK: unified channel interface'，Task H（场景收口）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
# 宿主 echo helper：两轮渠道中仅 virtio 轮走真实设备 → helper 恰回显 8 帧
#（net-test 每轮 8 帧；simulated 轮不触达 helper）
NET_ECHOED=$(grep -cF "net-echo: frame " "$NET_ECHO_LOG")
if [ "$NET_ECHOED" -ne 8 ]; then
    echo "" >&2
    echo "错误: 宿主 echo helper 回显帧数 = ${NET_ECHOED}（期望 8 = virtio 轮 8 帧），Task H（真实设备 + socket 后端 + helper 往返）验证未通过" >&2
    echo "echo helper 日志: $NET_ECHO_LOG" >&2
    exit 1
fi
# H 全部走协议退出/无 watch → 死亡记录计数仍恰 6（上方既有计数判定覆盖）；
# 池/槽数学（R7）：峰值 80 ≤ 88、H 后回 44 → i_scenario 原样（I 判定
# 逐字不回归，上方既有 I 判定覆盖）。

echo ""
echo "OK: 真实启动链验证通过（rustsbi 引导 + HS 确认 + B1 隔离 + B2 quota/lifecycle + C1 定时器轮转 + C2 IPC 语义 + D1 服务栈（弹性扩容 + 真实 IPC 进程创建 + 独立地址空间）+ D2 服务栈（MM 区块 alloc/free/复用 + IPC-REG 注册/NotFound + 阈值预扩容 + E6 回收归因）+ E2b 存储服务（store RAM 后端 3 块 + 共享映射 commit/checkout + 内容寻址去重 + 分支独立 + 检出逐字节校验）+ F1 包/装配机制（装配图 G1-G5 + 统一键空间 + 增量 reconciliation + 撤包顺序 + L-Raise + E12 系统级优先 + 收敛 + pm 退出协议全序列）+ F1b 死亡报告通道（watch 9 注册/清除 + VU 致命 fault 死亡转换 + 死亡记录投递 exactly-once=6（5 rogues + 1 J crash app）+ 批准时撤销 watch（协议退出无死亡记录）+ pm 失效流程 + 负向）+ F2 双 guest 跨 guest 只读共享（guest B2 偏移映射下启动 + A/B2 同一 HPA 共享区校验 + per-guest 定时器定向 VSTIP + 固定次序轮转 + B2 越界隔离负向）+ G Capability 权限（进程启动快照拷贝 + cap 命令组 + store checkout D40③ interception 检查点 + 用户级 revoke 快照实证 + timeboxed 授权 rdtime 真实过期 CapExpired + revoke CapDenied + SYSTEM 拒绝 + G OK）+ I wasm 双轨执行器（执行器映像 cache 区装载 + 运行期 process_create（slot 9，R|X）+ wasm 模块 U=1 R 共享映射直读 + 自研解释器 74 指令 + import print → 真实 syscall 往返 WASM42 + I OK + pm 退出协议）+ J 交互闭环（固件 getchar 原生非阻塞（D57 新固件）+ syscall 11 + NoData；shell pid 10（cache 区 R|X + 可写状态块）：输入注入 echo hi 回显/badcmd 结构化错误/run hello 装配器 launch（store checkout → MM 块 → process_create → HELLO → pm 协议退出 + 区块释放）/ps 清单/cat CapDenied（D40③，G 语义）/run crash F1b 死亡接管/exit pm 协议 → J OK）+ J4 RAM disk 块设备 + shell 能力操作（D50：RAM disk 0x8A000000..0x8C000000 分配器预留 + A guest G 阶段 RW + 内核 VS 根 U=1 RW；service-blk pid 11（cache 0x89A00000 R|X + 可写状态块 = 释放的 G botX 块）：read/write 共享块数据面往返逐字节校验 + 越界结构化 + size 几何 + IPC-REG 注册 + pm 退出协议；shell snapshot s1（branch create + tip）/caps {IPC_USE}/rollback main（branch switch）经真实 store/pm 协议 + J4 OK）+ H 网络渠道抽象（D16/D26/R7：统一渠道接口——同一 app 二进制两渠道各跑一轮（virtio 真实设备 0x10008000（QEMU 11 实测槽 7、Version=1 legacy：GuestPageSize+QueueAlign+QueuePFN）经 QEMU socket 后端 [4B 长度前缀] 成帧 + 宿主 echo helper 逐字节回显、simulated 内部回环（rdtime 截止 + token bucket 384B/s 限速））；渠道切换 = 服务 CMD_SWITCH 热切换（app 零修改，GO 语义两轮相同）；pm 指标断言 virtio 吞吐 > simulated（违反 PANIC）；死亡计数恰 6 不回归、I 判定逐字不回归；R7 插入点 = MM 退出协议之后（8 filler + slot-2 幸存者占位，峰值池 80 ≤ 88）+ W1 workspace 管理通路与生命周期（syscall 12 转发链（VU → 内核校验/转发 → VS ecall 0x57533132 → HS hivebase guest 表，内核零 workspace 语义）+ list/status/create/destroy/restart 全 op（初始 2 → create 3 → 地址复用 → restart 同区 → 净零回落 2）+ id 0 destroy 结构化 InvalidArg + 动态 guest 真实进入轮转（[guest-W] probe + rotate 行）+ 死亡计数恰 6 不回归（VS guest 无 VU 死亡记录）+ SBI shutdown，QEMU 退出码 0）"
exit 0
