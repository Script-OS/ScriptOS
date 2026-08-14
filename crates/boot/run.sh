#!/bin/sh
# ScriptOS 启动链运行脚本（真实 QEMU 验证，Task A + B1 + B2 + C1 + C2 + D1 + D2 + E2b + F1 + F1b + F2 + G）。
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
# 内核 SRST shutdown。
#
# 用法：./run.sh（可从任意目录调用；需先分别构建 boot / sos-kernel /
#   shared / sos-services；固件已锁定，勿重新构建；F2 需 riscv64-elf-objcopy
#   （Homebrew: riscv64-elf-binutils，用于 B 区内核平铺镜像））
# 成功判定：QEMU 退出码为 0、日志含 "HS mode CONFIRMED"（Task A）、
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
# "[sos-services] G OK:"（G 场景收口）。
# 日志：完整 QEMU 输出写入 target/boot.log，结束时统一打印（保证失败路径也不丢日志）。
set -u
cd "$(dirname "$0")"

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
for img in "$KERNEL_IMG" "$PM_IMG" "$P3_IMG" "$MM_IMG" "$IP_IMG" "$ST_IMG" "$CS_IMG" "$ASM_IMG"; do
    if [ ! -f "$img" ]; then
        echo "错误: 未找到镜像 $img" >&2
        echo "请分别在 crates/sos-kernel 与 crates/sos-services 下构建（见上方 RUSTC 写法）" >&2
        exit 1
    fi
done

mkdir -p target
: > "$LOG"

# F2 共享包 cache 区公共内容（装配期载入 0x89000000；word0="SOSC"=0x43534f53、
# word1="0001"=0x31303030——与 hivebase lib.rs SHARED_MAGIC0/1 及 guest_f2b.S
# 校验互指，三处必须一致）
printf 'SOSC0001ScriptOS shared package cache v1 (F2)\n' > target/shared-cache.bin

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

echo "启动真实启动链: QEMU BootROM -> rustsbi-qemu(M) -> boot(HS)..."
echo "固件: $FW"
echo "内核: $ELF"
echo "服务镜像: PM 0x86C00000, P3 0x86E00000, MM 0x85200000, IPC-REG 0x85400000, STORE 0x86200000, CLIENT-STORE 0x86400000, ASSEMBLER 0x86600000"
echo "F2: B 区镜像 = 同一批 flat bin 装到 0x87000000 起偏移（+0x02000000），共享 cache 0x89000000（R|X 只读）"

# 后台运行 QEMU，输出落盘。不用管道 tee 是为了保持 $! 即 QEMU 进程 pid，
# 使兜底超时哨兵能精确终止 QEMU（管道会让 $! 变成 tee 的 pid）。
qemu-system-riscv64 \
    -M virt \
    -cpu rv64 \
    -m 256M \
    -nographic \
    -bios "$FW" \
    -kernel "$ELF" \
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
    > "$LOG" 2>&1 &
QEMU_PID=$!

# 兜底超时 60s：正常路径 boot 经 SBI shutdown 数秒内退出；若 QEMU 挂死，
# 哨兵进程终止它，防止自动化卡住（被超时终止视为失败）。
( sleep 60; kill -TERM "$QEMU_PID" 2>/dev/null; sleep 2; kill -KILL "$QEMU_PID" 2>/dev/null ) &
TIMER_PID=$!

wait "$QEMU_PID"
QEMU_STATUS=$?
kill "$TIMER_PID" 2>/dev/null
wait "$TIMER_PID" 2>/dev/null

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
# exactly-once + 协议退出无记录：死亡记录投递计数恰 5（仅 5 个 watched
# 流氓进程；协议退出 P3/client/store/assembler 经批准时撤销 watch = 0 投递；
# 未 watch 流氓 0 投递；无重复）。计数 >5 即协议退出产生了记录或重复投递。
DEATH_RECORDS=$(grep -c "\[sos-kernel\] death record: pid " "$LOG")
if [ "$DEATH_RECORDS" -ne 5 ]; then
    echo "" >&2
    echo "错误: 死亡记录投递计数 = ${DEATH_RECORDS}（期望 5），Task F1b（exactly-once + 协议退出无死亡记录）验证未通过" >&2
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

echo ""
echo "OK: 真实启动链验证通过（rustsbi 引导 + HS 确认 + B1 隔离 + B2 quota/lifecycle + C1 定时器轮转 + C2 IPC 语义 + D1 服务栈（弹性扩容 + 真实 IPC 进程创建 + 独立地址空间）+ D2 服务栈（MM 区块 alloc/free/复用 + IPC-REG 注册/NotFound + 阈值预扩容 + E6 回收归因）+ E2b 存储服务（store RAM 后端 3 块 + 共享映射 commit/checkout + 内容寻址去重 + 分支独立 + 检出逐字节校验）+ F1 包/装配机制（装配图 G1-G5 + 统一键空间 + 增量 reconciliation + 撤包顺序 + L-Raise + E12 系统级优先 + 收敛 + pm 退出协议全序列）+ F1b 死亡报告通道（watch 9 注册/清除 + VU 致命 fault 死亡转换 + 死亡记录投递 exactly-once=5 + 批准时撤销 watch（协议退出无死亡记录）+ pm 失效流程 + 负向）+ F2 双 guest 跨 guest 只读共享（guest B2 偏移映射下启动 + A/B2 同一 HPA 共享区校验 + per-guest 定时器定向 VSTIP + 固定次序轮转 + B2 越界隔离负向）+ G Capability 权限（进程启动快照拷贝 + cap 命令组 + store checkout D40③ interception 检查点 + 用户级 revoke 快照实证 + timeboxed 授权 rdtime 真实过期 CapExpired + revoke CapDenied + SYSTEM 拒绝 + G OK）+ SBI shutdown，QEMU 退出码 0）"
exit 0
