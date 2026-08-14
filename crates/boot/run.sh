#!/bin/sh
# ScriptOS 启动链运行脚本（真实 QEMU 验证，Task A + B1 + B2 + C1 + C2 + D1 + D2 + E2b + F1）。
#
# 启动链（ARCHITECTURE.md D27/D28/D29/D30/D33/D34/D35/D36/D42/D43/D44）：
#   QEMU BootROM → rustsbi-qemu（M 态 trap + SBI）→ boot（HS，链接 0x80200000）
# boot 实测 hgatp 打印 HS 确认，交接 hivebase（Task B1/B2/C1）：B1 回归
# （A 非法指令隔离终止、B 完整运行）→ B2 场景（C 越界遏制、destroy/reuse、
# restart、配额拒绝、SYSTEM 拒绝）→ 内核 guest（sos-kernel，镜像由
# -device loader 装入 0x85000000）→ VS 定时器时间片轮转 → IPC/阻塞调度
# （C1/C2 证据）→ D1 服务栈（service-pm/client-test 平铺镜像由 loader 装入
# 固定 HPA，内核 process_create 映射 VA 0x40000000 → P1 真实 IPC 请求
# 创建 P3 → P3 独立地址空间运行）→ D2 服务栈（service-mm/service-ipc-reg
# 平铺镜像由 loader 装入 → P1 真实 IPC alloc/free/复用 + register/lookup/
# NotFound + 阈值预扩容 + E6 回收重试）→ E2b 存储服务（IPC-REG 编排创建
# service-store/client-store：store 向 MM 申请 3 块 RAM 后端；client 经
# 共享映射 commit/checkout/branch/history；去重/分支独立/逐字节校验证据）
# → F1 包/装配机制（service-assembler pid 8：装配图 G1-G5 → 统一键空间
# 绑定 → 增量 reconciliation → 撤包顺序 → L-Raise → E12 系统级优先 →
# 收敛检查 → pm 退出协议全序列 → IPC-REG 终局 → pm 自退）→ 内核 SRST shutdown。
#
# 用法：./run.sh（可从任意目录调用；需先分别构建 boot / sos-kernel /
#   shared / sos-services；固件已锁定，勿重新构建）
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
# "[sos-services] F1b OK:"（F1b 场景收口）。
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

echo "启动真实启动链: QEMU BootROM -> rustsbi-qemu(M) -> boot(HS)..."
echo "固件: $FW"
echo "内核: $ELF"
echo "服务镜像: PM 0x86C00000, P3 0x86E00000, MM 0x85200000, IPC-REG 0x85400000, STORE 0x86200000, CLIENT-STORE 0x86400000, ASSEMBLER 0x86600000"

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

echo ""
echo "OK: 真实启动链验证通过（rustsbi 引导 + HS 确认 + B1 隔离 + B2 quota/lifecycle + C1 定时器轮转 + C2 IPC 语义 + D1 服务栈（弹性扩容 + 真实 IPC 进程创建 + 独立地址空间）+ D2 服务栈（MM 区块 alloc/free/复用 + IPC-REG 注册/NotFound + 阈值预扩容 + E6 回收归因）+ E2b 存储服务（store RAM 后端 3 块 + 共享映射 commit/checkout + 内容寻址去重 + 分支独立 + 检出逐字节校验）+ F1 包/装配机制（装配图 G1-G5 + 统一键空间 + 增量 reconciliation + 撤包顺序 + L-Raise + E12 系统级优先 + 收敛 + pm 退出协议全序列）+ F1b 死亡报告通道（watch 9 注册/清除 + VU 致命 fault 死亡转换 + 死亡记录投递 exactly-once=5 + 批准时撤销 watch（协议退出无死亡记录）+ pm 失效流程 + 负向）+ SBI shutdown，QEMU 退出码 0）"
exit 0
