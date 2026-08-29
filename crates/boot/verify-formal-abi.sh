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
FORMAL_KERNEL_TOOLCHAIN=${SCRIPTOS_FORMAL_KERNEL_TOOLCHAIN:-nightly-2026-07-20}
TARGET=riscv64gc-unknown-none-elf
SCRIPTOS_BUILD_TARGET_DIR=${CARGO_TARGET_DIR:-"$REPO_ROOT/target"}
KERNEL_ELF="$SCRIPTOS_BUILD_TARGET_DIR/$TARGET/release/sos-kernel"
FORMAL_BOOT_ELF="$SCRIPTOS_BUILD_TARGET_DIR/$TARGET/release/boot-formal-c3"
FORMAL_NATIVE_TARGET=targets/scriptos-rv64.json
FORMAL_KERNEL_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/sos-kernel-formal-c3"
FORMAL_NATIVE_PROBE_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-native-contract-probe"
FORMAL_PM_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-pm"
FORMAL_MM_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-mm"
FORMAL_BLOCK_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-block"
FORMAL_RNG_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-rng"
FORMAL_RAW_STORE_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-raw-store"
FORMAL_NATIVE_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/linker.ld"
FORMAL_DRIVER_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/driver-linker.ld"
FORMAL_RAW_STORE_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/raw-store-linker.ld"
FORMAL_NATIVE_CARGO_CONTRACT="-Z json-target-spec; -Z build-std=core,compiler_builtins; -Z build-std-features=compiler-builtins-mem"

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

find_readelf() {
    for candidate in \
        "${SCRIPTOS_LLVM_READELF:-}" \
        /opt/homebrew/opt/llvm/bin/llvm-readelf \
        llvm-readelf \
        riscv64-elf-readelf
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
READELF_BIN=$(find_readelf) || {
    echo "formal kernel verification requires llvm-readelf or riscv64-elf-readelf" >&2
    exit 2
}

FORMAL_RUSTC_BIN=$(rustup which rustc --toolchain "$FORMAL_KERNEL_TOOLCHAIN") || {
    echo "formal kernel verification requires $FORMAL_KERNEL_TOOLCHAIN" >&2
    exit 2
}
FORMAL_CARGO_BIN=$(rustup which cargo --toolchain "$FORMAL_KERNEL_TOOLCHAIN") || {
    echo "formal kernel verification requires cargo from $FORMAL_KERNEL_TOOLCHAIN" >&2
    exit 2
}
FORMAL_NATIVE_COMPILER_CONTRACT=$($FORMAL_RUSTC_BIN -vV)
if ! rustup component list --toolchain "$FORMAL_KERNEL_TOOLCHAIN" | rg -q '^rust-src .*installed'; then
    echo "formal kernel verification requires rust-src for $FORMAL_KERNEL_TOOLCHAIN" >&2
    exit 2
fi

cd "$REPO_ROOT"

# Homebrew cargo + rustup target sysroot 会产生误导性的 missing core；cargo/rustc
# 必须来自同一 toolchain。
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" test \
    -p shared -p security -p layout-core -p entropy-core -p packaging -p runtime-native \
    -p scriptos-system-services -p sos-kernel --lib --release
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" check -p packaging --bins --release

# `layout-core` 与 `entropy-core` 都是 authority-free、no_std 纯机制；
# 必须连同当前 SYSTEM MM consumer 独立证明可在正式 RV64 目标构建，不能只因
# host fixture 或 host KAT 编过就声称完成迁移。
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" check \
    -p hivebase -p layout-core -p entropy-core -p sos-services --lib --release --target "$TARGET"

# Entropy 的 HMAC/SHA/zeroize dependency closure 还必须在 exact ScriptOS
# target + rebuilt core 上成立；none-elf 成功不能替代这条 production target 证据。
env RUSTC="$FORMAL_RUSTC_BIN" "$FORMAL_CARGO_BIN" check \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p entropy-core --release --target "$FORMAL_NATIVE_TARGET"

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

# The formal SoS is a distinct zero-based ET_DYN built with a PIC core/sysroot. Falling back to
# the precompiled none-elf core would reintroduce R_RISCV_64 and is therefore forbidden.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="-Zunstable-options -C panic=immediate-abort \
        -C link-arg=-pie -C link-arg=--no-dynamic-linker \
        -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
        -C link-arg=-Tcrates/sos-kernel/formal-linker.ld" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p sos-kernel --release --target "$FORMAL_NATIVE_TARGET" \
    --features formal-c3 --bin sos-kernel-formal-c3

# Native VU binaries use the exact same ScriptOS OS/ISA/codegen target. Only their entry/linker
# and offline artifact policy differ from the SoS kernel.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p runtime-native --release --target "$FORMAL_NATIVE_TARGET" \
    --bin scriptos-native-contract-probe

# The first real C3 SYSTEM roots use the same target/runtime contract as ordinary Native VU code.
# They are not wired into the machine manifest until all closed-world roots exist.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --bin scriptos-pm --bin scriptos-mm

# Device drivers use the same Native target but a stricter linker contract: the dedicated DMA
# PT_LOAD is producer input and must never be merged into ordinary BSS/data.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_DRIVER_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --bin scriptos-block --bin scriptos-rng

# The raw-store root has two separate owner-local CPU bulk mappings and one private staging
# mapping. None may be merged into BSS or treated as driver DMA.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_RAW_STORE_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --bin scriptos-raw-store

if [ ! -f "$FORMAL_BOOT_ELF" ]; then
    echo "formal C3 boot ELF missing after build: $FORMAL_BOOT_ELF" >&2
    exit 1
fi

if [ ! -f "$FORMAL_KERNEL_ELF" ]; then
    echo "formal SoS kernel ELF missing after build: $FORMAL_KERNEL_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_NATIVE_PROBE_ELF" ]; then
    echo "formal Native contract probe ELF missing after build: $FORMAL_NATIVE_PROBE_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_PM_ELF" ]; then
    echo "formal PM SYSTEM root ELF missing after build: $FORMAL_PM_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_MM_ELF" ]; then
    echo "formal MM SYSTEM root ELF missing after build: $FORMAL_MM_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_BLOCK_ELF" ]; then
    echo "formal block SYSTEM root ELF missing after build: $FORMAL_BLOCK_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_RNG_ELF" ]; then
    echo "formal rng SYSTEM root ELF missing after build: $FORMAL_RNG_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_RAW_STORE_ELF" ]; then
    echo "formal raw-store SYSTEM root ELF missing after build: $FORMAL_RAW_STORE_ELF" >&2
    exit 1
fi
FORMAL_KERNEL_HEADER=$($READELF_BIN -h "$FORMAL_KERNEL_ELF")
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Type:[[:space:]]+DYN'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Machine:[[:space:]]+RISC-V'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Entry point address:[[:space:]]+0x0'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Flags:[[:space:]]+0x1, RVC'
if ! "$READELF_BIN" -r "$FORMAL_KERNEL_ELF" | rg -q 'There are no relocations'; then
    echo "formal SoS kernel ELF retains a runtime relocation" >&2
    exit 1
fi
if "$READELF_BIN" -l "$FORMAL_KERNEL_ELF" | rg -q 'INTERP|LOAD.*RWE'; then
    echo "formal SoS kernel ELF has an interpreter or W+X load segment" >&2
    exit 1
fi
FORMAL_KERNEL_NM=$($NM_BIN -a "$FORMAL_KERNEL_ELF")
printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q '^0000000000000000 [tT] _start$'
printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q ' [bB] FORMAL_BOOTSTRAP_ROOT_FACT$'
printf '%s\n' "$FORMAL_KERNEL_NM" | \
    rg -q '^0000000000010000 [aA] SOS_BOOTSTRAP_MIN_STACK_BYTES$'
if printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q \
    'copy_image|p1_start|p2_start|scenario|run_rotation|read_boot_mode|GuestContext'
then
    echo "formal SoS kernel ELF retains a legacy kernel/runtime symbol" >&2
    exit 1
fi

verify_native_vu_elf() {
    native_elf=$1
    native_label=$2
    native_header=$($READELF_BIN -h "$native_elf")
    printf '%s\n' "$native_header" | rg -q 'Type:[[:space:]]+DYN'
    printf '%s\n' "$native_header" | rg -q 'Machine:[[:space:]]+RISC-V'
    printf '%s\n' "$native_header" | rg -q 'Entry point address:[[:space:]]+0x0'
    printf '%s\n' "$native_header" | rg -q 'Flags:[[:space:]]+0x1, RVC'
    if ! "$READELF_BIN" -r "$native_elf" | rg -q 'There are no relocations'; then
        echo "$native_label retains a runtime relocation" >&2
        exit 1
    fi
    if "$READELF_BIN" -l "$native_elf" | rg -q 'INTERP|LOAD.*RWE'; then
        echo "$native_label has an interpreter or W+X load segment" >&2
        exit 1
    fi
    native_nm=$($NM_BIN -a "$native_elf")
    printf '%s\n' "$native_nm" | rg -q '^0000000000000000 [tT] _start$'
}

verify_native_vu_elf "$FORMAL_NATIVE_PROBE_ELF" "formal Native contract probe"
verify_native_vu_elf "$FORMAL_PM_ELF" "formal PM SYSTEM root"
verify_native_vu_elf "$FORMAL_MM_ELF" "formal MM SYSTEM root"
verify_native_vu_elf "$FORMAL_BLOCK_ELF" "formal block SYSTEM root"
verify_native_vu_elf "$FORMAL_RNG_ELF" "formal rng SYSTEM root"
verify_native_vu_elf "$FORMAL_RAW_STORE_ELF" "formal raw-store SYSTEM root"
for formal_driver_elf in "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF"
do
    if ! "$NM_BIN" -a "$formal_driver_elf" | rg -q \
        ' [aA] __scriptos_driver_dma_start$'
    then
        echo "formal driver SYSTEM root is missing the producer-bound DMA marker: $formal_driver_elf" >&2
        exit 1
    fi
done
for raw_store_marker in \
    __scriptos_raw_store_read_buffer_start \
    __scriptos_raw_store_write_buffer_start \
    __scriptos_raw_store_staging_start
do
    if ! "$NM_BIN" -a "$FORMAL_RAW_STORE_ELF" | rg -q " [aA] $raw_store_marker\$"; then
        echo "formal raw-store SYSTEM root is missing $raw_store_marker" >&2
        exit 1
    fi
done
if "$NM_BIN" -a "$FORMAL_PM_ELF" "$FORMAL_MM_ELF" "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF" "$FORMAL_RAW_STORE_ELF" | rg -q \
    'sos_services|service_pm|pid_message|scenario|run_rotation|read_boot_mode|GuestContext'
then
    echo "formal SYSTEM root retains a frozen legacy runtime symbol" >&2
    exit 1
fi
if strings "$FORMAL_PM_ELF" "$FORMAL_MM_ELF" "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF" "$FORMAL_RAW_STORE_ELF" | rg -q \
    'VERIFY|run_rotation|read_boot_mode|guest A|guest B|workspace A|workspace B'
then
    echo "formal SYSTEM root retains a frozen legacy runtime string" >&2
    exit 1
fi

KERNEL_ARTIFACT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/scriptos-kernel-artifact.XXXXXX")
# Exercise detached provenance with a public test-only Ed25519 seed. No production trust policy
# contains this key. PKCS#8 DER = canonical Ed25519 header + 32 bytes of 0x53.
FORMAL_PROVENANCE_KEY="$KERNEL_ARTIFACT_DIR/formal-provenance-test-key.der"
printf '\060\056\002\001\000\060\005\006\003\053\145\160\004\042\004\040\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123' > "$FORMAL_PROVENANCE_KEY"
FORMAL_SOURCE_REVISION_DIGEST=1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_SOURCE_CONTENT_DIGEST=2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_BUILD_ENVIRONMENT_DIGEST=3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_BUILDER_IDENTITY=4123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
cleanup_kernel_artifact() {
    case "$KERNEL_ARTIFACT_DIR" in
        "${TMPDIR:-/tmp}"/scriptos-kernel-artifact.*)
            rm -rf -- "$KERNEL_ARTIFACT_DIR"
            ;;
        *)
            echo "refusing to clean unexpected artifact path: $KERNEL_ARTIFACT_DIR" >&2
            ;;
    esac
}
trap cleanup_kernel_artifact EXIT HUP INT TERM
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-kernel-artifact -- \
    --elf "$FORMAL_KERNEL_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/kernel.plan" \
    --image "$KERNEL_ARTIFACT_DIR/kernel.image" \
    --kernel-image-object 5 \
    --stack-bytes 65536 \
    --page-table-bytes 262144
test -s "$KERNEL_ARTIFACT_DIR/kernel.plan"
test -s "$KERNEL_ARTIFACT_DIR/kernel.image"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-system-root-artifact -- \
    --elf "$FORMAL_PM_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/pm.plan" \
    --image "$KERNEL_ARTIFACT_DIR/pm.image" \
    --provenance "$KERNEL_ARTIFACT_DIR/pm.provenance" \
    --root-image-object 1 \
    --stack-bytes 65536 \
    --system-root-contract pm-v1.1 \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --codegen-contract "$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    --linker-script crates/runtime-native/linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-trust-policy-epoch 1 \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY"
test -s "$KERNEL_ARTIFACT_DIR/pm.plan"
test -s "$KERNEL_ARTIFACT_DIR/pm.image"
test -s "$KERNEL_ARTIFACT_DIR/pm.provenance"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-system-root-artifact -- \
    --elf "$FORMAL_MM_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/mm.plan" \
    --image "$KERNEL_ARTIFACT_DIR/mm.image" \
    --provenance "$KERNEL_ARTIFACT_DIR/mm.provenance" \
    --root-image-object 2 \
    --stack-bytes 65536 \
    --system-root-contract mm-v4.1 \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --codegen-contract "$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    --linker-script crates/runtime-native/linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-trust-policy-epoch 1 \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY"
test -s "$KERNEL_ARTIFACT_DIR/mm.plan"
test -s "$KERNEL_ARTIFACT_DIR/mm.image"
test -s "$KERNEL_ARTIFACT_DIR/mm.provenance"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-system-root-artifact -- \
    --elf "$FORMAL_BLOCK_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/block.plan" \
    --image "$KERNEL_ARTIFACT_DIR/block.image" \
    --provenance "$KERNEL_ARTIFACT_DIR/block.provenance" \
    --root-image-object 3 \
    --stack-bytes 65536 \
    --system-root-contract block-v1.1 \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --codegen-contract "$FORMAL_DRIVER_CODEGEN_CONTRACT" \
    --linker-script crates/runtime-native/driver-linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-trust-policy-epoch 1 \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY"
test -s "$KERNEL_ARTIFACT_DIR/block.plan"
test -s "$KERNEL_ARTIFACT_DIR/block.image"
test -s "$KERNEL_ARTIFACT_DIR/block.provenance"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-system-root-artifact -- \
    --elf "$FORMAL_RNG_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/rng.plan" \
    --image "$KERNEL_ARTIFACT_DIR/rng.image" \
    --provenance "$KERNEL_ARTIFACT_DIR/rng.provenance" \
    --root-image-object 4 \
    --stack-bytes 65536 \
    --system-root-contract rng-v1.1 \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --codegen-contract "$FORMAL_DRIVER_CODEGEN_CONTRACT" \
    --linker-script crates/runtime-native/driver-linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-trust-policy-epoch 1 \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY"
test -s "$KERNEL_ARTIFACT_DIR/rng.plan"
test -s "$KERNEL_ARTIFACT_DIR/rng.image"
test -s "$KERNEL_ARTIFACT_DIR/rng.provenance"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-system-root-artifact -- \
    --elf "$FORMAL_RAW_STORE_ELF" \
    --plan "$KERNEL_ARTIFACT_DIR/raw-store.plan" \
    --image "$KERNEL_ARTIFACT_DIR/raw-store.image" \
    --provenance "$KERNEL_ARTIFACT_DIR/raw-store.provenance" \
    --root-image-object 5 \
    --stack-bytes 65536 \
    --system-root-contract raw-store-v1.1 \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --codegen-contract "$FORMAL_RAW_STORE_CODEGEN_CONTRACT" \
    --linker-script crates/runtime-native/raw-store-linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-trust-policy-epoch 1 \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY"
test -s "$KERNEL_ARTIFACT_DIR/raw-store.plan"
test -s "$KERNEL_ARTIFACT_DIR/raw-store.image"
test -s "$KERNEL_ARTIFACT_DIR/raw-store.provenance"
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

expect_absolute_symbol 0000000000000005 SOS_KERNEL_ABI_REVISION
expect_absolute_symbol 0000000000000001 SOS_NATIVE_TRAP_ABI
expect_absolute_symbol 0000000000000000 SOS_CALL_CAP_INVOKE
expect_absolute_symbol 0000000000000001 SOS_CALL_WAIT_CONTROL
expect_absolute_symbol 0000000000000002 SOS_CALL_CURRENT_EXECUTION
expect_absolute_symbol 0000000000000018 SOS_HANDLE_SLOT_BITS
expect_absolute_symbol 0000000000000018 SOS_HANDLE_GENERATION_BITS
expect_absolute_symbol 0000000000000020 SOS_HANDLE_BOOT_MEMORY_HANDOFF

for uaccess_symbol in \
    __scriptos_uaccess_copy \
    __scriptos_uaccess_load_byte \
    __scriptos_uaccess_store_byte \
    __scriptos_uaccess_fault_resume \
    _uaccess_fault_trap
do
    if ! printf '%s\n' "$ABI_NM" | rg -q "^[0-9a-fA-F]{16} [tT] $uaccess_symbol$"; then
        echo "formal ABI ELF is missing fault-safe uaccess symbol: $uaccess_symbol" >&2
        exit 1
    fi
done

rustfmt --edition 2021 --check \
    machines/qemu-virt-m1-c3.rs \
    crates/boot/src/bin/formal-c3.rs \
    crates/packaging/src/lib.rs \
    crates/packaging/src/boot_bundle.rs \
    crates/packaging/src/kernel_elf.rs \
    crates/packaging/src/kernel_bootstrap.rs \
    crates/packaging/src/raw_image.rs \
    crates/packaging/src/root_elf.rs \
    crates/packaging/src/system_root_package.rs \
    crates/packaging/src/bin/build-c3-raw-image.rs \
    crates/packaging/src/bin/build-kernel-artifact.rs \
    crates/packaging/src/bin/build-system-root-artifact.rs \
    crates/shared/src/machine_generation.rs \
    crates/shared/src/boot_kernel.rs \
    crates/shared/src/build_provenance.rs \
    crates/hivebase/src/formal_trap.rs \
    crates/hivebase/src/formal_start.rs \
    crates/hivebase/src/raw_boot.rs \
    crates/hivebase/src/csr.rs \
    crates/hivebase/src/mmu.rs \
    crates/hivebase/src/boot_private_handoff.rs \
    crates/hivebase/src/boot_store.rs \
    crates/layout-core/src/lib.rs \
    crates/shared/src/boot_policy.rs \
    crates/shared/src/boot_root.rs \
    crates/shared/src/startup_abi.rs \
    crates/shared/src/kernel_abi.rs \
    crates/shared/src/entropy_source.rs \
    crates/shared/src/boot_memory_import.rs \
    crates/shared/src/system_boot.rs \
    crates/security/src/lib.rs \
    crates/sos-kernel/src/boot_layout.rs \
    crates/sos-kernel/src/formal_bootstrap.rs \
    crates/sos-kernel/src/bin/formal-c3.rs \
    crates/sos-kernel/src/lib.rs \
    crates/sos-kernel/src/capability.rs \
    crates/sos-kernel/src/lifecycle.rs \
    crates/sos-kernel/src/objects.rs \
    crates/sos-kernel/src/wait.rs \
    crates/runtime-native/src/lib.rs \
    crates/runtime-native/src/trap.rs \
    crates/runtime-native/src/bin/contract-probe.rs \
    crates/system-services/src/lib.rs \
    crates/system-services/src/bin/process-manager.rs \
    crates/system-services/src/bin/memory-manager.rs \
    crates/system-services/src/bin/block-driver.rs \
    crates/system-services/src/bin/rng-driver.rs \
    crates/virtio-mmio-core/src/lib.rs \
    crates/virtio-block-core/src/lib.rs
./crates/boot/check-architecture-debt.sh
git diff --check

echo "formal ABI host/cross/ELF/debt verification passed"
