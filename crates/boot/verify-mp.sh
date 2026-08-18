#!/bin/sh
# S2-1 多 hart 锚点（D63）：-smp 2 副 hart 进入 HS + IPI。
# VERIFY 保持 ./run.sh（-smp 1）逐字零回归。本脚本不跑全链判定。
#
# 只需固件 + boot ELF（副 hart 在 hivebase::start 的 B1 场景之前拉起；
# 不装内核/服务镜像——F2 会在空 0x85000000 上失败，超时杀掉即可）。
cd /Users/lordcasser/workspace/projects/ScriptOS/crates/boot || exit 9
FW="target/fw/rustsbi-prototyper.bin"
ELF=""
for candidate in "../../target/riscv64gc-unknown-none-elf/release/boot" \
                 "target/riscv64gc-unknown-none-elf/release/boot"; do
    if [ -f "$candidate" ]; then
        ELF="$candidate"
        break
    fi
done
if [ ! -f "$FW" ] || [ -z "$ELF" ]; then
    echo "错误: 需要 $FW 与 boot release ELF（先 ./build-fw.sh 且 cargo build -p boot --release）" >&2
    exit 1
fi
LOG="target/mp.log"
: > "$LOG"
qemu-system-riscv64 -M virt -cpu rv64 -m 256M -nographic -smp 2 \
    -bios "$FW" -kernel "$ELF" > "$LOG" 2>&1 &
QEMU_PID=$!
( sleep 20; kill -TERM "$QEMU_PID" 2>/dev/null; sleep 1; kill -KILL "$QEMU_PID" 2>/dev/null ) &
wait "$QEMU_PID" 2>/dev/null
# boot hart 由 QEMU 竞速（可能是 0 或 1）。副 hart = 另一个。
if ! grep -qE "\[hivebase\] hart [01]: entered HS \(S2-1\)" "$LOG"; then
    echo "错误: 未找到副 hart 进入行（S2-1）" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qE "\[hivebase\] hart [01]: kick received \(S2-1\)" "$LOG"; then
    echo "错误: 未找到副 hart kick 行（S2-1 唤醒可见性）" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] S2-1 hart_start hart 1 -> error 0" "$LOG" \
    && ! grep -qF "[hivebase] hart 0: entered HS (S2-1)" "$LOG"; then
    echo "错误: 未见 hart_start(1) 成功，也未见 hart 0 作为副 hart 进入" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qE "\[hivebase\] S2-2 host_frame hart [01] ok" "$LOG"; then
    echo "错误: 未见 S2-2 per-hart HOST_FRAMES 回读行" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qE "\[hivebase\] S2-4 rpc hart [01] ok" "$LOG"; then
    echo "错误: 未见 S2-4 跨 hart RPC ping 往返行" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qE "\[hivebase\] S2-5 halt ack hart [01]" "$LOG"; then
    echo "错误: 未见 S2-5 副 hart halt ack" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
if ! grep -qF "[hivebase] S2-5 halt quorum ok" "$LOG"; then
    echo "错误: 未见 S2-5 halt quorum" >&2
    echo "完整日志: $LOG" >&2
    exit 1
fi
echo "S2-1/S2-5 OK: -smp 2 进入 + frame + RPC + halt quorum；日志: $LOG"

# ---- -smp 4 验收（里程碑 M5 / D56）----
LOG4="target/mp4.log"
: > "$LOG4"
qemu-system-riscv64 -M virt -cpu rv64 -m 256M -nographic -smp 4 \
    -bios "$FW" -kernel "$ELF" > "$LOG4" 2>&1 &
QEMU_PID=$!
( sleep 20; kill -TERM "$QEMU_PID" 2>/dev/null; sleep 1; kill -KILL "$QEMU_PID" 2>/dev/null ) &
wait "$QEMU_PID" 2>/dev/null
ENTERED=$(grep -cE "\[hivebase\] hart [0-3]: entered HS \(S2-1\)" "$LOG4" || true)
KICKED=$(grep -cE "\[hivebase\] hart [0-3]: kick received \(S2-1\)" "$LOG4" || true)
FRAMES=$(grep -cE "\[hivebase\] S2-2 host_frame hart [0-3] ok" "$LOG4" || true)
RPCS=$(grep -cE "\[hivebase\] S2-4 rpc hart [0-3] ok" "$LOG4" || true)
ACKS=$(grep -cE "\[hivebase\] S2-5 halt ack hart [0-3]" "$LOG4" || true)
if [ "$ENTERED" -lt 3 ]; then
    echo "错误: -smp 4 副 hart 进入行 = ${ENTERED}（期望 ≥3）" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
if [ "$KICKED" -lt 3 ]; then
    echo "错误: -smp 4 kick 行 = ${KICKED}（期望 ≥3）" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
if [ "$FRAMES" -lt 4 ]; then
    echo "错误: -smp 4 host_frame 行 = ${FRAMES}（期望 ≥4 = init+3 副）" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
if [ "$RPCS" -lt 3 ]; then
    echo "错误: -smp 4 rpc 行 = ${RPCS}（期望 ≥3）" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
if [ "$ACKS" -lt 3 ]; then
    echo "错误: -smp 4 halt ack 行 = ${ACKS}（期望 ≥3）" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
if ! grep -qF "[hivebase] S2-5 halt quorum ok" "$LOG4"; then
    echo "错误: -smp 4 未见 halt quorum" >&2
    echo "完整日志: $LOG4" >&2
    exit 1
fi
echo "S2-1/S2-5 OK: -smp 4 三副 hart 进入 + frame + RPC + halt quorum；日志: $LOG4"
exit 0
