#!/bin/sh
# D121 resource-only hart/RAM harness.
#
# Uses only firmware + boot ELF. It stops each QEMU instance after HiveBase proves the exact
# DTB-enabled set online, RPC-reachable and halt-acknowledged, and proves RAM above the frozen
# 256MiB runtime boundary allocatable and recoverable. No legacy guest/service images are needed.
# The full production regression remains run.sh's responsibility.

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd) || exit 9
cd "$SCRIPT_DIR" || exit 9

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
    echo "错误: 需要 $FW 与 boot release ELF（先 ./build-fw.sh，并从 crates/boot 执行 cargo build --release）" >&2
    exit 1
fi
if ! command -v qemu-system-riscv64 >/dev/null 2>&1; then
    echo "错误: 未找到 qemu-system-riscv64" >&2
    exit 1
fi

ACTIVE_QEMU_PID=""
cleanup_qemu() {
    if [ -n "$ACTIVE_QEMU_PID" ] && kill -0 "$ACTIVE_QEMU_PID" 2>/dev/null; then
        kill -TERM "$ACTIVE_QEMU_PID" 2>/dev/null || true
        wait "$ACTIVE_QEMU_PID" 2>/dev/null || true
    fi
    ACTIVE_QEMU_PID=""
}
trap cleanup_qemu EXIT HUP INT TERM

run_case() {
    smp="$1"
    mask="$2"
    log="$3"
    expected_secondaries=$((smp - 1))
    inventory_line="[hivebase] D121 hart inventory: $smp enabled, mask $mask"
    online_line="[hivebase] D121 hart online: $smp/$smp, enabled mask $mask, online mask $mask"
    fence_line="[hivebase] D121 remote fence: target mask $mask, translation ack mask $mask, icache ack mask $mask"

    : > "$log"
    qemu-system-riscv64 -M virt -cpu rv64 -m 256M -nographic -smp "$smp" \
        -bios "$FW" -kernel "$ELF" > "$log" 2>&1 &
    ACTIVE_QEMU_PID=$!

    polls=0
    observed=0
    while [ "$polls" -lt 400 ]; do
        if grep -qF "$online_line" "$log"; then
            observed=1
            break
        fi
        if ! kill -0 "$ACTIVE_QEMU_PID" 2>/dev/null; then
            break
        fi
        polls=$((polls + 1))
        sleep 0.05
    done
    cleanup_qemu

    if [ "$observed" -ne 1 ]; then
        echo "错误: -smp $smp 未完成 exact enabled=online 对账" >&2
        echo "完整日志: $log" >&2
        return 1
    fi
    if ! grep -qF "$inventory_line" "$log"; then
        echo "错误: -smp $smp inventory mask 不匹配" >&2
        echo "完整日志: $log" >&2
        return 1
    fi
    if [ "$(grep -cF "$fence_line" "$log" || true)" -ne 1 ]; then
        echo "错误: -smp $smp 未完成 exact remote translation/I-cache ack" >&2
        echo "完整日志: $log" >&2
        return 1
    fi

    entered=$(grep -cE "\[hivebase\] hart [0-3]: entered HS \(S2-1\)" "$log" || true)
    kicked=$(grep -cE "\[hivebase\] hart [0-3]: kick received \(S2-1\)" "$log" || true)
    frames=$(grep -cE "\[hivebase\] S2-2 host_frame hart [0-3] ok" "$log" || true)
    rpcs=$(grep -cE "\[hivebase\] S2-4 rpc hart [0-3] ok" "$log" || true)
    acks=$(grep -cE "\[hivebase\] S2-5 halt ack hart [0-3]" "$log" || true)

    if [ "$entered" -ne "$expected_secondaries" ] \
        || [ "$kicked" -ne "$expected_secondaries" ] \
        || [ "$frames" -ne "$smp" ] \
        || [ "$rpcs" -ne "$expected_secondaries" ] \
        || [ "$acks" -ne "$expected_secondaries" ]; then
        echo "错误: -smp $smp 消费计数不精确: entered=$entered kicked=$kicked frames=$frames rpc=$rpcs ack=$acks" >&2
        echo "完整日志: $log" >&2
        return 1
    fi

    if [ "$smp" -eq 1 ]; then
        if ! grep -qF "[hivebase] S2-1 hart_start skipped (DTB enabled set contains only init hart)" "$log"; then
            echo "错误: -smp 1 未证明 inventory 只有 init hart" >&2
            echo "完整日志: $log" >&2
            return 1
        fi
    elif ! grep -qF "[hivebase] S2-5 halt quorum ok" "$log"; then
        echo "错误: -smp $smp 未见 halt quorum" >&2
        echo "完整日志: $log" >&2
        return 1
    fi

    echo "D121 hart OK: -smp $smp inventory=$mask = online=$mask = remote-fence-ack; log: $log"
}

run_ram_case() {
    memory_mib="$1"
    expected_frames="$2"
    expected_reserved="$3"
    expected_free="$4"
    log="$5"
    ledger_line="[hivebase] D121 physical extent ledger: 1 RAM range(s), $memory_mib MiB raw, $expected_frames managed extent(s), $expected_reserved reserved, $expected_free free, 0 alignment-tail byte(s)"
    roundtrip_line="[hivebase] D121 extended RAM roundtrip: 0x0000000090000000 allocated/freed above legacy boundary"

    : > "$log"
    qemu-system-riscv64 -M virt -cpu rv64 -m "${memory_mib}M" -nographic -smp 1 \
        -bios "$FW" -kernel "$ELF" > "$log" 2>&1 &
    ACTIVE_QEMU_PID=$!

    polls=0
    observed=0
    while [ "$polls" -lt 400 ]; do
        if grep -qF "$roundtrip_line" "$log"; then
            observed=1
            break
        fi
        if ! kill -0 "$ACTIVE_QEMU_PID" 2>/dev/null; then
            break
        fi
        polls=$((polls + 1))
        sleep 0.05
    done
    cleanup_qemu

    if [ "$observed" -ne 1 ] || ! grep -qF "$ledger_line" "$log"; then
        echo "错误: -m ${memory_mib}M 未证明完整 RAM ledger 与高位帧往返" >&2
        echo "完整日志: $log" >&2
        return 1
    fi
    if grep -qF "D121 physical extent ledger admission FAILED" "$log" \
        || grep -qF "D121 physical extent ledger roundtrip FAILED" "$log"; then
        echo "错误: -m ${memory_mib}M 出现 physical extent ledger 失败证据" >&2
        echo "完整日志: $log" >&2
        return 1
    fi

    echo "D121 RAM OK: -m ${memory_mib}M frames=$expected_frames reserved=$expected_reserved free=$expected_free; log: $log"
}

run_case 1 0x0000000000000001 target/mp1.log || exit 1
run_case 2 0x0000000000000003 target/mp2.log || exit 1
run_case 4 0x000000000000000f target/mp4.log || exit 1
# f571914 added the fixed service-image reservation 0x8F600000..0x8FE00000
# (four 2 MiB extents) to the original 106-extent legacy set; the current exact
# reservation count is therefore 110, with free counts derived from managed frames.
run_ram_case 512 256 110 146 target/ram512.log || exit 1
run_ram_case 1024 512 110 402 target/ram1024.log || exit 1

echo "D121 resource matrix OK: -smp 1/2/4 exact hart reconciliation; -m 512M/1024M physical extent ledger and high-frame recovery"
