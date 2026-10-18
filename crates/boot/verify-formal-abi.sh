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
FORMAL_AUDIT_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-audit"
FORMAL_BLOCK_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-block"
FORMAL_RNG_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-rng"
FORMAL_ENTROPY_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-entropy"
FORMAL_RAW_STORE_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-raw-store"
FORMAL_PACKAGE_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-package"
FORMAL_IDENTITY_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-identity"
FORMAL_CREDENTIAL_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-credential"
FORMAL_ASSEMBLER_ELF="$SCRIPTOS_BUILD_TARGET_DIR/scriptos-rv64/release/scriptos-assembler"
FORMAL_CHECKED_C3_PROFILE_SOURCE=machines/qemu-virt-m1-profile.rs
FORMAL_ROOT_STACK_BYTES=131072
FORMAL_SYSTEM_WORKSPACE_ID=1
FORMAL_SYSTEM_WORKSPACE_GENERATION=1
FORMAL_IDENTITY_POLICY_REVISION=1
FORMAL_CHARGE_POLICY_REVISION=1
FORMAL_KERNEL_STACK_BYTES=65536
FORMAL_KERNEL_PAGE_TABLE_BYTES=262144
FORMAL_GENERATION_SEQUENCE=1
FORMAL_RAW_IMAGE_BYTES=100663296
FORMAL_SOURCE_REVISION_DIGEST=1123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_SOURCE_CONTENT_DIGEST=2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_BUILD_ENVIRONMENT_DIGEST=3123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_BUILDER_IDENTITY=4123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
FORMAL_NATIVE_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/linker.ld"
FORMAL_DRIVER_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/driver-linker.ld"
FORMAL_RAW_STORE_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/raw-store-linker.ld"
FORMAL_ENTROPY_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/entropy-linker.ld"
FORMAL_AUDIT_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/audit-linker.ld"
# Whole-program internalization makes core's immutable Unicode table PC-relative as well; the
# sealed Package image must still pass the same zero-runtime-relocation gate as every other root.
FORMAL_PACKAGE_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no -C lto=fat -C embed-bitcode=yes \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/package-linker.ld"
FORMAL_IDENTITY_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/identity-linker.ld"
FORMAL_CREDENTIAL_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/credential-linker.ld"
FORMAL_ASSEMBLER_CODEGEN_CONTRACT="-Zunstable-options -C panic=immediate-abort \
    -Z emit-stack-sizes=y -C jump-tables=no \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -C link-arg=-z -C link-arg=rodynamic -C link-arg=--build-id=none \
    -C link-arg=-Tcrates/runtime-native/assembler-linker.ld"
# One complete workflow contract is committed by every root's build provenance. Package adds
# alloc and the complete Native verifier; all other roots retain the core-only build below.
FORMAL_NATIVE_CARGO_CONTRACT="common: -Z json-target-spec -Z build-std-features=compiler-builtins-mem --release --target targets/scriptos-rv64.json; non-Package roots: -Z build-std=core,compiler_builtins --features c4-memory-import; Package: -Z build-std=core,alloc,compiler_builtins --features c4-memory-import,package-verification"

if ! command -v rustup >/dev/null 2>&1; then
    echo "formal ABI verification requires rustup" >&2
    exit 2
fi
if ! command -v rg >/dev/null 2>&1; then
    echo "formal ABI verification requires rg" >&2
    exit 2
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "formal ABI verification requires python3 for the HS stack gate" >&2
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

find_objdump() {
    for candidate in \
        "${SCRIPTOS_LLVM_OBJDUMP:-}" \
        /opt/homebrew/opt/llvm/bin/llvm-objdump \
        llvm-objdump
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
OBJDUMP_BIN=$(find_objdump) || {
    echo "formal kernel verification requires llvm-objdump" >&2
    exit 2
}
if ! "$OBJDUMP_BIN" --version | rg -q 'LLVM'; then
    echo "formal kernel verification requires an LLVM objdump" >&2
    exit 2
fi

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
env RUSTC="$RUSTC_BIN" RUST_MIN_STACK=67108864 "$CARGO_BIN" test \
    -p shared -p security -p layout-core -p entropy-core -p packaging -p runtime-native \
    -p scriptos-system-services -p sos-kernel --lib --release
# Host fixtures of the selected eleven-root runtime must exercise the same local feature gates.
# This host test-thread stack does not change any target stack or its ELF proof budget.
env RUSTC="$RUSTC_BIN" RUST_MIN_STACK=67108864 "$CARGO_BIN" test \
    -p mem -p runtime-native -p shared -p scriptos-system-services -p sos-kernel --lib --release \
    --features runtime-native/c4-memory-import,shared/c4-memory-import,scriptos-system-services/c4-memory-import,sos-kernel/formal-c3,sos-kernel/c4-memory-import
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" check -p packaging --bins --release
python3 "$SCRIPT_DIR/test-formal-c3-qemu.py"
python3 "$SCRIPT_DIR/test-formal-native-sort-bounds.py"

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

# The PM and MM SYSTEM roots use the same target/runtime contract as ordinary Native VU code. All
# SYSTEM service builds below enable the C4 memory-import contract before profile generation.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --features c4-memory-import \
    --bin scriptos-pm --bin scriptos-mm

# Audit owns one exact writable spool PT_LOAD. Its linker contract is an authenticated input to
# the checked profile and must stay separate from ordinary root writable mappings.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_AUDIT_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --features c4-memory-import \
    --bin scriptos-audit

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
    --features c4-memory-import \
    --bin scriptos-block --bin scriptos-rng

# C4 Raw Store keeps two exact owner-local 4KiB block buffers and a scratch PT_LOAD whose
# trailing 256 pages are the zero-file-byte ObjectPut staging segment.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_RAW_STORE_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --features c4-memory-import \
    --bin scriptos-raw-store

# Entropy is one of the eleven SYSTEM roots and has three exact writable pages as producer-visible
# ELF input. Generation reachability still depends on the later formal/raw closure in this gate.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="$FORMAL_ENTROPY_CODEGEN_CONTRACT" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
    --features c4-memory-import \
    --bin scriptos-entropy

for formal_service_spec in \
    "package:$FORMAL_PACKAGE_CODEGEN_CONTRACT:scriptos-package" \
    "identity:$FORMAL_IDENTITY_CODEGEN_CONTRACT:scriptos-identity" \
    "credential:$FORMAL_CREDENTIAL_CODEGEN_CONTRACT:scriptos-credential" \
    "assembler:$FORMAL_ASSEMBLER_CODEGEN_CONTRACT:scriptos-assembler"
do
    formal_service_args=${formal_service_spec#*:}
    formal_service_codegen=${formal_service_args%:*}
    formal_service_bin=${formal_service_args##*:}
    formal_service_std=core,compiler_builtins
    formal_service_features=c4-memory-import
    if [ "$formal_service_bin" = scriptos-package ]; then
        formal_service_std=core,alloc,compiler_builtins
        formal_service_features=c4-memory-import,package-verification
    fi
    env \
        RUSTC="$FORMAL_RUSTC_BIN" \
        RUSTFLAGS="$formal_service_codegen" \
        "$FORMAL_CARGO_BIN" build \
        -Z json-target-spec \
        -Z build-std="$formal_service_std" \
        -Z build-std-features=compiler-builtins-mem \
        -p scriptos-system-services --release --target "$FORMAL_NATIVE_TARGET" \
        --features "$formal_service_features" \
        --bin "$formal_service_bin"
done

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
if [ ! -f "$FORMAL_AUDIT_ELF" ]; then
    echo "formal Audit SYSTEM root ELF missing after build: $FORMAL_AUDIT_ELF" >&2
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
if [ ! -f "$FORMAL_ENTROPY_ELF" ]; then
    echo "formal entropy SYSTEM root ELF missing after build: $FORMAL_ENTROPY_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_RAW_STORE_ELF" ]; then
    echo "formal raw-store SYSTEM root ELF missing after build: $FORMAL_RAW_STORE_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_PACKAGE_ELF" ]; then
    echo "formal package SYSTEM root ELF missing after build: $FORMAL_PACKAGE_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_IDENTITY_ELF" ]; then
    echo "formal identity SYSTEM root ELF missing after build: $FORMAL_IDENTITY_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_CREDENTIAL_ELF" ]; then
    echo "formal credential SYSTEM root ELF missing after build: $FORMAL_CREDENTIAL_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_ASSEMBLER_ELF" ]; then
    echo "formal assembler SYSTEM root ELF missing after build: $FORMAL_ASSEMBLER_ELF" >&2
    exit 1
fi

cleanup_formal_artifacts() {
    case "${FORMAL_ARTIFACT_DIR:-}" in
        "${TMPDIR:-/tmp}"/scriptos-formal-c3.*)
            rm -rf -- "$FORMAL_ARTIFACT_DIR"
            ;;
        "")
            ;;
        *)
            echo "refusing to clean unexpected formal artifact path: $FORMAL_ARTIFACT_DIR" >&2
            ;;
    esac
}
FORMAL_ARTIFACT_DIR=$(mktemp -d "${TMPDIR:-/tmp}/scriptos-formal-c3.XXXXXX")
trap cleanup_formal_artifacts EXIT
trap 'trap - EXIT HUP INT TERM; cleanup_formal_artifacts; exit 129' HUP
trap 'trap - EXIT HUP INT TERM; cleanup_formal_artifacts; exit 130' INT
trap 'trap - EXIT HUP INT TERM; cleanup_formal_artifacts; exit 143' TERM

# Public test-only Ed25519 provenance seed. This authenticates offline root build facts only; it is
# deliberately distinct from the external key which signs the raw boot slot.
FORMAL_PROVENANCE_KEY="$FORMAL_ARTIFACT_DIR/formal-provenance-test-key.der"
printf '\060\056\002\001\000\060\005\006\003\053\145\160\004\042\004\040\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123\123' > "$FORMAL_PROVENANCE_KEY"

# D125's checked machine profile is generated from these exact eleven root ELFs. Byte equality is
# the linearization gate: formal boot and SoS builds may begin only after the fixed machine source
# has proved that it describes this build's artifacts and canonical policy inputs exactly.
FORMAL_GENERATED_C3_PROFILE_SOURCE="$FORMAL_ARTIFACT_DIR/qemu-virt-m1-profile.rs"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-c3-profile-source -- \
    --pm-elf "$FORMAL_PM_ELF" \
    --mm-elf "$FORMAL_MM_ELF" \
    --audit-elf "$FORMAL_AUDIT_ELF" \
    --block-elf "$FORMAL_BLOCK_ELF" \
    --rng-elf "$FORMAL_RNG_ELF" \
    --raw-store-elf "$FORMAL_RAW_STORE_ELF" \
    --entropy-elf "$FORMAL_ENTROPY_ELF" \
    --package-elf "$FORMAL_PACKAGE_ELF" \
    --identity-elf "$FORMAL_IDENTITY_ELF" \
    --credential-elf "$FORMAL_CREDENTIAL_ELF" \
    --assembler-elf "$FORMAL_ASSEMBLER_ELF" \
    --stack-bytes "$FORMAL_ROOT_STACK_BYTES" \
    --system-workspace-id "$FORMAL_SYSTEM_WORKSPACE_ID" \
    --workspace-generation "$FORMAL_SYSTEM_WORKSPACE_GENERATION" \
    --identity-policy-revision "$FORMAL_IDENTITY_POLICY_REVISION" \
    --charge-policy-revision "$FORMAL_CHARGE_POLICY_REVISION" \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --ordinary-codegen-contract "$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    --ordinary-linker-script crates/runtime-native/linker.ld \
    --audit-codegen-contract "$FORMAL_AUDIT_CODEGEN_CONTRACT" \
    --audit-linker-script crates/runtime-native/audit-linker.ld \
    --driver-codegen-contract "$FORMAL_DRIVER_CODEGEN_CONTRACT" \
    --driver-linker-script crates/runtime-native/driver-linker.ld \
    --raw-codegen-contract "$FORMAL_RAW_STORE_CODEGEN_CONTRACT" \
    --raw-linker-script crates/runtime-native/raw-store-linker.ld \
    --entropy-codegen-contract "$FORMAL_ENTROPY_CODEGEN_CONTRACT" \
    --entropy-linker-script crates/runtime-native/entropy-linker.ld \
    --package-codegen-contract "$FORMAL_PACKAGE_CODEGEN_CONTRACT" \
    --package-linker-script crates/runtime-native/package-linker.ld \
    --identity-codegen-contract "$FORMAL_IDENTITY_CODEGEN_CONTRACT" \
    --identity-linker-script crates/runtime-native/identity-linker.ld \
    --credential-codegen-contract "$FORMAL_CREDENTIAL_CODEGEN_CONTRACT" \
    --credential-linker-script crates/runtime-native/credential-linker.ld \
    --assembler-codegen-contract "$FORMAL_ASSEMBLER_CODEGEN_CONTRACT" \
    --assembler-linker-script crates/runtime-native/assembler-linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY" \
    > "$FORMAL_GENERATED_C3_PROFILE_SOURCE"
if ! cmp -s "$FORMAL_GENERATED_C3_PROFILE_SOURCE" "$FORMAL_CHECKED_C3_PROFILE_SOURCE"; then
    echo "generated eleven-root C4 profile does not match $FORMAL_CHECKED_C3_PROFILE_SOURCE" >&2
    exit 1
fi

env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="-C link-arg=-Tcrates/boot/linker.ld -C panic=abort \
        -Z emit-stack-sizes -C jump-tables=no -C llvm-args=--enable-machine-outliner=never" \
    "$FORMAL_CARGO_BIN" build -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p boot --release --target "$TARGET" --features formal-c3,c4-memory-import --bin boot-formal-c3

# The formal SoS is a distinct zero-based ET_DYN built with a PIC core/sysroot. Falling back to
# the precompiled none-elf core would reintroduce R_RISCV_64 and is therefore forbidden.
env \
    RUSTC="$FORMAL_RUSTC_BIN" \
    RUSTFLAGS="-Zunstable-options -C panic=immediate-abort \
        -Z emit-stack-sizes=y -C jump-tables=no \
        -C link-arg=-pie -C link-arg=--no-dynamic-linker \
        -C link-arg=-z -C link-arg=rodynamic -C link-arg=-z -C link-arg=norelro \
        -C link-arg=--build-id=none \
        -C link-arg=-Tcrates/sos-kernel/formal-linker.ld" \
    "$FORMAL_CARGO_BIN" build \
    -Z json-target-spec \
    -Z build-std=core,compiler_builtins \
    -Z build-std-features=compiler-builtins-mem \
    -p sos-kernel --release --target "$FORMAL_NATIVE_TARGET" \
    --features formal-c3,c4-memory-import --bin sos-kernel-formal-c3

if [ ! -f "$FORMAL_BOOT_ELF" ]; then
    echo "formal C3 boot ELF missing after build: $FORMAL_BOOT_ELF" >&2
    exit 1
fi
if [ ! -f "$FORMAL_KERNEL_ELF" ]; then
    echo "formal SoS kernel ELF missing after build: $FORMAL_KERNEL_ELF" >&2
    exit 1
fi

# Rebuild the HS sysroot with metadata: precompiled core/builtins cannot prove
# the complete 128 KiB decision-hart stack, including the retained trap prefix.
python3 "$SCRIPT_DIR/verify-formal-hs-stack.py" "$FORMAL_BOOT_ELF" \
    "$FORMAL_ARTIFACT_DIR/formal-hs-stack" \
    --readelf "$READELF_BIN" --objdump "$OBJDUMP_BIN"
python3 "$SCRIPT_DIR/test-formal-hs-stack.py" "$FORMAL_BOOT_ELF" \
    --readelf "$READELF_BIN" --objdump "$OBJDUMP_BIN"

# The real cross-built ELF must pass the complete offline Entropy producer, not only the linker
# shape checks below. The focused host test reads this exact file and reconstructs plan, image,
# execution context, initial handles and the machine root profile through the production producer.
env \
    RUSTC="$RUSTC_BIN" \
    SCRIPTOS_FORMAL_ENTROPY_ELF="$FORMAL_ENTROPY_ELF" \
    "$CARGO_BIN" test -p packaging --lib --release \
    entropy_root::tests::formal_real_elf_reaches_the_complete_entropy_producer -- --exact

FORMAL_KERNEL_HEADER=$($READELF_BIN -h "$FORMAL_KERNEL_ELF")
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Type:[[:space:]]+DYN'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Machine:[[:space:]]+RISC-V'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Entry point address:[[:space:]]+0x0'
printf '%s\n' "$FORMAL_KERNEL_HEADER" | rg -q 'Flags:[[:space:]]+0x1, RVC'
if "$READELF_BIN" -l "$FORMAL_KERNEL_ELF" | rg -q 'INTERP|LOAD.*RWE'; then
    echo "formal SoS kernel ELF has an interpreter or W+X load segment" >&2
    exit 1
fi

# The production kernel ELF producer is the relocation gate. It accepts only the formal-kernel
# self-relative RELA policy and writes fresh host artifacts, so this gate does not infer legality
# from readelf's presentation or silently treat a real relocation table as zero-relocation input.
FORMAL_KERNEL_PLAN="$FORMAL_ARTIFACT_DIR/formal-kernel.plan"
FORMAL_KERNEL_IMAGE="$FORMAL_ARTIFACT_DIR/formal-kernel.image"
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-kernel-artifact -- \
    --elf "$FORMAL_KERNEL_ELF" \
    --plan "$FORMAL_KERNEL_PLAN" \
    --image "$FORMAL_KERNEL_IMAGE" \
    --kernel-image-object 5 \
    --stack-bytes "$FORMAL_KERNEL_STACK_BYTES" \
    --page-table-bytes "$FORMAL_KERNEL_PAGE_TABLE_BYTES"
FORMAL_KERNEL_NM=$($NM_BIN -a "$FORMAL_KERNEL_ELF")
FORMAL_KERNEL_RELOCS=$($READELF_BIN -rW "$FORMAL_KERNEL_ELF")
printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q '^0000000000000000 [tT] _start$'
printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q ' [bB] FORMAL_BOOTSTRAP_ROOT_FACT$'
printf '%s\n' "$FORMAL_KERNEL_NM" | \
    rg -q '^0000000000010000 [aA] SOS_BOOTSTRAP_MIN_STACK_BYTES$'
if printf '%s\n' "$FORMAL_KERNEL_NM" | rg -q \
    'copy_image|p1_start|p2_start|scenario|run_rotation|read_boot_mode|GuestContext| (_kernel_trap|kernel_trap_handle|_enter_user|_kernel_idle_enter|idle_main|_idle_stack|_idle_stack_top)$'
then
    echo "formal SoS kernel ELF retains a legacy kernel/runtime symbol" >&2
    exit 1
fi

# Fault-safe uaccess addresses must be direct PC-relative references. In particular, no GOT
# indirection or dynamic RELA may bind any of these artifact-local labels.
for uaccess_local_symbol in \
    __scriptos_uaccess_copy \
    __scriptos_uaccess_load_byte \
    __scriptos_uaccess_store_byte \
    __scriptos_uaccess_fault_resume \
    __scriptos_uaccess_fault_check \
    _uaccess_fault_trap \
    uaccess_fatal_hook
do
    if printf '%s\n' "$FORMAL_KERNEL_RELOCS" | rg -q "$uaccess_local_symbol"; then
        echo "formal uaccess symbol retains a GOT/RELA relocation: $uaccess_local_symbol" >&2
        exit 1
    fi
done

# The formal trap path is hand-written assembly, but the frame/storage offsets injected into it
# come from Rust. Verify the linked artifact rather than grepping either source file: symbol pairs
# fix the exact disassembly bounds, ELF sections prove W^X placement, and normalized instructions
# prove the security-relevant order without pinning addresses, instruction bytes or Rust optimizer
# output. Runtime D90/CSR behavior remains a QEMU gate; this is deliberately only an artifact gate.
FORMAL_KERNEL_SYMBOLS=$($READELF_BIN -sW "$FORMAL_KERNEL_ELF")
FORMAL_KERNEL_SECTIONS=$($READELF_BIN -SW "$FORMAL_KERNEL_ELF")

formal_symbol_record() {
    formal_symbol=$1
    printf '%s\n' "$FORMAL_KERNEL_SYMBOLS" | awk -v symbol="$formal_symbol" '
        $NF == symbol {
            count += 1
            value = $2
            size = $3
            type = $4
            binding = $5
            section = $(NF - 1)
        }
        END {
            if (count != 1) {
                exit 1
            }
            printf "%s %s %s %s %s\n", value, size, type, binding, section
        }
    '
}

formal_section_record() {
    formal_section_index=$1
    printf '%s\n' "$FORMAL_KERNEL_SECTIONS" | awk -v wanted="$formal_section_index" '
        /^[[:space:]]*\[[[:space:]]*[0-9]+\]/ {
            line = $0
            gsub(/\[/, "", line)
            gsub(/\]/, "", line)
            sub(/^[[:space:]]+/, "", line)
            count = split(line, fields, /[[:space:]]+/)
            if (count >= 8 && fields[1] == wanted) {
                matches += 1
                name = fields[2]
                type = fields[3]
                flags = fields[8]
            }
        }
        END {
            if (matches != 1) {
                exit 1
            }
            printf "%s %s %s\n", name, type, flags
        }
    '
}

verify_formal_text_symbol_pair() {
    formal_start_symbol=$1
    formal_end_symbol=$2
    formal_start_record=$(formal_symbol_record "$formal_start_symbol") || {
        echo "formal SoS kernel ELF is missing unique symbol: $formal_start_symbol" >&2
        exit 1
    }
    formal_end_record=$(formal_symbol_record "$formal_end_symbol") || {
        echo "formal SoS kernel ELF is missing unique symbol: $formal_end_symbol" >&2
        exit 1
    }
    set -- $formal_start_record
    formal_start_hex=$1
    formal_start_size=$2
    formal_start_type=$3
    formal_start_binding=$4
    formal_start_section=$5
    set -- $formal_end_record
    formal_end_hex=$1
    formal_end_size=$2
    formal_end_type=$3
    formal_end_binding=$4
    formal_end_section=$5

    if [ "$formal_start_type" != "FUNC" ] \
        || [ "$formal_start_binding" != "GLOBAL" ] \
        || [ "$formal_end_binding" != "GLOBAL" ] \
        || [ "$formal_start_section" != "$formal_end_section" ]
    then
        echo "formal SoS kernel symbol pair has the wrong type/binding/section: $formal_start_symbol" >&2
        exit 1
    fi
    case "$formal_start_section" in
        ''|*[!0-9]*)
            echo "formal SoS kernel symbol is not defined in a concrete section: $formal_start_symbol" >&2
            exit 1
            ;;
    esac

    formal_start_value=$((0x$formal_start_hex))
    formal_end_value=$((0x$formal_end_hex))
    if [ $((formal_start_value % 4)) -ne 0 ] \
        || [ $((formal_end_value % 4)) -ne 0 ] \
        || [ "$formal_end_value" -le "$formal_start_value" ]
    then
        echo "formal SoS kernel symbol pair is empty, reversed or not 4-byte aligned: $formal_start_symbol" >&2
        exit 1
    fi
    case "$formal_start_size:$formal_end_size" in
        *[!0-9:]*|:*|*:)
            echo "formal SoS kernel function has a malformed ELF size: $formal_start_symbol" >&2
            exit 1
            ;;
    esac
    formal_code_end_value=$((formal_start_value + formal_start_size))
    formal_alignment_bytes=$((formal_end_value - formal_code_end_value))
    if [ "$formal_start_size" -le 0 ] \
        || [ "$formal_end_size" -ne 0 ] \
        || [ "$formal_alignment_bytes" -lt 0 ] \
        || [ "$formal_alignment_bytes" -ge 4 ]
    then
        echo "formal SoS kernel function size/end boundary drifted: $formal_start_symbol" >&2
        exit 1
    fi
    formal_section_record_value=$(formal_section_record "$formal_start_section") || {
        echo "formal SoS kernel symbol section is missing: $formal_start_symbol" >&2
        exit 1
    }
    set -- $formal_section_record_value
    formal_section_name=$1
    formal_section_type=$2
    formal_section_flags=$3
    case "$formal_section_flags" in
        *X*) ;;
        *)
            echo "formal SoS kernel symbol is not executable: $formal_start_symbol ($formal_section_name)" >&2
            exit 1
            ;;
    esac
    case "$formal_section_flags" in
        *W*)
            echo "formal SoS kernel symbol is in a writable executable section: $formal_start_symbol ($formal_section_name)" >&2
            exit 1
            ;;
    esac
    if [ "$formal_section_type" != "PROGBITS" ]; then
        echo "formal SoS kernel executable symbol is not backed by PROGBITS: $formal_start_symbol" >&2
        exit 1
    fi

    eval "${formal_start_symbol}_address=\$formal_start_hex"
    eval "${formal_end_symbol}_address=\$formal_end_hex"
    formal_code_end_hex=$(printf '%x' "$formal_code_end_value")
    eval "${formal_start_symbol}_code_end_address=\$formal_code_end_hex"
}

verify_formal_text_symbol_pair formal_trap_entry formal_trap_entry_end
verify_formal_text_symbol_pair formal_dispatch_entry formal_dispatch_entry_end
verify_formal_text_symbol_pair formal_terminal_entry formal_terminal_entry_end
verify_formal_text_symbol_pair formal_pm_terminal_entry formal_pm_terminal_entry_end
verify_formal_text_symbol_pair formal_restore_leaf formal_restore_leaf_end
verify_formal_text_symbol_pair formal_kernel_idle_entry formal_kernel_idle_entry_end

formal_absolute_offset_anchor() {
    formal_anchor_symbol=$1
    formal_anchor_record=$(formal_symbol_record "$formal_anchor_symbol") || {
        echo "formal SoS kernel ELF is missing unique offset anchor: $formal_anchor_symbol" >&2
        exit 1
    }
    set -- $formal_anchor_record
    if [ "$2" != "0" ] || [ "$3" != "NOTYPE" ] || [ "$4" != "GLOBAL" ] || [ "$5" != "ABS" ]; then
        echo "formal SoS kernel offset anchor has the wrong ELF shape: $formal_anchor_symbol" >&2
        exit 1
    fi
    printf '%s\n' "$1"
}

# Runtime stack/token profile witnesses are emitted by the formal release ELF.  They
# are intentionally separate from SOS_BOOTSTRAP_MIN_STACK_BYTES below: the latter is
# the 64KiB bootstrap input mapping, while these values describe per-Thread runtime
# storage and the two ordinary-terminal prepared-token phases.
FORMAL_RUNTIME_STACK_BYTES=$((0x$(formal_absolute_offset_anchor FORMAL_RUNTIME_KERNEL_STACK_BYTES_ANCHOR)))
FORMAL_IPC_TOKEN_LIMIT_BYTES=$((0x$(formal_absolute_offset_anchor FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES_ANCHOR)))
FORMAL_NON_IPC_RESERVE_BYTES=$((0x$(formal_absolute_offset_anchor FORMAL_NON_IPC_STACK_RESERVE_BYTES_ANCHOR)))
FORMAL_TERMINAL_PHASE_A_BYTES=$((0x$(formal_absolute_offset_anchor FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES_ANCHOR)))
FORMAL_TERMINAL_PHASE_B_BYTES=$((0x$(formal_absolute_offset_anchor FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES_ANCHOR)))
case "$FORMAL_RUNTIME_STACK_BYTES:$FORMAL_IPC_TOKEN_LIMIT_BYTES" in
    524288:507904) ;;
    *) echo "formal runtime stack/token profile ELF anchors are invalid" >&2; exit 1 ;;
esac
if [ "$FORMAL_NON_IPC_RESERVE_BYTES" -ne 16384 ] \
    || [ "$FORMAL_TERMINAL_PHASE_A_BYTES" -gt "$FORMAL_IPC_TOKEN_LIMIT_BYTES" ] \
    || [ "$FORMAL_TERMINAL_PHASE_B_BYTES" -gt "$FORMAL_IPC_TOKEN_LIMIT_BYTES" ] \
    || [ $((FORMAL_IPC_TOKEN_LIMIT_BYTES + FORMAL_NON_IPC_RESERVE_BYTES)) -gt "$FORMAL_RUNTIME_STACK_BYTES" ]
then
    echo "formal runtime stack/token profile ELF anchors are invalid" >&2
    exit 1
fi

formal_runtime_storage_record=$(formal_symbol_record FORMAL_RUNTIME_STORAGE) || {
    echo "formal SoS kernel ELF is missing unique FORMAL_RUNTIME_STORAGE" >&2
    exit 1
}
set -- $formal_runtime_storage_record
formal_runtime_storage_hex=$1
formal_runtime_storage_size=$2
formal_runtime_storage_type=$3
formal_runtime_storage_binding=$4
formal_runtime_storage_section=$5
case "$formal_runtime_storage_hex:$formal_runtime_storage_size:$formal_runtime_storage_section" in
    *[!0-9a-fA-F:]*|:*|*:|*::*)
        echo "formal SoS kernel runtime storage has malformed ELF facts" >&2
        exit 1
        ;;
esac
if [ "$formal_runtime_storage_type" != "OBJECT" ] \
    || [ "$formal_runtime_storage_binding" != "GLOBAL" ] \
    || [ "$formal_runtime_storage_size" -le 0 ]
then
    echo "formal SoS kernel runtime storage has the wrong ELF shape" >&2
    exit 1
fi
formal_runtime_storage_value=$((0x$formal_runtime_storage_hex))
formal_runtime_storage_end=$((formal_runtime_storage_value + formal_runtime_storage_size))
formal_context_offset_hex=$(formal_absolute_offset_anchor FORMAL_CURRENT_CONTEXT_OFFSET_ANCHOR)
formal_stack_top_offset_hex=$(formal_absolute_offset_anchor FORMAL_CURRENT_KERNEL_STACK_TOP_OFFSET_ANCHOR)
formal_idle_stack_top_offset_hex=$(formal_absolute_offset_anchor FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET_ANCHOR)
formal_terminal_scratch_offset_hex=$(formal_absolute_offset_anchor FORMAL_TERMINAL_SCRATCH_OFFSET_ANCHOR)
formal_terminal_scratch_state_offset_hex=$(formal_absolute_offset_anchor FORMAL_TERMINAL_SCRATCH_STATE_OFFSET_ANCHOR)
formal_terminal_scratch_bytes_hex=$(formal_absolute_offset_anchor FORMAL_TERMINAL_SCRATCH_BYTES_ANCHOR)
formal_terminal_scratch_align_hex=$(formal_absolute_offset_anchor FORMAL_TERMINAL_SCRATCH_ALIGN_ANCHOR)
formal_terminal_scratch_armed_state_hex=$(formal_absolute_offset_anchor FORMAL_TERMINAL_SCRATCH_ARMED_STATE_ANCHOR)
formal_context_target=$((formal_runtime_storage_value + 0x$formal_context_offset_hex))
formal_stack_top_target=$((formal_runtime_storage_value + 0x$formal_stack_top_offset_hex))
formal_idle_stack_top_target=$((formal_runtime_storage_value + 0x$formal_idle_stack_top_offset_hex))
formal_terminal_scratch_offset=$((0x$formal_terminal_scratch_offset_hex))
formal_terminal_scratch_state_offset=$((0x$formal_terminal_scratch_state_offset_hex))
formal_terminal_scratch_bytes=$((0x$formal_terminal_scratch_bytes_hex))
formal_terminal_scratch_align=$((0x$formal_terminal_scratch_align_hex))
formal_terminal_scratch_armed_state=$((0x$formal_terminal_scratch_armed_state_hex))
formal_terminal_scratch_target=$((formal_runtime_storage_value + formal_terminal_scratch_offset))
formal_terminal_scratch_state_target=$((formal_runtime_storage_value + formal_terminal_scratch_state_offset))
formal_terminal_scratch_end=$((formal_terminal_scratch_target + formal_terminal_scratch_bytes))
if [ "$formal_context_target" -lt "$formal_runtime_storage_value" ] \
    || [ "$formal_context_target" -ge "$formal_runtime_storage_end" ] \
    || [ $((formal_context_target % 8)) -ne 0 ] \
    || [ "$formal_stack_top_target" -lt "$formal_runtime_storage_value" ] \
    || [ "$formal_stack_top_target" -ge "$formal_runtime_storage_end" ] \
    || [ $((formal_stack_top_target % 8)) -ne 0 ] \
    || [ "$formal_idle_stack_top_target" -le "$formal_runtime_storage_value" ] \
    || [ "$formal_idle_stack_top_target" -gt "$formal_runtime_storage_end" ] \
    || [ $((formal_idle_stack_top_target % 16)) -ne 0 ] \
    || [ "$formal_context_target" -eq "$formal_stack_top_target" ] \
    || [ "$formal_context_target" -eq "$formal_idle_stack_top_target" ] \
    || [ "$formal_stack_top_target" -eq "$formal_idle_stack_top_target" ] \
    || [ "$formal_terminal_scratch_bytes" -le 0 ] \
    || [ "$formal_terminal_scratch_align" -ne 16 ] \
    || [ "$formal_terminal_scratch_target" -lt "$formal_runtime_storage_value" ] \
    || [ "$formal_terminal_scratch_end" -gt "$formal_runtime_storage_end" ] \
    || [ $((formal_terminal_scratch_target % formal_terminal_scratch_align)) -ne 0 ] \
    || [ "$formal_terminal_scratch_state_target" -ne "$formal_terminal_scratch_target" ] \
    || [ "$formal_terminal_scratch_armed_state" -ne 2 ]
then
    echo "formal SoS kernel Rust-derived storage offsets escape or misalign their storage" >&2
    exit 1
fi

formal_disassemble_range() {
    formal_range_start=$1
    formal_range_end=$2
    "$OBJDUMP_BIN" -d --no-show-raw-insn --no-print-imm-hex -M no-aliases \
        --start-address="0x$formal_range_start" --stop-address="0x$formal_range_end" \
        "$FORMAL_KERNEL_ELF"
}

formal_normalize_disassembly() {
    awk '
        /^[[:space:]]*[0-9a-fA-F]+:/ {
            sub(/^[[:space:]]*[0-9a-fA-F]+:[[:space:]]*/, "")
            sub(/[[:space:]]+#.*/, "")
            sub(/[[:space:]]+<[^>]*>.*/, "")
            gsub(/[[:space:]]+/, "")
            sub(/^c\.sdsp/, "sd")
            sub(/^c\.ldsp/, "ld")
            sub(/^c\.addisp,/, "addisp,sp,")
            sub(/^c\.j/, "jalzero,")
            print tolower($0)
        }
    '
}

# A compressed instruction before the HS vector must not turn a direct stvec address into a
# reserved MODE encoding. Such writes are WARL and can silently retain the bootstrap vector.
formal_hs_trap_hex=$("$NM_BIN" -a "$FORMAL_BOOT_ELF" | awk '
    $NF == "_boot_kernel_trap_entry" {
        count++
        if ($(NF - 1) != "T") exit 1
        address = $1
    }
    END { if (count != 1) exit 1; print address }
')
if [ $((0x$formal_hs_trap_hex % 4)) -ne 0 ]; then
    echo "formal HS trap vector is not aligned for direct stvec mode" >&2
    exit 1
fi
formal_hs_trap_end=$(printf '%x' "$((0x$formal_hs_trap_hex + 4))")
formal_hs_trap_head=$("$OBJDUMP_BIN" -d --no-show-raw-insn --no-print-imm-hex -M no-aliases \
    --start-address="0x$formal_hs_trap_hex" --stop-address="0x$formal_hs_trap_end" \
    "$FORMAL_BOOT_ELF" | formal_normalize_disassembly)
if [ "$formal_hs_trap_head" != 'csrrwt0,sscratch,t0' ]; then
    echo "formal HS stvec does not target the private trap-frame exchange" >&2
    exit 1
fi

# D126 validates the complete integer/CSR prefix before the first relocation read or Rust call.
# Inspect the real entry bytes: host state validation alone cannot prove the assembly gate.
formal_bootstrap_fail_record=$(formal_symbol_record formal_entry_fail)
set -- $formal_bootstrap_fail_record
formal_bootstrap_fail_hex=$1
if [ "$2" -ne 2 ] || [ "$3" != FUNC ] || [ "$4" != GLOBAL ]; then
    echo "formal bootstrap fail-stop has an invalid ELF shape" >&2
    exit 1
fi
formal_bootstrap_fail_end=$(printf '%x' "$((0x$formal_bootstrap_fail_hex + 2))")
formal_bootstrap_fail_target=$(printf '0x%x' "$((0x$formal_bootstrap_fail_hex))")
formal_disassemble_range 0 "$formal_bootstrap_fail_end" \
    | formal_normalize_disassembly > "$FORMAL_ARTIFACT_DIR/formal-bootstrap-entry.normalized"
awk -v stop="$formal_bootstrap_fail_target" '
    function expect(instruction) { expected[++count] = instruction }
    BEGIN {
        n = split("t1 t2 t3 t4 t5 t6 ra gp tp s0 s1 s2 s3 s4 s5 s6 s7 s8 s9 s10 s11", regs, " ")
        for (i = 1; i <= n; i++) expect("ort0,t0," regs[i])
        expect("bnet0,zero," stop)
        expect("c.mvt0,sp")
        expect("c.addi16spsp,-208")
        for (i = 0; i < 8; i++) expect("sda" i "," (8*i) "(sp)")
        expect("auipct1,0")
        expect("addit1,t1,-108")
        expect("sdt1,64(sp)")
        expect("sdt0,72(sp)")
        expect("csrrst1,satp,zero")
        expect("sdt1,80(sp)")
        expect("bnet1,zero," stop)
        expect("csrrst1,sstatus,zero")
        expect("sdt1,88(sp)")
        expect("c.lit2,1")
        expect("c.sllit2,33")
        expect("bnet1,t2," stop)
        n = split("sie stvec sscratch", csrs, " ")
        for (i = 1; i <= n; i++) {
            expect("csrrst1," csrs[i] ",zero")
            expect("sdt1," (88 + 8*i) "(sp)")
            expect("bnet1,zero," stop)
        }
    }
    NR <= count && $0 != expected[NR] {
        print "formal bootstrap entry gate: unexpected instruction " NR ": " $0 > "/dev/stderr"
        failed = 1
    }
    { last = $0 }
    END {
        if (NR < count || last != "jalzero," stop) {
            print "formal bootstrap entry gate: missing prefix or exact self-loop" > "/dev/stderr"
            failed = 1
        }
        exit failed
    }
' "$FORMAL_ARTIFACT_DIR/formal-bootstrap-entry.normalized"

verify_formal_terminal_function_frame() {
    formal_terminal_symbol=$1
    formal_terminal_record=$(formal_symbol_record "$formal_terminal_symbol") || {
        echo "formal SoS kernel ELF is missing terminal function symbol: $formal_terminal_symbol" >&2
        exit 1
    }
    set -- $formal_terminal_record
    formal_terminal_hex=$1
    formal_terminal_size=$2
    case "$formal_terminal_hex:$formal_terminal_size" in
        *[!0-9a-fA-F:]*|:*|*:)
            echo "formal terminal function has malformed ELF range: $formal_terminal_symbol" >&2
            exit 1
            ;;
    esac
    formal_terminal_end=$(printf '%x' "$((0x$formal_terminal_hex + formal_terminal_size))")
    formal_terminal_disassembly="$FORMAL_ARTIFACT_DIR/$formal_terminal_symbol.objdump"
    formal_disassemble_range "$formal_terminal_hex" "$formal_terminal_end" \
        > "$formal_terminal_disassembly"
    if rg -qi 'memcpy|memmove|copy_nonoverlapping' "$formal_terminal_disassembly"; then
        echo "formal terminal function contains an aggregate-copy helper: $formal_terminal_symbol" >&2
        exit 1
    fi
}

FORMAL_STACK_SIZES=$($READELF_BIN --stack-sizes "$FORMAL_KERNEL_ELF")
for formal_terminal_symbol in \
    finish_formal_ordinary_terminal_after_d90 \
    formal_terminal_continue_rust \
    commit_formal_ordinary_terminal_in_place
do
    verify_formal_terminal_function_frame "$formal_terminal_symbol"
    if ! printf '%s\n' "$FORMAL_STACK_SIZES" | rg -q "[[:space:]]$formal_terminal_symbol$"; then
        echo "formal terminal function has no stable stack-size record: $formal_terminal_symbol" >&2
        exit 1
    fi
    formal_terminal_stack_bytes=$(printf '%s\n' "$FORMAL_STACK_SIZES" | \
        awk -v symbol="$formal_terminal_symbol" '$NF == symbol { print $1; exit }')
    case "$formal_terminal_stack_bytes" in
        ''|*[!0-9]*)
            echo "formal terminal function has malformed stack-size record: $formal_terminal_symbol" >&2
            exit 1
            ;;
    esac
    if [ "$formal_terminal_stack_bytes" -gt 16384 ]; then
        echo "formal terminal function frame exceeds 16KiB reserve: $formal_terminal_symbol" >&2
        exit 1
    fi
done

# PM termination carries its prepared transaction in a0 across the assembly stack switch, and
# kernel D90 progress resets the idle stack between transactions. These roots participate only in
# the complete current C4 496KiB call-depth proof below. Keep their ELF/frame witnesses explicit without
# applying the ordinary singleton-scratch frame policy.
for formal_d90_function_symbol in \
    finish_formal_pm_terminal_preflight \
    formal_pm_terminal_continue_rust \
    formal_progress_generation_exit_rust
do
    formal_d90_function_record=$(formal_symbol_record "$formal_d90_function_symbol") || {
        echo "formal SoS kernel ELF is missing D90 function symbol: $formal_d90_function_symbol" >&2
        exit 1
    }
    set -- $formal_d90_function_record
    if [ "$3" != "FUNC" ] || [ "$4" != "GLOBAL" ]; then
        echo "formal D90 function has the wrong ELF shape: $formal_d90_function_symbol" >&2
        exit 1
    fi
    formal_d90_function_stack_record_count=$(printf '%s\n' "$FORMAL_STACK_SIZES" | \
        awk -v symbol="$formal_d90_function_symbol" '$NF == symbol { count += 1 } END { print count + 0 }')
    if [ "$formal_d90_function_stack_record_count" -ne 1 ]; then
        echo "formal D90 function lacks one stable stack-size record: $formal_d90_function_symbol" >&2
        exit 1
    fi
    formal_d90_function_stack_bytes=$(printf '%s\n' "$FORMAL_STACK_SIZES" | \
        awk -v symbol="$formal_d90_function_symbol" '$NF == symbol { print $1; exit }')
    case "$formal_d90_function_stack_bytes" in
        ''|*[!0-9]*)
            echo "formal D90 function has malformed stack-size record: $formal_d90_function_symbol" >&2
            exit 1
            ;;
    esac
done

# Conservative call depth for the S1 leaves that were split to stay inside the
# current C4 496KiB live-token ceiling (512KiB Thread/idle stack, 16KiB reserve). Depth is stack(f) + max(depth(g)) over direct
# and exact-mapped indirect callees, stopping at stack-domain boundaries. Reachable
# recursion and unresolved indirect transfers fail closed.
verify_formal_call_depth_fixture() {
    formal_fixture_name=$1
    formal_fixture_expected_status=$2
    formal_fixture_input="$SCRIPT_DIR/formal-call-depth-$formal_fixture_name.in"
    formal_fixture_expected="$SCRIPT_DIR/formal-call-depth-$formal_fixture_name.out"
    formal_fixture_actual="$FORMAL_ARTIFACT_DIR/formal-call-depth-$formal_fixture_name.out"
    if awk -f "$SCRIPT_DIR/formal-call-depth.awk" \
        "$formal_fixture_input" > "$formal_fixture_actual"
    then
        formal_fixture_status=0
    else
        formal_fixture_status=$?
    fi
    if [ "$formal_fixture_status" -ne "$formal_fixture_expected_status" ] \
        || ! cmp -s "$formal_fixture_actual" "$formal_fixture_expected"
    then
        echo "formal call-depth fixture failed: $formal_fixture_name" >&2
        cat "$formal_fixture_actual" >&2
        exit 1
    fi
}

verify_formal_call_depth_fixture long-v0 0
verify_formal_call_depth_fixture cycles 1
verify_formal_call_depth_fixture unknown 1
verify_formal_call_depth_fixture mapped 0
verify_formal_call_depth_fixture bounded 0
verify_formal_call_depth_fixture boundary-reject 1
verify_formal_call_depth_fixture boundary-exact 0
if ! awk -f "$SCRIPT_DIR/formal-call-graph.awk" \
    "$SCRIPT_DIR/formal-call-graph.in" \
    | cmp -s - "$SCRIPT_DIR/formal-call-graph.out"
then
    echo "formal call-graph extractor accepted an unresolved jalr or lost a call edge" >&2
    exit 1
fi

# The formal closed world has one variable-size BLAKE3 domain: the authenticated
# boot bundle and its object sub-slices. The parser caps that domain at 64 MiB;
# runtime digest callsites hash fixed records or one 4 KiB page. RV64 has scalar
# BLAKE3 (SIMD degree 1), so a 64 MiB input has at most 17 simultaneously active
# compress_subtree_wide frames (2^16 chunks down through the one-chunk leaf).
FORMAL_BOOT_BUNDLE_MAX_BYTES=$((64 * 1024 * 1024))
if ! rg -q '^pub const MAX_BOOT_BUNDLE_BYTES: usize = 64 \* 1024 \* 1024;$' \
        "$REPO_ROOT/crates/shared/src/boot_bundle.rs"
then
    echo "formal BLAKE3 recursion proof no longer matches the boot-bundle ceiling" >&2
    exit 1
fi
formal_blake3_chunks=$(((FORMAL_BOOT_BUNDLE_MAX_BYTES + 1023) / 1024))
FORMAL_BLAKE3_MAX_ACTIVE_FRAMES=1
while [ "$formal_blake3_chunks" -gt 1 ]; do
    formal_blake3_chunks=$(((formal_blake3_chunks + 1) / 2))
    FORMAL_BLAKE3_MAX_ACTIVE_FRAMES=$((FORMAL_BLAKE3_MAX_ACTIVE_FRAMES + 1))
done
FORMAL_BLAKE3_RECURSION_SYMBOL=$(printf '%s\n' "$FORMAL_KERNEL_SYMBOLS" | awk '
    $4 == "FUNC" && $NF ~ /6blake321compress_subtree_wide.*10SerialJoin/ {
        if (!seen[$NF]++) {
            count++
            symbol = $NF
        }
    }
    END {
        if (count == 1) print symbol
    }
')
if [ -z "$FORMAL_BLAKE3_RECURSION_SYMBOL" ]; then
    echo "formal ELF does not contain one unique serial BLAKE3 recursion symbol" >&2
    exit 1
fi
if ! rg -q '^pub const MAX_BOOT_ROOTS: usize = 16;$' \
    "$REPO_ROOT/crates/shared/src/boot_bundle.rs"
then
    echo "formal boot dependency recursion proof no longer matches MAX_BOOT_ROOTS" >&2
    exit 1
fi
FORMAL_BOOT_ROOT_VISIT_MAX_ACTIVE_FRAMES=16
FORMAL_BOOT_ROOT_VISIT_SYMBOL=$(printf '%s\n' "$FORMAL_KERNEL_SYMBOLS" | awk '
    $4 == "FUNC" && $NF ~ /6shared11boot_bundle10visit_root$/ {
        if (!seen[$NF]++) {
            count++
            symbol = $NF
        }
    }
    END {
        if (count == 1) print symbol
    }
')
if [ -z "$FORMAL_BOOT_ROOT_VISIT_SYMBOL" ]; then
    echo "formal ELF does not contain one unique boot dependency visitor" >&2
    exit 1
fi
FORMAL_CALL_GRAPH_FUNCTIONS="$FORMAL_ARTIFACT_DIR/formal-call-functions.in"
printf '%s\n' "$FORMAL_KERNEL_SYMBOLS" | awk '
    $4 == "FUNC" && $NF != "" { printf "FUNC\t%s\t%s\t%d\n", $NF, $2, $3+0 }
' > "$FORMAL_CALL_GRAPH_FUNCTIONS"
FORMAL_CALL_DEPTH_GRAPH="$FORMAL_ARTIFACT_DIR/formal-call-depth.in"
FORMAL_CALL_DEPTH_REPORT="$FORMAL_ARTIFACT_DIR/formal-call-depth.out"
FORMAL_KERNEL_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-kernel.objdump"
"$OBJDUMP_BIN" -d --no-show-raw-insn --no-print-imm-hex -M no-aliases \
    "$FORMAL_KERNEL_ELF" > "$FORMAL_KERNEL_OBJDUMP"
{
    printf 'LIMIT\t%s\n' "$FORMAL_IPC_TOKEN_LIMIT_BYTES"
    printf 'BOUNDARY\t%s\n' formal_resumable_idle_entry
    printf 'BOUNDARY\t%s\n' formal_terminal_entry
    printf 'BOUNDARY\t%s\n' formal_pm_terminal_entry
    printf 'BOUNDARY\t%s\n' formal_kernel_idle_entry
    printf 'BOUNDARY\t%s\n' formal_restore_leaf
    # The D126 entry prefix ELF check above fixes this assembly snapshot frame at 208 bytes.
    printf 'SIZE\t%s\t208\n' _start
    printf 'SIZE\t%s\t0\n' formal_entry_fail
    # The exact fail-stop below is checked as one non-linking self jump.
    # It has no frame; an arbitrary _end label receives no such allowance.
    printf 'SIZE\t%s\t0\n' formal_resumable_idle_entry_end
    printf 'SIZE\t%s\t32\n' __scriptos_uaccess_copy
    printf 'SIZE\t%s\t0\n' __scriptos_uaccess_load_byte
    printf 'SIZE\t%s\t0\n' __scriptos_uaccess_store_byte
    printf 'SIZE\t%s\t0\n' __scriptos_uaccess_fault_resume
    printf 'SIZE\t%s\t0\n' __scriptos_uaccess_fault_check
    printf 'SIZE\t%s\t0\n' _uaccess_fault_trap
    printf 'SIZE\t%s\t0\n' uaccess_fatal_hook
    printf 'RECURSION_BOUND\t%s\t%s\n' \
        "$FORMAL_BLAKE3_RECURSION_SYMBOL" "$FORMAL_BLAKE3_MAX_ACTIVE_FRAMES"
    printf 'RECURSION_BOUND\t%s\t%s\n' \
        "$FORMAL_BOOT_ROOT_VISIT_SYMBOL" "$FORMAL_BOOT_ROOT_VISIT_MAX_ACTIVE_FRAMES"
    printf '%s\n' "$FORMAL_STACK_SIZES" | awk '
        $1 ~ /^[0-9]+$/ && NF >= 2 {
            bytes = $1
            $1 = ""
            sub(/^ +/, "")
            n = split($0, names, /,/)
            for (i = 1; i <= n; i++) {
                gsub(/^ +| +$/, "", names[i])
                if (names[i] != "") printf "SIZE\t%s\t%d\n", names[i], bytes
            }
        }
    '
    printf '%s\n' "$FORMAL_KERNEL_SYMBOLS" | awk '
        $4 == "FUNC" && $NF != "" { printf "FUNC\t%s\t%s\t%d\n", $NF, $2, $3+0 }
    '
    awk -f "$SCRIPT_DIR/formal-call-graph.awk" "$FORMAL_CALL_GRAPH_FUNCTIONS" "$FORMAL_KERNEL_OBJDUMP"
    for formal_call_depth_root in \
        formal_handle_pm_post_mm_start_commit \
        formal_handle_pm_start_commit \
        formal_handle_pm_process_exit \
        formal_handle_pm_terminal_fatal \
        formal_handle_pm_ready_failed \
        formal_handle_wait \
        formal_handle_active_sleep_wait \
        formal_handle_pm_mm_permit_wait \
        formal_handle_ordinary_invocation_wait \
        formal_handle_ordinary_device_wait \
        formal_handle_audit_wait \
        formal_handle_audit_stream \
        formal_handle_mm_pre_ready_wait \
        formal_handle_active_endpoint_wait \
        formal_handle_pm_active_child_wait \
        formal_handle_pm_bootstrap_audit_wait \
        formal_handle_pm_capability \
        dispatch_formal_ordinary_pm_discovery \
        dispatch_formal_ordinary_pm_reclaim \
        formal_handle_mm_capability \
        formal_handle_memory_fault \
        formal_handle_mm_fault_capability \
        formal_handle_fault_terminal \
        formal_handle_pager_pm_terminal \
        formal_handle_ordinary_capability \
        formal_handle_ordinary_invoke_start \
        formal_handle_ordinary_invocation_cancel \
        formal_handle_ordinary_invocation_take_result \
        formal_handle_ordinary_invocation_close \
        formal_handle_ordinary_snapshot_control_buffer \
        formal_handle_ordinary_clock_now \
        formal_handle_ordinary_describe_boot_context \
        formal_handle_boot_fault_key_install \
        formal_handle_ordinary_device_request \
        formal_handle_ordinary_buffer_describe_local_window \
        formal_handle_ordinary_buffer_close \
        formal_handle_provider_capability_receive \
        formal_handle_provider_capability_reply \
        formal_handle_ordinary_boot_root_ready \
        formal_handle_pm_boot_root_ready \
        formal_handle_mm_first_boot_root_ready \
        formal_handle_mm_replay_boot_root_ready \
        formal_handle_yield \
        finish_formal_ordinary_terminal_after_d90 \
        formal_terminal_continue_rust \
        commit_formal_ordinary_terminal_in_place \
        finish_formal_pm_terminal_preflight \
        formal_pm_terminal_continue_rust \
        formal_progress_generation_exit_rust \
        formal_handle_ordinary_process_exit \
        formal_handle_ordinary_ready_failed \
        formal_handle_ordinary_terminal_fatal \
        formal_handle_ready_mm_terminal_fatal \
        formal_handle_pre_ready_mm_terminal_fatal
    do
        printf 'ROOT\t%s\n' "$formal_call_depth_root"
    done
} > "$FORMAL_CALL_DEPTH_GRAPH"

# These actual PM routes dispatch outside the existing handler call closures.
# Check membership independently of depth so an omitted root cannot pass vacuously.
if ! awk '
    BEGIN { FS = "\t" }
    $1 == "ROOT" { count++; seen[$2]++ }
    END {
        if (count != 54 || seen["formal_handle_pm_capability"] != 1 \
            || seen["dispatch_formal_ordinary_pm_discovery"] != 1 \
            || seen["dispatch_formal_ordinary_pm_reclaim"] != 1) exit 1
    }
' "$FORMAL_CALL_DEPTH_GRAPH"
then
    echo "formal runtime call-depth root roster is incomplete or duplicated" >&2
    exit 1
fi

FORMAL_ENFORCED_CALL_DEPTH_FAILED=0
# Bootstrap is an enforced root in its own D126 stack domain. Reuse the exact ELF
# graph and boundary/recursion evidence, but never apply its 64KiB budget to traps.
FORMAL_BOOTSTRAP_CALL_DEPTH_GRAPH="$FORMAL_ARTIFACT_DIR/formal-bootstrap-entry.in"
FORMAL_BOOTSTRAP_CALL_DEPTH_REPORT="$FORMAL_ARTIFACT_DIR/formal-bootstrap-entry.out"
awk 'BEGIN { FS = "\t" } $1 != "ROOT" && $1 != "LIMIT"' \
    "$FORMAL_CALL_DEPTH_GRAPH" > "$FORMAL_BOOTSTRAP_CALL_DEPTH_GRAPH"
printf 'LIMIT\t%s\nROOT\t_start\n' "$FORMAL_KERNEL_STACK_BYTES" \
    >> "$FORMAL_BOOTSTRAP_CALL_DEPTH_GRAPH"
if ! awk -v print_path=1 -v report_oversized_frames=1 \
    -f "$SCRIPT_DIR/formal-call-depth.awk" "$FORMAL_BOOTSTRAP_CALL_DEPTH_GRAPH" \
    > "$FORMAL_BOOTSTRAP_CALL_DEPTH_REPORT"
then
    FORMAL_ENFORCED_CALL_DEPTH_FAILED=1
    echo "formal bootstrap call-depth gate failed:" >&2
fi
cat "$FORMAL_BOOTSTRAP_CALL_DEPTH_REPORT"
if ! awk -f "$SCRIPT_DIR/formal-call-depth.awk" "$FORMAL_CALL_DEPTH_GRAPH" \
    > "$FORMAL_CALL_DEPTH_REPORT"
then
    FORMAL_ENFORCED_CALL_DEPTH_FAILED=1
    echo "formal S1 call-depth gate failed:" >&2
fi
cat "$FORMAL_CALL_DEPTH_REPORT"
if [ "$FORMAL_ENFORCED_CALL_DEPTH_FAILED" -ne 0 ]; then
    echo "formal stack verification failed: an enforced root exceeds its budget or lacks a complete proof" >&2
    exit 1
fi

# Restore calls this Rust projection before loading the user SP. Its complete
# pre-switch closure must remain zero-frame to justify the restore boundary.
FORMAL_RESTORE_PREFIX_GRAPH="$FORMAL_ARTIFACT_DIR/formal-restore-prefix.in"
FORMAL_RESTORE_PREFIX_REPORT="$FORMAL_ARTIFACT_DIR/formal-restore-prefix.out"
awk 'BEGIN { FS = "\t" } $1 != "ROOT" && $1 != "LIMIT"' \
    "$FORMAL_CALL_DEPTH_GRAPH" > "$FORMAL_RESTORE_PREFIX_GRAPH"
printf 'LIMIT\t0\nROOT\tformal_active_sie_mask_rust\n' >> "$FORMAL_RESTORE_PREFIX_GRAPH"
if ! awk -f "$SCRIPT_DIR/formal-call-depth.awk" "$FORMAL_RESTORE_PREFIX_GRAPH" \
    > "$FORMAL_RESTORE_PREFIX_REPORT"
then
    echo "formal restore pre-switch projection is not a complete zero-frame closure" >&2
    cat "$FORMAL_RESTORE_PREFIX_REPORT" >&2
    exit 1
fi
cat "$FORMAL_RESTORE_PREFIX_REPORT"

verify_formal_uaccess_symbol() {
    formal_uaccess_symbol=$1
    formal_uaccess_expected_type=$2
    formal_uaccess_alignment=$3
    formal_uaccess_record=$(formal_symbol_record "$formal_uaccess_symbol") || {
        echo "formal SoS kernel ELF is missing unique uaccess symbol: $formal_uaccess_symbol" >&2
        exit 1
    }
    set -- $formal_uaccess_record
    formal_uaccess_value=$1
    formal_uaccess_size=$2
    formal_uaccess_type=$3
    formal_uaccess_binding=$4
    formal_uaccess_section=$5
    eval "${formal_uaccess_symbol}_target=\$((0x${formal_uaccess_value}))"
    case "$formal_uaccess_section" in
        ''|*[!0-9]*)
            echo "formal uaccess symbol is not defined in a concrete section: $formal_uaccess_symbol" >&2
            exit 1
            ;;
    esac
    if [ "$formal_uaccess_binding" != "GLOBAL" ] \
        || [ "$formal_uaccess_type" != "$formal_uaccess_expected_type" ]
    then
        echo "formal uaccess symbol has the wrong ELF shape: $formal_uaccess_symbol" >&2
        exit 1
    fi
    case "$formal_uaccess_size" in
        ''|*[!0-9]*)
            echo "formal uaccess symbol has a malformed ELF size: $formal_uaccess_symbol" >&2
            exit 1
            ;;
    esac
    if [ "$formal_uaccess_expected_type" = "FUNC" ] && [ "$formal_uaccess_size" -le 0 ]; then
        echo "formal uaccess function has an empty ELF body: $formal_uaccess_symbol" >&2
        exit 1
    fi
    if [ "$formal_uaccess_expected_type" = "NOTYPE" ] && [ "$formal_uaccess_size" -ne 0 ]; then
        echo "formal uaccess witness must have size zero: $formal_uaccess_symbol" >&2
        exit 1
    fi
    if [ $((0x${formal_uaccess_value} % formal_uaccess_alignment)) -ne 0 ]; then
        echo "formal uaccess symbol has the wrong alignment: $formal_uaccess_symbol" >&2
        exit 1
    fi
    formal_uaccess_section_record=$(formal_section_record "$formal_uaccess_section") || {
        echo "formal uaccess symbol section is missing: $formal_uaccess_symbol" >&2
        exit 1
    }
    set -- $formal_uaccess_section_record
    if [ "$2" != "PROGBITS" ]; then
        echo "formal uaccess symbol is not in a PROGBITS section: $formal_uaccess_symbol" >&2
        exit 1
    fi
    case "$3" in
        *X*) ;;
        *) echo "formal uaccess symbol is not executable: $formal_uaccess_symbol" >&2; exit 1 ;;
    esac
    case "$3" in
        *W*) echo "formal uaccess symbol is writable: $formal_uaccess_symbol" >&2; exit 1 ;;
    esac
}

for formal_uaccess_symbol in \
    __scriptos_uaccess_copy \
    _uaccess_fault_trap
do
    verify_formal_uaccess_symbol "$formal_uaccess_symbol" FUNC 4
done
for formal_uaccess_symbol in \
    __scriptos_uaccess_load_byte \
    __scriptos_uaccess_store_byte \
    __scriptos_uaccess_fault_resume \
    __scriptos_uaccess_fault_check
do
    verify_formal_uaccess_symbol "$formal_uaccess_symbol" NOTYPE 4
done
verify_formal_uaccess_symbol uaccess_fatal_hook FUNC 2
formal_uaccess_load_byte_target=$__scriptos_uaccess_load_byte_target
formal_uaccess_store_byte_target=$__scriptos_uaccess_store_byte_target
formal_uaccess_fault_resume_target=$__scriptos_uaccess_fault_resume_target

formal_uaccess_checker_record=$(formal_symbol_record _uaccess_fault_trap)
set -- $formal_uaccess_checker_record
formal_uaccess_checker_hex=$1
formal_uaccess_checker_value=$((0x$formal_uaccess_checker_hex))
formal_uaccess_checker_end=$(printf '%x' "$((formal_uaccess_checker_value + $2))")
FORMAL_UACCESS_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-uaccess.objdump"
FORMAL_UACCESS_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-uaccess.normalized"
formal_disassemble_range "$formal_uaccess_checker_hex" "$formal_uaccess_checker_end" \
    > "$FORMAL_UACCESS_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_UACCESS_OBJDUMP" > "$FORMAL_UACCESS_NORMALIZED"

FORMAL_TRAP_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-trap.objdump"
FORMAL_TRAP_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-trap.normalized"
FORMAL_TERMINAL_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-terminal.objdump"
FORMAL_TERMINAL_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-terminal.normalized"
FORMAL_PM_TERMINAL_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-pm-terminal.objdump"
FORMAL_PM_TERMINAL_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-pm-terminal.normalized"
FORMAL_RESTORE_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-restore.objdump"
FORMAL_RESTORE_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-restore.normalized"
FORMAL_IDLE_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-idle.objdump"
FORMAL_IDLE_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-idle.normalized"
formal_disassemble_range "$formal_trap_entry_address" "$formal_trap_entry_code_end_address" \
    > "$FORMAL_TRAP_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_TRAP_OBJDUMP" > "$FORMAL_TRAP_NORMALIZED"
formal_disassemble_range "$formal_terminal_entry_address" "$formal_terminal_entry_code_end_address" \
    > "$FORMAL_TERMINAL_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_TERMINAL_OBJDUMP" > "$FORMAL_TERMINAL_NORMALIZED"
formal_disassemble_range "$formal_pm_terminal_entry_address" "$formal_pm_terminal_entry_code_end_address" \
    > "$FORMAL_PM_TERMINAL_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_PM_TERMINAL_OBJDUMP" > "$FORMAL_PM_TERMINAL_NORMALIZED"
formal_disassemble_range "$formal_restore_leaf_address" "$formal_restore_leaf_code_end_address" \
    > "$FORMAL_RESTORE_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_RESTORE_OBJDUMP" > "$FORMAL_RESTORE_NORMALIZED"
formal_disassemble_range "$formal_kernel_idle_entry_address" "$formal_kernel_idle_entry_code_end_address" \
    > "$FORMAL_IDLE_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_IDLE_OBJDUMP" > "$FORMAL_IDLE_NORMALIZED"

# Active restore must project the sole post-commit Device pending fact.  Keep the target check on
# the raw disassembly because normalization intentionally removes symbol annotations.
formal_restore_mask_call_count=$(awk '
    /<formal_active_sie_mask_rust>/ && /jalr[[:space:]]+ra,/ { count += 1 }
    END { print count + 0 }
' "$FORMAL_RESTORE_OBJDUMP")
if [ "$formal_restore_mask_call_count" -ne 1 ]; then
    echo "formal restore must call formal_active_sie_mask_rust exactly once" >&2
    exit 1
fi

formal_pcrel_records() {
    awk '
        function normalize(line) {
            sub(/^[[:space:]]*[0-9a-fA-F]+:[[:space:]]*/, "", line)
            sub(/[[:space:]]+#.*/, "", line)
            sub(/[[:space:]]+<[^>]*>.*/, "", line)
            gsub(/[[:space:]]+/, "", line)
            return tolower(line)
        }
        /^[[:space:]]*[0-9a-fA-F]+:/ {
            pc = $1
            sub(/:$/, "", pc)
            instruction = normalize($0)
            if (pending) {
                addi_prefix = "addi" pending_register "," pending_register ","
                if (index(instruction, addi_prefix) == 1) {
                    low = instruction
                    sub("^" addi_prefix, "", low)
                    print pending_pc, pending_register, "addi", pending_high, low
                }
            }
            pending = 0
            if (instruction ~ /^auipc[a-z0-9]+,-?[0-9]+$/) {
                pending_register = instruction
                sub(/^auipc/, "", pending_register)
                sub(/,.*/, "", pending_register)
                pending_high = instruction
                sub(/^auipc[a-z0-9]+,/, "", pending_high)
                pending_pc = tolower(pc)
                pending = 1
            }
        }
    '
}

formal_assert_pcrel_count() {
    formal_records=$1
    formal_register=$2
    formal_expected_count=$3
    formal_label=$4
    formal_actual_count=$(printf '%s\n' "$formal_records" | awk -v register="$formal_register" '
        $2 == register { count += 1 }
        END { print count + 0 }
    ')
    if [ "$formal_actual_count" -ne "$formal_expected_count" ]; then
        echo "formal $formal_label has the wrong number of complete PC-relative $formal_register address pairs" >&2
        exit 1
    fi
}

formal_assert_pcrel_target() {
    formal_records=$1
    formal_register=$2
    formal_occurrence=$3
    formal_expected_target=$4
    formal_label=$5
    formal_record=$(printf '%s\n' "$formal_records" | awk \
        -v register="$formal_register" -v wanted="$formal_occurrence" '
        $2 == register {
            seen += 1
            if (seen == wanted) {
                print
            }
        }
    ')
    set -- $formal_record
    if [ "$#" -ne 5 ] || [ "$2" != "$formal_register" ] || [ "$3" != "addi" ]; then
        echo "formal $formal_label lacks its exact direct PC-relative address pair" >&2
        exit 1
    fi
    case "$1:$4:$5" in
        *[!0-9a-fA-F:-]*|:*|*:|*::*)
            echo "formal $formal_label has malformed PC-relative address operands" >&2
            exit 1
            ;;
    esac
    formal_actual_target=$((0x$1 + $4 * 4096 + $5))
    if [ "$formal_actual_target" -ne "$formal_expected_target" ]; then
        echo "formal $formal_label does not resolve to its Rust-derived storage field" >&2
        exit 1
    fi
}

FORMAL_TRAP_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_TRAP_OBJDUMP")
FORMAL_TERMINAL_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_TERMINAL_OBJDUMP")
FORMAL_PM_TERMINAL_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_PM_TERMINAL_OBJDUMP")
FORMAL_RESTORE_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_RESTORE_OBJDUMP")
FORMAL_IDLE_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_IDLE_OBJDUMP")
FORMAL_UACCESS_PCREL_RECORDS=$(formal_pcrel_records < "$FORMAL_UACCESS_OBJDUMP")
formal_assert_pcrel_count "$FORMAL_TRAP_PCREL_RECORDS" t0 3 "trap entry"
formal_assert_pcrel_count "$FORMAL_TRAP_PCREL_RECORDS" t1 1 "trap entry"
formal_assert_pcrel_count "$FORMAL_RESTORE_PCREL_RECORDS" t0 1 "restore leaf"
formal_assert_pcrel_count "$FORMAL_RESTORE_PCREL_RECORDS" t1 1 "restore leaf"
formal_assert_pcrel_count "$FORMAL_IDLE_PCREL_RECORDS" sp 1 "kernel idle entry"
formal_assert_pcrel_target "$FORMAL_TRAP_PCREL_RECORDS" t0 1 "$formal_stack_top_target" "trap stack gate"
formal_assert_pcrel_target "$FORMAL_TRAP_PCREL_RECORDS" t0 2 "$formal_context_target" "trap context gate"
formal_assert_pcrel_target "$FORMAL_TRAP_PCREL_RECORDS" t0 3 "$formal_context_target" "trap context reload"
formal_assert_pcrel_target "$FORMAL_TRAP_PCREL_RECORDS" t1 1 "$formal_stack_top_target" "trap dispatch stack reload"
formal_assert_pcrel_count "$FORMAL_TERMINAL_PCREL_RECORDS" a0 1 "terminal entry"
formal_assert_pcrel_count "$FORMAL_TERMINAL_PCREL_RECORDS" t0 1 "terminal entry"
formal_assert_pcrel_count "$FORMAL_TERMINAL_PCREL_RECORDS" sp 1 "terminal entry"
formal_assert_pcrel_target "$FORMAL_TERMINAL_PCREL_RECORDS" a0 1 \
    "$formal_terminal_scratch_target" "terminal singleton scratch"
formal_assert_pcrel_target "$FORMAL_TERMINAL_PCREL_RECORDS" t0 1 \
    "$formal_terminal_scratch_state_target" "terminal scratch state"
formal_assert_pcrel_target "$FORMAL_TERMINAL_PCREL_RECORDS" sp 1 \
    "$formal_idle_stack_top_target" "terminal idle stack"
formal_assert_pcrel_count "$FORMAL_PM_TERMINAL_PCREL_RECORDS" sp 1 "PM terminal entry"
formal_assert_pcrel_target "$FORMAL_PM_TERMINAL_PCREL_RECORDS" sp 1 \
    "$formal_idle_stack_top_target" "PM terminal idle stack"
formal_assert_pcrel_target "$FORMAL_RESTORE_PCREL_RECORDS" t0 1 "$formal_context_target" "restore context gate"
formal_assert_pcrel_target "$FORMAL_RESTORE_PCREL_RECORDS" t1 1 "$formal_stack_top_target" "restore stack publication"
formal_assert_pcrel_target "$FORMAL_IDLE_PCREL_RECORDS" sp 1 "$formal_idle_stack_top_target" "kernel idle stack"
formal_assert_pcrel_count "$FORMAL_UACCESS_PCREL_RECORDS" t1 2 "uaccess checker"
formal_assert_pcrel_count "$FORMAL_UACCESS_PCREL_RECORDS" t0 1 "uaccess checker"
formal_assert_pcrel_target "$FORMAL_UACCESS_PCREL_RECORDS" t1 1 \
    "$formal_uaccess_load_byte_target" "uaccess load target"
formal_assert_pcrel_target "$FORMAL_UACCESS_PCREL_RECORDS" t1 2 \
    "$formal_uaccess_store_byte_target" "uaccess store target"
formal_assert_pcrel_target "$FORMAL_UACCESS_PCREL_RECORDS" t0 1 \
    "$formal_uaccess_fault_resume_target" "uaccess resume target"

if [ "$__scriptos_uaccess_fault_check_target" -ne "$_uaccess_fault_trap_target" ]; then
    echo "formal uaccess checker alias does not share the trap entry address" >&2
    exit 1
fi
formal_uaccess_fatal_line=$(awk '
    /^[[:space:]]*[0-9a-fA-F]+:/ {
        instructions += 1
        if ($0 ~ /<uaccess_fatal_hook>/) {
            matches += 1
            matched_instruction = instructions
        }
    }
    END {
        if (matches != 1) exit 1
        print matched_instruction
    }
' "$FORMAL_UACCESS_OBJDUMP") || {
    echo "formal uaccess checker does not have one direct fatal-hook tail" >&2
    exit 1
}

awk -v fatal_line="$formal_uaccess_fatal_line" '
    function fail(message) {
        print "formal uaccess checker gate: " message > "/dev/stderr"
        exit 1
    }
    function exact(expected,   cursor, count, found) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == expected) {
                count += 1
                found = cursor
            }
        }
        if (count != 1) fail("expected exactly one instruction: " expected)
        return found
    }
    function first(pattern,   cursor) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) return cursor
        }
        fail("missing instruction pattern: " pattern)
    }
    function before(left, right, label) {
        if (left >= right) fail("instruction order drifted: " label)
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        spp_read = exact("csrrst0,sstatus,zero")
        spp_mask = exact("andit0,t0,256")
        spp_reject = first("^beqt0,zero,")
        cause_read = exact("csrrst0,scause,zero")
        if (spp_read != 1 || spp_mask != 2 || spp_reject != 3) {
            fail("SPP gate must be the checker prologue")
        }
        before(spp_mask, spp_reject, "SPP mask before reject")
        before(spp_reject, cause_read, "SPP reject before cause read")

        cause_load_access = first("^addit1,zero,5$")
        cause_load_page = first("^addit1,zero,13$")
        cause_store_access = first("^addit1,zero,7$")
        cause_store_page = first("^addit1,zero,15$")
        load_branch_1 = cause_load_access + 1
        load_branch_2 = cause_load_page + 1
        store_branch_1 = cause_store_access + 1
        store_branch_2 = cause_store_page + 1
        if (code[load_branch_1] !~ "^beqt0,t1," || code[load_branch_2] !~ "^beqt0,t1," \
            || code[store_branch_1] !~ "^beqt0,t1," || code[store_branch_2] !~ "^beqt0,t1,") {
            fail("each exact fault cause must branch through t0/t1")
        }
        load_target = substr(code[load_branch_1], index(code[load_branch_1], ",") + 1)
        load_target = substr(load_target, index(load_target, ",") + 1)
        load_target_2 = substr(code[load_branch_2], index(code[load_branch_2], ",") + 1)
        load_target_2 = substr(load_target_2, index(load_target_2, ",") + 1)
        store_target = substr(code[store_branch_1], index(code[store_branch_1], ",") + 1)
        store_target = substr(store_target, index(store_target, ",") + 1)
        store_target_2 = substr(code[store_branch_2], index(code[store_branch_2], ",") + 1)
        store_target_2 = substr(store_target_2, index(store_target_2, ",") + 1)
        if (load_target != load_target_2 || store_target != store_target_2 || load_target == store_target) {
            fail("load/store causes must select distinct shared PC checks")
        }

        load_sepc = first("^csrrst0,sepc,zero$")
        load_lla = first("^auipct1,")
        load_addi = load_lla + 1
        load_mismatch = load_addi + 1
        load_recover_jump = load_mismatch + 1
        if (code[load_mismatch] !~ "^bnet0,t1," || code[load_recover_jump] !~ "^jalzero,") {
            fail("load PC check must reject mismatch and recover on equality")
        }
        store_sepc = load_recover_jump + 1
        store_lla = store_sepc + 1
        store_addi = store_lla + 1
        store_mismatch = store_addi + 1
        if (code[store_sepc] != "csrrst0,sepc,zero" || code[store_mismatch] !~ "^bnet0,t1,") {
            fail("store PC check must reject mismatch")
        }
        recover_lla = store_mismatch + 1
        if (code[recover_lla] !~ "^auipct0," || code[recover_lla + 1] !~ "^addit0,t0," \
            || code[recover_lla + 2] != "csrrwzero,sepc,t0" \
            || code[recover_lla + 3] != "csrrwzero,sscratch,zero" \
            || code[recover_lla + 4] != "sret") {
            fail("only successful PC checks may enter the exact recovery sequence")
        }
        unexpected = recover_lla + 5
        if (code[unexpected] != "csrrwzero,sscratch,zero" \
            || code[unexpected + 1] != "csrrsa0,scause,zero" \
            || code[unexpected + 2] != "csrrsa1,sepc,zero" \
            || code[unexpected + 3] !~ "^jalzero," \
            || unexpected + 3 != fatal_line) {
            fail("unexpected cause/PC must clear marker and tail directly to fatal hook")
        }
    }
' "$FORMAL_UACCESS_NORMALIZED"

FORMAL_UACCESS_COPY_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-uaccess-copy.objdump"
FORMAL_UACCESS_COPY_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-uaccess-copy.normalized"
formal_uaccess_copy_record=$(formal_symbol_record __scriptos_uaccess_copy)
set -- $formal_uaccess_copy_record
formal_uaccess_copy_hex=$1
formal_uaccess_copy_value=$((0x$formal_uaccess_copy_hex))
formal_uaccess_copy_end=$(printf '%x' "$((formal_uaccess_copy_value + $2))")
formal_disassemble_range "$formal_uaccess_copy_hex" "$formal_uaccess_copy_end" \
    > "$FORMAL_UACCESS_COPY_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_UACCESS_COPY_OBJDUMP" > "$FORMAL_UACCESS_COPY_NORMALIZED"
awk '
    function fail(message) {
        print "formal uaccess copy gate: " message > "/dev/stderr"
        exit 1
    }
    function exact_count(expected,   cursor, count) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == expected) count += 1
        }
        return count
    }
    function first(pattern,   cursor) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) return cursor
        }
        fail("missing instruction: " pattern)
    }
    function second(pattern,   cursor, seen) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) {
                seen += 1
                if (seen == 2) return cursor
            }
        }
        fail("missing second instruction: " pattern)
    }
    function third(pattern,   cursor, seen) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) {
                seen += 1
                if (seen == 3) return cursor
            }
        }
        fail("missing third instruction: " pattern)
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (code[1] != "addisp,sp,-32" || code[2] != "csrrst0,sepc,zero" \
            || code[3] != "sdt0,0(sp)" || code[4] != "csrrst0,scause,zero" \
            || code[5] != "sdt0,8(sp)" || code[6] != "csrrst0,stval,zero" \
            || code[7] != "sdt0,16(sp)") {
            fail("copy must save the outer trap CSRs before dispatching any user access")
        }
        if (exact_count("csrrwzero,sscratch,t0") != 2) fail("marker must be armed exactly twice")
        if (exact_count("csrrwzero,sscratch,zero") < 4) fail("marker clears are missing")
        load_user = first("^lbu")
        load_kernel = second("^lbu")
        store_kernel = first("^sb")
        store_user = second("^sb")
        arm_one = first("^csrrwzero,sscratch,t0$")
        arm_two = second("^csrrwzero,sscratch,t0$")
        disarm_one = first("^csrrwzero,sscratch,zero$")
        disarm_two = second("^csrrwzero,sscratch,zero$")
        if (!(arm_one < load_user && load_user < disarm_one && disarm_one < store_kernel)) {
            fail("copy-from marker must cover only the user load")
        }
        if (!(load_kernel < arm_two && arm_two < store_user && store_user < disarm_two)) {
            fail("copy-to marker must cover only the user store")
        }
        success_clear = third("^csrrwzero,sscratch,zero$")
        if (code[success_clear + 1] != "luit0,64" \
            || code[success_clear + 2] != "csrrczero,sstatus,t0" \
            || code[success_clear + 3] != "addia0,zero,0" \
            || code[success_clear + 4] !~ "^jalzero,") {
            fail("normal success must clear marker and SUM before entering the common CSR restore tail")
        }
        restore_target = substr(code[success_clear + 4], index(code[success_clear + 4], ",") + 1)
        for (cursor = 1; cursor < lines; cursor += 1) {
            if (code[cursor] == "addia0,zero,1" && code[cursor + 1] !~ "^jalzero,") {
                fail("invalid and fault returns must enter the common CSR restore tail")
            }
            if (code[cursor] == "addia0,zero,1" \
                && substr(code[cursor + 1], index(code[cursor + 1], ",") + 1) != restore_target) {
                fail("invalid and fault returns must share one CSR restore target")
            }
        }
        restore = lines - 7
        if (code[restore] != "ldt0,0(sp)" || code[restore + 1] != "csrrwzero,sepc,t0" \
            || code[restore + 2] != "ldt0,8(sp)" || code[restore + 3] != "csrrwzero,scause,t0" \
            || code[restore + 4] != "ldt0,16(sp)" || code[restore + 5] != "csrrwzero,stval,t0" \
            || code[restore + 6] != "addisp,sp,32" || code[restore + 7] != "jalrzero,0(ra)") {
            fail("copy must end in one exact outer-CSR restore and stack-recovery tail")
        }
    }
' "$FORMAL_UACCESS_COPY_NORMALIZED"

# Bind all three public copy outcomes to the first instruction of the one linked restore tail.
# Comparing the disassembler's absolute jump target with the actual instruction PC prevents three
# mutually-consistent but wrong jumps from satisfying the text-only gate above.
awk '
    function fail(message) {
        print "formal uaccess copy target gate: " message > "/dev/stderr"
        exit 1
    }
    function normalized_instruction(line) {
        sub(/^[[:space:]]*[0-9a-fA-F]+:[[:space:]]*/, "", line)
        sub(/[[:space:]]+#.*/, "", line)
        sub(/[[:space:]]+<[^>]*>.*/, "", line)
        gsub(/[[:space:]]+/, "", line)
        sub(/^c\.sdsp/, "sd", line)
        sub(/^c\.ldsp/, "ld", line)
        sub(/^c\.addisp,/, "addisp,sp,", line)
        sub(/^c\.j/, "jalzero,", line)
        return tolower(line)
    }
    function canonical_hex(value) {
        value = tolower(value)
        sub(/^0x/, "", value)
        sub(/^0+/, "", value)
        return value == "" ? "0" : value
    }
    /^[[:space:]]*[0-9a-fA-F]+:/ {
        pc = $1
        sub(/:$/, "", pc)
        pcs[++lines] = canonical_hex(pc)
        code[lines] = normalized_instruction($0)
    }
    END {
        restore = lines - 7
        if (restore < 1 || code[restore] != "ldt0,0(sp)") {
            fail("linked restore tail has no exact first instruction")
        }
        for (cursor = 1; cursor < lines; cursor += 1) {
            if ((code[cursor] == "addia0,zero,0" || code[cursor] == "addia0,zero,1") \
                && code[cursor + 1] ~ /^jalzero,/) {
                target = code[cursor + 1]
                sub(/^jalzero,/, "", target)
                if (canonical_hex(target) != pcs[restore]) {
                    fail("public outcome does not jump to the linked restore tail")
                }
                outcomes += 1
            }
        }
        if (outcomes != 3) {
            fail("success, fault and invalid outcomes must each enter the restore tail")
        }
    }
' "$FORMAL_UACCESS_COPY_OBJDUMP"

FORMAL_UACCESS_RESUME_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-uaccess-resume.objdump"
FORMAL_UACCESS_RESUME_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-uaccess-resume.normalized"
formal_uaccess_resume_hex=$(printf '%x' "$formal_uaccess_fault_resume_target")
formal_uaccess_trap_hex=$(printf '%x' "$_uaccess_fault_trap_target")
formal_disassemble_range "$formal_uaccess_resume_hex" "$formal_uaccess_trap_hex" \
    > "$FORMAL_UACCESS_RESUME_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_UACCESS_RESUME_OBJDUMP" > "$FORMAL_UACCESS_RESUME_NORMALIZED"
awk '
    function fail(message) {
        print "formal uaccess resume gate: " message > "/dev/stderr"
        exit 1
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (lines < 7 || code[1] != "csrrwzero,sscratch,zero" \
            || code[2] != "luit0,64" || code[3] != "csrrczero,sstatus,t0" \
            || code[4] != "addit0,zero,32" || code[5] != "csrrczero,sstatus,t0" \
            || code[6] != "addia0,zero,1" || code[7] !~ "^jalzero,") {
            fail("fault resume must clear sscratch, SUM and SPIE before returning 1")
        }
    }
' "$FORMAL_UACCESS_RESUME_NORMALIZED"

formal_uaccess_load_hex=$(printf '%x' "$formal_uaccess_load_byte_target")
formal_uaccess_store_hex=$(printf '%x' "$formal_uaccess_store_byte_target")
awk -v load_hex="$formal_uaccess_load_hex" -v store_hex="$formal_uaccess_store_hex" '
    function hex(value) {
        sub(/^0+/, "", value)
        return value == "" ? "0" : tolower(value)
    }
    function fail(message) {
        print "formal uaccess marker target gate: " message > "/dev/stderr"
        exit 1
    }
    function instruction(line) {
        sub(/^[^:]*:[[:space:]]*/, "", line)
        sub(/[[:space:]]+#.*/, "", line)
        sub(/[[:space:]]+<[^>]*>.*/, "", line)
        gsub(/[[:space:]]+/, "", line)
        return tolower(line)
    }
    /^[[:space:]]*[0-9a-fA-F]+:/ {
        pc = $1
        sub(/:$/, "", pc)
        pcs[++lines] = hex(pc)
        code[lines] = instruction($0)
    }
    END {
        load = -1
        store = -1
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (pcs[cursor] == hex(load_hex)) load = cursor
            if (pcs[cursor] == hex(store_hex)) store = cursor
        }
        if (load < 1 || store < 1 || code[load] !~ /^lbu/ || code[store] !~ /^sb/) {
            fail("load/store witness addresses are not the exact user accesses")
        }
        if (code[load + 1] != "csrrwzero,sscratch,zero" || code[store + 1] != "csrrwzero,sscratch,zero") {
            fail("each user access must immediately clear its marker")
        }
        arm_count = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == "csrrwzero,sscratch,t0") {
                arm_count += 1
                if (cursor == 1 || code[cursor - 1] != "addit0,zero,1") {
                    fail("marker arm must be preceded by t0=1")
                }
                expected = arm_count == 1 ? hex(load_hex) : hex(store_hex)
                if (pcs[cursor + 1] != expected) fail("marker arm is not tied to its user-access witness")
            }
        }
        if (arm_count != 2) fail("marker must be armed exactly twice")
    }
' "$FORMAL_UACCESS_COPY_OBJDUMP"

awk '
    function fail(message) {
        print "formal trap artifact gate: " message > "/dev/stderr"
        failed = 1
        exit 1
    }
    function exact(expected,   cursor, count, found) {
        count = 0
        found = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == expected) {
                count += 1
                found = cursor
            }
        }
        if (count != 1) {
            fail("expected exactly one instruction: " expected)
        }
        return found
    }
    function first(pattern,   cursor) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) {
                return cursor
            }
        }
        fail("missing instruction pattern: " pattern)
    }
    function nth(pattern, ordinal,   cursor, seen) {
        seen = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) {
                seen += 1
                if (seen == ordinal) {
                    return cursor
                }
            }
        }
        fail("missing instruction #" ordinal " for pattern: " pattern)
    }
    function second(pattern,   cursor) {
        return nth(pattern, 2)
    }
    function before(left, right, label) {
        if (left >= right) {
            fail("instruction order drifted: " label)
        }
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (failed) {
            exit 1
        }
        if (lines == 0 || code[1] != "csrrwsp,sscratch,sp") {
            fail("first instruction must swap user sp with the trusted sscratch stack top")
        }
        idle_branch = nth("^beqsp,zero,", 1)
        marker_probe = exact("addisp,sp,-1")
        marker_branch = nth("^beqsp,zero,", 2)
        normal_probe_restore = exact("addisp,sp,1")
        stack_top_reject = nth("^beqsp,zero,", 3)
        marker_restore = exact("orisp,sp,1")
        marker_exchange = second("^csrrwsp,sscratch,sp$")
        stack_spill_reserve = exact("addisp,sp,-16")
        spill_t0 = exact("sdt0,0(sp)")
        first_store = first("^(sd|sw|sh|sb|sc\\.|amo)")
        read_user_sp = exact("csrrst0,sscratch,zero")
        spill_sp = exact("sdt0,8(sp)")
        clear_sscratch = first("^csrrwzero,sscratch,zero$")
        read_sstatus = exact("csrrst0,sstatus,zero")
        spp_mask = exact("andit0,t0,256")
        spp_reject = first("^bnet0,zero,")
        stack_reject = first("^bnesp,t0,")
        context_reject = first("^beqt0,zero,")
        context_align = exact("andit0,t0,7")
        context_align_reject = second("^bnet0,zero,")
        first_frame = exact("sdt1,48(t0)")
        second_frame = exact("sdt2,56(t0)")
        if (idle_branch != 2 || marker_probe != 3 || marker_branch != 4 \
            || normal_probe_restore != 5 || stack_top_reject != 6 \
            || marker_restore <= marker_branch \
            || marker_exchange <= marker_branch \
            || stack_top_reject <= normal_probe_restore \
            || stack_spill_reserve <= stack_top_reject \
            || spill_t0 != stack_spill_reserve + 1) {
            fail("trap entry must identify and restore marker=1 before the trusted-stack spills")
        }
        before(idle_branch, marker_probe, "idle branch before marker probe")
        before(marker_probe, marker_branch, "marker probe before marker branch")
        before(marker_branch, stack_top_reject, "marker branch before trusted stack gate")
        before(idle_branch, first_store, "idle branch before any store")
        before(marker_branch, first_store, "marker branch before any store")
        before(stack_top_reject, first_store, "trusted stack gate before any store")
        before(marker_restore, marker_exchange, "marker restored before outer-stack exchange")
        before(marker_exchange, first_store, "marker exchange before any store")
        before(spill_t0, read_user_sp, "spill t0 before reading saved user sp")
        before(read_user_sp, spill_sp, "read and spill user sp")
        before(spill_sp, clear_sscratch, "clear sscratch after the two spills")
        before(clear_sscratch, read_sstatus, "enter kernel domain before reading SPP")
        before(read_sstatus, spp_mask, "read sstatus before masking SPP")
        before(spp_mask, spp_reject, "reject SPP after masking it")
        before(spp_reject, stack_reject, "SPP gate before exact stack gate")
        before(stack_reject, context_reject, "stack gate before context gate")
        before(context_reject, context_align, "nonzero context before alignment")
        before(context_align, context_align_reject, "context alignment rejection")
        before(context_align_reject, first_frame, "all trust gates before first frame write")
        if (second_frame != first_frame + 1) {
            fail("x6/t1 and x7/t2 must be the first two frame writes")
        }
        stores = 0
        for (cursor = 1; cursor < first_frame; cursor += 1) {
            if (code[cursor] ~ /^(sd|sw|sh|sb|sc\.|amo)/) {
                stores += 1
            }
        }
        if (stores != 2) {
            fail("pre-gate path must contain only the two stack spills")
        }

        split("ra:8 gp:24 tp:32 t1:48 t2:56 s0:64 s1:72 a0:80 a1:88 a2:96 a3:104 a4:112 a5:120 a6:128 a7:136 s2:144 s3:152 s4:160 s5:168 s6:176 s7:184 s8:192 s9:200 s10:208 s11:216 t3:224 t4:232 t5:240 t6:248", direct, " ")
        for (cursor in direct) {
            split(direct[cursor], pair, ":")
            exact("sd" pair[1] "," pair[2] "(t0)")
        }
        exact("sdt1,16(t0)")
        exact("sdt1,40(t0)")
        if (exact("ldt1,0(sp)") + 1 != exact("sdt1,40(t0)")) {
            fail("saved x5/t0 must come from the first trusted spill")
        }
        if (exact("ldt1,8(sp)") + 1 != exact("sdt1,16(t0)")) {
            fail("saved x2/sp must come from the second trusted spill")
        }
        sepc_read = exact("csrrst1,sepc,zero")
        scause_read = exact("csrrst1,scause,zero")
        stval_read = exact("csrrst1,stval,zero")
        if (sepc_read + 1 != exact("sdt1,256(t0)") \
            || scause_read + 1 != exact("sdt1,264(t0)") \
            || stval_read + 1 != exact("sdt1,272(t0)")) {
            fail("sepc/scause/stval must be written directly to 0x100/0x108/0x110")
        }
        frame_stores = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ /^sd[a-z0-9]+,[0-9]+\(t0\)$/) {
                frame_stores += 1
            }
            if (code[cursor] == "sret") {
                fail("trap entry must not return without the restore leaf")
            }
        }
        if (frame_stores != 34) {
            fail("trap entry must write 31 GPR slots and three hardware fact slots exactly once")
        }
    }
' "$FORMAL_TRAP_NORMALIZED"

formal_terminal_continue_call_count=$(awk '
    /jalr[[:space:]]+ra,/ && /<formal_terminal_continue_rust>/ { count += 1 }
    END { print count + 0 }
' "$FORMAL_TERMINAL_OBJDUMP")
if [ "$formal_terminal_continue_call_count" -ne 1 ]; then
    echo "formal terminal entry must call formal_terminal_continue_rust exactly once" >&2
    exit 1
fi

formal_pm_terminal_continue_call_count=$(awk '
    /jalr[[:space:]]+ra,/ && /<formal_pm_terminal_continue_rust>/ { count += 1 }
    END { print count + 0 }
' "$FORMAL_PM_TERMINAL_OBJDUMP")
if [ "$formal_pm_terminal_continue_call_count" -ne 1 ]; then
    echo "formal PM terminal entry must call formal_pm_terminal_continue_rust exactly once" >&2
    exit 1
fi

formal_generation_d90_progress_call_count=$(awk '
    /jalr[[:space:]]+ra,/ && /<formal_progress_generation_exit_rust>/ { count += 1 }
    END { print count + 0 }
' "$FORMAL_IDLE_OBJDUMP")
if [ "$formal_generation_d90_progress_call_count" -ne 1 ]; then
    echo "formal kernel idle must call formal_progress_generation_exit_rust exactly once" >&2
    exit 1
fi

formal_resumable_idle_end_record=$(formal_symbol_record formal_resumable_idle_entry_end) || {
    echo "formal SoS kernel ELF is missing unique resumable idle boundary" >&2
    exit 1
}
set -- $formal_resumable_idle_end_record
formal_terminal_failstop_hex=$1
case "$formal_terminal_failstop_hex" in
    ''|*[!0-9a-fA-F]*)
        echo "formal terminal fail-stop boundary has a malformed ELF address" >&2
        exit 1
        ;;
esac
formal_terminal_failstop_hex=$(printf '%x' "$((0x$formal_terminal_failstop_hex))")
FORMAL_TERMINAL_FAILSTOP_OBJDUMP="$FORMAL_ARTIFACT_DIR/formal-terminal-failstop.objdump"
FORMAL_TERMINAL_FAILSTOP_NORMALIZED="$FORMAL_ARTIFACT_DIR/formal-terminal-failstop.normalized"
formal_disassemble_range "$formal_terminal_failstop_hex" \
    "$(printf '%x' "$((0x$formal_terminal_failstop_hex + 4))")" \
    > "$FORMAL_TERMINAL_FAILSTOP_OBJDUMP"
formal_normalize_disassembly < "$FORMAL_TERMINAL_FAILSTOP_OBJDUMP" \
    > "$FORMAL_TERMINAL_FAILSTOP_NORMALIZED"
formal_terminal_failstop_instruction=$(head -n 1 "$FORMAL_TERMINAL_FAILSTOP_NORMALIZED")
case "$formal_terminal_failstop_instruction" in
    jalzero,0x$formal_terminal_failstop_hex) ;;
    *)
        echo "formal terminal fail-stop target is not a self-looping unconditional branch" >&2
        exit 1
        ;;
esac
formal_terminal_tail=$(tail -n 1 "$FORMAL_TERMINAL_NORMALIZED")
case "$formal_terminal_tail" in
    jalzero,0x*) formal_terminal_tail_hex=${formal_terminal_tail#jalzero,0x} ;;
    *)
        echo "formal terminal entry must end in an unconditional fail-stop branch" >&2
        exit 1
        ;;
esac
case "$formal_terminal_tail_hex" in
    ''|*[!0-9a-fA-F]*)
        echo "formal terminal fail-stop branch has a malformed target" >&2
        exit 1
        ;;
esac
if [ $((0x$formal_terminal_tail_hex)) -ne $((0x$formal_terminal_failstop_hex)) ]; then
    echo "formal terminal entry does not end at the existing fail-stop loop" >&2
    exit 1
fi

awk -v failstop_hex="$formal_terminal_failstop_hex" '
    function fail(message) {
        print "formal terminal artifact gate: " message > "/dev/stderr"
        exit 1
    }
    function target(line,   fields, count, value) {
        count = split(line, fields, ",")
        value = fields[count]
        sub(/^0x/, "", value)
        sub(/^0+/, "", value)
        if (value == "") value = "0"
        return tolower(value)
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (lines != 19) {
            fail("terminal entry must contain exactly the 19 linked instructions")
        }
        if (code[1] != "csrrst0,sscratch,zero" || code[2] !~ /^bnet0,zero,/) {
            fail("terminal entry must reject a nonzero sscratch immediately")
        }
        if (code[3] != "csrrwzero,sie,zero" || code[4] != "csrrcizero,sstatus,2" \
            || code[5] != "csrrst0,sstatus,zero" || code[6] != "andit0,t0,2" \
            || code[7] !~ /^bnet0,zero,/) {
            fail("terminal entry must clear and verify SIE/SSTATUS before scratch access")
        }
        if (code[8] !~ /^auipca0,-?[0-9]+$/ || code[9] !~ /^addia0,a0,-?[0-9]+$/ \
            || code[10] !~ /^auipct0,-?[0-9]+$/ || code[11] !~ /^addit0,t0,-?[0-9]+$/) {
            fail("terminal scratch pointers must be complete PC-relative pairs")
        }
        if (code[12] != "lbut1,0(t0)" \
            || (code[13] != "c.lit0,2" && code[13] !~ /^(addi|addiw)t0,(zero|x0),2$/) \
            || code[14] !~ /^bnet1,t0,/) {
            fail("terminal entry must check the exact armed singleton state")
        }
        if (code[15] !~ /^auipcsp,-?[0-9]+$/ || code[16] !~ /^addisp,sp,-?[0-9]+$/ \
            || code[17] !~ /^auipcra,-?[0-9]+$/ || code[18] !~ /^jalrra,-?[0-9]+\(ra\)$/) {
            fail("terminal entry must switch to the existing idle stack before its Rust call")
        }
        if (code[19] !~ /^jalzero,0x[0-9a-f]+$/) {
            fail("terminal entry must end in an unconditional fail-stop branch")
        }
        if (target(code[2]) != failstop_hex || target(code[7]) != failstop_hex \
            || target(code[14]) != failstop_hex || target(code[19]) != failstop_hex) {
            fail("all terminal rejection branches must target the existing fail-stop loop")
        }
    }
' "$FORMAL_TERMINAL_NORMALIZED"

awk -v failstop_hex="$formal_terminal_failstop_hex" '
    function fail(message) {
        print "formal PM terminal artifact gate: " message > "/dev/stderr"
        exit 1
    }
    function target(line,   fields, count, value) {
        count = split(line, fields, ",")
        value = fields[count]
        sub(/^0x/, "", value)
        sub(/^0+/, "", value)
        if (value == "") value = "0"
        return tolower(value)
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (lines != 15) {
            fail("PM terminal entry must contain exactly the 15 linked instructions")
        }
        if (code[1] != "csrrst0,sscratch,zero" || code[2] !~ /^bnet0,zero,/) {
            fail("PM terminal entry must reject a nonzero sscratch immediately")
        }
        if (code[3] != "csrrwzero,sie,zero" || code[4] != "csrrcizero,sstatus,2" \
            || code[5] != "csrrst0,sstatus,zero" || code[6] != "andit0,t0,2" \
            || code[7] !~ /^bnet0,zero,/) {
            fail("PM terminal entry must clear and verify SIE/SSTATUS before pointer access")
        }
        if ((code[8] !~ /^beqa0,zero,/ && code[8] !~ /^c\.beqza0,/) \
            || code[9] != "andit0,a0,15" || code[10] !~ /^bnet0,zero,/) {
            fail("PM terminal entry must reject a null or non-16-byte-aligned transaction")
        }
        if (code[11] !~ /^auipcsp,-?[0-9]+$/ || code[12] !~ /^addisp,sp,-?[0-9]+$/ \
            || code[13] !~ /^auipcra,-?[0-9]+$/ || code[14] !~ /^jalrra,-?[0-9]+\(ra\)$/) {
            fail("PM terminal entry must preserve a0 and switch to the idle stack before its Rust call")
        }
        if (code[15] !~ /^jalzero,0x[0-9a-f]+$/) {
            fail("PM terminal entry must end in an unconditional fail-stop branch")
        }
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ /^(sd|sw|sh|sb|fsd|fsw)/ \
                || code[cursor] == "ret" || code[cursor] == "sret") {
                fail("PM terminal entry must not store or return")
            }
        }
        if (target(code[2]) != failstop_hex || target(code[7]) != failstop_hex \
            || target(code[8]) != failstop_hex || target(code[10]) != failstop_hex \
            || target(code[15]) != failstop_hex) {
            fail("all PM terminal rejection and tail branches must target the existing fail-stop loop")
        }
    }
' "$FORMAL_PM_TERMINAL_NORMALIZED"

awk '
    function fail(message) {
        print "formal restore artifact gate: " message > "/dev/stderr"
        failed = 1
        exit 1
    }
    function exact(expected,   cursor, count, found) {
        count = 0
        found = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == expected) {
                count += 1
                found = cursor
            }
        }
        if (count != 1) {
            fail("expected exactly one instruction: " expected)
        }
        return found
    }
    function first(pattern,   cursor) {
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ pattern) {
                return cursor
            }
        }
        fail("missing instruction pattern: " pattern)
    }
    function either(first_expected, second_expected,   cursor, count, found) {
        count = 0
        found = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == first_expected || code[cursor] == second_expected) {
                count += 1
                found = cursor
            }
        }
        if (count != 1) {
            fail("expected one of: " first_expected " | " second_expected)
        }
        return found
    }
    function before(left, right, label) {
        if (left >= right) {
            fail("instruction order drifted: " label)
        }
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (failed) {
            exit 1
        }
        context_load = exact("ldt0,0(t0)")
        context_reject = first("^beqt0,zero,")
        sepc_load = exact("ldt1,256(t0)")
        sepc_write = exact("csrrwzero,sepc,t1")
        sstatus_read = exact("csrrst1,sstatus,zero")
        mask_high = either("luit2,198", "luit2,0xc6")
        mask_low = either("addiwt2,t2,1794", "addit2,t2,1794")
        mask_invert = exact("xorit2,t2,-1")
        mask_apply = exact("andt1,t1,t2")
        spie_set = exact("orit1,t1,32")
        sstatus_write = exact("csrrwzero,sstatus,t1")
        sie_write = exact("csrrwzero,sie,a0")
        sie_projection_call = first("^jalr?ra,")
        stack_load = exact("ldt1,0(t1)")
        stack_reject = first("^beqt1,zero,")
        stack_align = exact("andit2,t1,15")
        stack_align_reject = first("^bnet2,zero,")
        sscratch_write = exact("csrrwzero,sscratch,t1")
        x5_last = exact("ldt0,40(t0)")
        sret = exact("sret")
        before(context_load, context_reject, "load and reject current context")
        before(context_reject, sepc_load, "context gate before frame read")
        if (sepc_load + 1 != sepc_write) {
            fail("sepc must be restored directly from frame offset 0x100")
        }
        before(sstatus_read, mask_high, "sstatus read before return mask")
        if (mask_high + 1 != mask_low || mask_low + 1 != mask_invert) {
            fail("return mask must materialize exact 0x000c6702 before inversion")
        }
        before(mask_invert, mask_apply, "invert and apply return mask")
        before(mask_apply, spie_set, "clear forbidden bits before setting SPIE")
        before(spie_set, sstatus_write, "publish cleaned return sstatus")
        if (sie_projection_call + 1 != sie_write) {
            fail("Device sie projection result must be consumed immediately")
        }
        before(sie_write, context_load, "publish Device sie projection before context restore")
        before(sie_write, stack_load, "load exact current stack only after Device sie projection")
        before(stack_load, stack_reject, "reject null current stack")
        before(stack_reject, stack_align, "align only a nonzero current stack")
        before(stack_align, stack_align_reject, "reject misaligned current stack")
        before(stack_align_reject, sscratch_write, "write sscratch only after stack gates")
        before(sscratch_write, x5_last, "publish user-domain stack before GPR restore")
        if (x5_last + 1 != sret || sret != lines) {
            fail("x5/t0 must be restored last and followed only by sret")
        }

        split("ra:8 sp:16 gp:24 tp:32 t0:40 t1:48 t2:56 s0:64 s1:72 a0:80 a1:88 a2:96 a3:104 a4:112 a5:120 a6:128 a7:136 s2:144 s3:152 s4:160 s5:168 s6:176 s7:184 s8:192 s9:200 s10:208 s11:216 t3:224 t4:232 t5:240 t6:248", direct, " ")
        for (cursor in direct) {
            split(direct[cursor], pair, ":")
            exact("ld" pair[1] "," pair[2] "(t0)")
        }
        frame_loads = 0
        stores = 0
        calls = 0
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] ~ /^ld[a-z0-9]+,[0-9]+\(t0\)$/) {
                frame_loads += 1
            }
            if (code[cursor] ~ /^(sd|sw|sh|sb|sc\.|amo)/) {
                stores += 1
            }
            if (code[cursor] ~ /^jalr?ra,/) {
                calls += 1
            }
        }
        if (frame_loads != 33 || stores != 0 || calls != 1) {
            fail("restore must read one context, sepc and all 31 GPRs with only the Device sie projection call")
        }
    }
' "$FORMAL_RESTORE_NORMALIZED"

awk '
    function fail(message) {
        print "formal kernel-idle artifact gate: " message > "/dev/stderr"
        failed = 1
        exit 1
    }
    {
        lines += 1
        code[lines] = $0
    }
    END {
        if (failed) {
            exit 1
        }
        if (lines != 10) {
            fail("kernel idle D90 entry must contain exactly the 10 linked instructions")
        }
        if (code[1] != "csrrwzero,sscratch,zero" \
            || code[2] != "csrrwzero,sie,zero" \
            || code[3] != "csrrcizero,sstatus,2") {
            fail("kernel idle must clear sscratch, sie and sstatus.SIE before D90 progress")
        }
        if (code[4] !~ /^auipcsp,-?[0-9]+$/ || code[5] !~ /^addisp,sp,-?[0-9]+$/ \
            || code[6] !~ /^auipcra,-?[0-9]+$/ || code[7] !~ /^jalrra,-?[0-9]+\(ra\)$/) {
            fail("each D90 round must reset the existing idle stack immediately before its Rust call")
        }
        if (code[8] !~ /^(bnea0,zero,|c\.bneza0,)0x[0-9a-f]+$/) {
            fail("kernel idle must branch on the Rust progress result")
        }
        if (code[9] != "wfi" || code[10] !~ /^jalzero,0x[0-9a-f]+$/) {
            fail("completed generation progress must enter the terminal WFI loop")
        }
        for (cursor = 1; cursor <= lines; cursor += 1) {
            if (code[cursor] == "sret" || code[cursor] == "ret") {
                fail("terminal kernel idle must not return to VU")
            }
            if (code[cursor] ~ /^(sd|sw|sh|sb|sc\.|amo)/) {
                fail("terminal kernel idle must switch stacks before any memory write")
            }
        }
    }
' "$FORMAL_IDLE_NORMALIZED"

formal_idle_stack_reset_hex=$(awk '
    $2 == "auipc" && $3 ~ /^sp,/ {
        pc = $1
        sub(/:$/, "", pc)
        count += 1
        found = tolower(pc)
    }
    END {
        if (count != 1) exit 1
        print found
    }
' "$FORMAL_IDLE_OBJDUMP") || {
    echo "formal kernel idle must contain one addressable idle-stack reset" >&2
    exit 1
}

formal_idle_progress_target_hex=$(awk '
    /^(bnea0,zero,|c\.bneza0,)0x[0-9a-f]+$/ {
        target = $0
        sub(/^.*0x/, "", target)
        count += 1
        found = tolower(target)
    }
    END {
        if (count != 1) exit 1
        print found
    }
' "$FORMAL_IDLE_NORMALIZED") || {
    echo "formal kernel idle must contain one linked progress branch" >&2
    exit 1
}
case "$formal_idle_stack_reset_hex:$formal_idle_progress_target_hex" in
    *[!0-9a-fA-F:]*|:*|*:)
        echo "formal kernel idle progress loop has malformed linked addresses" >&2
        exit 1
        ;;
esac
if [ $((0x$formal_idle_stack_reset_hex)) -ne $((0x$formal_idle_progress_target_hex)) ]; then
    echo "formal kernel idle progress branch must return to the idle-stack reset" >&2
    exit 1
fi

formal_idle_wfi_hex=$(awk '
    $2 == "wfi" {
        pc = $1
        sub(/:$/, "", pc)
        count += 1
        found = tolower(pc)
    }
    END {
        if (count != 1) {
            exit 1
        }
        print found
    }
' "$FORMAL_IDLE_OBJDUMP") || {
    echo "formal kernel idle must contain one addressable WFI instruction" >&2
    exit 1
}
formal_idle_loop=$(tail -n 1 "$FORMAL_IDLE_NORMALIZED")
case "$formal_idle_loop" in
    jalzero,0x*) formal_idle_loop_hex=${formal_idle_loop#jalzero,0x} ;;
    *)
        echo "formal kernel idle must end in an unconditional local branch" >&2
        exit 1
        ;;
esac
case "$formal_idle_wfi_hex:$formal_idle_loop_hex" in
    *[!0-9a-fA-F:]*|:*|*:)
        echo "formal kernel idle WFI loop has malformed linked addresses" >&2
        exit 1
        ;;
esac
if [ $((0x$formal_idle_wfi_hex)) -ne $((0x$formal_idle_loop_hex)) ]; then
    echo "formal kernel idle branch does not return to its WFI instruction" >&2
    exit 1
fi

verify_native_vu_elf() {
    native_elf=$1
    native_label=$2
    native_header=$($READELF_BIN -h "$native_elf")
    printf '%s\n' "$native_header" | rg -q 'Type:[[:space:]]+DYN'
    printf '%s\n' "$native_header" | rg -q 'Machine:[[:space:]]+RISC-V'
    printf '%s\n' "$native_header" | rg -q 'OS/ABI:[[:space:]]+UNIX - System V'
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

# Every production Native root gets the same conservative call-graph proof as the resident
# admission evidence. The Python fragment only extracts facts from this ELF; the repository's
# formal AWK graph/depth verifiers remain authoritative for unknown indirect transfers, cycles,
# and reachable frame depth.
verify_native_call_depth() {
    formal_native_depth_elf=$1
    formal_native_depth_label=$2
    formal_native_depth_slug=$3
    formal_native_depth_symbols="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug-symbols.txt"
    formal_native_depth_sizes="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug-stack-sizes.txt"
    formal_native_depth_objdump="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug.objdump"
    formal_native_depth_functions="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug-functions.in"
    formal_native_depth_graph="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug-call-depth.in"
    formal_native_depth_report="$FORMAL_ARTIFACT_DIR/native-$formal_native_depth_slug-call-depth.out"
    "$READELF_BIN" -sW "$formal_native_depth_elf" > "$formal_native_depth_symbols"
    "$READELF_BIN" --stack-sizes "$formal_native_depth_elf" > "$formal_native_depth_sizes"
    "$OBJDUMP_BIN" -d -z --no-show-raw-insn --no-print-imm-hex -M no-aliases \
        "$formal_native_depth_elf" > "$formal_native_depth_objdump"
    if ! python3 - "$formal_native_depth_label" "$formal_native_depth_symbols" \
        "$formal_native_depth_sizes" "$formal_native_depth_objdump" \
        "$formal_native_depth_functions" "$formal_native_depth_graph" \
        "$FORMAL_ROOT_STACK_BYTES" "$FORMAL_BLAKE3_MAX_ACTIVE_FRAMES" <<'PY'
import re
import sys
from pathlib import Path

label, symbols_path, sizes_path, objdump_path, functions_path, graph_path, limit, recursion_bound = sys.argv[1:]
limit = int(limit)
recursion_bound = int(recursion_bound)
symbols = Path(symbols_path).read_text()
sizes = Path(sizes_path).read_text()
objdump = Path(objdump_path).read_text()

def fail(message):
    print(f"{label}: {message}", file=sys.stderr)
    raise SystemExit(1)

functions = []
for line in symbols.splitlines():
    words = line.split()
    if len(words) >= 8 and words[3] == "FUNC" and words[-1]:
        functions.append((words[-1], words[1], words[2]))
if not any(name == "_start" for name, _, _ in functions):
    fail("ELF symbol table has no FUNC _start range")

start_match = re.search(
    r"(?m)^[0-9a-fA-F]+ <_start>:\n(.*?)(?=^[0-9a-fA-F]+ <|\Z)",
    objdump,
    re.S,
)
if start_match is None:
    fail("disassembly has no _start body")
start_body = start_match.group(1)
if re.search(r"\bsp\b", start_body):
    fail("_start references sp before entering Native Rust")
start_instructions = [
    line for line in start_body.splitlines()
    if re.match(r"^\s*[0-9a-fA-F]+:", line)
]
if not start_instructions or "__scriptos_native_rust_entry" not in start_instructions[-1]:
    fail("_start does not tail-enter __scriptos_native_rust_entry")
if not re.search(r"\b(?:jal|jalr)\s+zero,", start_instructions[-1]):
    fail("_start entry transfer is not an unlinked tail transfer")

stack_records = []
for line in sizes.splitlines():
    words = line.split(None, 1)
    if len(words) != 2 or not words[0].isdigit():
        continue
    for name in words[1].split(","):
        name = name.strip()
        if name and name != "_start":
            stack_records.append((name, int(words[0])))
if not stack_records:
    fail("ELF has no stack-size records")

recursive = [
    name for name, _ in stack_records
    if "6blake321compress_subtree_wide" in name and "10SerialJoin" in name
]
if len(set(recursive)) > 1:
    fail("ELF has more than one SerialJoin BLAKE3 recursion symbol")
if recursive and recursion_bound != 17:
    fail("formal BLAKE3 recursion bound is not the 64MiB/17-frame bound")

Path(functions_path).write_text(
    "".join(f"FUNC\t{name}\t{address}\t{size}\n" for name, address, size in functions)
)
graph = [f"LIMIT\t{limit}", "SIZE\t_start\t0", "ROOT\t_start"]
graph.extend(f"SIZE\t{name}\t{size}" for name, size in stack_records)
if recursive:
    graph.append(f"RECURSION_BOUND\t{recursive[0]}\t{recursion_bound}")
graph.extend(f"FUNC\t{name}\t{address}\t{size}" for name, address, size in functions)
Path(graph_path).write_text("\n".join(graph) + "\n")
PY
    then
        echo "$formal_native_depth_label Native stack fact extraction failed" >&2
        exit 1
    fi
    awk -f "$SCRIPT_DIR/formal-call-graph.awk" \
        "$formal_native_depth_functions" "$formal_native_depth_objdump" \
        >> "$formal_native_depth_graph"
    python3 "$SCRIPT_DIR/formal-native-sort-bounds.py" \
        "$formal_native_depth_graph" "$("$FORMAL_RUSTC_BIN" --print sysroot)"
    if ! awk -f "$SCRIPT_DIR/formal-call-depth.awk" "$formal_native_depth_graph" \
        > "$formal_native_depth_report"
    then
        echo "$formal_native_depth_label Native call-depth proof failed:" >&2
        cat "$formal_native_depth_report" >&2
        exit 1
    fi
    cat "$formal_native_depth_report"
}

entropy_shape_counts() {
    awk '
        BEGIN {
            load_count = 0;
            exact_secret_count = 0;
        }
        $1 == "LOAD" {
            load_count += 1;
            flags = "";
            for (i = 7; i < NF; i += 1) {
                flags = flags $i;
            }
            if ($5 == "0x000000" && $6 == "0x001000" && flags == "RW") {
                exact_secret_count += 1;
            }
        }
        END {
            printf "%u %u\n", load_count, exact_secret_count;
        }
    '
}

raw_store_shape_counts() {
    awk '
        BEGIN {
            load_count = 0;
            execute_count = 0;
            readonly_count = 0;
            writable_count = 0;
            exact_buffer_count = 0;
            zeroed_writable_count = 0;
            large_zeroed_writable_count = 0;
        }
        $1 == "LOAD" {
            load_count += 1;
            flags = "";
            for (i = 7; i < NF; i += 1) {
                flags = flags $i;
            }
            if (flags == "RE") {
                execute_count += 1;
            } else if (flags == "R") {
                readonly_count += 1;
            } else if (flags == "RW") {
                writable_count += 1;
            }
            if ($5 == "0x000000" && $6 == "0x001000" && flags == "RW") {
                exact_buffer_count += 1;
            }
            if ($5 == "0x000000" && flags == "RW") {
                zeroed_writable_count += 1;
                if ($6 != "0x001000") {
                    large_zeroed_writable_count += 1;
                }
            }
        }
        END {
            printf "%u %u %u %u %u %u %u\n", load_count, execute_count, readonly_count,
                writable_count, exact_buffer_count, zeroed_writable_count,
                large_zeroed_writable_count;
        }
    '
}

verify_native_vu_elf "$FORMAL_NATIVE_PROBE_ELF" "formal Native contract probe"
verify_native_vu_elf "$FORMAL_PM_ELF" "formal PM SYSTEM root"
verify_native_vu_elf "$FORMAL_MM_ELF" "formal MM SYSTEM root"
verify_native_vu_elf "$FORMAL_AUDIT_ELF" "formal Audit SYSTEM root"
verify_native_vu_elf "$FORMAL_BLOCK_ELF" "formal block SYSTEM root"
verify_native_vu_elf "$FORMAL_RNG_ELF" "formal rng SYSTEM root"
verify_native_vu_elf "$FORMAL_ENTROPY_ELF" "formal entropy SYSTEM root"
verify_native_vu_elf "$FORMAL_RAW_STORE_ELF" "formal raw-store SYSTEM root"
verify_native_vu_elf "$FORMAL_PACKAGE_ELF" "formal package SYSTEM root"
verify_native_vu_elf "$FORMAL_IDENTITY_ELF" "formal identity SYSTEM root"
verify_native_vu_elf "$FORMAL_CREDENTIAL_ELF" "formal credential SYSTEM root"
verify_native_vu_elf "$FORMAL_ASSEMBLER_ELF" "formal assembler SYSTEM root"
for formal_root_shape in \
    "$FORMAL_PACKAGE_ELF:__scriptos_package_read_buffer_start" \
    "$FORMAL_IDENTITY_ELF:__scriptos_identity_read_buffer_start" \
    "$FORMAL_CREDENTIAL_ELF:__scriptos_credential_state_start" \
    "$FORMAL_CREDENTIAL_ELF:__scriptos_credential_raw_read_start" \
    "$FORMAL_CREDENTIAL_ELF:__scriptos_credential_identity_read_start" \
    "$FORMAL_ASSEMBLER_ELF:__scriptos_assembler_catalog_read_start" \
    "$FORMAL_ASSEMBLER_ELF:__scriptos_assembler_raw_read_start"
do
    formal_root_shape_elf=${formal_root_shape%%:*}
    formal_root_shape_symbol=${formal_root_shape##*:}
    if ! "$NM_BIN" -a "$formal_root_shape_elf" | rg -q \
        " [aA] $formal_root_shape_symbol\$"
    then
        echo "formal SYSTEM root is missing its linker shape symbol: $formal_root_shape_symbol" >&2
        exit 1
    fi
done
verify_native_call_depth "$FORMAL_PM_ELF" "formal PM SYSTEM root" pm
verify_native_call_depth "$FORMAL_MM_ELF" "formal MM SYSTEM root" mm
verify_native_call_depth "$FORMAL_AUDIT_ELF" "formal Audit SYSTEM root" audit
verify_native_call_depth "$FORMAL_BLOCK_ELF" "formal block SYSTEM root" block
verify_native_call_depth "$FORMAL_RNG_ELF" "formal rng SYSTEM root" rng
verify_native_call_depth "$FORMAL_ENTROPY_ELF" "formal entropy SYSTEM root" entropy
verify_native_call_depth "$FORMAL_RAW_STORE_ELF" "formal raw-store SYSTEM root" raw-store
verify_native_call_depth "$FORMAL_PACKAGE_ELF" "formal package SYSTEM root" package
verify_native_call_depth "$FORMAL_IDENTITY_ELF" "formal identity SYSTEM root" identity
verify_native_call_depth "$FORMAL_CREDENTIAL_ELF" "formal credential SYSTEM root" credential
verify_native_call_depth "$FORMAL_ASSEMBLER_ELF" "formal assembler SYSTEM root" assembler
if ! rg -n 'boot_root_ready\(entropy_ready_contract_digest\(\)\)' \
    crates/system-services/src/bin/entropy.rs >/dev/null
then
    echo "formal entropy service must publish the exact entropy Ready contract" >&2
    exit 1
fi
if rg -n 'EntropyFailureStage::NotReady|formal entropy sentinel|fixed.*WrongState' \
    crates/system-services/src/bin/entropy.rs
then
    echo "formal entropy service still contains the sentinel-only failure path" >&2
    exit 1
fi
for formal_driver_elf in "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF"
do
    if ! "$NM_BIN" -a "$formal_driver_elf" | rg -q \
        ' [aA] __scriptos_driver_dma_start$'
    then
        echo "formal driver SYSTEM root is missing the producer-bound DMA marker: $formal_driver_elf" >&2
        exit 1
    fi
done
FORMAL_RAW_STORE_NM=$("$NM_BIN" -a "$FORMAL_RAW_STORE_ELF")
for raw_store_marker in \
    __scriptos_raw_store_read_buffer_start \
    __scriptos_raw_store_read_buffer_end \
    __scriptos_raw_store_write_buffer_start \
    __scriptos_raw_store_write_buffer_end \
    __scriptos_raw_store_scratch_start \
    __scriptos_raw_store_scratch_end \
    __scriptos_raw_store_staging_start \
    __scriptos_raw_store_staging_end
do
    if ! printf '%s\n' "$FORMAL_RAW_STORE_NM" | rg -q " [aA] $raw_store_marker\$"; then
        echo "formal raw-store SYSTEM root is missing $raw_store_marker" >&2
        exit 1
    fi
done
raw_store_absolute_symbol_value() {
    raw_store_symbol=$1
    printf '%s\n' "$FORMAL_RAW_STORE_NM" | awk -v symbol="$raw_store_symbol" '
        $2 == "A" && $3 == symbol {
            count += 1;
            value = $1;
        }
        END {
            if (count != 1) {
                exit 1;
            }
            print value;
        }
    '
}
FORMAL_RAW_STORE_READ_START_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_read_buffer_start)
FORMAL_RAW_STORE_READ_END_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_read_buffer_end)
FORMAL_RAW_STORE_WRITE_START_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_write_buffer_start)
FORMAL_RAW_STORE_WRITE_END_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_write_buffer_end)
FORMAL_RAW_STORE_SCRATCH_START_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_scratch_start)
FORMAL_RAW_STORE_SCRATCH_END_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_scratch_end)
FORMAL_RAW_STORE_STAGING_START_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_staging_start)
FORMAL_RAW_STORE_STAGING_END_HEX=$(raw_store_absolute_symbol_value __scriptos_raw_store_staging_end)
FORMAL_RAW_STORE_READ_START=$((0x$FORMAL_RAW_STORE_READ_START_HEX))
FORMAL_RAW_STORE_READ_END=$((0x$FORMAL_RAW_STORE_READ_END_HEX))
FORMAL_RAW_STORE_WRITE_START=$((0x$FORMAL_RAW_STORE_WRITE_START_HEX))
FORMAL_RAW_STORE_WRITE_END=$((0x$FORMAL_RAW_STORE_WRITE_END_HEX))
FORMAL_RAW_STORE_SCRATCH_START=$((0x$FORMAL_RAW_STORE_SCRATCH_START_HEX))
FORMAL_RAW_STORE_SCRATCH_END=$((0x$FORMAL_RAW_STORE_SCRATCH_END_HEX))
FORMAL_RAW_STORE_STAGING_START=$((0x$FORMAL_RAW_STORE_STAGING_START_HEX))
FORMAL_RAW_STORE_STAGING_END=$((0x$FORMAL_RAW_STORE_STAGING_END_HEX))
if [ "$FORMAL_RAW_STORE_READ_END" -ne "$((FORMAL_RAW_STORE_READ_START + 0x1000))" ] \
    || [ "$FORMAL_RAW_STORE_WRITE_END" -ne "$((FORMAL_RAW_STORE_WRITE_START + 0x1000))" ] \
    || [ "$FORMAL_RAW_STORE_READ_START" -ge "$FORMAL_RAW_STORE_READ_END" ] \
    || [ "$FORMAL_RAW_STORE_READ_END" -gt "$FORMAL_RAW_STORE_WRITE_START" ] \
    || [ "$FORMAL_RAW_STORE_WRITE_END" -gt "$FORMAL_RAW_STORE_SCRATCH_START" ] \
    || [ "$FORMAL_RAW_STORE_SCRATCH_END" -le "$((FORMAL_RAW_STORE_SCRATCH_START + 0x1000))" ] \
    || [ "$FORMAL_RAW_STORE_STAGING_START" -ne "$((FORMAL_RAW_STORE_STAGING_END - 0x100000))" ] \
    || [ "$FORMAL_RAW_STORE_STAGING_END" -ne "$FORMAL_RAW_STORE_SCRATCH_END" ] \
    || [ "$FORMAL_RAW_STORE_STAGING_START" -lt "$((FORMAL_RAW_STORE_SCRATCH_START + 0x1000))" ]
then
    echo "formal C4 raw-store absolute buffer/scratch/staging bounds are not canonical" >&2
    exit 1
fi
FORMAL_ENTROPY_NM=$("$NM_BIN" -a "$FORMAL_ENTROPY_ELF")
for entropy_marker in \
    __scriptos_entropy_state_start \
    __scriptos_entropy_source_scratch_start \
    __scriptos_entropy_control_start
do
    if ! printf '%s\n' "$FORMAL_ENTROPY_NM" | rg -q " [aA] $entropy_marker\$"; then
        echo "formal entropy SYSTEM root is missing $entropy_marker" >&2
        exit 1
    fi
done
FORMAL_ENTROPY_READELF=$("$READELF_BIN" -lW "$FORMAL_ENTROPY_ELF")
set -- $(printf '%s\n' "$FORMAL_ENTROPY_READELF" | entropy_shape_counts)
FORMAL_ENTROPY_LOAD_COUNT=$1
FORMAL_ENTROPY_SECRET_LOAD_COUNT=$2
if [ "$FORMAL_ENTROPY_LOAD_COUNT" -ne 5 ]; then
    echo "formal entropy SYSTEM root must have exactly five PT_LOAD segments" >&2
    exit 1
fi
if [ "$FORMAL_ENTROPY_SECRET_LOAD_COUNT" -ne 3 ]; then
    echo "formal entropy SYSTEM root must have exactly three zero-file-byte 4KiB RW PT_LOAD segments" >&2
    exit 1
fi
set -- $(cat <<'EOF' | entropy_shape_counts
  LOAD           0x001000 0x0000000000000000 0x0000000000000000 0x0049a2 0x0049a2 R E 0x1000
  LOAD           0x006000 0x0000000000005000 0x0000000000005000 0x00038c 0x00038c R   0x1000
  LOAD           0x007000 0x0000000000006000 0x0000000000006000 0x000000 0x001000 RW  0x1000
  LOAD           0x007000 0x0000000000007000 0x0000000000007000 0x000000 0x001000 RW  0x1000
  LOAD           0x007000 0x0000000000008000 0x0000000000008000 0x000000 0x001000 RW  0x1000
EOF
)
[ "$1" -eq 5 ] && [ "$2" -eq 3 ] || {
    echo "entropy shape counter self-check failed on canonical sample" >&2
    exit 1
}
set -- $(cat <<'EOF' | entropy_shape_counts
  LOAD           0x001000 0x0000000000000000 0x0000000000000000 0x0049a2 0x0049a2 R E 0x1000
  LOAD           0x006000 0x0000000000005000 0x0000000000005000 0x00038c 0x00038c R   0x1000
  LOAD           0x007000 0x0000000000006000 0x0000000000006000 0x000000 0x001000 RW  0x1000
  LOAD           0x007000 0x0000000000007000 0x0000000000007000 0x000000 0x001000 RW  0x1000
EOF
)
[ "$1" -eq 4 ] && [ "$2" -eq 2 ] || {
    echo "entropy shape counter self-check failed on underfilled sample" >&2
    exit 1
}
FORMAL_RAW_STORE_READELF=$("$READELF_BIN" -lW "$FORMAL_RAW_STORE_ELF")
set -- $(printf '%s\n' "$FORMAL_RAW_STORE_READELF" | raw_store_shape_counts)
FORMAL_RAW_STORE_LOAD_COUNT=$1
FORMAL_RAW_STORE_EXECUTE_COUNT=$2
FORMAL_RAW_STORE_READONLY_COUNT=$3
FORMAL_RAW_STORE_WRITABLE_COUNT=$4
FORMAL_RAW_STORE_BUFFER_COUNT=$5
FORMAL_RAW_STORE_ZEROED_WRITABLE_COUNT=$6
FORMAL_RAW_STORE_LARGE_ZEROED_WRITABLE_COUNT=$7
if [ "$FORMAL_RAW_STORE_LOAD_COUNT" -ne 6 ] \
    || [ "$FORMAL_RAW_STORE_EXECUTE_COUNT" -ne 1 ] \
    || [ "$FORMAL_RAW_STORE_READONLY_COUNT" -ne 1 ] \
    || [ "$FORMAL_RAW_STORE_WRITABLE_COUNT" -ne 4 ]
then
    echo "formal C4 raw-store SYSTEM root must have exact text/rodata/data/read/write/scratch PT_LOADs" >&2
    exit 1
fi
if [ "$FORMAL_RAW_STORE_BUFFER_COUNT" -ne 2 ] \
    || [ "$FORMAL_RAW_STORE_ZEROED_WRITABLE_COUNT" -ne 3 ] \
    || [ "$FORMAL_RAW_STORE_LARGE_ZEROED_WRITABLE_COUNT" -ne 1 ]
then
    echo "formal C4 raw-store SYSTEM root must have two exact buffers and one scratch PT_LOAD with trailing staging" >&2
    exit 1
fi
set -- $(cat <<'EOF' | raw_store_shape_counts
  LOAD           0x001000 0x0000000000000000 0x0000000000000000 0x0049a2 0x0049a2 R E 0x1000
  LOAD           0x006000 0x0000000000005000 0x0000000000005000 0x00038c 0x00038c R   0x1000
  LOAD           0x007000 0x0000000000006000 0x0000000000006000 0x000010 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000007000 0x0000000000007000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000008000 0x0000000000008000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000009000 0x0000000000009000 0x000000 0x002000 RW  0x1000
EOF
)
[ "$1" -eq 6 ] && [ "$2" -eq 1 ] && [ "$3" -eq 1 ] \
    && [ "$4" -eq 4 ] && [ "$5" -eq 2 ] && [ "$6" -eq 3 ] && [ "$7" -eq 1 ] || {
    echo "raw-store shape counter self-check failed on canonical sample" >&2
    exit 1
}
set -- $(cat <<'EOF' | raw_store_shape_counts
  LOAD           0x001000 0x0000000000000000 0x0000000000000000 0x0049a2 0x0049a2 R E 0x1000
  LOAD           0x006000 0x0000000000005000 0x0000000000005000 0x00038c 0x00038c R   0x1000
  LOAD           0x007000 0x0000000000006000 0x0000000000006000 0x000010 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000007000 0x0000000000007000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000008000 0x0000000000008000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000009000 0x0000000000009000 0x000000 0x002000 RW  0x1000
  LOAD           0x008000 0x000000000000b000 0x000000000000b000 0x000000 0x001000 RW  0x1000
EOF
)
[ "$1" -eq 7 ] && [ "$2" -eq 1 ] && [ "$3" -eq 1 ] \
    && [ "$4" -eq 5 ] && [ "$5" -eq 3 ] && [ "$6" -eq 4 ] && [ "$7" -eq 1 ] || {
    echo "raw-store shape counter self-check failed on extra-mapping sample" >&2
    exit 1
}
set -- $(cat <<'EOF' | raw_store_shape_counts
  LOAD           0x001000 0x0000000000000000 0x0000000000000000 0x0049a2 0x0049a2 R E 0x1000
  LOAD           0x006000 0x0000000000005000 0x0000000000005000 0x00038c 0x00038c R   0x1000
  LOAD           0x007000 0x0000000000006000 0x0000000000006000 0x000000 0x100000 RW  0x1000
  LOAD           0x008000 0x0000000000106000 0x0000000000106000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000107000 0x0000000000107000 0x000000 0x001000 RW  0x1000
  LOAD           0x008000 0x0000000000108000 0x0000000000108000 0x000000 0x002000 RW  0x1000
EOF
)
[ "$1" -eq 6 ] && [ "$2" -eq 1 ] && [ "$3" -eq 1 ] \
    && [ "$4" -eq 4 ] && [ "$5" -eq 2 ] && [ "$6" -eq 4 ] && [ "$7" -eq 2 ] || {
    echo "raw-store shape counter self-check failed on hidden-staging sample" >&2
    exit 1
}
if "$NM_BIN" -a "$FORMAL_PM_ELF" "$FORMAL_MM_ELF" "$FORMAL_AUDIT_ELF" "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF" "$FORMAL_ENTROPY_ELF" "$FORMAL_RAW_STORE_ELF" "$FORMAL_PACKAGE_ELF" "$FORMAL_IDENTITY_ELF" "$FORMAL_CREDENTIAL_ELF" "$FORMAL_ASSEMBLER_ELF" | rg -q \
    'sos_services|service_pm|pid_message|scenario|run_rotation|read_boot_mode|GuestContext'
then
    echo "formal SYSTEM root retains a frozen legacy runtime symbol" >&2
    exit 1
fi
if strings "$FORMAL_PM_ELF" "$FORMAL_MM_ELF" "$FORMAL_AUDIT_ELF" "$FORMAL_BLOCK_ELF" "$FORMAL_RNG_ELF" "$FORMAL_ENTROPY_ELF" "$FORMAL_RAW_STORE_ELF" "$FORMAL_PACKAGE_ELF" "$FORMAL_IDENTITY_ELF" "$FORMAL_CREDENTIAL_ELF" "$FORMAL_ASSEMBLER_ELF" | rg -q \
    'VERIFY|run_rotation|read_boot_mode|guest A|guest B|workspace A|workspace B'
then
    echo "formal SYSTEM root retains a frozen legacy runtime string" >&2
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
    if ! printf '%s\n' "$ABI_NM" | rg "^$value [aA] $name$" >/dev/null; then
        echo "formal ABI ELF symbol mismatch: $name expected $value" >&2
        exit 1
    fi
}

ABI_REVISION_HEX=$(awk '
    /^pub const KERNEL_ABI_REVISION: u32 = [0-9]+;$/ {
        value = $6
        sub(/;$/, "", value)
        count++
    }
    END {
        if (count != 1) exit 1
        printf "%016x\n", value
    }
' "$REPO_ROOT/crates/shared/src/kernel_abi.rs")
expect_absolute_symbol "$ABI_REVISION_HEX" SOS_KERNEL_ABI_REVISION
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
    __scriptos_uaccess_fault_check \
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
    crates/packaging/src/c3_generation.rs \
    crates/packaging/src/c3_profile.rs \
    crates/packaging/src/c3_system_boot.rs \
    crates/packaging/src/entropy_root.rs \
    crates/packaging/src/root_elf.rs \
    crates/packaging/src/system_root_package.rs \
    crates/packaging/src/bin/build_c3_common/mod.rs \
    crates/packaging/src/bin/build-c3-profile-source.rs \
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
    crates/system-services/src/bin/audit.rs \
    crates/system-services/src/bin/block-driver.rs \
    crates/system-services/src/bin/rng-driver.rs \
    crates/system-services/src/bin/entropy.rs \
    crates/system-services/src/bin/raw-store.rs \
    crates/system-services/src/bin/identity.rs \
    crates/system-services/src/bin/credential.rs \
    crates/system-services/src/bin/package.rs \
    crates/system-services/src/bin/assembler.rs \
    crates/virtio-mmio-core/src/lib.rs \
    crates/virtio-block-core/src/lib.rs
./crates/boot/check-architecture-debt.sh
git diff --check
echo "formal ABI host/cross/ELF/debt enforced gates passed"

# The checked profile source above is generated output and is verified by exact byte comparison,
# not rewritten by rustfmt. The final raw-image process rebuilds all eleven roots plus kernel objects
# 44/45 from the same canonical inputs and performs the second artifact/profile reconciliation.
if [ -z "${SCRIPTOS_C3_BOOT_SIGNING_KEY:-}" ]; then
    echo "formal C3 raw-image verification requires SCRIPTOS_C3_BOOT_SIGNING_KEY=PKCS8.der" >&2
    exit 2
fi
if [ ! -f "$SCRIPTOS_C3_BOOT_SIGNING_KEY" ] || [ ! -r "$SCRIPTOS_C3_BOOT_SIGNING_KEY" ]; then
    echo "formal C3 boot signing key is not a readable file: $SCRIPTOS_C3_BOOT_SIGNING_KEY" >&2
    exit 2
fi
if [ "$SCRIPTOS_C3_BOOT_SIGNING_KEY" = "$FORMAL_PROVENANCE_KEY" ] \
    || cmp -s "$SCRIPTOS_C3_BOOT_SIGNING_KEY" "$FORMAL_PROVENANCE_KEY"
then
    echo "formal C3 boot signing key must be distinct from the provenance signing key" >&2
    exit 2
fi

# An explicit output retains the same verified image for the separate QEMU harness. The builder
# remains the only writer and keeps its no-clobber publication contract.
FORMAL_RAW_IMAGE=${SCRIPTOS_C3_RAW_IMAGE_OUTPUT:-"$FORMAL_ARTIFACT_DIR/formal-c3.raw"}
env RUSTC="$RUSTC_BIN" "$CARGO_BIN" run -p packaging --release \
    --bin build-c3-raw-image -- \
    --pm-elf "$FORMAL_PM_ELF" \
    --mm-elf "$FORMAL_MM_ELF" \
    --audit-elf "$FORMAL_AUDIT_ELF" \
    --block-elf "$FORMAL_BLOCK_ELF" \
    --rng-elf "$FORMAL_RNG_ELF" \
    --raw-store-elf "$FORMAL_RAW_STORE_ELF" \
    --entropy-elf "$FORMAL_ENTROPY_ELF" \
    --package-elf "$FORMAL_PACKAGE_ELF" \
    --identity-elf "$FORMAL_IDENTITY_ELF" \
    --credential-elf "$FORMAL_CREDENTIAL_ELF" \
    --assembler-elf "$FORMAL_ASSEMBLER_ELF" \
    --stack-bytes "$FORMAL_ROOT_STACK_BYTES" \
    --system-workspace-id "$FORMAL_SYSTEM_WORKSPACE_ID" \
    --workspace-generation "$FORMAL_SYSTEM_WORKSPACE_GENERATION" \
    --identity-policy-revision "$FORMAL_IDENTITY_POLICY_REVISION" \
    --charge-policy-revision "$FORMAL_CHARGE_POLICY_REVISION" \
    --compiler-contract "$FORMAL_NATIVE_COMPILER_CONTRACT" \
    --target-spec "$FORMAL_NATIVE_TARGET" \
    --cargo-contract "$FORMAL_NATIVE_CARGO_CONTRACT" \
    --ordinary-codegen-contract "$FORMAL_NATIVE_CODEGEN_CONTRACT" \
    --ordinary-linker-script crates/runtime-native/linker.ld \
    --audit-codegen-contract "$FORMAL_AUDIT_CODEGEN_CONTRACT" \
    --audit-linker-script crates/runtime-native/audit-linker.ld \
    --driver-codegen-contract "$FORMAL_DRIVER_CODEGEN_CONTRACT" \
    --driver-linker-script crates/runtime-native/driver-linker.ld \
    --raw-codegen-contract "$FORMAL_RAW_STORE_CODEGEN_CONTRACT" \
    --raw-linker-script crates/runtime-native/raw-store-linker.ld \
    --entropy-codegen-contract "$FORMAL_ENTROPY_CODEGEN_CONTRACT" \
    --entropy-linker-script crates/runtime-native/entropy-linker.ld \
    --package-codegen-contract "$FORMAL_PACKAGE_CODEGEN_CONTRACT" \
    --package-linker-script crates/runtime-native/package-linker.ld \
    --identity-codegen-contract "$FORMAL_IDENTITY_CODEGEN_CONTRACT" \
    --identity-linker-script crates/runtime-native/identity-linker.ld \
    --credential-codegen-contract "$FORMAL_CREDENTIAL_CODEGEN_CONTRACT" \
    --credential-linker-script crates/runtime-native/credential-linker.ld \
    --assembler-codegen-contract "$FORMAL_ASSEMBLER_CODEGEN_CONTRACT" \
    --assembler-linker-script crates/runtime-native/assembler-linker.ld \
    --source-revision-digest "$FORMAL_SOURCE_REVISION_DIGEST" \
    --source-content-digest "$FORMAL_SOURCE_CONTENT_DIGEST" \
    --build-environment-digest "$FORMAL_BUILD_ENVIRONMENT_DIGEST" \
    --builder-identity "$FORMAL_BUILDER_IDENTITY" \
    --provenance-signing-key "$FORMAL_PROVENANCE_KEY" \
    --kernel-elf "$FORMAL_KERNEL_ELF" \
    --kernel-stack-bytes "$FORMAL_KERNEL_STACK_BYTES" \
    --kernel-page-table-bytes "$FORMAL_KERNEL_PAGE_TABLE_BYTES" \
    --generation-sequence "$FORMAL_GENERATION_SEQUENCE" \
    --boot-signing-key "$SCRIPTOS_C3_BOOT_SIGNING_KEY" \
    --output "$FORMAL_RAW_IMAGE" \
    --image-bytes "$FORMAL_RAW_IMAGE_BYTES"
if [ ! -s "$FORMAL_RAW_IMAGE" ]; then
    echo "formal C3 raw image missing or empty after build: $FORMAL_RAW_IMAGE" >&2
    exit 1
fi
FORMAL_RAW_IMAGE_ACTUAL_BYTES=$(wc -c < "$FORMAL_RAW_IMAGE" | tr -d '[:space:]')
if [ "$FORMAL_RAW_IMAGE_ACTUAL_BYTES" -ne "$FORMAL_RAW_IMAGE_BYTES" ]; then
    echo "formal C3 raw image size mismatch: expected $FORMAL_RAW_IMAGE_BYTES, got $FORMAL_RAW_IMAGE_ACTUAL_BYTES" >&2
    exit 1
fi

# The signed producer and the runtime verifier must agree on this exact machine generation.
# This fixture authenticates the completed image before applying the kernel's root semantics.
env RUSTC="$RUSTC_BIN" RUST_MIN_STACK=67108864 SCRIPTOS_FORMAL_C3_RAW_IMAGE="$FORMAL_RAW_IMAGE" \
    "$CARGO_BIN" test -p sos-kernel --lib --release --features formal-c3,c4-memory-import \
    formal_signed_raw_image_passes_kernel_root_semantics

echo "formal ABI host/cross/ELF/debt and signed raw-image gates passed"
