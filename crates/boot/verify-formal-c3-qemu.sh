#!/bin/sh
# Minimal C3 formal raw-slot QEMU observation harness.
#
# QEMU virt allocates its eight fixed transports from the high end when devices are
# added without a bus.  QEMU 11.0.3 was checked with `info qtree`: explicit
# virtio-mmio-bus.0 puts the block device at 0x10001000/IRQ1 and explicit
# virtio-mmio-bus.1 puts the RNG device at 0x10002000/IRQ2.  Keep these bindings
# because the live DTB is what HiveBase authenticates.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd)
TARGET=riscv64gc-unknown-none-elf
BUILD_TARGET_DIR=${CARGO_TARGET_DIR:-"$REPO_ROOT/target"}
case "$BUILD_TARGET_DIR" in
    /*) : ;;
    *) BUILD_TARGET_DIR="$REPO_ROOT/$BUILD_TARGET_DIR" ;;
esac
FIRMWARE="$SCRIPT_DIR/target/fw/rustsbi-prototyper.bin"
BOOT_ELF="$BUILD_TARGET_DIR/$TARGET/release/boot-formal-c3"
QEMU=${QEMU_SYSTEM_RISCV64:-qemu-system-riscv64}
POSITIVE_ANCHOR='[hivebase] formal raw-slot authenticated source + private owner installed; entering formal kernel'
FAILURE_PATTERN='\[hivebase\] formal D121 extent-ledger admission FAILED|\[hivebase\] formal D124 boot-memory profile admission FAILED|\[hivebase\] formal kernel trap rejected|boot attempt failed closed|\[hivebase\] formal raw-slot boot FAILED at|\[ScriptOS formal C3\] PANIC|\[ScriptOS formal C3\] early HS trap'

: "${SCRIPTOS_C3_RAW_IMAGE:?SCRIPTOS_C3_RAW_IMAGE must point to the signed formal-c3.raw}"
TIMEOUT_SECONDS=${SCRIPTOS_C3_QEMU_TIMEOUT_SECONDS:-30}
case "$TIMEOUT_SECONDS" in
    ''|*[!0-9]*)
        echo "SCRIPTOS_C3_QEMU_TIMEOUT_SECONDS must be a positive integer" >&2
        exit 2
        ;;
esac
if [ "$TIMEOUT_SECONDS" -eq 0 ]; then
    echo "SCRIPTOS_C3_QEMU_TIMEOUT_SECONDS must be a positive integer" >&2
    exit 2
fi

if ! command -v "$QEMU" >/dev/null 2>&1; then
    echo "missing QEMU: $QEMU" >&2
    exit 2
fi
for required in "$FIRMWARE" "$BOOT_ELF" "$SCRIPTOS_C3_RAW_IMAGE"; do
    if [ ! -r "$required" ] || [ ! -s "$required" ]; then
        if [ "$required" = "$FIRMWARE" ]; then
            echo "missing, unreadable, or empty firmware: $required (run crates/boot/build-fw.sh)" >&2
        else
            echo "missing, unreadable, or empty input: $required" >&2
        fi
        exit 2
    fi
done

# This is the small fixture contract for this harness: one signed raw image, modern
# block + RNG transports, and no generated image/build owner.
block_device='virtio-blk-device,drive=c3raw,bus=virtio-mmio-bus.0'
rng_device='virtio-rng-device,bus=virtio-mmio-bus.1'

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/scriptos-formal-c3-qemu.XXXXXX")
LOG="$TMP_DIR/qemu.log"
OBSERVATION="$TMP_DIR/observation.log"
RUN_IMAGE="$TMP_DIR/formal-c3.raw"
QEMU_PID=
RESULT=1
cleanup() {
    status=$?
    if [ -n "${QEMU_PID:-}" ] && kill -0 "$QEMU_PID" 2>/dev/null; then
        kill "$QEMU_PID" 2>/dev/null || true
        wait "$QEMU_PID" 2>/dev/null || true
    fi
    if [ "${RESULT:-1}" -ne 0 ] && [ -s "$LOG" ]; then
        echo "--- formal C3 QEMU log (failure) ---" >&2
        sed -n '1,240p' "$LOG" >&2
        echo "--- end formal C3 QEMU log ---" >&2
    fi
    find "$TMP_DIR" -type f -delete 2>/dev/null || true
    rmdir "$TMP_DIR" 2>/dev/null || true
    return "$status"
}
on_signal() {
    echo "formal C3 QEMU interrupted before the stage-only anchor" >&2
    exit 130
}
trap cleanup EXIT
trap on_signal INT TERM

# RecoverOpen writes to the raw store during boot. Each observation owns a private copy so
# the authenticated builder input stays reproducible across successful and failed runs.
cp "$SCRIPTOS_C3_RAW_IMAGE" "$RUN_IMAGE"
: > "$LOG"

# The shared FrameLedger still reserves 106 legacy extents until C7. At 256 MiB only
# 22 remain: the measured eleven-root construction exhausts them during kernel copying.
# 512 MiB admits that same inventory plus source, resident arena and protected floors.
# This harness retains its stage-only assertion; RAM size does not enable new roots.
"$QEMU" \
    -M virt -cpu rv64 -m 512M -smp 1 -nographic \
    -bios "$FIRMWARE" \
    -kernel "$BOOT_ELF" \
    -global virtio-mmio.force-legacy=false \
    -drive "if=none,file=$RUN_IMAGE,format=raw,id=c3raw" \
    -device "$block_device" \
    -device "$rng_device" \
    >"$LOG" 2>&1 &
QEMU_PID=$!

deadline=$(( $(date +%s) + TIMEOUT_SECONDS ))
while :; do
    exited=0
    if ! kill -0 "$QEMU_PID" 2>/dev/null; then
        exited=1
    fi
    # Both verdicts must inspect the same captured bytes. Checking the live log twice can
    # miss a failure written between the negative check and the positive anchor check.
    cp "$LOG" "$OBSERVATION"
    if grep -Eq "$FAILURE_PATTERN" "$OBSERVATION"; then
        echo "formal C3 QEMU failed during the stage-only observation" >&2
        exit 1
    fi
    if grep -Fq "$POSITIVE_ANCHOR" "$OBSERVATION"; then
        RESULT=0
        echo "formal C3 QEMU stage-only/pass: authenticated source + private owner installed"
        exit 0
    fi
    if [ "$exited" -eq 1 ]; then
        echo "formal C3 QEMU exited before the stage-only anchor" >&2
        exit 1
    fi
    if [ "$(date +%s)" -ge "$deadline" ]; then
        echo "formal C3 QEMU timed out before the stage-only anchor" >&2
        exit 1
    fi
    sleep 1
done
