#!/bin/sh
# ScriptOS 启动链运行脚本（真实 QEMU 验证，Task A + B1 + B2 + C1 + C2 + D1 + D2 + E2b + F1 + F1b + F2 + G + I + J + J4 + H + K）。
#
# 启动链（ARCHITECTURE.md D27/D28/D29/D30/D33/D34/D35/D36/D42/D43/D44）：
#   QEMU BootROM → rustsbi-qemu（M 态 trap + SBI）→ boot（HS，链接 0x80200000）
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
# Task H 网络渠道抽象（D16/D26/R7：统一渠道接口——同一 app 二进制两渠道
# 各跑一轮，渠道切换 = 服务 CMD_SWITCH 热切换（app 零修改，GO 语义两轮
# 相同）；virtio 真实设备 + QEMU socket 后端 + 宿主 echo helper
# （net_echo.py，定长帧回显）逐字节往返、simulated 内部回环（rdtime
# 截止时间 + token bucket 限速）；pm 指标断言 virtio 吞吐 > simulated
# （违反 PANIC）。R7 插入点 = MM 退出协议之后（原 BLK 插入点方案池数学
# 92 > 88 打回——见 PLAN Task H 行）。H 判定见下方新增段。
#
# 用法：./run.sh（可从任意目录调用；需先分别构建 boot / sos-kernel /
#   shared / sos-services；固件已锁定，勿重新构建；F2 需 riscv64-elf-objcopy
#   （Homebrew: riscv64-elf-binutils，用于 B 区内核平铺镜像））
#   ./run.sh interactive = Task K NORMAL 启动形态：构建检查/镜像装配/QEMU
#   参数/echo helper 生命周期与验证模式完全一致；shared-cache.bin 模式字节
#   写 'N'（offset 0x20）——无演示进程输出、无场景自驱、内核抑制噪音日志，
#   服务安静启动直达 shell（约 10-20s）。输入侧直通终端/管道（无注入节奏），
#   日志仍落盘 target/boot.log（另起 tail 实时回显终端）。提示符 "sos> "
#   出现前不要敲键盘（UART RX FIFO 16B、shell 未启动时输入会丢）；命令表
#   见 shell help。敲 exit → 全链级联 → SRST → QEMU 退出码 0。收尾判定
#   三条：提示符出现 + 零洪水行（timer tick/1111/2222/IPC 噪音 grep -c = 0）
#   + shell exit 级联（exit protocol pid 10: exit granted）；任一条失败
#   报错退出 1。管道验证（CI）：宿主以 sleep 节奏注入命令序列
#   （echo hi/ps/run hello/snapshot s1/caps/blktest/rollback main/exit 类）。
# 成功判定（验证模式；交互模式仅检查 QEMU 退出码）：QEMU 退出码为 0、日志含 "HS mode CONFIRMED"（Task A）、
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
# interactive = 交互模式（输入直通终端 + 仅查 QEMU 退出码，见头注释用法段）。
MODE="${1:-}"
if [ -n "$MODE" ] && [ "$MODE" != "interactive" ]; then
    echo "用法: ./run.sh [interactive]（无参数 = 完整验证模式）" >&2
    exit 1
fi

FW="target/fw/rustsbi-qemu.bin"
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
    echo "错误: 未找到 rustsbi-qemu 固件: $FW" >&2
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
for img in "$KERNEL_IMG" "$PM_IMG" "$P3_IMG" "$MM_IMG" "$IP_IMG" "$ST_IMG" "$CS_IMG" "$ASM_IMG" "$EXEC_IMG" "$SHELL_IMG" "$HELLO_IMG" "$BLK_IMG" "$NET_IMG" "$APP_IMG"; do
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

mkdir -p target
: > "$LOG"

# F2 共享包 cache 区公共内容（装配期载入 0x89000000；word0="SOSC"=0x43534f53、
# word1="0001"=0x31303030——与 hivebase lib.rs SHARED_MAGIC0/1 及 guest_f2b.S
# 校验互指，三处必须一致）。
# Task K（2026-08-15）：offset 0x20（第 32 字节）承载**启动模式字节**——
# 'V' = VERIFY（默认，全部测试场景与证据行逐字回归）、'N' = NORMAL
# （interactive：无演示进程输出、无场景自驱、内核抑制噪音日志、服务安静
# 启动直达 shell）。字节位置在文本 "pa<mode>che" 中段：F2 校验只读
# word0/word1（offset 0/4），本字节不影响 F2 判定。三读点（内核 rust_main
# 前 / p1.S/p2.S / service-pm）各在启动时直读一次 VA 0x89000020（cache 区
# 恒等映射）。
MODE_BYTE="V"
if [ "$MODE" = "interactive" ]; then
    MODE_BYTE="N"
fi
printf 'SOSC0001ScriptOS shared package ' > target/shared-cache.bin   # 前 32 字节（0x00..0x1F）
printf '%s' "$MODE_BYTE" >> target/shared-cache.bin                   # 模式字节 @ 0x20
printf 'ache v1 (F2)\n' >> target/shared-cache.bin                    # 尾 13 字节（0x21..0x2D）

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
python3 net_echo.py 2>> "$NET_ECHO_LOG" &
ECHO_PID=$!

echo "启动真实启动链: QEMU BootROM -> rustsbi-qemu(M) -> boot(HS)..."
echo "固件: $FW"
echo "内核: $ELF"
echo "服务镜像: PM 0x86C00000, P3 0x86E00000, MM 0x85200000, IPC-REG 0x85400000, STORE 0x86200000, CLIENT-STORE 0x86400000, ASSEMBLER 0x86600000"
echo "F2: B 区镜像 = 同一批 flat bin 装到 0x87000000 起偏移（+0x02000000），共享 cache 0x89000000（R|X 只读）"
echo "I: 执行器映像 cache+0x200000 = 0x89200000（运行期 process_create 装载），wasm 模块 cache+0x400000 = 0x89400000"
echo "J: shell 映像 cache+0x600000 = 0x89600000（运行期 process_create 装载，R|X），hello 包内容 cache+0x800000 = 0x89800000（assembler 提交到 store）"
echo "J4: blk 映像 cache+0xA00000 = 0x89A00000（运行期 process_create 装载，R|X，D50）；RAM disk 0x8A000000..0x8C000000（32MiB，A guest G 阶段 RW + 内核 VS 根 U=1 RW）"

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
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-mm,addr=0x85200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-ipc-reg,addr=0x85400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-store,addr=0x86200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/client-store,addr=0x86400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-assembler,addr=0x86600000 \
    -device loader,file=target/sos-kernel-b.bin,addr=0x87000000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-mm,addr=0x87200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-ipc-reg,addr=0x87400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-store,addr=0x88200000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/client-store,addr=0x88400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-assembler,addr=0x88600000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-pm,addr=0x88C00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/client-test,addr=0x88E00000 \
    -device loader,file=target/shared-cache.bin,addr=0x89000000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-exec,addr=0x89200000 \
    -device loader,file=target/wasm-app.wasm,addr=0x89400000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-shell,addr=0x89600000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-hello,addr=0x89800000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-blk,addr=0x89A00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/service-net,addr=0x89C00000 \
    -device loader,file=../../target/riscv64gc-unknown-none-elf/release/net-test,addr=0x89E00000 \
    -netdev socket,id=n1,listen=:18001 \
    -device virtio-net-device,netdev=n1"

# 交互模式（./run.sh interactive）= Task K NORMAL 启动形态：与验证模式同一
# 构建检查/镜像装配/echo helper 生命周期/QEMU 命令行；shared-cache.bin 模式
# 字节写 'N'（上方生成处）——系统服务安静启动直达 shell（无演示进程输出、
# 无场景自驱、内核抑制噪音日志）。仅输入侧不做注入管道（QEMU stdin 直接
# 继承终端或宿主管道，键盘直通 UART）、收尾判定简化为「提示符出现 + 零
# 洪水行 + shell exit 级联 + 退出码 0」。输出仍落盘 $LOG；另起 tail -f 把
# 日志实时回显终端（人工使用必需）。交互模式不设 180s 兜底超时：人工会话
# 时长不定，结束 = 用户敲 exit（级联收口 → SRST，退出码 0）或 Ctrl-C/kill
# （QEMU 非 0，报错说明）。管道验证（CI）：宿主以 sleep 节奏向 stdin 注入
# 命令序列（每条 < 16 字节——UART RX FIFO 16B 不溢出），提示符 "sos> "
# 出现后开始注入。
if [ "$MODE" = "interactive" ]; then
    echo "NORMAL 模式: 服务安静启动直达 shell（约 10-20s；提示符 'sos> ' 出现前不要敲键盘——UART RX FIFO 16B、shell 未启动时输入会丢）；命令表见 shell help；敲 exit → 全链级联 → SRST → QEMU 退出码 0"
    # POSIX：非交互 shell 中后台命令的 stdin 会被置为 /dev/null——QEMU 必须
    # 前台运行才能真正继承脚本 stdin（终端或管道直通 UART）；tail 先起
    # （后台读日志文件，实时回显终端）。QEMU 退出码即命令返回值。
    tail -f "$LOG" &
    TAIL_PID=$!
    $QEMU_CMD > "$LOG" 2>&1
    QEMU_STATUS=$?
    kill "$TAIL_PID" 2>/dev/null
    wait "$TAIL_PID" 2>/dev/null
    # Task H：QEMU 结束后终止 echo helper（生命周期与验证模式一致）
    kill "$ECHO_PID" 2>/dev/null
    wait "$ECHO_PID" 2>/dev/null
    if [ "$QEMU_STATUS" -ne 0 ]; then
        echo "" >&2
        echo "错误: QEMU 退出码 ${QEMU_STATUS}（交互模式期望 0 = shell exit → 级联收口 → SRST 正常关机；非 0 = QEMU 被 kill/异常退出）" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    # ---- Task K（NORMAL）判定三条：提示符出现 + 零洪水行 + shell exit 级联 ----
    if ! grep -qF "sos> " "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 shell 提示符 'sos> '，NORMAL 模式未进入交互状态" >&2
        echo "完整日志: $LOG" >&2
        exit 1
    fi
    if ! grep -qF "[sos-services] service-pm: exit protocol pid 10: exit granted" "$LOG"; then
        echo "" >&2
        echo "错误: 日志中未找到 'exit protocol pid 10: exit granted'，NORMAL 退出级联未收口" >&2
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
    echo "NORMAL 模式: 提示符出现 + 零洪水行 + shell exit 级联 + SRST 正常关机（退出码 0）；完整日志: $LOG"
    exit 0
fi

# Task J（D47）输入注入：QEMU -nographic 下宿主 stdin 即 UART 输入。以
# sleep 节奏经管道逐条注入（每条 < 16 字节——UART RX FIFO 16B 不溢出；
# 2-5s 间隔覆盖命令处理时间）。T0=40s：shell 于 ~tick 450（~23s）进入
# 读行循环，40s 时注入首条——留 ~17s 裕量（压力复验稳定；判定基于日志
# 行存在性，不依赖精确时序）。`$!` 仍为 QEMU 进程 pid（管道末元素）。
# 不用 tee 的原因同前（保持可精确终止）；输入侧为 subshell，QEMU 退出后
# 其 printf 触发 SIGPIPE 自然结束。
# J4（D50）：在 run crash 之后追加 snapshot/caps/blktest/rollback 四命令
# （各 2s 间隔；全部 < 16B）。
( sleep 40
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
) | $QEMU_CMD > "$LOG" 2>&1 &
QEMU_PID=$!

# 兜底超时 180s（J 相位交互输入使总时长 ~70s；正常路径 boot 经 SBI
# shutdown 在输入节奏结束 + 级联收口后退出）：若 QEMU 挂死，哨兵进程
# 终止它，防止自动化卡住（被超时终止视为失败）。
( sleep 180; kill -TERM "$QEMU_PID" 2>/dev/null; sleep 2; kill -KILL "$QEMU_PID" 2>/dev/null ) &
TIMER_PID=$!

wait "$QEMU_PID"
QEMU_STATUS=$?
kill "$TIMER_PID" 2>/dev/null
wait "$TIMER_PID" 2>/dev/null

# Task H：QEMU 结束后终止 echo helper 并打印其日志（判定证据的一部分）
kill "$ECHO_PID" 2>/dev/null
wait "$ECHO_PID" 2>/dev/null
echo "---- net-echo helper log ----"
cat "$NET_ECHO_LOG"

# 统一打印完整日志（无论成功失败）
cat "$LOG"

if [ "$QEMU_STATUS" -ne 0 ]; then
    echo "" >&2
    echo "错误: QEMU 退出码 ${QEMU_STATUS}（期望 0；被 60s 兜底超时终止同样视为失败）" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -q "HS mode CONFIRMED" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'HS mode CONFIRMED'，HS 实测验证未通过" >&2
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
if ! grep -qF "[sos-kernel] C2 OK:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] C2 OK:'，Task C2（IPC/阻塞调度/契约语义）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-kernel] IPC queue of P2 grew:" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 '[sos-kernel] IPC queue of P2 grew:'，Task D1（IPC 弹性扩容）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] D1 OK:" "$LOG"; then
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
if ! grep -qF "[guest-B2] shared cache verify: GPA 0x89000000 -> HPA 0x89000000, word0=0x43534f53 word1=0x31303030 (R|X) OK" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 B 侧共享区校验行，Task F2（共享区校验——B 在 VS 模式经 G 阶段真实读取同一 HPA）验证未通过" >&2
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
if ! grep -qF "[sos-services] service-pm: J run: app 'hello' launched pid 5" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 "J run: app 'hello' launched pid 5"，Task J（run hello → launch → app 启动）验证未通过" >&2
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
if ! grep -qF "[sos-services] service-pm: J app pid 5 (hello) exit protocol (pm protocol exit)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 hello 的协议退出 + 区块释放行，Task J（app 退出回收证据，pm 协议序列）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: ps: pid 10 (SH) running" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'ps: pid 10 (SH) running'，Task J（ps 清单：pid/name/state）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-pm: ps: app pid 5 (hello) exited (J launch record)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 ps 的 app 记录行，Task J（ps 含 launch 清单记录）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-shell: cat deadbeef -> CapDenied" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'cat deadbeef -> CapDenied'，Task J（cat 的 D40③ interception 结构化拒绝，G 语义不绕过）验证未通过" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[sos-services] service-store: checkout CapDenied: pid 10" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 'checkout CapDenied: pid 10'，Task J（store 访问点 CapDenied——shell 快照无 STORE_READ）验证未通过" >&2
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
if ! grep -qF "[sos-services] service-pm: J app pid 5 (crash) death invalidation (F1b death record path)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到崩溃 app 的死亡失效 + 区块释放行，Task J（F1b death record 接管 + 系统继续）验证未通过" >&2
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
if ! grep -qF "[sos-services] service-shell: caps 10 -> {IPC_USE} (pm cap_query, D45)" "$LOG"; then
    echo "" >&2
    echo "错误: 日志中未找到 caps 权限行（shell 快照 {IPC_USE}），Task J4（caps 经真实 pm 协议）验证未通过" >&2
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
echo "OK: 真实启动链验证通过（rustsbi 引导 + HS 确认 + B1 隔离 + B2 quota/lifecycle + C1 定时器轮转 + C2 IPC 语义 + D1 服务栈（弹性扩容 + 真实 IPC 进程创建 + 独立地址空间）+ D2 服务栈（MM 区块 alloc/free/复用 + IPC-REG 注册/NotFound + 阈值预扩容 + E6 回收归因）+ E2b 存储服务（store RAM 后端 3 块 + 共享映射 commit/checkout + 内容寻址去重 + 分支独立 + 检出逐字节校验）+ F1 包/装配机制（装配图 G1-G5 + 统一键空间 + 增量 reconciliation + 撤包顺序 + L-Raise + E12 系统级优先 + 收敛 + pm 退出协议全序列）+ F1b 死亡报告通道（watch 9 注册/清除 + VU 致命 fault 死亡转换 + 死亡记录投递 exactly-once=6（5 rogues + 1 J crash app）+ 批准时撤销 watch（协议退出无死亡记录）+ pm 失效流程 + 负向）+ F2 双 guest 跨 guest 只读共享（guest B2 偏移映射下启动 + A/B2 同一 HPA 共享区校验 + per-guest 定时器定向 VSTIP + 固定次序轮转 + B2 越界隔离负向）+ G Capability 权限（进程启动快照拷贝 + cap 命令组 + store checkout D40③ interception 检查点 + 用户级 revoke 快照实证 + timeboxed 授权 rdtime 真实过期 CapExpired + revoke CapDenied + SYSTEM 拒绝 + G OK）+ I wasm 双轨执行器（执行器映像 cache 区装载 + 运行期 process_create（slot 9，R|X）+ wasm 模块 U=1 R 共享映射直读 + 自研解释器 74 指令 + import print → 真实 syscall 往返 WASM42 + I OK + pm 退出协议）+ J 交互闭环（固件 getchar 非阻塞补丁 + syscall 11 + NoData；shell pid 10（cache 区 R|X + 可写状态块）：输入注入 echo hi 回显/badcmd 结构化错误/run hello 装配器 launch（store checkout → MM 块 → process_create → HELLO → pm 协议退出 + 区块释放）/ps 清单/cat CapDenied（D40③，G 语义）/run crash F1b 死亡接管/exit pm 协议 → J OK）+ J4 RAM disk 块设备 + shell 能力操作（D50：RAM disk 0x8A000000..0x8C000000 分配器预留 + A guest G 阶段 RW + 内核 VS 根 U=1 RW；service-blk pid 11（cache 0x89A00000 R|X + 可写状态块 = 释放的 G botX 块）：read/write 共享块数据面往返逐字节校验 + 越界结构化 + size 几何 + IPC-REG 注册 + pm 退出协议；shell snapshot s1（branch create + tip）/caps {IPC_USE}/rollback main（branch switch）经真实 store/pm 协议 + J4 OK）+ H 网络渠道抽象（D16/D26/R7：统一渠道接口——同一 app 二进制两渠道各跑一轮（virtio 真实设备 0x10008000（QEMU 11 实测槽 7、Version=1 legacy：GuestPageSize+QueueAlign+QueuePFN）经 QEMU socket 后端 [4B 长度前缀] 成帧 + 宿主 echo helper 逐字节回显、simulated 内部回环（rdtime 截止 + token bucket 384B/s 限速））；渠道切换 = 服务 CMD_SWITCH 热切换（app 零修改，GO 语义两轮相同）；pm 指标断言 virtio 吞吐 > simulated（违反 PANIC）；死亡计数恰 6 不回归、I 判定逐字不回归；R7 插入点 = MM 退出协议之后（8 filler + slot-2 幸存者占位，峰值池 80 ≤ 88）+ SBI shutdown，QEMU 退出码 0）"
exit 0
