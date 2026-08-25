#!/bin/sh
# ABI-1 外部验证入口（PLAN P0-B/ABI-1）。
#
# 只观察公共 Rust 契约、纯授权规则、kernel object 机制、目标 ELF 和架构债务
# 门，不向 PM、assembler 或其他 production service 注入 VERIFY 分支。当前不
# 启动 QEMU；正式 trap runtime 接入后，T3 probe 继续挂在本脚本而不是写回
# 生产服务。
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd)
TOOLCHAIN=${SCRIPTOS_RUST_TOOLCHAIN:-stable}
TARGET=riscv64gc-unknown-none-elf
KERNEL_ELF="$REPO_ROOT/target/$TARGET/release/sos-kernel"
FORMAL_BOOT_ELF="$REPO_ROOT/target/$TARGET/release/boot-formal-c3"

if ! command -v rustup >/dev/null 2>&1; then
    echo "formal ABI verification requires rustup" >&2
    exit 2
fi
if ! command -v rg >/dev/null 2>&1; then
    echo "formal ABI verification requires rg" >&2
    exit 2
fi

RUSTC_BIN=$(rustup which rustc --toolchain "$TOOLCHAIN")
CARGO_BIN=$(rustup which cargo --toolchain "$TOOLCHAIN")

find_nm() {
    for candidate in \
        "${SCRIPTOS_LLVM_NM:-}" \
        /opt/homebrew/opt/llvm/bin/llvm-nm \
        llvm-nm \
        riscv64-elf-nm
    do
        [ -n "$candidate" ] || continue
        if command -v "$candidate" >/dev/null 2>&1; then
            command -v "$candidate"
            return 0
        fi
        if [ -x "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    return 1
}

NM_BIN=$(find_nm) || {
    echo "formal ABI verification requires llvm-nm or riscv64-elf-nm" >&2
    exit 2
}

cd "$REPO_ROOT"

# Homebrew cargo + rustup target sysroot 会产生误导性的 missing core；cargo/rustc
# 必须来自同一 toolchain。
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" test \
    -p shared -p security -p layout-core -p packaging -p sos-kernel --lib --release
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" check -p packaging --bins --release

# `layout-core` 是 boot genesis sealer 与 SYSTEM MM 共用的 no_std 纯机制；
# 必须连同当前 SYSTEM MM consumer 独立证明可在正式 RV64 目标构建，不能只因
# kernel host fixture 的 dev-dependency 编过就声称完成迁移。
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" check \
    -p hivebase -p layout-core -p sos-services --lib --release --target "$TARGET"

if rg -n \
    '\b(scenario|run_rotation|read_boot_mode|mode_normal|mode_clean)[[:space:]]*\(' \
    crates/hivebase/src/formal_start.rs crates/hivebase/src/raw_boot.rs
then
    echo "formal raw boot path references the frozen legacy runtime" >&2
    exit 1
fi

env \
    RUSTC="$RUSTC_BIN" \
    RUSTFLAGS="-C link-arg=-Tcrates/sos-kernel/linker.ld -C panic=abort" \
    "$CARGO_BIN" build -p sos-kernel --release --target "$TARGET"

env \
    RUSTC="$RUSTC_BIN" \
    RUSTFLAGS="-C link-arg=-Tcrates/boot/linker.ld -C panic=abort" \
    "$CARGO_BIN" build -p boot --release --target "$TARGET" \
    --features formal-c3 --bin boot-formal-c3

if [ ! -f "$FORMAL_BOOT_ELF" ]; then
    echo "formal C3 boot ELF missing after build: $FORMAL_BOOT_ELF" >&2
    exit 1
fi
if "$NM_BIN" "$FORMAL_BOOT_ELF" | rg -n \
    'scenario|run_rotation|read_boot_mode|mode_normal|mode_clean|start_with_dtb'
then
    echo "formal C3 boot ELF retains a legacy runtime symbol" >&2
    exit 1
fi
if strings "$FORMAL_BOOT_ELF" | rg -n \
    'VERIFY|run_rotation|read_boot_mode|guest A|guest B|workspace A|workspace B'
then
    echo "formal C3 boot ELF retains a legacy runtime string" >&2
    exit 1
fi

if [ ! -f "$KERNEL_ELF" ]; then
    echo "kernel ELF missing after build: $KERNEL_ELF" >&2
    exit 1
fi

ABI_NM=$($NM_BIN -a "$KERNEL_ELF")
expect_absolute_symbol() {
    value=$1
    name=$2
    if ! printf '%s\n' "$ABI_NM" | rg -q "^$value [aA] $name$"; then
        echo "formal ABI ELF symbol mismatch: $name expected $value" >&2
        exit 1
    fi
}

expect_absolute_symbol 0000000000000002 SOS_KERNEL_ABI_REVISION
expect_absolute_symbol 0000000000000001 SOS_NATIVE_TRAP_ABI
expect_absolute_symbol 0000000000000000 SOS_CALL_CAP_INVOKE
expect_absolute_symbol 0000000000000001 SOS_CALL_WAIT_CONTROL
expect_absolute_symbol 0000000000000002 SOS_CALL_CURRENT_EXECUTION
expect_absolute_symbol 0000000000000018 SOS_HANDLE_SLOT_BITS
expect_absolute_symbol 0000000000000018 SOS_HANDLE_GENERATION_BITS
expect_absolute_symbol 0000000000000020 SOS_HANDLE_BOOT_MEMORY_HANDOFF

rustfmt --edition 2021 --check \
    machines/qemu-virt-m1-c3.rs \
    crates/boot/src/bin/formal-c3.rs \
    crates/packaging/src/lib.rs \
    crates/packaging/src/boot_bundle.rs \
    crates/packaging/src/kernel_bootstrap.rs \
    crates/packaging/src/raw_image.rs \
    crates/packaging/src/bin/build-c3-raw-image.rs \
    crates/shared/src/machine_generation.rs \
    crates/shared/src/boot_kernel.rs \
    crates/hivebase/src/formal_trap.rs \
    crates/hivebase/src/formal_start.rs \
    crates/hivebase/src/raw_boot.rs \
    crates/hivebase/src/csr.rs \
    crates/hivebase/src/mmu.rs \
    crates/hivebase/src/boot_private_handoff.rs \
    crates/hivebase/src/boot_store.rs \
    crates/layout-core/src/lib.rs \
    crates/shared/src/boot_root.rs \
    crates/shared/src/kernel_abi.rs \
    crates/security/src/lib.rs \
    crates/sos-kernel/src/boot_layout.rs \
    crates/sos-kernel/src/formal_bootstrap.rs \
    crates/sos-kernel/src/lib.rs \
    crates/sos-kernel/src/capability.rs \
    crates/sos-kernel/src/lifecycle.rs \
    crates/sos-kernel/src/objects.rs \
    crates/sos-kernel/src/wait.rs
./crates/boot/check-architecture-debt.sh
git diff --check

echo "formal ABI host/cross/ELF/debt verification passed"
