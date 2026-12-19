#!/bin/sh
# ScriptOS 构建、启动与端到端验证脚本。
#
# 用法：
#   ./run.sh              构建全部组件并进入交互式 Shell（[ws0] / >）
#   ./run.sh interactive  同上（默认模式）
#   ./run.sh build        仅交叉编译并组装镜像，不启动 QEMU
#   ./run.sh test         启动 QEMU 并自动注入完整端到端验收命令流
#   SOS_WORKSPACE_INIT_DIR 指定 build / interactive 的模板目录（可选 0.sos 与 1.sos）

set -eu
INIT_DIR="${SOS_WORKSPACE_INIT_DIR:-}"
case "$INIT_DIR" in
    ""|/*) ;;
    *) INIT_DIR="$PWD/$INIT_DIR" ;;
esac
cd "$(dirname "$0")"

MODE="${1:-interactive}"
case "$MODE" in
    interactive|build|test) ;;
    *)
        echo "用法: ./run.sh [interactive|build|test]" >&2
        exit 1
        ;;
esac

# 优先使用 rustup stable 工具链（确保自带 riscv64gc-unknown-none-elf 目标库；沙盒无 HOME/.rustup 时平滑回退当前 cargo）
if command -v rustup >/dev/null 2>&1 && rustup which cargo --toolchain stable >/dev/null 2>&1; then
    RUSTUP_BIN_DIR="$(dirname "$(rustup which cargo --toolchain stable)")"
    export PATH="${RUSTUP_BIN_DIR}:${PATH}"
fi

ROOT_DIR="$(cd ../.. && pwd)"
REL_DIR="${ROOT_DIR}/target/riscv64gc-unknown-none-elf/release"
FW="target/fw/rustsbi-prototyper.bin"
LOG="target/boot.log"
FAT_TEST_DIR="fat-test"
NET_PORT="${NET_PORT:-${SOS_NET_PORT:-18001}}"

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

FW_EXPECTED_SHA256="$(sed -n 's/^FW_BIN_SHA256="\([0-9a-f]*\)"$/\1/p' build-fw.sh | head -n 1)"
if [ -z "$FW_EXPECTED_SHA256" ]; then
    echo "错误: 无法从 build-fw.sh 读取 FW_BIN_SHA256" >&2
    exit 1
fi
if [ ! -f "$FW" ]; then
    echo "错误: 未找到固件 $FW，请先运行 ./build-fw.sh" >&2
    exit 1
fi
FW_ACTUAL_SHA256="$(sha256_file "$FW")"
if [ "$FW_ACTUAL_SHA256" != "$FW_EXPECTED_SHA256" ]; then
    echo "错误: 固件 $FW SHA-256 校验失败（期望 ${FW_EXPECTED_SHA256}，实际 ${FW_ACTUAL_SHA256}），请运行 ./build-fw.sh" >&2
    exit 1
fi

echo "[1/3] 编译 HiveBase / sos-kernel / 9 PIE sos-services / 56 PIE apps / fatimg..."
(cd "${ROOT_DIR}/crates/boot" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-kernel" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-services" && cargo build --bin service-hello --target riscv64gc-unknown-none-elf --release -q)
(
    cd "$ROOT_DIR"
    for svc in service-pm service-mm service-ipc-reg service-store service-blk service-vfs service-assembler service-net service-exec; do
        RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
            cargo rustc -q --config 'profile.release.lto="fat"' -p sos-services --bin "$svc" --release --target riscv64gc-unknown-none-elf -- \
                -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
    done
    for name in echo pwd sleep wc cat head tail grep sort uniq cut tr \
        clear touch mkdir blake3sum cp dd mv write test cmp rm ls find \
        netstat snapshot rollback lore ps caps ws blktest run shell top dmesg \
        df which free uptime uname more edit kill env ifconfig ping dns curl \
        shutdown lsdev du lz4 stress fastfetch; do
        RUSTFLAGS="-D warnings -C relocation-model=pic -C panic=abort -C opt-level=s" \
            cargo rustc -q --config 'profile.release.lto="fat"' -p apps --features sos-app --bin "$name" --release --target riscv64gc-unknown-none-elf -- \
                -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
    done
    examples=checksum
    if [ "$MODE" = test ]; then examples="$examples space_probe"; fi
    for example in $examples; do
        RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
            cargo rustc -q -p sos-app --example "$example" --release --target riscv64gc-unknown-none-elf -- \
                -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
        RUSTFLAGS="-C panic=abort -C opt-level=s" \
            cargo rustc -q -p sos-app --example "$example" --release --target wasm32v1-none -- \
                -C link-arg=-zstack-size=4096 -C link-arg=--strip-all
    done
    mkdir -p target/wasm32v1-none/release/examples
    rustc --edition 2021 --target wasm32v1-none \
        -C opt-level=s -C panic=abort \
        -C link-arg=-zstack-size=4096 -C link-arg=--strip-all \
        -o target/wasm32v1-none/release/examples/wasi_demo.wasm \
        crates/apps/examples/wasi_demo.rs
    CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 cargo build -q -p sos-services --features pkgimg --bin pkgimg --release
)
(cd "${ROOT_DIR}" && CARGO_FEATURE_PURE=1 CC_FORCE_DISABLE=1 cargo build -p fs --features fatimg --bin fatimg --release -q)

mkdir -p target

# 常规构建与验收都从独立的候选目录和启动图生成镜像。
(
    manifest=packages.manifest
    graph=packages.graph
    if [ "$MODE" = test ]; then
        manifest=$(mktemp .pkg-test.XXXXXXXX)
        graph=$(mktemp .graph-test.XXXXXXXX)
        trap 'rm -f "$manifest" "$graph"' EXIT
        cat packages.graph > "$graph"
        printf '%s\n' 'limited 2.0' 'absent 1.0' >> "$graph"
        cat packages.manifest > "$manifest"
        cat >> "$manifest" <<'PACKAGES'
limited 2.0 elf lim cnt - ../../target/riscv64gc-unknown-none-elf/release/wc
absent 1.0 wasm lost miss - ../../target/wasm32v1-none/release/examples/checksum.wasm
conflict 1.0 elf part,vfs - - ../../target/riscv64gc-unknown-none-elf/release/wc
vault 1.0 elf - vfs fs_read,fs_write,safe_access ../../target/riscv64gc-unknown-none-elf/release/examples/space_probe
peer 1.0 wasm - vfs fs_read,fs_write,safe_access ../../target/wasm32v1-none/release/examples/space_probe.wasm
vault 2.0 wasm - sum fs_read,fs_write,safe_access ../../target/wasm32v1-none/release/examples/space_probe.wasm
vault 1.0 elf - vfs fs_read,fs_write,safe_access ../../target/riscv64gc-unknown-none-elf/release/examples/space_probe source=community tenants=all
PACKAGES
    fi
    "$ROOT_DIR/target/release/pkgimg" "$manifest" "$graph" target/packages.bin
)

# 生成 Workspace B 偏移装载用内核平铺镜像（QEMU loader 对 ELF 忽略 addr 参数）
if command -v riscv64-elf-objcopy >/dev/null 2>&1; then
    riscv64-elf-objcopy -O binary "${REL_DIR}/sos-kernel" target/sos-kernel-b.bin
else
    python3 - "${REL_DIR}/sos-kernel" target/sos-kernel-b.bin <<'PY'
import struct, sys
data = open(sys.argv[1], "rb").read()
e_phoff, = struct.unpack_from("<Q", data, 32)
e_phentsize, e_phnum = struct.unpack_from("<HH", data, 54)
segs = []
base = None
end = 0
for i in range(e_phnum):
    off = e_phoff + i * e_phentsize
    p_type, p_flags, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, _ = struct.unpack_from("<IIQQQQQQ", data, off)
    if p_type == 1 and p_memsz > 0:
        segs.append((p_paddr, p_offset, p_filesz, p_memsz))
        base = p_paddr if base is None else min(base, p_paddr)
        end = max(end, p_paddr + p_memsz)
buf = bytearray(end - base)
for paddr, offset, filesz, _ in segs:
    buf[paddr - base : paddr - base + filesz] = data[offset : offset + filesz]
open(sys.argv[2], "wb").write(buf)
PY
fi

echo "[2/3] 组装共享只读包缓存与 FAT32 磁盘镜像..."
if [ "$MODE" = "test" ]; then
    INIT_DIR=target/test-workspace-init
    mkdir -p "$INIT_DIR"
    printf '%s\n' 'export INIT=alpha' 'run /bin/wc /mnt/disk/missing.bin' > "$INIT_DIR/0.sos"
    printf '%s\n' 'export INIT=beta' 'cd /tmp' 'run /mnt/disk/status.wasm fail' > "$INIT_DIR/1.sos"
fi
python3 build-workspace-init.py target/shared-cache.bin "$INIT_DIR"

# 131B WebAssembly MVP 验证模块（打印 WASM42，执行 74 条指令）
printf '\x00\x61\x73\x6D\x01\x00\x00\x00\x01\x08\x02\x60\x01\x7F\x00\x60\x00\x00\x02\x0D\x01\x03\x65\x6E\x76\x05\x70\x72\x69\x6E\x74\x00\x00\x03\x02\x01\x01\x05\x03\x01\x00\x01\x07\x07\x01\x03\x72\x75\x6E\x00\x01\x0A\x42\x01\x40\x01\x01\x7F\x41\x00\x21\x00\x02\x40\x03\x40\x20\x00\x41\x04\x4F\x0D\x01\x20\x00\x2D\x00\x00\x10\x00\x20\x00\x41\x01\x6A\x21\x00\x0C\x00\x0B\x0B\x41\x06\x41\x07\x6C\x21\x00\x20\x00\x41\x0A\x6E\x41\x30\x6A\x10\x00\x20\x00\x41\x0A\x6F\x41\x30\x6A\x10\x00\x0B\x0B\x0A\x01\x00\x41\x00\x0B\x04\x57\x41\x53\x4D' > target/wasm-app.wasm

# 校验关键包尺寸边界
check_max_size() {
    file_path="$1"
    max_bytes="$2"
    sz=$(wc -c < "$file_path" | tr -d ' ')
    if [ "$sz" -ge "$max_bytes" ]; then
        echo "错误: $file_path 大小 ${sz}B 超出上限 ${max_bytes}B" >&2
        exit 1
    fi
}
check_max_size "${REL_DIR}/sos-kernel" 2097153
check_max_size "${REL_DIR}/service-hello" 32768
for svc in service-pm service-mm service-ipc-reg service-store service-assembler service-blk service-vfs service-net service-exec; do
    check_max_size "${REL_DIR}/${svc}" 524288
done
for app in echo pwd sleep wc cat head tail grep sort uniq cut tr \
    clear touch mkdir blake3sum cp dd mv write test cmp rm ls find \
    netstat snapshot rollback lore ps caps ws blktest run shell top dmesg \
    df which free uptime uname more edit kill env ifconfig ping dns curl \
    shutdown lsdev du lz4 stress fastfetch; do
    check_max_size "${REL_DIR}/${app}" 262145
done

FAT_ROOT="target/fat-root"
rm -rf "$FAT_ROOT"
mkdir -p "$FAT_ROOT"
cp packages.graph "$FAT_ROOT/packages.graph"
for f in "$FAT_TEST_DIR"/*; do
    [ -f "$f" ] || continue
    cp "$f" "$FAT_ROOT/"
done
# The system image is rebuilt independently of the four writable volumes.
SYSTEM_IMAGE=target/system-commands.bin
python3 - "$REL_DIR" <<'PYPIE'
from pathlib import Path
import struct
import sys

def verify_commands(directory):
    for path in (
        "svc/service-pm",
        "svc/service-mm",
        "svc/service-ipc-reg",
        "svc/service-store",
        "svc/service-blk",
        "svc/service-vfs",
        "svc/service-assembler",
        "svc/service-net",
        "svc/service-exec",
        "bin/echo",
        "bin/pwd",
        "bin/sleep",
        "bin/wc",
        "bin/cat",
        "bin/head",
        "bin/tail",
        "bin/grep",
        "bin/sort",
        "bin/uniq",
        "bin/cut",
        "bin/tr",
        "bin/clear",
        "bin/touch",
        "bin/mkdir",
        "bin/blake3sum",
        "bin/cp",
        "bin/dd",
        "bin/mv",
        "bin/write",
        "bin/test",
        "bin/cmp",
        "bin/rm",
        "bin/ls",
        "bin/find",
        "bin/netstat",
        "bin/snapshot",
        "bin/rollback",
        "bin/lore",
        "bin/ps",
        "bin/caps",
        "bin/ws",
        "bin/blktest",
        "bin/run",
        "bin/shell",
        "bin/top",
        "bin/dmesg",
        "bin/df",
        "bin/which",
        "bin/free",
        "bin/uptime",
        "bin/uname",
        "bin/more",
        "bin/edit",
        "bin/kill",
        "bin/env",
        "bin/ifconfig",
        "bin/ping",
        "bin/dns",
        "bin/curl",
        "bin/shutdown",
        "bin/lsdev",
        "bin/du",
        "bin/lz4",
        "bin/stress",
        "bin/fastfetch",
    ):
        image = (directory / Path(path).name).read_bytes()
        if image[:7] != b"\x7fELF\x02\x01\x01" or struct.unpack_from("<HH", image, 16) != (3, 243):
            raise ValueError(f"/{path}: expected a little-endian RISC-V ELF64 PIE")
        entry, phoff = struct.unpack_from("<QQ", image, 24)
        stride, count = struct.unpack_from("<HH", image, 54)
        executable, writable = [], []
        entry_executable = False
        for i in range(count):
            kind, flags, _, va, _, _, size, _ = struct.unpack_from("<IIQQQQQQ", image, phoff + i * stride)
            if kind == 1 and size:  # PT_LOAD
                pages = (va // 4096, (va + size - 1) // 4096)
                if flags & 1:
                    executable.append(pages)
                    entry_executable |= va <= entry < va + size
                if flags & 2:
                    writable.append(pages)
        if not entry_executable or any(x <= w_end and w <= x_end for x, x_end in executable for w, w_end in writable):
            raise ValueError(f"/{path}: invalid entry or writable executable 4 KiB page")

verify_commands(Path(sys.argv[1]))
PYPIE
"$ROOT_DIR/target/release/pkgimg" --system-bin "$REL_DIR" "$SYSTEM_IMAGE"
check_max_size "$SYSTEM_IMAGE" 1966081
"$ROOT_DIR/target/release/pkgimg" --boot-bundle "${REL_DIR}/service-pm" "${REL_DIR}/service-mm" target/boot-services.bin
"$ROOT_DIR/target/release/pkgimg" --system-services "$REL_DIR" target/system-services.bin
check_max_size target/system-services.bin 6291457
# 编译标准 RISC-V 64 位位置无关 ELF (ET_DYN PIE) 并连同 .wasm 模块放入 /mnt/disk，验证双轨透明执行与 4KiB W^X
rustc --edition 2021 --target riscv64gc-unknown-none-elf \
    -C opt-level=s -C panic=abort -C relocation-model=pic \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -o "$FAT_ROOT/pie_demo.elf" "${ROOT_DIR}/crates/apps/examples/pie_demo.rs"
check_max_size "$FAT_ROOT/pie_demo.elf" 262145
cp target/wasm-app.wasm "$FAT_ROOT/demo.wasm"
cp "${ROOT_DIR}/target/wasm32v1-none/release/examples/wasi_demo.wasm" "$FAT_ROOT/wasi_demo.wasm"
check_max_size "$FAT_ROOT/wasi_demo.wasm" 65537
if [ "$MODE" = "test" ]; then
    (
        cd "$ROOT_DIR"
        for example in hello context repeat checksum fileop schedule frame status coro_demo; do
            RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
                cargo rustc -q -p sos-app --example "$example" --release --target riscv64gc-unknown-none-elf -- \
                    -C link-arg=-pie -C link-arg=--no-dynamic-linker -C link-arg=--strip-all
            RUSTFLAGS="-C panic=abort -C opt-level=s" \
                cargo rustc -q -p sos-app --example "$example" --release --target wasm32v1-none -- \
                    -C link-arg=-zstack-size=4096 -C link-arg=--strip-all
        done
    )
    cp "$REL_DIR/examples/hello" "$FAT_ROOT/sdk.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/hello.wasm" "$FAT_ROOT/sdk.wasm"
    cp "$REL_DIR/examples/status" "$FAT_ROOT/status.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/status.wasm" "$FAT_ROOT/status.wasm"
    cp "$REL_DIR/examples/space_probe" "$FAT_ROOT/probe.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/space_probe.wasm" "$FAT_ROOT/probe.wasm"
    cat > "$FAT_ROOT/status.sos" <<'SOS'
export CASES=start
/mnt/disk/status.elf fail > /tmp/status || export CASES=$CASES-elf-fail
/mnt/disk/status.elf fault >> /tmp/status || export CASES=$CASES-elf-trap
/mnt/disk/status.elf >> /tmp/status && export CASES=$CASES-elf-ok
run /mnt/disk/status.elf fail >> /tmp/status || export CASES=$CASES-run-elf-fail
run /mnt/disk/status.elf fault >> /tmp/status || export CASES=$CASES-run-elf-trap
run /mnt/disk/status.elf ok >> /tmp/status && export CASES=$CASES-run-elf-ok
/mnt/disk/status.wasm fail >> /tmp/status || export CASES=$CASES-wasm-fail
/mnt/disk/status.wasm fault >> /tmp/status || export CASES=$CASES-wasm-trap
/mnt/disk/status.wasm >> /tmp/status && export CASES=$CASES-wasm-ok
run /mnt/disk/status.wasm fail >> /tmp/status || export CASES=$CASES-run-wasm-fail
run /mnt/disk/status.wasm fault >> /tmp/status || export CASES=$CASES-run-wasm-trap
run /mnt/disk/status.wasm ok >> /tmp/status && export CASES=$CASES-run-wasm-ok
/mnt/disk/broken.elf > /tmp/status || export CASES=$CASES-bad-elf
run /mnt/disk/missing.elf || export CASES=$CASES-missing
cmp /tmp/status /mnt/disk/status.txt && echo status-cmp-ok
rm /tmp/status
printenv CASES
unset CASES
SOS
    for route in direct-elf run-elf direct-wasm run-wasm; do
        printf '%s\n' 'status fail' 'status fault' 'status ok'
    done > "$FAT_ROOT/status.txt"
    cp "$REL_DIR/examples/context" "$FAT_ROOT/context.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/context.wasm" "$FAT_ROOT/context.wasm"
    cp "$FAT_ROOT/context.wasm" "$FAT_ROOT/pwd"
    printf '%s\n' '' 'direct one two' \
        '' 'split one two' \
        'a b c d e f g h i j k l m n o p q r' \
        'a b c d e f g h i j k l m n o' > "$FAT_ROOT/echo.txt"
    cat > "$FAT_ROOT/echo.sos" <<'SOS'
echo > /tmp/echo-out
/bin/echo direct one two >> /tmp/echo-out
run echo >> /tmp/echo-out
run /bin/echo split one two >> /tmp/echo-out
echo a b c d e f g h i j k l m n o p q r >> /tmp/echo-out
run /bin/echo a b c d e f g h i j k l m n o >> /tmp/echo-out
export ARGTEST=start
/mnt/disk/fileop.elf copy /mnt/disk/broken.elf /tmp/arg-side 1 2 3 4 5 6 7 8 9 10 11 12 13 14 > /tmp/echo-out || export ARGTEST=$ARGTEST-limit
touch /tmp/arg-side | wc -c > || export ARGTEST=$ARGTEST-redir
test -f /tmp/arg-side || export ARGTEST=$ARGTEST-clean
printenv ARGTEST
unset ARGTEST
cmp /tmp/echo-out /mnt/disk/echo.txt && echo echo-cmp-ok
rm /tmp/echo-out
echo shell words
run echo named words
run echo pipe words | wc -c
SOS
    printf 'a\nbc' > "$FAT_ROOT/-edge"
    cat > "$FAT_ROOT/wc.sos" <<'SOS'
cd /mnt/disk
wc -c input.bin
/bin/wc -l input.bin
wc empty.bin
wc -l broken.elf
wc -- -edge
wc -c -- -edge > /tmp/wc-report
grep 4 /tmp/wc-report
rm /tmp/wc-report
wc -c < empty.bin | wc -c
export CASES=start
wc -z input.bin || export CASES=$CASES-option
wc -c -l input.bin || export CASES=$CASES-conflict
wc || export CASES=$CASES-usage
run /bin/wc /mnt/disk/missing.bin || export CASES=$CASES-missing
wc /safe/key.txt || export CASES=$CASES-denied
printenv CASES
unset CASES
cd /
SOS
    printf '%s\n' '/tmp' > "$FAT_ROOT/utils.txt"
    cat > "$FAT_ROOT/utils.sos" <<'SOS'
cd /tmp
pwd > /tmp/utils
/bin/pwd
pwd | wc -c
sleep 0
/bin/sleep 001 >> /tmp/utils
cmp /tmp/utils /mnt/disk/utils.txt && echo utils-cmp-ok
sleep 0 1 || echo usage-handled
/bin/sleep nope || echo invalid-handled
export PATH=/mnt/disk:/bin
pwd shadow-one shadow-two
export PATH=/bin
cd /
SOS
    cp "$REL_DIR/examples/repeat" "$FAT_ROOT/repeat.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/repeat.wasm" "$FAT_ROOT/repeat.wasm"
    cp "$REL_DIR/examples/checksum" "$FAT_ROOT/checksum.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/checksum.wasm" "$FAT_ROOT/checksum.wasm"
    cp "$REL_DIR/examples/fileop" "$FAT_ROOT/fileop.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/fileop.wasm" "$FAT_ROOT/fileop.wasm"
    cp "$REL_DIR/examples/schedule" "$FAT_ROOT/schedule.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/schedule.wasm" "$FAT_ROOT/schedule.wasm"
    cp "$REL_DIR/examples/coro_demo" "$FAT_ROOT/coro_demo.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/coro_demo.wasm" "$FAT_ROOT/coro_demo.wasm"
    cp "$REL_DIR/examples/frame" "$FAT_ROOT/frame.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/frame.wasm" "$FAT_ROOT/frame.wasm"
    cat > "$FAT_ROOT/frame-a.sos" <<'SOS'
/mnt/disk/frame.elf send 1 < /mnt/disk/frame.bin
run /mnt/disk/frame.wasm send 1 < /mnt/disk/LONGNAME.TXT
/mnt/disk/frame.wasm send 1 < /mnt/disk/demo.wasm
run /mnt/disk/frame.elf send 1 < /mnt/disk/empty.bin
/mnt/disk/frame.elf send 9 < /mnt/disk/broken.elf
/mnt/disk/repeat.elf 1 j | /mnt/disk/frame.elf send 1
ws send 1 pad2
ws send 1 pad3
ws send 1 pad4
ws send 1 pad5
ws send 1 pad6
/mnt/disk/frame.wasm send 1 < /mnt/disk/broken.elf
SOS
    cat > "$FAT_ROOT/frame-b.sos" <<'SOS'
/mnt/disk/frame.wasm recv first
run /mnt/disk/frame.elf recv second
ws recv
ws recv
ws recv
ws recv
ws recv
ws recv
/mnt/disk/frame.wasm recv empty
run /mnt/disk/frame.wasm send 0 < /mnt/disk/frame.bin
/mnt/disk/frame.elf send 0 < /mnt/disk/LONGNAME.TXT
SOS
    cat > "$FAT_ROOT/frame-back.sos" <<'SOS'
/mnt/disk/frame.elf recv first
run /mnt/disk/frame.wasm recv second
/mnt/disk/frame.elf recv empty
SOS
    cat > "$FAT_ROOT/packages.sos" <<'SOS'
ls /pkg
call reg look sum
call reg look cnt
export PKGTEST=start
call reg look lost || export PKGTEST=$PKGTEST-unbound
test -f /pkg/absent || export PKGTEST=$PKGTEST-hidden
run /pkg/absent || export PKGTEST=$PKGTEST-inactive
echo changed > /pkg/count || export PKGTEST=$PKGTEST-ro
cmp /pkg/count /pkg/limited && echo pkg-cmp-ok
export PATH=/pkg:/bin
count -c /mnt/disk/frame.bin > /tmp/pkg-out || export PKGTEST=$PKGTEST-nomnt
caps grant-path /mnt/disk r
count -c /mnt/disk/frame.bin > /tmp/pkg-out
cat /tmp/pkg-out
run /pkg/sum < /mnt/disk/frame.bin
/pkg/limited -c /mnt/disk/frame.bin || export PKGTEST=$PKGTEST-caps
run /pkg/limited -c /mnt/disk/frame.bin || export PKGTEST=$PKGTEST-run
caps revoke-path /mnt/disk r
caps grant-safe 8000
/bin/wc -c /safe/key.txt
run /pkg/count -c /safe/key.txt || export PKGTEST=$PKGTEST-safe
caps revoke-safe
printenv PKGTEST
rm /tmp/pkg-out
unset PKGTEST
export PATH=/bin
SOS
    printf '%s\n' 'sum 2.0' 'count 1.0' > "$FAT_ROOT/native.graph"
    printf '%s\n' 'sum 2.0' 'count 1.0' 'absent 1.0' > "$FAT_ROOT/invalid-dep.graph"
    printf '%s\n' 'sum 2.0' 'count 1.0' 'conflict 1.0' > "$FAT_ROOT/key-clash.graph"
    printf '%s\n' 'sum 2.0' 'sum 1.0' > "$FAT_ROOT/duplicate.graph"
    printf '%s\n' 'count 9.0' > "$FAT_ROOT/unknown.graph"
    cat > "$FAT_ROOT/boot-list.txt" <<'LIST'
sum 1.0 wasm active
count 1.0 elf active
sum 2.0 elf available
community/sum 2.0 elf available
community/alt-only 1.0 elf available
vault-a 1.0 elf available [private]
community/wasi-demo 1.0 wasm available
limited 2.0 elf active
absent 1.0 wasm available
conflict 1.0 elf available
vault 1.0 elf available
peer 1.0 wasm available
vault 2.0 wasm available
community/vault 1.0 elf available
LIST
    cat > "$FAT_ROOT/native-list.txt" <<'LIST'
sum 1.0 wasm available
count 1.0 elf active
sum 2.0 elf active
community/sum 2.0 elf available
community/alt-only 1.0 elf available
vault-a 1.0 elf available [private]
community/wasi-demo 1.0 wasm available
limited 2.0 elf available
absent 1.0 wasm available
conflict 1.0 elf available
vault 1.0 elf available
peer 1.0 wasm available
vault 2.0 wasm available
community/vault 1.0 elf available
LIST
    cat > "$FAT_ROOT/graphs.sos" <<'SOS'
cd /mnt/disk
export GRAPH=start
pkg apply missing.graph || export GRAPH=$GRAPH-file
pkg apply unknown.graph || export GRAPH=$GRAPH-version
pkg apply duplicate.graph || export GRAPH=$GRAPH-name
pkg apply invalid-dep.graph || export GRAPH=$GRAPH-dep
pkg apply key-clash.graph || export GRAPH=$GRAPH-clash
call reg look part || export GRAPH=$GRAPH-clean
pkg list > /tmp/graph-list
cmp /tmp/graph-list /mnt/disk/boot-list.txt && echo boot-list-ok
cmp /pkg/sum /mnt/disk/checksum.wasm && echo wasm-sum-ok
call reg look sum
call reg look lim
pkg apply native.graph && export GRAPH=$GRAPH-update
pkg apply native.graph && export GRAPH=$GRAPH-repeat
pkg list > /tmp/graph-list
cmp /tmp/graph-list /mnt/disk/native-list.txt && echo native-list-ok
pkg list | wc -l
cmp /pkg/sum /mnt/disk/checksum.elf && echo elf-sum-ok
run /pkg/sum < frame.bin
pkg apply empty.bin && export GRAPH=$GRAPH-empty
test -f /pkg/sum || export GRAPH=$GRAPH-hidden
call reg look cnt || export GRAPH=$GRAPH-nocnt
call reg look sum || export GRAPH=$GRAPH-nosum
call reg look vfs
run /pkg/count -c /mnt/disk/frame.bin || export GRAPH=$GRAPH-gone
pkg apply native.graph && export GRAPH=$GRAPH-back
printenv GRAPH
unset GRAPH
rm /tmp/graph-list
cd /
SOS
    printf '%s\n' 'vault 1.0' 'peer 1.0' > "$FAT_ROOT/spaces.graph"
    printf '%s\n' 'vault 2.0' 'peer 1.0' 'sum 2.0' 'count 1.0' > "$FAT_ROOT/upgrade.graph"
    cat > "$FAT_ROOT/spaces-a.sos" <<'SOS'
pkg apply /mnt/disk/spaces.graph
caps grant-pkg-safe vault 0 || echo zero-lease-denied
caps grant-pkg-safe unknown-pkg 8000 || echo unknown-package
caps grant-safe 8000
mkdir /safe/vault
write /safe/vault/key ordinary-safe
/pkg/vault /safe/vault/key denied || echo general-lease-denied
caps revoke-safe
mkdir /tmp/vault
write /tmp/vault/live ordinary-tmp
caps grant-pkg-safe vault 8000
/pkg/vault /safe/vault/key alpha
run /pkg/vault /safe/vault/key
/pkg/vault /safe/vault --list
/pkg/vault /data/spaces shared
run /pkg/peer /data/spaces
/pkg/vault /tmp/vault/live one
run /pkg/vault /tmp/vault/live
/pkg/vault /tmp/vault/fault native fault || echo native-fault
run /pkg/vault /tmp/vault/fault
cat /tmp/vault/live
rm -r /tmp/vault
caps grant-pkg-safe peer 8000
/pkg/peer /safe/peer/key own
/pkg/peer /safe/vault --list
/pkg/peer /safe --list
/pkg/peer /safe/vault/key || echo peer-read-denied
run /pkg/peer /safe/vault/key forged || echo peer-write-denied
/pkg/vault /safe/peer/key || echo vault-read-denied
/pkg/peer /tmp/vault/other forged || echo peer-tmp-denied
run /pkg/peer /tmp/peer/fault wasm fault || echo wasm-fault
/pkg/peer /tmp/peer/fault
caps revoke-pkg-safe vault
caps grant-pkg-safe vault 1000
/pkg/vault /safe/vault/ttl initial lease
caps grant-pkg-safe vault 8000
pkg apply /mnt/disk/upgrade.graph
run /pkg/vault /safe/vault/key && echo revision-kept
caps revoke-pkg-safe vault
run /pkg/vault /safe/vault/key || echo revoked-denied
caps revoke-pkg-safe peer
caps grant-safe 8000
cat /safe/vault/key
caps revoke-safe
SOS
    cat > "$FAT_ROOT/spaces-b.sos" <<'SOS'
pkg apply /mnt/disk/spaces.graph
run /pkg/vault /safe/vault/key || echo b-lease-missing
caps grant-pkg-safe vault 8000
run /pkg/vault /safe/vault/key
/pkg/vault /safe/vault/key beta
/pkg/vault /data/spaces
caps revoke-pkg-safe vault
pkg apply /mnt/disk/packages.graph
SOS
    cat > "$FAT_ROOT/spaces-back.sos" <<'SOS'
run /pkg/vault /safe/vault/key
caps revoke-pkg-safe vault
pkg apply /mnt/disk/native.graph
SOS
    printf '%s\n' 'vault-a 1.0' > "$FAT_ROOT/tenant-a.graph"
    printf '%s\n' 'vault-b 1.0' > "$FAT_ROOT/tenant-b.graph"
    printf '%s\n' 'nonexistent 1.0' > "$FAT_ROOT/nonexistent.graph"
    printf '%s\n' 'alt-only 1.0' > "$FAT_ROOT/unqualified-alt.graph"
    printf '%s\n' 'community/alt-only 1.0' > "$FAT_ROOT/qualified-alt.graph"
    printf '%s\n' 'vault 1.0' 'community/vault 1.0' > "$FAT_ROOT/cross-source-vault.graph"
    printf '%s\n' 'community/sum 2.0 @3' 'sum 1.0 @2' 'sum 2.0' 'count 1.0' > "$FAT_ROOT/multi-realm-input.graph"
    printf '%s\n' 'count 1.0' 'sum 2.0' 'sum 1.0 @2' 'community/sum 2.0 @3' > "$FAT_ROOT/multi-realm.graph"
    cat > "$FAT_ROOT/pkg-p2p4.sos" <<'SOS'
caps probe-pkg-cache || echo pkg-cache-fault-ok
pkg list > /tmp/ws0-list
grep vault-a /tmp/ws0-list
grep vault-b /tmp/ws0-list || echo ws0-hides-vault-b
pkg apply /mnt/disk/tenant-b.graph || echo ws0-apply-b-denied
pkg apply /mnt/disk/nonexistent.graph || echo ws0-apply-none-denied
caps grant-pkg-safe vault-b 5000 || echo ws0-cap-b-denied
caps grant-pkg-safe nonexistent 5000 || echo ws0-cap-none-denied
pkg apply /mnt/disk/tenant-a.graph && echo ws0-apply-a-ok
pkg apply /mnt/disk/unqualified-alt.graph || echo unqualified-alt-denied
pkg apply /mnt/disk/qualified-alt.graph && echo qualified-alt-ok
which community/alt-only
ls /pkg
ls /pkg/community
test -f /pkg/alt-only || echo thirdparty-no-shadow
/pkg/community/alt-only < /mnt/disk/frame.bin
pkg apply /mnt/disk/cross-source-vault.graph
caps grant-pkg-safe vault 8000
/pkg/vault /safe/vault/secret official-only
/pkg/community/vault /safe/vault/secret || echo cross-source-safe-denied
/pkg/community/vault /safe/community/vault/secret || echo community-unleased-denied
caps grant-pkg-safe community/vault 8000
/pkg/community/vault /safe/community/vault/secret community-own
/pkg/vault /safe/vault/secret
caps revoke-pkg-safe vault
caps revoke-pkg-safe community/vault
pkg apply /mnt/disk/multi-realm-input.graph
pkg list > /tmp/multi-list
grep @2 /tmp/multi-list
grep @3 /tmp/multi-list
ls /pkg
ls /pkg/@2
ls /pkg/@3
ls /pkg/@3/community
cmp /pkg/sum /mnt/disk/checksum.elf && echo p2p4-cmp1-ok
cmp /pkg/@2/sum /mnt/disk/checksum.wasm && echo p2p4-cmp2-ok
cmp /pkg/@3/community/sum /mnt/disk/checksum.elf && echo p2p4-cmp3-ok
/pkg/sum < /mnt/disk/frame.bin
/pkg/@2/sum < /mnt/disk/frame.bin
/pkg/@3/community/sum < /mnt/disk/frame.bin
pkg export /tmp/env.graph
cmp /tmp/env.graph /mnt/disk/multi-realm.graph && echo p2p4-env-ok
pkg apply /mnt/disk/native.graph
test -f /pkg/@2/sum || echo realm2-gone
pkg apply /tmp/env.graph
/pkg/@2/sum < /mnt/disk/frame.bin
/pkg/@3/community/sum < /mnt/disk/frame.bin
rm /tmp/env.graph
rm /tmp/multi-list
rm /tmp/ws0-list
pkg apply /mnt/disk/native.graph
SOS
    cat > "$FAT_ROOT/pkg-ws1.sos" <<'SOS'
pkg list > /tmp/ws1-list
grep vault-b /tmp/ws1-list
grep vault-a /tmp/ws1-list || echo ws1-hides-vault-a
pkg apply /mnt/disk/tenant-a.graph || echo ws1-apply-a-denied
caps grant-pkg-safe vault-a 5000 || echo ws1-cap-a-denied
caps grant-pkg-safe nonexistent 5000 || echo ws1-cap-none-denied
pkg apply /mnt/disk/tenant-b.graph && echo ws1-apply-b-ok
rm /tmp/ws1-list
SOS
    for ws in a b; do
        case "$ws" in
            a) side=alpha; active=keep; other=main; graph=multi-realm.graph ;;
            b) side=beta; active=main; other=keep; graph=empty.bin ;;
        esac
        cat > "$FAT_ROOT/save-$ws.sos" <<SOS
lore checkout main
write /data/reboot.txt $side-main
lore commit
snapshot keep
write /data/reboot.txt $side-keep
lore commit
lore checkout $active
pkg apply /mnt/disk/$graph
lore status
lore log main
lore log keep
run /bin/pwd first-$ws ignored
ls /mnt/disk/bin
write /mnt/disk/slot.txt $side-exchange
write /data/draft.txt $side-draft
write /tmp/volatile.txt $side-tmp
cat /data/draft.txt
cat /tmp/volatile.txt
caps grant-safe 30000
write /safe/token $side-token
cat /safe/token
SOS
        cat > "$FAT_ROOT/read-$ws.sos" <<SOS
lore status
lore log main
lore log keep
run /bin/pwd restored-$ws-$active v2
cat /data/reboot.txt
cat /mnt/disk/slot.txt
ls /pkg | wc -l
test -f /data/draft.txt || echo draft-gone
test -f /tmp/volatile.txt || echo tmp-gone
cat /safe/token
lore checkout $other
run /bin/pwd switched-$ws-$other v2
cat /data/reboot.txt
lore checkout $active
SOS
    done
    cat >> "$FAT_ROOT/read-a.sos" <<'SOS'
cmp /pkg/sum /mnt/disk/checksum.elf && echo ra-cmp1
run /pkg/sum < /mnt/disk/frame.bin
cmp /pkg/@2/sum /mnt/disk/checksum.wasm && echo ra-cmp2
run /pkg/@2/sum < /mnt/disk/frame.bin
cmp /pkg/@3/community/sum /mnt/disk/checksum.elf && echo ra-cmp3
run /pkg/@3/community/sum < /mnt/disk/frame.bin
SOS
    cat >> "$FAT_ROOT/read-b.sos" <<'SOS'
test -f /pkg/sum || echo rb-nosum
test -f /pkg/count || echo rb-nocount
pkg apply /mnt/disk/native.graph
cmp /pkg/sum /mnt/disk/checksum.elf && echo rb-cmp-ok
SOS
    cat > "$FAT_ROOT/fileop.sos" <<'SOS'
caps grant-safe 8000
/mnt/disk/fileop.elf copy /mnt/disk/demo.wasm /safe/fs.bin
run /mnt/disk/fileop.wasm copy /safe/fs.bin /tmp/fs-copy
/mnt/disk/fileop.wasm list /safe
cmp /tmp/fs-copy /mnt/disk/demo.wasm && echo fop-cmp1-ok
caps revoke-safe
mkdir /tmp/fs-dir
/mnt/disk/fileop.wasm copy /mnt/disk/broken.elf /tmp/fs-copy
run /mnt/disk/fileop.elf copy /tmp/fs-copy /tmp/fs-dir/short
cmp /tmp/fs-dir/short /mnt/disk/broken.elf && echo fop-cmp2-ok
/mnt/disk/fileop.elf copy /mnt/disk/empty.bin /tmp/fs-empty
cmp /tmp/fs-empty /mnt/disk/empty.bin && echo fop-cmp3-ok
/mnt/disk/fileop.elf list /tmp
/mnt/disk/fileop.elf copy /mnt/disk/missing.bin /tmp/fs-copy
run /mnt/disk/fileop.wasm copy /mnt/disk/input.bin /tmp/fs-copy
/mnt/disk/fileop.wasm copy /safe/fs.bin /tmp/fs-copy
run /mnt/disk/fileop.elf copy /mnt/disk/broken.elf /safe/fs.bin
cmp /tmp/fs-copy /mnt/disk/broken.elf && echo fop-cmp4-ok
caps grant-safe 1000
run /mnt/disk/fileop.wasm lease /safe/fs.bin
SOS
    python3 - "$FAT_ROOT" <<'PY'
from pathlib import Path
import sys
root = Path(sys.argv[1])
(root / "input.bin").write_bytes(bytes(range(256)) * 190)
frame = bytes(range(16)) + bytes(range(240, 256))
(root / "frame.bin").write_bytes(frame)
(root / "window.bin").write_bytes(frame + bytes(48640 - len(frame)) + b"\x7fELF")
lines = (root / "wc.sos").read_bytes().splitlines(keepends=True)
selected = frame * 2 + b"\x7fELF" + b"a\n" + b"bc" + b"a\nbc" + b"".join(lines[:10] + lines[-10:])
(root / "selected.bin").write_bytes(selected)
PY
    : > "$FAT_ROOT/empty.bin"
    cat > "$FAT_ROOT/readers.sos" <<'SOS'
cd /mnt/disk
/bin/cat prefix.txt
head -n 1 -- -edge
tail -n 1 -- -edge
cat frame.bin > /tmp/readers
head -c 32 window.bin >> /tmp/readers
run /bin/tail -c 4 /mnt/disk/window.bin >> /tmp/readers
head -n 1 -- -edge >> /tmp/readers
tail -n 1 -- -edge >> /tmp/readers
tail -c 99 -- -edge >> /tmp/readers
head empty.bin >> /tmp/readers
head wc.sos >> /tmp/readers
tail wc.sos >> /tmp/readers
cmp /tmp/readers /mnt/disk/selected.bin && echo readers-cmp-ok
cat input.bin | /mnt/disk/checksum.elf
test -f /tmp/.pipe || echo native-pipe-no-tmp
export READTEST=start
cat missing.bin > /tmp/readers || export READTEST=$READTEST-missing
cmp /tmp/readers /mnt/disk/empty.bin && echo readers-empty-ok
head -n 1 window.bin || export READTEST=$READTEST-large
head -c 0 frame.bin || export READTEST=$READTEST-head
tail -n 0 frame.bin || export READTEST=$READTEST-tail
tail -c 4 /safe/key.txt || export READTEST=$READTEST-denied
printenv READTEST
unset READTEST
rm /tmp/readers
cd /
SOS
    printf '%s\n' 'beta 20' 'alpha 10' 'beta 20' 'gamma 30' > "$FAT_ROOT/textops.txt"
    printf '%s\n' 'beta 20' 'beta 20' > "$FAT_ROOT/grep-expect.txt"
    printf '%s\n' 'alpha 10' 'beta 20' 'gamma 30' > "$FAT_ROOT/su-expect.txt"
    printf '%s\n' '10' '20' '30' > "$FAT_ROOT/cut-expect.txt"
    printf '%s\n' 'AlphA 10' 'BetA 20' 'gAmmA 30' > "$FAT_ROOT/tr-expect.txt"
    cat > "$FAT_ROOT/textops.sos" <<'SOS'
grep beta /mnt/disk/textops.txt > /tmp/grep-out && echo grep-hit
cmp /tmp/grep-out /mnt/disk/grep-expect.txt && echo grep-cmp-ok
grep missing /mnt/disk/textops.txt || echo grep-miss
grep x /safe/key.txt || echo grep-denied
sort /mnt/disk/textops.txt | uniq > /tmp/su-out
cmp /tmp/su-out /mnt/disk/su-expect.txt && echo su-cmp-ok
cut -f 2 /tmp/su-out > /tmp/cut-out
cmp /tmp/cut-out /mnt/disk/cut-expect.txt && echo cut-cmp-ok
tr ab AB /tmp/su-out > /tmp/tr-out
cmp /tmp/tr-out /mnt/disk/tr-expect.txt && echo tr-cmp-ok
tr a xy /mnt/disk/empty.bin || echo tr-mismatch
run /mnt/disk/repeat.elf 3 xy | /pkg/count -c
echo hello | /pkg/count -c
run /pkg/count -c < /mnt/disk/empty.bin
/pkg/count || echo count-usage
run /bin/cat < /mnt/disk/empty.bin
run /bin/head -n 1 < /tmp/su-out
run /bin/grep alpha < /tmp/su-out
rm /tmp/grep-out
rm /tmp/su-out
rm /tmp/cut-out
rm /tmp/tr-out
SOS
    cat > "$FAT_ROOT/fileutils.sos" <<'SOS'
clear
mkdir /tmp/fu
mkdir /tmp/fu || echo mkdir-exists
touch /tmp/fu/empty
write /tmp/fu/a hello world
cp /tmp/fu/a /tmp/fu/b
cmp /tmp/fu/a /tmp/fu/b && echo cmp-same-ok
cmp /tmp/fu/a /tmp/fu/empty || echo cmp-diff-ok
mv /tmp/fu/b /tmp/fu/c
test -f /tmp/fu/b || echo mv-src-gone
mv /tmp/fu/c /tmp/fu/c && test -f /tmp/fu/c && echo mv-self-ok
dd if=/tmp/fu/c of=/tmp/fu/d
cmp /tmp/fu/a /tmp/fu/d && echo dd-cmp-ok
dd if=/safe/key.txt of=/tmp/fu/x || echo dd-cap-ok
blake3sum /tmp/fu/a
blake3sum /tmp/fu/empty
cat /tmp/fu/a | blake3sum
test -f /tmp/.pipe || echo fu-pipe-notmp
run /bin/blake3sum < /tmp/fu/a
run /bin/blake3sum < /tmp/fu/empty
blake3sum /safe/key.txt || echo b3-cap-ok
ls /tmp/fu
ls /tmp/fu | wc -l
ls -l /tmp/fu
ls -l /tmp/fu | wc -l
mkdir /tmp/fu/sub
write /tmp/fu/sub/x.txt hi
find /tmp/fu -name .txt
find /tmp/fu -name .txt | wc -l
find /tmp/fu/sub -newer /tmp/fu/empty
find /tmp/fu/missing -name x || echo find-err-ok
test -d /tmp/fu && echo test-dir-ok
test -f /tmp/fu/a && echo test-file-ok
test -f /tmp/fu/nope || echo test-nofile-ok
test foo = foo && echo test-eq-ok
test foo != bar && echo test-ne-ok
test -n hi && echo test-n-ok
test -z hi || echo test-z-ok
rm /tmp/fu || echo rm-isdir-ok
rm -r /tmp/fu
test -d /tmp/fu || echo rm-gone-ok
SOS
    cat > "$FAT_ROOT/stdin.sos" <<'SOS'
cd /mnt/disk
./checksum.elf < input.bin > /tmp/in-native
cd /
run /mnt/disk/checksum.wasm < /mnt/disk/input.bin > /tmp/in-wasm
/mnt/disk/sdk.elf | /mnt/disk/checksum.wasm
/mnt/disk/repeat.wasm 3 xy | run /mnt/disk/checksum.elf
/mnt/disk/checksum.wasm /mnt/disk/input.bin > /tmp/in-positional
run /mnt/disk/checksum.elf < /mnt/disk/empty.bin > /tmp/in-empty
run /mnt/disk/context.wasm /mnt/disk/input.bin < /mnt/disk/empty.bin
wc -c < /mnt/disk/input.bin
/mnt/disk/pie_demo.elf stdin-must-not-start < /mnt/disk/missing.bin > /tmp/in-native || echo stdin-rejected
run /mnt/disk/pie_demo.elf stdin-must-not-start < /safe/key.txt > /tmp/in-wasm || echo stdin-denied
cmp /tmp/in-native /tmp/in-wasm && echo stdin-cmp1-ok
cat /tmp/in-native
cmp /tmp/in-positional /tmp/in-empty && echo stdin-cmp2-ok
cat /tmp/in-empty
SOS
    printf '\177ELF' > "$FAT_ROOT/broken.elf"
    printf 'WASM42hello from sos-app\n' > "$FAT_ROOT/joined.txt"
    awk 'BEGIN { for (i = 0; i < 682; i++) printf "abc"; printf "ab" }' > "$FAT_ROOT/prefix.txt"
    awk 'BEGIN { for (i = 0; i < 5458; i++) printf "abc"; printf "ab" }' > "$FAT_ROOT/prefix16k.txt"
    cat > "$FAT_ROOT/capture.sos" <<'SOS'
/mnt/disk/repeat.elf 5500 abc > /tmp/elong
/mnt/disk/demo.wasm > /tmp/joined
/mnt/disk/repeat.elf 0 abc > /tmp/eempty
run /mnt/disk/repeat.wasm 5500 abc > /tmp/wlong
run /mnt/disk/sdk.elf >> /tmp/joined
run /mnt/disk/repeat.wasm 0 abc > /tmp/wempty
/mnt/disk/sdk.wasm | wc -c
run /mnt/disk/repeat.elf 3 xy | wc -c
/mnt/disk/broken.elf > /tmp/joined || echo bad-image-kept
cmp /tmp/joined /mnt/disk/joined.txt && echo cap-joined-ok
cmp /tmp/elong /mnt/disk/prefix16k.txt && echo cap-elong-ok
cmp /tmp/wlong /mnt/disk/prefix16k.txt && echo cap-wlong-ok
rm /tmp/elong
rm /tmp/wlong
wc -c /tmp/eempty
wc -c /tmp/wempty
SOS
    cat > "$FAT_ROOT/context.sos" <<'SOS'
export SDK_CONTEXT=direct
/mnt/disk/context.elf direct-elf second
/mnt/disk/context.wasm direct-wasm second
export SDK_CONTEXT=wrapped
run /mnt/disk/context.elf run-elf tail
run /mnt/disk/context.wasm run-wasm tail
export SDK_CONTEXT=
/mnt/disk/context.elf
run /mnt/disk/context.wasm empty-wasm
unset SDK_CONTEXT
/mnt/disk/context.wasm
run /mnt/disk/context.elf missing-elf
/mnt/disk/schedule.elf direct-elf
/mnt/disk/schedule.wasm direct-wasm
run /mnt/disk/schedule.elf wrapped-elf
run /mnt/disk/schedule.wasm wrapped-wasm
SOS
    cp "$FAT_ROOT/pie_demo.elf" "$FAT_ROOT/cat"
    printf '%s\r\n' '#!sos' 'export CHILD=$1' 'cd /' 'exit 7' 'echo script-skipped' > "$FAT_ROOT/worker"
    printf '%s\n' '/mnt/disk/depth.sos' > "$FAT_ROOT/depth.sos"
    cat > "$FAT_ROOT/flow.sos" <<'SOS'
# Resolve the nested script from PATH, then continue in its working directory.
export PATH=/bin:/mnt/disk
export FLOW=updated && echo $FLOW
worker nested && echo script-skipped || echo child-$CHILD
./mnt/disk/pie_demo.elf script-cwd

echo sample | wc -l && echo pipe-ok
test yes = yes || echo script-skipped
touch /tmp/empty.sos
/tmp/empty.sos && echo empty-ok
/mnt/disk/depth.sos || echo depth-recovered
SOS
    printf '%s' 'test end = fail' >> "$FAT_ROOT/flow.sos"
    cat > "$FAT_ROOT/calls.sos" <<'SOS'
blocks 0 && echo alias-called
blocks 0 | wc -c
call blk size nope || echo bad-number
blocks 0 > /tmp/call-good
call blk size 2 > /tmp/call-error || echo invalid-disk
wc -c /tmp/call-good
wc -c /tmp/call-error
call blk nope 0 || echo unknown-op
call vfs read 0 || echo no-text-layout
alias blocks reg look
SOS
    cat > "$FAT_ROOT/safe-edit.cap" <<'CAP'
# Declarative CAP template with timeboxed safe_access
name = safe-edit
caps = store_read, ipc_use, fs_read, fs_write, safe_access
ttl_ms = 5000
CAP
    cat > "$FAT_ROOT/bad-safe.cap" <<'CAP'
# Permanent safe_access (ttl_ms = 0) must be rejected
name = bad-safe
caps = fs_read, safe_access
ttl_ms = 0
CAP
    cat > "$FAT_ROOT/too-long.cap" <<'CAP'
# Exceeds tightened max_safe_ttl_ms (10000)
name = too-long
caps = fs_read, safe_access
ttl_ms = 20000
CAP
    cat > "$FAT_ROOT/no-store.cap" <<'CAP'
# Strips CAP_STORE_READ and CAP_FS_WRITE while keeping FS_READ
name = no-store
caps = ipc_use, fs_read
ttl_ms = 0
CAP
    cp "$REL_DIR/caps" "$FAT_ROOT/unsealed-caps.elf"
    cat > "$FAT_ROOT/caps-s2.sos" <<'SOS'
caps template list
caps template apply readonly
write /tmp/ro-denied.txt nope || echo ro-write-denied
caps template apply standard
write /tmp/ro-ok.txt yes
cat /tmp/ro-ok.txt
cp /mnt/disk/safe-edit.cap /tmp/safe-edit.cap
caps template load /tmp/safe-edit.cap
caps template list
caps template apply safe-edit
ls /safe
caps template apply standard
ls /safe || echo safe-dropped-ok
cp /mnt/disk/bad-safe.cap /tmp/bad-safe.cap
caps template load /tmp/bad-safe.cap || echo bad-tmpl-rejected
caps system status
caps system set-max-safe-ttl 10000
caps system status
cp /mnt/disk/too-long.cap /tmp/too-long.cap
caps template load /tmp/too-long.cap || echo ttl-policy-rejected
caps grant-safe 20000 || echo grant-safe-ceiling-rejected
caps system set-max-safe-ttl 60000
caps system status
caps system set-user-caps 0x07
caps system status
caps system set-user-caps 0x03
caps system set-ws-quota 2 16
caps system set-ws-quota 9 4 || echo ws-quota-invalid
caps system probe
cp /mnt/disk/no-store.cap /tmp/no-store.cap
caps template load /tmp/no-store.cap
caps template apply no-store
caps 10
caps system set-user-caps 0x0f
caps template apply readonly
caps 10
write /tmp/ro-denied2.txt nope || echo ro-beats-user-caps
caps template apply standard
caps system set-user-caps 0x02
caps 10
caps system set-user-caps 0x03
caps template apply minimal
ls /tmp || echo minimal-ls-denied
caps 10
caps template apply standard
caps 10
/mnt/disk/unsealed-caps.elf system set-max-safe-ttl 15000 || echo unsealed-sys-denied
/mnt/disk/unsealed-caps.elf template apply readonly || echo unsealed-tmpl-denied
rm /tmp/no-store.cap
rm /tmp/ro-ok.txt
rm /tmp/safe-edit.cap
rm /tmp/bad-safe.cap
rm /tmp/too-long.cap
SOS
    cp "$REL_DIR/ps" "$FAT_ROOT/unsealed-ps.elf"
    cp "$REL_DIR/shell" "$FAT_ROOT/unsealed-shell.elf"
    cat > "$FAT_ROOT/runtime-24a.sos" <<'SOS'
caps probe-stack-grow
caps probe-stack-grow
caps probe-stack-overflow || echo guard-fault-ok
ps ipc
call blk size 1
call blk sz0 1
call blk xdbg 1 || echo exp-blocked-ok
caps system set-experimental on
caps system status
call blk xdbg 1
caps system set-experimental off
caps system status
call blk xdbg 1 || echo exp-relocked-ok
/mnt/disk/unsealed-ps.elf stats 9 || echo unsealed-stats-denied
ps stats 9
ps stats
SOS
    cat > "$FAT_ROOT/ws-lifecycle.sos" <<'SOS'
lore checkout main
ls /
snapshot tpl
mkdir /data/seed
write /data/seed/cfg.txt seed-v1
write /data/extra.txt extra-data
lore commit
lore checkout main
lore init shared-base tpl ws-shared
lore checkout ws-shared
cat /data/seed/cfg.txt
cat /data/extra.txt
lore init full-copy tpl ws-full
lore checkout ws-full
cat /data/seed/cfg.txt
cat /data/extra.txt
write /data/extra.txt full-edited
lore commit
lore checkout tpl
cat /data/extra.txt
lore init seed-copy tpl ws-seed /data/seed
lore checkout ws-seed
cat /data/seed/cfg.txt
test -f /data/extra.txt || echo seed-filtered-ok
lore checkout ws-shared
write /data/from-parent.txt fork-payload
lore fork ws-child
lore status
cat /data/from-parent.txt
lore checkout ws-child
cat /data/from-parent.txt
write /data/child-note.txt child-v1
lore commit
lore checkout ws-seed
lore handoff ws-child:/data/child-note.txt /data/handed.txt
cat /data/handed.txt
lore commit
lore checkout ws-shared
lore merge ws-child
cat /data/from-parent.txt
cat /data/child-note.txt
lore commit
lore branches
lore checkout main
lore trash delete ws-full
lore trash delete ws-seed
ls /trash
ls /trash | wc -l
lore trash list
cat /trash/ws-full/data/seed/cfg.txt
write /trash/ws-full/data/denied.txt nope || echo trash-ro-ok
mkdir /trash/ws-full/data/nope || echo trash-mkdir-ro-ok
lore checkout trash/ws-full || echo trash-checkout-denied
lore trash delete main || echo trash-main-denied
lore trash restore ws-full ws-restored
test -d /trash/ws-full || echo trash-restored-gone
lore checkout ws-restored
cat /data/seed/cfg.txt
cat /data/extra.txt
lore checkout main
lore init shared-base tpl ws-ephemeral
lore trash delete ws-ephemeral
lore trash purge ws-ephemeral
test -d /trash/ws-ephemeral || echo purge-gone-ok
ls /trash
ls /trash | wc -l
lore checkout main
SOS
    cat > "$FAT_ROOT/trash-reboot.sos" <<'SOS'
ls /trash
ls /trash | wc -l
lore trash list
cat /trash/ws-seed/data/seed/cfg.txt
cat /trash/ws-seed/data/handed.txt
test -d /trash/ws-ephemeral || echo purged-stays-deleted
write /trash/ws-seed/data/denied2.txt nope || echo reboot-trash-ro-ok
SOS
    cat > "$FAT_ROOT/sync-d2d3.sos" <<'SOS'
lore checkout main
mkdir /data/sync
mkdir /data/cache
write /data/sync/doc.txt sync-v1
write /data/sync/state.lww base-lww
write /data/cache/draft.tmp local-only-draft
lore commit
lore sync mark /data/cache local-only
lore sync class /data/cache/draft.tmp
lore sync class /data/sync/doc.txt
lore sync list
/mnt/disk/fileop.wasm mark /data/cache local-only
/mnt/disk/fileop.wasm sync-class /data/cache/draft.tmp
/mnt/disk/fileop.elf sync-class /data/sync/doc.txt
lore archive export /mnt/disk/ws-a.sosa
lore archive import /mnt/disk/ws-a.sosa restored-arc
lore checkout restored-arc
cat /data/sync/doc.txt
test -f /data/cache/draft.tmp || echo local-only-excluded-ok
write /tmp/bad.sosa invalid-archive-bytes
lore archive import /tmp/bad.sosa bad-arc || echo bad-archive-rejected
rm /tmp/bad.sosa
lore checkout main
lore fork peer-b
lore checkout peer-b
write /data/sync/state.lww peer-lww-v2
write /data/sync/peer.txt from-peer
lore commit
lore checkout main
lore archive export /mnt/disk/peer-b.full.sosa peer-b
lore sync export-delta peer-b main /mnt/disk/peer-b.delta
lore sync import-delta /mnt/disk/peer-b.delta shadow/peer-b
ls /
ls /shadow
cat /shadow/peer-b/data/sync/peer.txt
cat /shadow/peer-b/data/sync/doc.txt
test -f /shadow/peer-b/data/cache/draft.tmp || echo shadow-local-only-excluded-ok
write /shadow/peer-b/data/deny.txt x || echo shadow-ro-ok
mkdir /shadow/peer-b/data/nope || echo shadow-mkdir-ro-ok
lore checkout shadow/peer-b || echo shadow-checkout-denied
lore merge peer-b
cat /data/sync/state.lww
cat /data/sync/peer.txt
lore commit
SOS
    cat > "$FAT_ROOT/sync-reboot.sos" <<'SOS'
lore sync class /data/cache/draft.tmp
lore sync class /data/sync/doc.txt
lore sync list
ls /shadow
ls /shadow | wc -l
cat /shadow/peer-b/data/sync/peer.txt
cat /shadow/peer-b/data/sync/doc.txt
cat /shadow/ws1/data/from-ws1.txt
test -f /shadow/ws1/data/cache/local-ws1.tmp || echo ws1-local-excluded
write /shadow/peer-b/data/deny2.txt x || echo reboot-shadow-ro-ok
lore checkout shadow/peer-b || echo reboot-shadow-checkout-denied
SOS
    cat > "$FAT_ROOT/persist-t.cap" <<'CAP'
# Custom CAP template persisted across cold reboot via S2 RecordKind::Policy
name = persist-t
caps = store_read, ipc_use, fs_read
ttl_ms = 0
CAP
    cat > "$FAT_ROOT/serve-ws1.sos" <<'SOS'
ws daemon 1 on
ws switch 0
lore sync serve-ws 0 main
SOS
    cat > "$FAT_ROOT/top-wasi.sos" <<'SOS'
top -b
top -b | wc -l
top -n 2 -d 150 && echo top-n2-ok
top --invalid-flag || echo top-bad-flag-ok
run /mnt/disk/wasi_demo.wasm greet world
run /mnt/disk/repeat.elf 3 ab | run /mnt/disk/wasi_demo.wasm stdin
run /mnt/disk/wasi_demo.wasm write tmp/wasi-out.txt wasi-payload
run /mnt/disk/wasi_demo.wasm cat tmp/wasi-out.txt
run /mnt/disk/wasi_demo.wasm cat ../etc/passwd || echo wasi-traversal-blocked
run /mnt/disk/wasi_demo.wasm cat safe/key.txt || echo wasi-cap-blocked
run /mnt/disk/wasi_demo.wasm write trash/ws-seed/data/x deny || echo wasi-erofs-blocked
run /mnt/disk/wasi_demo.wasm exit 7 || echo wasi-exit-7
rm /tmp/wasi-out.txt
SOS
    cat > "$FAT_ROOT/smp-gc.sos" <<'SOS'
echo smp-gc-begin
ws daemon 1 on
ws attention 1 high
ws status 1
ws list
ws attention 1 normal
ws attention 1 150
ws status 1
ws attention 1 0 || echo att-zero-denied
ws attention 1 10001 || echo att-over-denied
ws create --compute
ws send 2 smp4
sleep 1
ws recv
ws status 0
ws status 2
ws list
ws destroy 2
ws attention 1 normal
ws daemon 1 off
ws freeze 1
lore discard
lore fork gc-dead
lore checkout gc-dead
write /data/gc-churn.txt churn-v1-alpha-0123456789abcdef
lore commit
write /data/gc-churn.txt churn-v2-beta-fedcba9876543210
lore commit
write /data/gc-churn.txt churn-v3-gamma-1122334455667788
lore commit
write /data/gc-churn.txt churn-v4-delta-8877665544332211
lore commit
lore checkout keep
lore trash delete gc-dead
lore trash purge gc-dead
lore status
df
lore gc
lore status
df
echo smp-gc-end
SOS
    cat > "$FAT_ROOT/f3-f4.sos" <<'SOS'
echo f3-f4-begin
ws irqs
which jobs fg kill
jobs --help
fg --help
kill --help
jobs
echo a | wc -c &
echo bg-pipe-rc-$?
cd / &
echo bg-builtin-rc-$?
sleep 2 &
jobs
ps stats
fg %1
echo fg-rc-$?
jobs
/mnt/disk/checksum.elf < /mnt/disk/frame.bin &
wc -c < /mnt/disk/input.bin > /tmp/fg-in-len.txt
fg
cat /tmp/fg-in-len.txt
rm /tmp/fg-in-len.txt
sleep 30 &
sleep 30 &
jobs
kill %1
kill 11
jobs
jobs
kill 1 || echo kill-pm-denied
kill 9 || echo kill-shell-denied
kill %9 || echo kill-nojob-ok
cat /mnt/disk/input.bin | tr aA Aa | tr aA Aa | /mnt/disk/checksum.elf
test -f /tmp/.pipe || echo stream4-no-tmp
cat /mnt/disk/input.bin | head -c 32 | wc -c
ps
echo f3-f4-script-done
SOS
    cat > "$FAT_ROOT/f5.sos" <<'SOS'
echo f5-begin
free
ws quota 0
ws grow 0 4
ws quota 0
free
ws shrink 0 4
ws quota 0
free
/mnt/disk/unsealed-caps.elf supervise-fault vfs || echo unsealed-supervise-denied
caps supervise-fault pm || echo root-supervise-rejected
caps supervise-fault reg
call reg look vfs
ps ipc
caps supervise-fault blk
blktest
caps supervise-fault store
lore status
write /data/f5-uncommitted.txt transient-overlay-draft
write /tmp/f5-ephemeral.txt transient-tmpfs-draft
caps supervise-fault vfs
test -f /data/f5-uncommitted.txt || echo vfs-uncommitted-discarded-ok
test -f /tmp/f5-ephemeral.txt || echo vfs-tmpfs-reset-ok
cat /data/reboot.txt
/pkg/sum < /mnt/disk/frame.bin
caps supervise-fault asm
run hello
caps supervise-fault net
netstat
run net
ps
free
echo f5-end
SOS
    cat > "$FAT_ROOT/expand-reboot.sos" <<'SOS'
echo expand-reboot-begin
lore status
df
lore gc
lore status
lore gc
lore status
df
cat /data/reboot.txt
echo expand-reboot-end
SOS
    cat > "$FAT_ROOT/env-net.sos" <<'SOS'
echo env-net-begin
free
which env ifconfig ping dns curl netstat
env --help
ifconfig --help
ping --help
dns --help
curl --help
netstat --help
write /pkg/@env tamper || echo pkg-env-ro-ok
lore fork env-br
lore checkout env-br
env status
export OVERLAY_ONLY=ephemeral
env status
env base
env set APP_ENV=prod API_URL=http://example.sos/
echo app-env-1-$APP_ENV
env get APP_ENV
snapshot env-s1
env set APP_ENV=staging
echo app-env-2-$APP_ENV
rollback env-br
echo app-env-rb-$APP_ENV
env status
env set APP_ENV=keep-v1
export PROMOTED=from-overlay
unset OVERLAY_ONLY
env commit
env status
env -i CLEAN_A=1 CLEAN_B=2
lore checkout keep
unset --reset
ifconfig
dns example.sos
dns example.sos
dns api.sos
dns nope.sos || echo dns-nxdomain-ok
dns cache
ping -c 2 10.0.2.2
ping -c 1 example.sos
ping -c 1 127.0.0.1
curl -s http://example.sos/ | grep "channel: virtio"
curl -s http://example.sos/chunked
curl -I http://example.sos/status | head -n 1
curl -s -f http://example.sos/missing || echo curl-404-rc-$?
curl https://example.sos/ || echo curl-https-mvp-rc-$?
curl -s -o /tmp/http-status.json http://example.sos/status
cat /tmp/http-status.json
rm /tmp/http-status.json
ifconfig arp
netstat -a
ifconfig down
ping -c 1 10.0.2.2 || echo net-down-blocked
ifconfig up
ifconfig chan simulated
ping -c 1 10.0.2.2
curl -s http://example.sos/ | grep "channel: simulated"
ifconfig chan virtio
curl -s http://example.sos/ | grep "channel: virtio"
caps supervise-fault net
ping -c 1 10.0.2.2
curl -s http://example.sos/ | grep "channel: virtio"
ps
free
echo env-net-end
SOS
    cat > "$FAT_ROOT/env-net-reboot.sos" <<'SOS'
echo env-net-reboot-begin
unset --reset
lore checkout env-br
printenv APP_ENV
printenv PROMOTED
env status
lore checkout keep
env status
ping -c 1 10.0.2.2
curl -s http://example.sos/ | grep "channel: virtio"
echo env-net-reboot-end
SOS
    cat > "$FAT_ROOT/sub-child.sos" <<'SOS'
echo child-args=$1-$2
test "$1" = "bad" && exit 7
echo child-done
SOS
    cat > "$FAT_ROOT/t6-t9.sos" <<'SOS'
echo t6-t9-begin
free
which shell shutdown poweroff lsdev
shell --help
shutdown --help
poweroff --help
lsdev --help
export T6_PARENT=keep-me
shell -c 'echo sub1-inherit=$T6_PARENT ; export T6_PARENT=child-only ; cd /tmp ; pwd ; echo sub1-local=$T6_PARENT'
pwd
printenv T6_PARENT
shell -c 'shell -c "echo depth2-ok"'
shell -c 'echo pipe-a ; echo pipe-b' | wc -l
shell /mnt/disk/sub-child.sos alpha beta
shell /mnt/disk/sub-child.sos bad now || echo sub-script-rc=$?
shell -c 'caps template apply readonly ; caps template apply standard || echo subshell-escalate-blocked'
shell -c 'caps template apply readonly ; caps grant-path /tmp rw || echo subshell-grant-blocked'
shell -c 'caps system set-experimental on || echo subshell-sys-blocked ; caps grant-pkg-safe vault 2000 || echo subshell-pkgsafe-blocked'
shell -c 'caps supervise-fault blk || echo subshell-fault-blocked ; ws blueprint clear || echo subshell-bp-blocked'
shell -c 'ws create || echo subshell-ws-blocked ; shutdown || echo subshell-halt-blocked ; poweroff || echo subshell-poweroff-blocked'
shell -c 'pkg apply /mnt/disk/native.graph || echo subshell-pkg-blocked ; pkg action clear || echo subshell-act-blocked'
write /tmp/subshell-parent-ok.txt ok && rm /tmp/subshell-parent-ok.txt && echo subshell-parent-intact
caps check-handle
lsdev
lsdev -v
lsdev | grep virtio-blk | wc -l
caps supervise-fault blk
blktest
lsdev
ps ipc
caps grants
caps check-grant
caps check-commit
caps check-threads
ps threads
/mnt/disk/coro_demo.elf elf-coro
run /mnt/disk/coro_demo.wasm wasm-coro
ps maps
free -c
/mnt/disk/pie_demo.elf aslr-1
/mnt/disk/pie_demo.elf aslr-2
/mnt/disk/unsealed-shell.elf --help | head -n 1 && echo multichunk-elf-ok
ps
free
echo t6-t9-end
SOS
    cat > "$FAT_ROOT/t2-t3-t8.sos" <<'SOS'
echo t238-begin
free
ls -1 /
echo root-ls-end
ls /mnt
ls /app | wc -l
ls /deps | wc -l
write /app/x nope || echo app-ro-shell
write /deps/x nope || echo deps-ro-shell
write /mnt/x nope || echo mnt-ro-root
pkg apply /mnt/disk/upgrade.graph
/pkg/vault /app --list
/pkg/vault /app/manifest
/pkg/vault /app/x nope || echo app-ro-pkg
/pkg/vault /deps --list
/pkg/vault /deps/sum/manifest
/pkg/vault /deps/cnt/manifest || echo deps-hide-cnt
/pkg/vault /deps/vfs/manifest || echo deps-hide-vfs
/pkg/vault /deps/peer/manifest || echo deps-hide-peer
/pkg/vault /mnt/disk/README.TXT || echo mnt-pkg-denied-1
caps grant-path /mnt/disk r
/pkg/vault /mnt/disk/README.TXT
/pkg/vault /mnt/disk/probe.txt x || echo mnt-pkg-write-denied
caps revoke-path /mnt/disk r
/pkg/vault /mnt/disk/README.TXT || echo mnt-pkg-denied-2
/pkg/vault /pkg/sum/manifest || echo pkg-fence-pkg
/pkg/vault /bin/ls || echo pkg-fence-bin
/pkg/vault /trash --list || echo pkg-fence-trash
/pkg/vault /shadow --list || echo pkg-fence-shadow
/pkg/vault /escape.txt nope || echo pkg-fence-root
pkg action bind ls blk size || echo act-shadow-ls-denied
pkg action bind blk-sectors blk size
pkg action bind mm-usage mm stat
pkg action bind-pkg run-vault /pkg/vault
pkg action list
which blk-sectors mm-usage run-vault
cat /bin/blk-sectors
ls /bin | wc -l
df | grep /bin
call mm stat > /tmp/mm-base.txt
mm-usage > /tmp/mm-act.txt
cmp /tmp/mm-base.txt /tmp/mm-act.txt && echo act-zero-proc-pages-ok
blk-sectors 1 > /tmp/act-rpc.txt
mm-usage | wc -l > /tmp/act-pipe.txt
cat /tmp/act-rpc.txt
cat /tmp/act-pipe.txt
rm /tmp/mm-base.txt
rm /tmp/mm-act.txt
rm /tmp/act-rpc.txt
rm /tmp/act-pipe.txt
run-vault /app/manifest
blk-sectors 1 > /tmp/act-base.txt
caps supervise-fault asm
blk-sectors 1 > /tmp/act-asm.txt
cmp /tmp/act-base.txt /tmp/act-asm.txt && echo act-asm-rpc-ok
run-vault /app/manifest && echo act-asm-pkg-ok
caps supervise-fault reg
blk-sectors 1 > /tmp/act-reg.txt
cmp /tmp/act-base.txt /tmp/act-reg.txt && echo act-reg-rpc-ok
run-vault /app/manifest && echo act-reg-pkg-ok
rm /tmp/act-base.txt
rm /tmp/act-asm.txt
rm /tmp/act-reg.txt
pkg apply /mnt/disk/native.graph
pkg action list
which run-vault || echo act-pruned-ok
pkg action clear
ls /bin | wc -l
pkg apply /mnt/disk/multi-realm.graph
ws blueprint status
ws restart 5 || echo ws-restart-unocc-rejected
ws create dev-tmp
ws create c3-keep
ws destroy dev-tmp
ws restart c3-keep
ws list
ws destroy c3-keep
free
echo t238-end
SOS
    cat > "$FAT_ROOT/t8-ws1.sos" <<'SOS'
echo t8-ws1-begin
ws blueprint status
ws blueprint stage --graph /mnt/disk/invalid-dep.graph || echo bp-invalid-dep-rejected
ws blueprint stage --graph /mnt/disk/tenant-a.graph || echo bp-tenant-a-rejected
ws blueprint status
ws blueprint stage --graph /mnt/disk/native.graph --exp on --max-safe-ttl 45000
ws blueprint status
caps system status
pkg list | grep " active" | wc -l
ws blueprint clear
ws blueprint status
ws blueprint stage --graph /mnt/disk/empty.bin --exp on --max-safe-ttl 42000
ws blueprint status
caps system status
call blk xdbg 1 || echo ws1-boot1-xdbg-blocked
echo t8-ws1-end
SOS
    cat > "$FAT_ROOT/t8-ws1-reboot.sos" <<'SOS'
echo t8-ws1-reboot-begin
ws blueprint status
caps system status
call blk xdbg 1
echo t8-ws1-reboot-end
SOS
    cat > "$FAT_ROOT/vfs-decouple.sos" <<'SOS'
echo vfs-decouple-begin
cp /bin/shell /data/big-shell.elf
dd if=/data/big-shell.elf of=/data/dd-shell.elf
cmp /bin/shell /data/dd-shell.elf && echo vfs-big-dd-cmp-ok
mkdir /data/vfs-d1
mv /data/dd-shell.elf /data/vfs-d1/shell.elf
mv /data/vfs-d1 /data/vfs-d2
rm /data/big-shell.elf
lore commit
lore checkout main
lore checkout keep
cmp /bin/shell /data/vfs-d2/shell.elf && echo vfs-cas-checkout-cmp-ok
/data/vfs-d2/shell.elf --help | head -n 1
mv /data/vfs-d2/shell.elf /tmp/xdev-shell.elf
test -f /data/vfs-d2/shell.elf || echo vfs-xdev-src-gone
cmp /bin/shell /tmp/xdev-shell.elf && echo vfs-xdev-cmp-ok
mv /bin/echo /tmp/ro-nope || echo vfs-ro-mv-denied
test -f /tmp/ro-nope || echo vfs-ro-no-pollute
rm /tmp/xdev-shell.elf
echo vfs-decouple-end
SOS
    cat > "$FAT_ROOT/track12-boot1.sos" <<'SOS'
echo track12-b1-begin
run /mnt/disk/wasi_demo.wasm stream40k tmp/wasi40k.bin
wc -c /tmp/wasi40k.bin
rm /tmp/wasi40k.bin
mount ramfs /mnt/work
echo "dyn-ramfs-ok" > /mnt/work/note.txt
cat /mnt/work/note.txt
mkdir /tmp/bind-src
echo "ro-bind-payload" > /tmp/bind-src/ro.txt
mount bind /tmp/bind-src /mnt/roview ro
cat /mnt/roview/ro.txt
write /mnt/roview/nope.txt x || echo ro-bind-write-denied
mount bind / /mnt/badroot || echo bind-root-denied
mount bind /safe /mnt/badsafe || echo bind-safe-denied
mount bind /pkg /mnt/badpkg || echo bind-pkg-denied
mount disk ro
write /mnt/disk/ro-deny.txt x || echo disk-ro-denied
df
mount | wc -l
mount disk rw
umount /mnt/work
umount /mnt/roview
rm -r /tmp/bind-src
pkg install /mnt/disk/sdk.elf dyn-sdk 1.0 dsdk sum fs_read
pkg install /mnt/disk/wasi_demo.wasm community/dyn-wasi 2.0 - dsdk fs_read,fs_write
echo "dyn-sdk 1.0" > /tmp/dyn-bad.graph
pkg apply /tmp/dyn-bad.graph || echo dyn-missing-dep-rejected
echo "count 1.0" > /tmp/dyn-ok.graph
echo "sum 2.0" >> /tmp/dyn-ok.graph
echo "dyn-sdk 1.0" >> /tmp/dyn-ok.graph
echo "community/dyn-wasi 2.0 @2" >> /tmp/dyn-ok.graph
pkg apply /tmp/dyn-ok.graph
pkg list
/pkg/dyn-sdk
pkg action bind-pkg dyn-hi /pkg/dyn-sdk
which dyn-hi dyn-sdk @2/community/dyn-wasi
dyn-hi
run /pkg/@2/community/dyn-wasi stream40k tmp/forbidden.bin
run /pkg/@2/community/dyn-wasi stream40k tmp/community/dyn-wasi/pkg-wasi40k.bin
test -f /tmp/community/dyn-wasi/pkg-wasi40k.bin || echo dyn-pkg-tmp-isolated
pkg action clear
pkg apply /mnt/disk/multi-realm.graph
rm /tmp/dyn-bad.graph
rm /tmp/dyn-ok.graph
lore fork oci-e3
lore checkout oci-e3
mkdir /tmp/oci-l1
mkdir /tmp/oci-l1/usr
mkdir /tmp/oci-l1/usr/bin
mkdir /tmp/oci-l1/etc
mkdir /tmp/oci-l1/var
mkdir /tmp/oci-l1/var/cache
cp /mnt/disk/long30.txt /tmp/oci-l1/usr/bin/base-tool
echo "base-keep-v1" > /tmp/oci-l1/etc/keep.conf
echo "must-be-whited-out" > /tmp/oci-l1/etc/secret.conf
echo "stale-cache-1" > /tmp/oci-l1/var/cache/old1.dat
lore oci pack-tar /tmp/oci-l1 /tmp/layer1.tar --symlink bin=usr/bin --symlink etc/rel-link=/etc/sos-oci-release
mkdir /tmp/oci-l2
mkdir /tmp/oci-l2/bin
mkdir /tmp/oci-l2/var
mkdir /tmp/oci-l2/var/cache
cp /mnt/disk/long30.txt /tmp/oci-l2/bin/merged-tool
echo "fresh-after-opaque" > /tmp/oci-l2/var/cache/fresh.dat
lore oci pack-tar /tmp/oci-l2 /tmp/layer2.tar --whiteout etc/secret.conf --opaque var/cache
lore oci ingest /data/app.ocim /tmp/layer1.tar /tmp/layer2.tar --inject-etc --fallback-sh
lore oci inspect /data/app.ocim
lore oci inspect /data/app.ocim usr/bin -l
lore oci cat /data/app.ocim /etc/keep.conf
lore oci cat /data/app.ocim /etc/secret.conf || echo oci-wh-gone-ok
lore oci cat /data/app.ocim /var/cache/old1.dat || echo oci-opq-gone-ok
lore oci cat /data/app.ocim /var/cache/fresh.dat
lore oci cat /data/app.ocim /bin/merged-tool | head -n 1
lore oci cat /data/app.ocim /etc/rel-link | head -n 1
lore oci cat /data/app.ocim /bin/sh
echo "dead-gc-bait" > /data/gc-bait.tmp
lore commit
rm /data/gc-bait.tmp
lore commit
lore gc
lore gc
lore oci cat /data/app.ocim /bin/merged-tool | tail -n 1
rm -r /tmp/oci-l1
rm -r /tmp/oci-l2
rm /tmp/layer1.tar
rm /tmp/layer2.tar
lore checkout keep
echo track12-b1-end
SOS
    cat > "$FAT_ROOT/track12-boot2.sos" <<'SOS'
echo track12-b2-begin
pkg list
echo "count 1.0" > /tmp/dyn-rb.graph
echo "sum 2.0" >> /tmp/dyn-rb.graph
echo "dyn-sdk 1.0" >> /tmp/dyn-rb.graph
echo "community/dyn-wasi 2.0 @2" >> /tmp/dyn-rb.graph
pkg apply /tmp/dyn-rb.graph
/pkg/dyn-sdk
run /pkg/@2/community/dyn-wasi stream40k tmp/community/dyn-wasi/rb-wasi40k.bin
pkg uninstall dyn-sdk || echo dyn-uninstall-active-denied
pkg apply /mnt/disk/multi-realm.graph
pkg uninstall sum || echo static-uninstall-denied
pkg uninstall dyn-sdk@1.0
pkg uninstall community/dyn-wasi
rm /tmp/dyn-rb.graph
lore checkout oci-e3
lore oci inspect /data/app.ocim
lore oci cat /data/app.ocim /bin/merged-tool | wc -l
lore oci cat /data/app.ocim /bin/sh
lore checkout keep
echo track12-b2-end
SOS
    cat > "$FAT_ROOT/e2-qbox-boot1.sos" <<'SOS'
echo e2-qbox-b1-begin
free
free --drop-caches
free -c
lore checkout oci-e3
lore oci cat /data/app.ocim /bin/merged-tool | wc -l
lore oci cat /data/app.ocim /bin/merged-tool | wc -l
free -c
shell -c 'free --drop-caches || echo subshell-drop-denied'
ws grow 0 2
free --drop-caches
lore oci cat /data/app.ocim /bin/merged-tool | wc -l
free -c
ws shrink 0 2
lore oci cat /data/app.ocim /bin/merged-tool | wc -l
free --drop-caches
free -c
lore checkout keep
pkg install -q /mnt/disk/pie_demo.elf community/q-pie 1.0 - - fs_read
pkg install --quarantine /mnt/disk/probe.wasm community/q-probe 1.0 - - fs_read,fs_write
pkg install -q /mnt/disk/status.elf community/q-unverified 1.0 - - -
pkg list
echo "community/q-pie 1.0" > /tmp/q-try.graph
pkg apply /tmp/q-try.graph || echo qbox-apply-blocked
ws blueprint stage --graph /tmp/q-try.graph || echo qbox-bp-blocked
pkg verify community/q-pie@1.0 ws-escape || echo qbox-ws-escape-caught
pkg verify community/q-pie@1.0 chan-spoof || echo qbox-chan-spoof-caught
pkg verify community/q-pie@1.0 guard-fault || echo qbox-fault-caught
pkg verify --timeout-ms 300 community/q-pie@1.0 spin || echo qbox-timeout-caught
pkg verify community/q-probe@1.0 /safe/secret.txt || echo qbox-wasm-safe-caught
pkg verify community/q-probe@1.0 /bin/echo || echo qbox-wasm-bin-caught
pkg verify community/q-unverified@1.0 fail || echo qbox-nonzero-caught
pkg apply /tmp/q-try.graph || echo qbox-still-blocked
pkg verify community/q-pie@1.0 clean-ok
pkg verify community/q-probe@1.0 /tmp/community/q-probe/qbox-isolated.txt sandbox-only
test -f /tmp/community/q-probe/qbox-isolated.txt && echo qbox-ramdisk-leaked || echo qbox-ramdisk-isolated
pkg list
pkg export /tmp/pre-qbox.graph
echo "community/q-probe 1.0 @2" >> /tmp/q-try.graph
pkg apply /tmp/q-try.graph
/pkg/community/q-pie host-verified
pkg apply /tmp/pre-qbox.graph
rm /tmp/q-try.graph
rm /tmp/pre-qbox.graph
free
echo e2-qbox-b1-end
SOS
    cat > "$FAT_ROOT/e2-qbox-boot2.sos" <<'SOS'
echo e2-qbox-b2-begin
pkg list
echo "community/q-unverified 1.0" > /tmp/q-rb-bad.graph
pkg apply /tmp/q-rb-bad.graph || echo qbox-rb-quarantine-still-blocked
echo "community/q-pie 1.0" > /tmp/q-rb-ok.graph
pkg apply /tmp/q-rb-ok.graph
/pkg/community/q-pie reboot-verified
pkg apply /mnt/disk/multi-realm.graph
pkg uninstall community/q-pie@1.0
pkg uninstall community/q-probe@1.0
pkg uninstall community/q-unverified@1.0
rm /tmp/q-rb-bad.graph
rm /tmp/q-rb-ok.graph
free -c
echo e2-qbox-b2-end
SOS
    cat > "$FAT_ROOT/mt-apps.sos" <<'SOS'
echo mt-apps-begin
free -c
which du lz4 stress fastfetch
grep --help | head -n 1
blake3sum --help | head -n 1
sort --help | head -n 1
du --help | head -n 1
lz4 --help | head -n 1
stress --help | head -n 1
fastfetch --help | head -n 1
fastfetch --force-color
mkdir /tmp/mt
mkdir /tmp/mt/d1
mkdir /tmp/mt/d2
echo "ok start" > /tmp/mt/d1/a.log
echo "Fatal ERROR alpha" >> /tmp/mt/d1/a.log
echo "warn beta" > /tmp/mt/d1/b.log
echo "minor error gamma" > /tmp/mt/d2/c.log
echo "ERROR delta" >> /tmp/mt/d2/c.log
grep -rni -j 4 error /tmp/mt | sort
grep -rci -j 4 error /tmp/mt | sort
grep -rli -j 4 error /tmp/mt | sort
blake3sum -r -j 4 /tmp/mt > /tmp/mt.b3
wc -l /tmp/mt.b3
blake3sum -c -j 4 /tmp/mt.b3
echo "tamper" >> /tmp/mt/d1/b.log
blake3sum -c -j 4 /tmp/mt.b3 || echo b3-tamper-caught
echo "warn beta" > /tmp/mt/d1/b.log
du -sb -j 4 /tmp/mt
du -sh -j 4 /tmp/mt
du -ab -j 4 /tmp/mt
du -sh /mnt/disk/input.bin
echo "42 beta" > /tmp/nums.txt
echo "-7 neg" >> /tmp/nums.txt
echo "100 top" >> /tmp/nums.txt
echo "0 zero" >> /tmp/nums.txt
echo "42 beta" >> /tmp/nums.txt
echo "7 pos" >> /tmp/nums.txt
echo "-7 neg" >> /tmp/nums.txt
echo "9 mid" >> /tmp/nums.txt
echo "3 low" >> /tmp/nums.txt
echo "88 high" >> /tmp/nums.txt
sort -nu -j 4 /tmp/nums.txt
sort -nru -j 4 /tmp/nums.txt | head -n 3
lz4 -j 4 /mnt/disk/input.bin /tmp/in.lz4
lz4 -j 4 /mnt/disk/input.bin /tmp/in.lz4 || echo lz4-exists-protected
lz4 -t -j 4 /tmp/in.lz4
lz4 -df -j 4 /tmp/in.lz4 /tmp/in.out
cmp /mnt/disk/input.bin /tmp/in.out && echo lz4-roundtrip-cmp-ok
echo "corrupted-frame-bytes" > /tmp/bad.lz4
lz4 -t /tmp/bad.lz4 || echo lz4-corrupt-caught
stress -t 150
stress -s -c 2 -m 1 -f 2 -i 1 -t 5500 &
sleep 1
ps threads
fastfetch -a -l none
top -b
fg
echo stress-fg-rc-$?
rm -r /tmp/mt
rm /tmp/mt.b3
rm /tmp/nums.txt
rm /tmp/in.lz4
rm /tmp/in.out
rm /tmp/bad.lz4
ps
free -c
echo mt-apps-end
SOS
    awk 'BEGIN { for (i = 1; i <= 30; i++) printf "line %02d payload\n", i }' > "$FAT_ROOT/long30.txt"
fi
MEDIA_DIR=target
if [ "$MODE" = test ]; then
    MEDIA_DIR="$(mktemp -d "${TMPDIR:-/tmp}/scriptos-test.XXXXXX")"
    trap 'rm -rf "$MEDIA_DIR"' 0
fi
python3 provision-media.py "$MEDIA_DIR" "${ROOT_DIR}/target/release/fatimg" "$FAT_ROOT"

if [ "$MODE" = "build" ]; then
    echo "构建完成: 固件=$FW, 内核=${REL_DIR}/sos-kernel, FAT 与 Lore 磁盘位于 $MEDIA_DIR"
    exit 0
fi

if ! command -v qemu-system-riscv64 >/dev/null 2>&1; then
    echo "错误: 未找到 qemu-system-riscv64" >&2
    exit 1
fi

USE_NET_SOCKETPAIR=0
SOCKPAIR_LAUNCHER=""
if [ "$MODE" = "test" ] && [ -z "${NET_BACKEND:-}" ]; then
    if ! python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); s.close()' 2>/dev/null; then
        USE_NET_SOCKETPAIR=1
        SOCKPAIR_LAUNCHER="$MEDIA_DIR/run_sockpair.py"
        cat > "$SOCKPAIR_LAUNCHER" <<'PYSOCKPAIR'
import os, socket, subprocess, sys
peer_script = sys.argv[1]
qemu_argv = sys.argv[2:]
s_qemu, s_peer = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
os.set_inheritable(s_peer.fileno(), True)
subprocess.Popen(
    [sys.executable, peer_script, "0", str(s_peer.fileno())],
    pass_fds=(s_peer.fileno(),),
    stdin=subprocess.DEVNULL,
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
s_peer.close()
if s_qemu.fileno() != 9:
    os.dup2(s_qemu.fileno(), 9)
    s_qemu.close()
os.set_inheritable(9, True)
os.execvp(qemu_argv[0], qemu_argv)
PYSOCKPAIR
    fi
fi

run_qemu() {
    NET_MAC_VAL="${NET_MAC:-52:54:00:12:34:56}"
    if [ "$USE_NET_SOCKETPAIR" = "1" ]; then
        NETDEV_ARG="socket,id=n1,fd=9"
    elif [ -n "${NET_UDP_LOCAL:-}" ] && [ -n "${NET_UDP_REMOTE:-}" ]; then
        NETDEV_ARG="socket,id=n1,udp=127.0.0.1:${NET_UDP_REMOTE},localaddr=127.0.0.1:${NET_UDP_LOCAL}"
    elif [ "${NET_BACKEND:-}" = "user" ] || { [ "$MODE" = "interactive" ] && [ -z "${NET_BACKEND:-}" ]; }; then
        NETDEV_ARG="user,id=n1"
    else
        NETDEV_ARG="socket,id=n1,listen=127.0.0.1:${NET_PORT}"
    fi
    set -- qemu-system-riscv64 \
        -M virt \
        -cpu rv64 \
        -smp 4 \
        -m 512M \
        -nographic \
        -bios "$FW" \
        -kernel "${REL_DIR}/boot" \
        -device "loader,file=${REL_DIR}/sos-kernel,addr=0x85000000" \
        -device "loader,file=target/boot-services.bin,addr=0x85201000,force-raw=on" \
        -device "loader,file=target/sos-kernel-b.bin,addr=0x87000000" \
        -device "loader,file=target/boot-services.bin,addr=0x87201000,force-raw=on" \
        -device "loader,file=target/shared-cache.bin,addr=0x89000000" \
        -device "loader,file=$SYSTEM_IMAGE,addr=0x89020000,force-raw=on" \
        -device "loader,file=target/wasm-app.wasm,addr=0x89400000" \
        -device "loader,file=target/packages.bin,addr=0x89600000,force-raw=on" \
        -device "loader,file=${REL_DIR}/service-hello,addr=0x89800000" \
        -device "loader,file=target/system-services.bin,addr=0x89A00000,force-raw=on" \
        -netdev "$NETDEV_ARG" \
        -device "virtio-net-device,netdev=n1,bus=virtio-mmio-bus.7,mac=${NET_MAC_VAL}" \
        -drive "if=none,file=$MEDIA_DIR/disk.img,format=raw,id=fat-a" \
        -device virtio-blk-device,drive=fat-a,bus=virtio-mmio-bus.3 \
        -drive "if=none,file=$MEDIA_DIR/lore-a.img,format=raw,cache=directsync,id=lore-a" \
        -device virtio-blk-device,drive=lore-a,bus=virtio-mmio-bus.4,write-cache=off \
        -drive "if=none,file=$MEDIA_DIR/disk-b.img,format=raw,id=fat-b" \
        -device virtio-blk-device,drive=fat-b,bus=virtio-mmio-bus.5 \
        -drive "if=none,file=$MEDIA_DIR/lore-b.img,format=raw,cache=directsync,id=lore-b" \
        -device virtio-blk-device,drive=lore-b,bus=virtio-mmio-bus.6,write-cache=off
    if [ "$USE_NET_SOCKETPAIR" = "1" ]; then
        exec python3 "$SOCKPAIR_LAUNCHER" "$NET_PEER_SCRIPT" "$@"
    else
        exec "$@"
    fi
}

if [ "$MODE" = "interactive" ]; then
    echo "[3/3] 启动 ScriptOS 交互模式（输入 shutdown 有序关机）..."
    run_qemu
    exit $?
fi

echo "[3/3] 执行 QEMU 端到端功能验收测试..."
INPUT_FIFO="$MEDIA_DIR/in"
mkfifo "$INPUT_FIFO"

QEMU_PID=""
INJECT_PID=""
WATCHDOG_PID=""
NET_PEER_PID=""
cleanup() {
    trap - 0 INT TERM HUP
    for pid in "$NET_PEER_PID" "$WATCHDOG_PID" "$INJECT_PID" "$QEMU_PID"; do
        if [ -n "$pid" ]; then
            kill "$pid" 2>/dev/null || :
            wait "$pid" 2>/dev/null || :
        fi
    done
    rm -rf "$MEDIA_DIR"
}
trap cleanup 0
trap 'exit 1' INT TERM HUP

# 等待提示符就绪后按 5B 小片节奏注入，并在每条命令后同步等待下一个提示符，彻底杜绝 16550A 16B RX FIFO 溢出丢字
send_cmd() {
    python3 - "$1" "$LOG" "${2:-0.4}" "${3:-}" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
cmd_line, log_path, post_wait = sys.argv[1], sys.argv[2], float(sys.argv[3])
switch_prompt = sys.argv[4].encode()
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
s = cmd_line + "\n"
for i in range(0, len(s), 5):
    sys.stdout.write(s[i:i+5])
    sys.stdout.flush()
    time.sleep(0.07)
if not cmd_line.startswith(("shutdown", "poweroff")):
    if switch_prompt:
        prompt = re.escape(switch_prompt) + rb"(?:\[\d+\] )?> "
    else:
        prompt = rb"\[[A-Za-z0-9_-]{1,16}\] /[^>\r\n]*> "
    deadline = time.time() + (45.0 if switch_prompt else 6.0)
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(before_sz)
                tail = ANSI_RE.sub(b"", f.read())
            if re.search(prompt, tail):
                break
        time.sleep(0.05)
    else:
        if switch_prompt:
            raise SystemExit(f"Timed out waiting for {switch_prompt.decode()!r} after {cmd_line!r}")
time.sleep(post_wait)
PY
}

# 发送带实测时延上限的 Ctrl-C (0x03) 交互测试（mode: prompt | child）。
send_ctrl_c() {
    python3 - "$1" "$2" "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
mode, cmd_text, log_path = sys.argv[1], sys.argv[2], sys.argv[3]
s = cmd_text + ("\n" if mode == "child" else "")
for i in range(0, len(s), 5):
    sys.stdout.write(s[i:i+5])
    sys.stdout.flush()
    time.sleep(0.06)
time.sleep(0.45 if mode == "child" else 0.25)
before_intr = os.path.getsize(log_path) if os.path.exists(log_path) else 0
t0 = time.time()
sys.stdout.write("\x03")
sys.stdout.flush()
prompt = rb"\[ws0\] / \[130\] > "
deadline = t0 + 3.0
while time.time() < deadline:
    if os.path.exists(log_path):
        with open(log_path, "rb") as f:
            f.seek(before_intr)
            tail = ANSI_RE.sub(b"", f.read())
        if re.search(prompt, tail):
            dt = time.time() - t0
            print(f"[Ctrl-C:{mode}] interrupted and returned prompt in {dt:.2f}s", file=sys.stderr)
            break
    time.sleep(0.05)
else:
    raise SystemExit(f"Ctrl-C ({mode}) failed to return [ws0] / [130] > within 3.0s for {cmd_text!r}")
time.sleep(0.15)
PY
}

# 启动交互式 `top -d 200`，依次注入 s（pid -> sys）、s（sys -> ipc）、r（强制刷新重绘）、q（退出）并验证恢复主屏与提示符。
send_top_interactive() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
log_path = sys.argv[1]
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
s = "top -d 200\n"
for i in range(0, len(s), 5):
    sys.stdout.write(s[i:i+5])
    sys.stdout.flush()
    time.sleep(0.06)

def wait_for(pattern, start_off, timeout, desc, strip=False):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(start_off)
                tail = f.read()
            if strip:
                tail = ANSI_RE.sub(b"", tail)
            if re.search(pattern, tail, re.S):
                return os.path.getsize(log_path)
        time.sleep(0.05)
    raise SystemExit(f"top interactive timed out waiting for {desc}")

# Wait for alternate screen enter + initial frame footer
off = wait_for(rb"\x1b\[\?1049h\x1b\[\?25l.*q:quit", before_sz, 8.0, "initial live top frame")
# Send 's' -> cycle sort pid -> sys
sys.stdout.write("s")
sys.stdout.flush()
off = wait_for(rb"\[sort: sys\]", off, 5.0, "[sort: sys] after first 's'")
# Send 's' -> cycle sort sys -> ipc
sys.stdout.write("s")
sys.stdout.flush()
off = wait_for(rb"ipc", off, 5.0, "ipc sort update after second 's'")
# Send 'r' -> force immediate full refresh showing full Processes [sort: ipc] + [refreshed]
sys.stdout.write("r")
sys.stdout.flush()
off = wait_for(rb"Processes \[sort: ipc\].*\[refreshed\]", off, 5.0, "Processes [sort: ipc] & [refreshed] after 'r'")
# Send 'q' -> quit cleanly, restore alt screen + cursor, return [ws0] / >
sys.stdout.write("q")
sys.stdout.flush()
wait_for(rb"\x1b\[\?25h\x1b\[\?1049l\x1b\[0m\x1b\[36m\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[32m>\x1b\[0m ", off, 5.0, "terminal restore & [ws0] / > prompt after 'q'")
time.sleep(0.15)
PY
}

# 在全屏 `top -d 500` 运行中等待 0.3s 后发送 Ctrl-C (0x03)，验证立即中断、终端主屏/光标恢复与提示符完好。
send_top_ctrl_c() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
log_path = sys.argv[1]
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
s = "top -d 500\n"
for i in range(0, len(s), 5):
    sys.stdout.write(s[i:i+5])
    sys.stdout.flush()
    time.sleep(0.06)

deadline = time.time() + 8.0
while time.time() < deadline:
    if os.path.exists(log_path):
        with open(log_path, "rb") as f:
            f.seek(before_sz)
            tail = f.read()
        if re.search(rb"\x1b\[\?1049h\x1b\[\?25l.*q:quit", tail, re.S):
            break
    time.sleep(0.05)
else:
    raise SystemExit("top Ctrl-C test timed out waiting for initial live top frame")

time.sleep(0.30)
before_intr = os.path.getsize(log_path) if os.path.exists(log_path) else 0
t0 = time.time()
sys.stdout.write("\x03")
sys.stdout.flush()
pat = rb"\^C\r?\n\x1b\[\?25h\x1b\[\?1049l\x1b\[0m\x1b\[36m\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[31m\[130\] >\x1b\[0m "
deadline = t0 + 3.0
while time.time() < deadline:
    if os.path.exists(log_path):
        with open(log_path, "rb") as f:
            f.seek(before_intr)
            tail = f.read()
        if re.search(pat, tail):
            dt = time.time() - t0
            print(f"[Ctrl-C:top] interrupted and restored alt-screen/cursor in {dt:.2f}s", file=sys.stderr)
            break
    time.sleep(0.05)
else:
    raise SystemExit("Ctrl-C on live top failed to emit terminal restore + [ws0] / [130] > within 3.0s")
time.sleep(0.15)
PY
}

# Batch UX-3: HiveBase 全局 Ctrl-] (0x1D) 热键测试：Ctrl-] l 摘要、Ctrl-] 1 切 ws1、Ctrl-] 0 切回 ws0。
send_hotkey_ctrl_rbrack() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
log_path = sys.argv[1]

def wait_for(pattern, start_off, timeout, desc):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(start_off)
                tail = ANSI_RE.sub(b"", f.read())
            if re.search(pattern, tail, re.S):
                return os.path.getsize(log_path)
        time.sleep(0.05)
    raise SystemExit(f"Ctrl-] hotkey timed out waiting for {desc}")

# 1. Ctrl-] + l -> prints [workspaces] live summary
off = os.path.getsize(log_path) if os.path.exists(log_path) else 0
sys.stdout.write("\x1dl")
sys.stdout.flush()
off = wait_for(rb"\[workspaces\] \*0:ws0\(FG\)", off, 5.0, "[workspaces] *0:ws0(FG)")
time.sleep(0.10)

# 2. Ctrl-] + 1 -> immediately switches foreground to ws 1
sys.stdout.write("\x1d1")
sys.stdout.flush()
off = wait_for(rb"\[ws1\] /[^>\r\n]*> ", off, 8.0, "[ws1] prompt after Ctrl-] 1")
time.sleep(0.15)

# 3. Ctrl-] + 0 -> immediately switches foreground back to ws 0
sys.stdout.write("\x1d0")
sys.stdout.flush()
wait_for(rb"\[ws0\] /[^>\r\n]*> ", off, 8.0, "[ws0] prompt after Ctrl-] 0")
time.sleep(0.15)
PY
}

# Batch UX-3: 交互式 /bin/more 分页器测试（Space 翻页到尾 + q 立即退出）。
send_more_interactive() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
log_path = sys.argv[1]

def send_slow(s):
    for i in range(0, len(s), 5):
        sys.stdout.write(s[i:i+5])
        sys.stdout.flush()
        time.sleep(0.06)

def wait_for(pattern, start_off, timeout, desc):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(start_off)
                tail = ANSI_RE.sub(b"", f.read())
            if re.search(pattern, tail, re.S):
                return os.path.getsize(log_path)
        time.sleep(0.05)
    raise SystemExit(f"more interactive timed out waiting for {desc}")

# 1. more /tmp/long30.txt -> wait for --More-- -> Space -> reaches line 30 and returns to [ws0]
off = os.path.getsize(log_path) if os.path.exists(log_path) else 0
send_slow("more /tmp/long30.txt\n")
off = wait_for(rb"--More--\(\d+%\)", off, 6.0, "--More-- prompt on long30.txt")
sys.stdout.write(" ")
sys.stdout.flush()
off = wait_for(rb"line 30 payload.*\[ws0\] /[^>\r\n]*> ", off, 6.0, "line 30 + [ws0] after Space")
time.sleep(0.15)

# 2. more /tmp/long30.txt -> wait for --More-- -> q -> quits cleanly to [ws0]
send_slow("more /tmp/long30.txt\n")
off = wait_for(rb"--More--\(\d+%\)", off, 6.0, "--More-- prompt before quit")
sys.stdout.write("q")
sys.stdout.flush()
wait_for(rb"\[ws0\] /[^>\r\n]*> ", off, 6.0, "[ws0] prompt after 'q'")
time.sleep(0.15)
PY
}

# Batch UX-3: 交互式 /bin/edit 全屏编辑器测试（编辑保存 + 只读文件 EROFS 保护）。
send_edit_interactive() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
log_path = sys.argv[1]

def send_slow(s):
    for i in range(0, len(s), 4):
        sys.stdout.write(s[i:i+4])
        sys.stdout.flush()
        time.sleep(0.06)

def wait_for(pattern, start_off, timeout, desc, strip=False):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(start_off)
                tail = f.read()
            if strip:
                tail = ANSI_RE.sub(b"", tail)
            if re.search(pattern, tail, re.S):
                return os.path.getsize(log_path)
        time.sleep(0.05)
    raise SystemExit(f"edit interactive timed out waiting for {desc}")

# 1. Create /tmp/edited.txt, type "hello editor\rline two", Ctrl-S save, Ctrl-Q quit
off = os.path.getsize(log_path) if os.path.exists(log_path) else 0
send_slow("edit /tmp/edited.txt\n")
off = wait_for(rb"\x1b\[\?1049h.*edit: /tmp/edited\.txt", off, 8.0, "edit alt-screen header")
send_slow("hello editor\rline two")
time.sleep(0.25)
sys.stdout.write("\x13")
sys.stdout.flush()
off = wait_for(rb"Saved 21 bytes", off, 6.0, "Saved 21 bytes after Ctrl-S", strip=True)
sys.stdout.write("\x11")
sys.stdout.flush()
off = wait_for(rb"\x1b\[\?25h\x1b\[\?1049l\x1b\[0m.*\[ws0\]", off, 6.0, "alt-screen exit + [ws0] after Ctrl-Q")
time.sleep(0.15)

# 2. Read-only protection on /trash/ws-seed/data/seed/cfg.txt: Ctrl-S -> read-only file system -> Ctrl-Q
send_slow("edit /trash/ws-seed/data/seed/cfg.txt\n")
off = wait_for(rb"\x1b\[\?1049h.*seed-v1", off, 8.0, "edit read-only seed-v1 load")
sys.stdout.write("\x13")
sys.stdout.flush()
off = wait_for(rb"read-only file system", off, 6.0, "read-only file system feedback after Ctrl-S", strip=True)
sys.stdout.write("\x11")
sys.stdout.flush()
wait_for(rb"\x1b\[\?25h\x1b\[\?1049l\x1b\[0m.*\[ws0\]", off, 6.0, "clean exit from read-only edit")
time.sleep(0.15)
PY
}

# 终端大块多行与超长单行无人工限速突发粘贴回归测试（单次 >5400B 零 sleep 写入，覆盖 4KiB RX 环 + 16550A/PLIC 硬件反压、Bracketed Paste、CRLF 与 # 注释）。
send_paste_burst() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
log_path = sys.argv[1]
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0

long_body = ("0123456789abcdef" * 21) + "END!"  # 340 bytes (> old 256B LINE_CAP)
pad_comments = "".join(
    f"# burst-pad-{i:02d}: don't drop bytes under 16550A FIFO + PLIC IRQ 10 hardware backpressure ({'x' * 72})\r\n"
    for i in range(36)
)
payload = (
    "\x1b[?2004h\x1b[200~"
    "echo paste-burst-begin\r\n"
    "# Leading comment with apostrophe: don't trigger unclosed quote!\r\n"
    "mkdir /tmp/pdemo && mkdir /tmp/pdemo/sub\r\n"
    'write /tmp/pdemo/shot.txt "42 alpha | -7 beta | 42 alpha | 100 KernelThread | 7 gamma" # inline don\'t break\n'
    f'write /tmp/pdemo/long.txt "{long_body}"\r\n'
    + pad_comments +
    'echo "42 alpha" > /tmp/pdemo/lines.txt\r\n'
    'echo "-7 beta" >> /tmp/pdemo/lines.txt\n'
    'echo "42 alpha" >> /tmp/pdemo/lines.txt\r\n'
    'echo "100 KernelThread" >> /tmp/pdemo/lines.txt\n'
    "wc -c /tmp/pdemo/shot.txt\n"
    "wc -c /tmp/pdemo/long.txt\r\n"
    "sort -nu -j 4 /tmp/pdemo/lines.txt\n"
    "grep -ni -j 2 kernel /tmp/pdemo/lines.txt\r\n"
    "rm -r /tmp/pdemo\n"
    "echo paste-burst-end\x1b[201~\x1b[?2004l\r\n"
).encode("ascii")
assert len(payload) > 5400, f"expected >5400B burst to exercise 4KiB ring backpressure, got {len(payload)}"

# Zero time.sleep: push the entire >5.4 KiB burst into QEMU stdin FIFO as fast as the OS pipe accepts!
fd = sys.stdout.fileno()
view = memoryview(payload)
written = 0
while written < len(payload):
    written += os.write(fd, view[written:])

deadline = time.time() + 25.0
while time.time() < deadline:
    if os.path.exists(log_path):
        with open(log_path, "rb") as f:
            f.seek(before_sz)
            tail = ANSI_RE.sub(b"", f.read()).replace(b"\r", b"")
        if re.search(rb"^paste-burst-end\n\[ws0\] / > ", tail, re.M):
            break
    time.sleep(0.05)
else:
    with open(log_path, "rb") as f:
        f.seek(before_sz)
        tail = ANSI_RE.sub(b"", f.read()).decode("utf-8", "replace")
    raise SystemExit(f"Unthrottled {len(payload)}B paste burst timed out waiting for paste-burst-end:\n{tail[-1600:]}")
time.sleep(0.15)
PY
}

inject_regression() {
    # Batch UX-1: fresh boot dmesg + clean echo/-n + multi-column colored ls + red exit badge
    send_cmd "echo ux1-begin" 0.1 "[ws0] / "
    send_cmd "dmesg" 0.2 "[ws0] / "
    send_cmd "dmesg -c" 0.2 "[ws0] / "
    send_cmd "dmesg" 0.1 "[ws0] / "
    send_cmd "dmesg --help" 0.1 "[ws0] / "
    send_cmd "echo -n abc | wc -c" 0.1 "[ws0] / "
    send_cmd 'echo "hello world" > /tmp/echo-cfg.txt' 0.1 "[ws0] / "
    send_cmd "cat /tmp/echo-cfg.txt" 0.1 "[ws0] / "
    send_cmd "wc -c /tmp/echo-cfg.txt" 0.1 "[ws0] / "
    send_cmd "rm /tmp/echo-cfg.txt" 0.1 "[ws0] / "
    send_cmd "ls /" 0.1 "[ws0] / "
    send_cmd "ls /bin" 0.1 "[ws0] / "
    send_cmd "ls /bin | wc -l" 0.1 "[ws0] / "
    send_cmd "ls /bin > /tmp/ls-pipe.txt" 0.1 "[ws0] / "
    send_cmd "wc -l /tmp/ls-pipe.txt" 0.1 "[ws0] / "
    send_cmd "wc -c /tmp/ls-pipe.txt" 0.1 "[ws0] / "
    send_cmd "rm /tmp/ls-pipe.txt" 0.1 "[ws0] / "
    send_cmd "ls -1 /bin | wc -l" 0.1 "[ws0] / "
    send_cmd "test 1 = 2" 0.1 "[ws0] / "
    send_cmd "echo ux1-badge-recovered" 0.1 "[ws0] / "
    send_cmd "echo ux1-end" 0.1 "[ws0] / "
    send_cmd "echo sos-ready" 0.1
    send_cmd 'echo boot-a-$INIT' 0.1
    send_cmd 'export INIT=changed' 0.1
    send_cmd "cd data/" 0.1 "[ws0] /data "
    send_cmd "pwd" 0.1 "[ws0] /data "
    send_cmd "cd .." 0.1 "[ws0] / "
    send_cmd "pwd" 0.1 "[ws0] / "
    send_cmd "ls data/" 0.1 "[ws0] / "
    send_cmd "test -d data/ && echo test-data-dir-ok" 0.1 "[ws0] / "
    send_cmd "ps" 0.1
    send_cmd "ps ipc" 0.1
    send_cmd "call blk size 0" 0.1
    send_cmd "call reg look vfs" 0.1
    send_cmd "alias blocks blk size" 0.1
    send_cmd "/mnt/disk/calls.sos" 0.1 "[ws0] / "
    send_cmd "blocks vfs" 0.1
    send_cmd "write /bin/echo tamper" 0.1
    send_cmd "write /data/draft.txt uncommitted" 0.1
    send_cmd "lore discard" 0.1
    send_cmd "cat /data/draft.txt" 0.1
    send_cmd "write /note.txt layerfs-ok" 0.1
    send_cmd "snapshot s1" 0.1
    send_cmd "write /data/merge.txt merged-via-lww" 0.1
    send_cmd "lore commit" 0.1
    send_cmd "lore checkout main" 0.1
    send_cmd "lore merge s1" 0.1
    send_cmd "cat /data/merge.txt" 0.1
    send_cmd "rollback s1" 0.1
    send_cmd "rollback main" 0.1
    send_cmd "write /safe/key.txt denied" 0.1
    send_cmd "caps grant-safe 8000" 0.1
    send_cmd "write /safe/key.txt safe-granted-ok" 0.1
    send_cmd "cat /safe/key.txt" 0.1
    send_cmd "caps revoke-safe" 0.1
    send_cmd "run /safe/key.txt" 0.1
    send_cmd "caps check-handle" 0.1
    send_cmd "caps probe-mmio || echo mmio-fault-ok" 0.1
    send_cmd "caps probe-ramdisk || echo ramdisk-fault-ok" 0.1
    send_cmd "cat /mnt/disk/README.TXT" 0.1
    send_cmd "caps" 0.1
    send_cmd "blktest" 0.1
    send_cmd "run hello" 0.1
    send_cmd "run /mnt/disk/pie_demo.elf hello-wx" 0.1
    send_cmd "run /mnt/disk/pie_demo.elf wx-fault" 0.1
    send_cmd "run /mnt/disk/pie_demo.elf guard-fault" 0.1
    send_cmd "run /mnt/disk/demo.wasm" 0.1
    send_cmd "/mnt/disk/sdk.elf && echo sdk-elf-returned" 0.1
    send_cmd "/mnt/disk/sdk.wasm && echo sdk-wasm-returned" 0.1
    send_cmd "/mnt/disk/context.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/utils.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/echo.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/wc.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/packages.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/graphs.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/spaces-a.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/readers.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/textops.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/fileutils.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/status.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/capture.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/stdin.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/fileop.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/caps-s2.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/runtime-24a.sos" 0.1 "[ws0] / "
    send_cmd "write /tmp/echo invalid-image" 0.1
    send_cmd "export PATH=/tmp:/mnt/disk:/bin" 0.1
    send_cmd "cat plain-arg" 0.1
    send_cmd "echo shadow-fallback" 0.1
    send_cmd "run echo sealed after shadow" 0.1
    send_cmd "/bin/echo after-failure" 0.1
    send_cmd "/mnt/disk/pie_demo.elf abs-pie" 0.1
    send_cmd "cd /mnt/disk" 0.1
    send_cmd "./demo.wasm" 0.1
    send_cmd '/mnt/disk/flow.sos || echo script-failed' 0.1 "[ws0] / "
    send_cmd 'echo session-$CHILD' 0.1
    send_cmd "cd /" 0.1
    send_cmd "export PATH=/bin" 0.1
    send_cmd "netstat" 0.1
    send_cmd "run net" 0.1
    send_cmd "run crash" 0.1
    send_cmd "ws list" 0.1 "[ws0] / "
    send_cmd "ws create --compute" 0.2
    send_cmd "ws switch 2 || echo switch-compute-denied" 0.1 "[ws0] / "
    send_cmd "ws status 2" 0.1
    send_cmd "ws send 2 ping4" 0.4
    send_cmd "ws recv" 0.1
    send_cmd "ws grow 2 2" 0.1
    send_cmd "ws shrink 2 1" 0.1
    send_cmd "ws destroy 2" 0.1
    send_cmd "ws create" 0.2 "[ws0] / "
    send_cmd "ws send 1 wsA-to-wsB" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.1 "[ws1] /tmp "
    send_cmd "ws recv" 0.1 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/frame-a.sos" 0.1 "[ws0] / "
    send_cmd "caps grant-pkg-safe vault 30000" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/frame-b.sos" 0.1 "[ws1] /tmp "
    send_cmd 'cmp /pkg/sum /mnt/disk/checksum.wasm && echo b-wasm-ok' 0.1 "[ws1] /tmp "
    send_cmd '/pkg/sum' 0.1 "[ws1] /tmp "
    send_cmd 'caps grant-path /mnt/disk r' 0.1 "[ws1] /tmp "
    send_cmd 'run /pkg/count -c /mnt/disk/frame.bin' 0.1 "[ws1] /tmp "
    send_cmd 'caps revoke-path /mnt/disk r' 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/spaces-b.sos" 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/pkg-ws1.sos" 0.1 "[ws1] /tmp "
    # Pre-seed ws 1 main branch for Round 2B-2 live cross-VM sync before save-b snapshots main/keep
    send_cmd "mkdir /data/cache" 0.1 "[ws1] /tmp "
    send_cmd "write /data/from-ws1.txt live-ws1-to-ws0" 0.1 "[ws1] /tmp "
    send_cmd "write /data/cache/local-ws1.tmp never-sync" 0.1 "[ws1] /tmp "
    send_cmd "lore sync mark /data/cache local-only" 0.1 "[ws1] /tmp "
    send_cmd "lore commit" 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/save-b.sos" 0.1 "[ws1] /tmp "
    send_cmd 'echo boot-b-$INIT' 0.1
    send_cmd "ws switch 0" 0.1 "[ws0] / "
    send_cmd "cmp /pkg/sum /mnt/disk/checksum.elf && echo a-elf-ok" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/spaces-back.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/frame-back.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/pkg-p2p4.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/ws-lifecycle.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/sync-d2d3.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/top-wasi.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/save-a.sos" 0.1 "[ws0] / "
    send_cmd 'echo resumed-a-$INIT' 0.1
    # Phase 2.1a W4: Background Non-Daemon Freeze / Thaw / Daemon 端到端验收
    send_cmd "echo w4-begin" 0.1 "[ws0] / "
    send_cmd "ws freeze 0 || echo freeze-fg-denied" 0.1 "[ws0] / "
    send_cmd "ws status 1" 0.1 "[ws0] / "
    send_cmd "ws list" 0.1 "[ws0] / "
    send_cmd "ws chan 0" 0.1 "[ws0] / "
    send_cmd "ws chan 1" 0.1 "[ws0] / "
    send_cmd "sleep 5" 0.1 "[ws0] / "
    send_cmd "echo w4-check" 0.1 "[ws0] / "
    send_cmd "ls /tmp" 0.1 "[ws0] / "
    send_cmd "ws chan 0" 0.1 "[ws0] / "
    send_cmd "ws chan 1" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.1 "[ws1] /tmp "
    send_cmd "ws status 1" 0.1 "[ws1] /tmp "
    send_cmd "ws status 0" 0.1 "[ws1] /tmp "
    send_cmd "ws daemon 1 on" 0.1 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.1 "[ws0] / "
    send_cmd "ws status 1" 0.1 "[ws0] / "
    send_cmd "ws daemon 1 off" 0.1 "[ws0] / "
    send_cmd "ws freeze 1" 0.1 "[ws0] / "
    send_cmd "ws status 1" 0.1 "[ws0] / "
    send_cmd "ws create --compute" 0.2 "[ws0] / "
    send_cmd "ws send 2 ping4" 0.3 "[ws0] / "
    send_cmd "ws recv" 0.1 "[ws0] / "
    send_cmd "ws freeze 2" 0.1 "[ws0] / "
    send_cmd "ws status 2" 0.1 "[ws0] / "
    send_cmd "ws chan 2" 0.1 "[ws0] / "
    send_cmd "ws send 2 held5" 0.1 "[ws0] / "
    send_cmd "sleep 5" 0.1 "[ws0] / "
    send_cmd "ws recv" 0.1 "[ws0] / "
    send_cmd "ws chan 2" 0.1 "[ws0] / "
    send_cmd "ws thaw 2" 0.2 "[ws0] / "
    send_cmd "ws status 2" 0.1 "[ws0] / "
    send_cmd "ws recv" 0.1 "[ws0] / "
    send_cmd "ws send 2 thaw1" 0.3 "[ws0] / "
    send_cmd "ws recv" 0.1 "[ws0] / "
    send_cmd "ws destroy 2" 0.1 "[ws0] / "
    send_cmd "echo w4-end" 0.1 "[ws0] / "
    # First-class interactive ws 2 + daemon prompt redraw + unified 80-col CLI help E2E
    send_cmd "echo ws-cli-begin" 0.1 "[ws0] / "
    send_cmd "help" 0.1 "[ws0] / "
    send_cmd "ws --help && lore --help && caps --help && top --help && ps --help && pkg --help && run --help && dmesg --help && echo all-helps-ok" 0.2 "[ws0] / "
    send_cmd "ws create" 0.3 "[ws0] / "
    send_cmd "ws list" 0.1 "[ws0] / "
    send_cmd "ws switch 2" 0.2 "[ws2] / "
    send_cmd "ls" 0.1 "[ws2] / "
    send_cmd "ls /mnt/disk || echo ws2-no-disk-ok" 0.1 "[ws2] / "
    send_cmd "df" 0.1 "[ws2] / "
    send_cmd "write /data/ws2.txt hello-from-ws2" 0.1 "[ws2] / "
    send_cmd "cat /data/ws2.txt" 0.1 "[ws2] / "
    send_cmd "lore commit" 0.2 "[ws2] / "
    send_cmd "blktest" 0.2 "[ws2] / "
    send_cmd "ws switch 0" 0.2 "[ws0] / "
    send_cmd "ws status 2" 0.1 "[ws0] / "
    send_cmd "ws daemon 0 on" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "ws status 0" 0.1 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.2 "[ws0] / "
    send_cmd "echo daemon-redraw-ok" 0.1 "[ws0] / "
    send_cmd "ws daemon 0 off" 0.1 "[ws0] / "
    send_cmd "ws destroy 2" 0.2 "[ws0] / "
    send_cmd "ws status 2 || echo ws2-reclaimed-ok" 0.1 "[ws0] / "
    send_cmd "echo ws-cli-end" 0.1 "[ws0] / "
    # Round 1 High-Impact Interactive UX Polish E2E:
    # 16 KiB stdout pipe, quoted args, unified -h/--help, per-ws VCon + ws logs, global Ctrl-C
    send_cmd "echo ux-r1-begin" 0.1 "[ws0] / "
    send_cmd "ls -l /bin | wc -l" 0.1 "[ws0] / "
    send_cmd "top -b | wc -l" 0.1 "[ws0] / "
    send_cmd 'write /tmp/quoted.txt "hello   world"' 0.1 "[ws0] / "
    send_cmd "wc -c /tmp/quoted.txt" 0.1 "[ws0] / "
    send_cmd 'grep "hello   world" /tmp/quoted.txt' 0.1 "[ws0] / "
    send_cmd 'echo "hello   world"' 0.1 "[ws0] / "
    send_cmd "echo 'a | b'" 0.1 "[ws0] / "
    send_cmd 'test -z "" && echo empty-quote-ok' 0.1 "[ws0] / "
    send_cmd 'echo "unclosed' 0.1 "[ws0] / "
    send_cmd "rm /tmp/quoted.txt" 0.1 "[ws0] / "
    send_cmd "ls --help && grep --help && wc --help && cat --help && echo --help && pwd --help && echo file-helps-ok" 0.2 "[ws0] / "
    send_cmd "ws daemon 1 on" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "ws switch 0 && echo bg-from-ws1" 0.2 "[ws0] / "
    send_cmd "sleep 1" 0.1 "[ws0] / "
    send_cmd "echo fg-clean-marker" 0.1 "[ws0] / "
    send_cmd "ws logs 1" 0.1 "[ws0] / "
    send_cmd "ws logs 1 --clear" 0.1 "[ws0] / "
    send_cmd "ws logs 1" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "ws switch 0 && echo bg-flush-ws1" 0.2 "[ws0] / "
    send_cmd "sleep 1" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.2 "[ws0] / "
    send_cmd "ws daemon 1 off" 0.1 "[ws0] / "
    send_cmd "ws freeze 1" 0.1 "[ws0] / "
    send_ctrl_c prompt "echo prompt-abort-nope"
    send_ctrl_c child "sleep 30"
    send_cmd "ps" 0.1 "[ws0] / "
    send_cmd "echo after-ctrl-c-ok" 0.1 "[ws0] / "
    send_cmd "echo ux-r1-end" 0.1 "[ws0] / "
    # Round 2A: Shell Essentials ($?/$VAR, history, 4-stage pipeline, >>, ;) & Interactive /bin/top
    send_cmd "echo r2a-begin" 0.1 "[ws0] / "
    send_cmd 'export TAG=scriptos ; echo "$TAG" $?' 0.1 "[ws0] / "
    send_cmd "echo '\$TAG \$?'" 0.1 "[ws0] / "
    send_cmd "history" 0.1 "[ws0] / "
    send_cmd "history -c" 0.1 "[ws0] / "
    send_cmd "cat /mnt/disk/textops.txt | grep a | sort | uniq" 0.1 "[ws0] / "
    send_cmd "echo first > /tmp/append.txt ; echo second >> /tmp/append.txt ; wc -l /tmp/append.txt" 0.1 "[ws0] / "
    send_cmd "test -f /tmp/no-such-file ; echo after-semi \$?" 0.1 "[ws0] / "
    send_top_interactive
    send_cmd "echo top-exit \$?" 0.1 "[ws0] / "
    send_top_ctrl_c
    send_cmd "echo top-ctrlc-exit \$?" 0.1 "[ws0] / "
    send_cmd "ps" 0.1 "[ws0] / "
    send_cmd "rm /tmp/append.txt ; unset TAG" 0.1 "[ws0] / "
    send_cmd "echo r2a-end" 0.1 "[ws0] / "
    # Round 2B-2: Live Two-VM ws 1 -> ws 0 32B Mailbox Incremental CAS Sync
    send_cmd "echo r2b2-begin" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "cp /mnt/disk/serve-ws1.sos /tmp/serve.sos" 0.1 "[ws1] /tmp "
    send_cmd "/tmp/serve.sos" 0.2 "[ws0] / "
    send_cmd "lore sync pull-ws 1 shadow/ws1" 0.2 "[ws0] / "
    send_cmd "cat /shadow/ws1/data/from-ws1.txt" 0.1 "[ws0] / "
    send_cmd "test -f /shadow/ws1/data/cache/local-ws1.tmp || echo ws1-local-excluded" 0.1 "[ws0] / "
    send_cmd "write /shadow/ws1/data/deny.txt no || echo ws1-shadow-ro" 0.2 "[ws0] / "
    send_cmd "ws logs 1" 0.1 "[ws0] / "
    send_cmd "ws daemon 1 off" 0.1 "[ws0] / "
    send_cmd "ws freeze 1" 0.1 "[ws0] / "
    send_cmd "echo r2b2-end" 0.1 "[ws0] / "
    # Round 2B-1 (pre-reboot): S2 Policy & Custom CAP Template Cold-Reboot Persistence
    send_cmd "echo r2b1-begin" 0.1 "[ws0] / "
    send_cmd "cp /mnt/disk/persist-t.cap /tmp/persist-t.cap" 0.1 "[ws0] / "
    send_cmd "caps template load /tmp/persist-t.cap" 0.1 "[ws0] / "
    send_cmd "caps system set-max-safe-ttl 25000" 0.1 "[ws0] / "
    send_cmd "caps system set-experimental on" 0.1 "[ws0] / "
    send_cmd "echo r2b1-end" 0.1 "[ws0] / "
    # Unthrottled >5.4 KiB Bracketed Paste + CRLF + `#` comments + >340B single-line & multi-line burst E2E
    send_paste_burst
    # Batch UX-2: df / which / free / uptime / uname, cd / cd -, alias / unalias & /mnt/disk/.history persistence
    send_cmd "echo ux2-begin" 0.1 "[ws0] / "
    send_cmd "df" 0.1 "[ws0] / "
    send_cmd "df | grep /pkg" 0.1 "[ws0] / "
    send_cmd "df --help" 0.1 "[ws0] / "
    send_cmd 'which cd ls sum @3/community/sum /pkg/@2/sum nope || echo which-exit-$?' 0.1 "[ws0] / "
    send_cmd "which cd ls sum @3/community/sum && echo which-ok" 0.1 "[ws0] / "
    send_cmd "which --help" 0.1 "[ws0] / "
    send_cmd "free" 0.1 "[ws0] / "
    send_cmd "free | wc -l" 0.1 "[ws0] / "
    send_cmd "free --help" 0.1 "[ws0] / "
    send_cmd "uptime" 0.1 "[ws0] / "
    send_cmd "uptime | wc -l" 0.1 "[ws0] / "
    send_cmd "uptime --help" 0.1 "[ws0] / "
    send_cmd "uname" 0.1 "[ws0] / "
    send_cmd "uname -s" 0.1 "[ws0] / "
    send_cmd "uname -r" 0.1 "[ws0] / "
    send_cmd "uname -m" 0.1 "[ws0] / "
    send_cmd "uname -a" 0.1 "[ws0] / "
    send_cmd "uname -z || echo uname-bad-flag" 0.1 "[ws0] / "
    send_cmd "uname --help" 0.1 "[ws0] / "
    send_cmd "cd" 0.1 "[ws0] /data "
    send_cmd "pwd" 0.1 "[ws0] /data "
    send_cmd "cd /tmp" 0.1 "[ws0] /tmp "
    send_cmd "cd -" 0.1 "[ws0] /data "
    send_cmd "pwd" 0.1 "[ws0] /data "
    send_cmd "cd /" 0.1 "[ws0] / "
    send_cmd "alias" 0.1 "[ws0] / "
    send_cmd "alias bsize blk size" 0.1 "[ws0] / "
    send_cmd "alias" 0.1 "[ws0] / "
    send_cmd "bsize 0" 0.1 "[ws0] / "
    send_cmd "unalias bsize" 0.1 "[ws0] / "
    send_cmd "unalias nope || echo unalias-miss-ok" 0.1 "[ws0] / "
    send_cmd "unalias -a" 0.1 "[ws0] / "
    send_cmd "alias" 0.1 "[ws0] / "
    send_cmd "echo hist-persist-marker" 0.1 "[ws0] / "
    send_cmd "history -w" 0.1 "[ws0] / "
    send_cmd "echo ux2-end" 0.1 "[ws0] / "
    # Batch UX-3: Workspace naming, Ctrl-] global hotkeys, /bin/more pager & /bin/edit full-screen editor
    send_cmd "echo ux3-begin" 0.1 "[ws0] / "
    send_cmd "ws create dev" 0.3 "[ws0] / "
    send_cmd "ws list" 0.1 "[ws0] / "
    send_cmd "ws switch dev" 0.2 "[dev] / "
    send_cmd "ws rename dev lab" 0.1 "[lab] / "
    send_cmd "ws switch 0" 0.2 "[ws0] / "
    send_cmd "ws destroy lab" 0.2 "[ws0] / "
    send_hotkey_ctrl_rbrack
    send_cmd "more --help" 0.1 "[ws0] / "
    send_cmd "ls /bin | more | wc -l" 0.1 "[ws0] / "
    send_cmd "cp /mnt/disk/long30.txt /tmp/long30.txt" 0.1 "[ws0] / "
    send_more_interactive
    send_cmd "rm /tmp/long30.txt" 0.1 "[ws0] / "
    send_cmd "edit --help" 0.1 "[ws0] / "
    send_edit_interactive
    send_cmd "cat /tmp/edited.txt" 0.1 "[ws0] / "
    send_cmd "rm /tmp/edited.txt" 0.1 "[ws0] / "
    send_cmd "echo ux3-end" 0.1 "[ws0] / "
    # Foundation 1 & 2 E2E: 4-Core Attention SMP (ws attention / sched_info) + Live lore gc Dual-Arena Compaction
    send_cmd "/mnt/disk/smp-gc.sos" 0.2 "[ws0] / "
    # Foundation 3 & 4 E2E: MAX_PROCS=32, Attention Scheduler, Streaming Pipes, Background Jobs/fg/kill & PLIC UART0 RX IRQs
    send_cmd "/mnt/disk/f3-f4.sos" 0.2 "[ws0] / "
    send_cmd "sleep 1" 0.1 "[ws0] / "
    send_cmd "ws irqs" 0.1 "[ws0] / "
    send_cmd "echo f3-f4-end" 0.1 "[ws0] / "
    # Foundation 5 E2E: 4 KiB W^X PIE Services, Unified service-mm + Online Interactive ws grow/shrink, & Service Supervision Tree
    send_cmd "/mnt/disk/f5.sos" 0.3 "[ws0] / "
    # ADR-T1 3-Tier Versioned Env + VirtIO/Simulated Network Micro-Stack & Tools E2E
    send_cmd "/mnt/disk/env-net.sos" 0.3 "[ws0] / "
    # ADR-T6 Reentrant Multi-Session Shell & /bin/shutdown + ADR-T9 FDT/PLIC User-Space IRQs & /bin/lsdev E2E
    send_cmd "/mnt/disk/t6-t9.sos" 0.3 "[ws0] / "
    send_cmd "/mnt/disk/t2-t3-t8.sos" 0.3 "[ws0] / "
    send_cmd "ws switch 1" 0.2 "[ws1] /tmp "
    send_cmd "/mnt/disk/t8-ws1.sos" 0.2 "[ws1] /tmp "
    send_cmd "echo ws1-poweroff-hist-saved" 0.1 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.2 "[ws0] / "
    send_cmd "/mnt/disk/track12-boot1.sos" 0.5 "[ws0] / "
    send_cmd "/mnt/disk/e2-qbox-boot1.sos" 0.8 "[ws0] / "
    send_cmd "/mnt/disk/mt-apps.sos" 1.0 "[ws0] / "
    send_cmd "shell" 0.1 "[ws0] / "
    send_cmd "echo interactive-subshell-ok" 0.1 "[ws0] / "
    send_cmd "exit" 0.1 "[ws0] / "
    send_cmd "echo back-in-parent-shell-ok" 0.1 "[ws0] / "
    send_cmd "exit" 0.2 "[ws0] / "
    send_cmd "echo top-shell-respawned-ok" 0.1 "[ws0] / "
    send_cmd "ws create" 0.3 "[ws0] / "
    send_cmd "shutdown -P now" 0.2
}

inject_recovery() {
    send_cmd "/mnt/disk/read-a.sos" 0.1 "[ws0] / "
    send_cmd "ws send 1 wake" 0.1 "[ws0] / "
    send_cmd "ws switch 1" 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/read-b.sos" 0.1 "[ws1] /tmp "
    send_cmd "/mnt/disk/t8-ws1-reboot.sos" 0.1 "[ws1] /tmp "
    send_cmd "echo pwr-ws1-rb-begin" 0.1 "[ws1] /tmp "
    send_cmd "history" 0.1 "[ws1] /tmp "
    send_cmd "echo pwr-ws1-rb-end" 0.1 "[ws1] /tmp "
    send_cmd "ws switch 0" 0.1 "[ws0] / "
    send_cmd "echo ux2-reboot-begin" 0.1 "[ws0] / "
    send_cmd "history" 0.1 "[ws0] / "
    send_cmd "echo ux2-reboot-end" 0.1 "[ws0] / "
    send_cmd "cat /mnt/disk/slot.txt" 0.1 "[ws0] / "
    send_cmd "cat /data/reboot.txt" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/trash-reboot.sos" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/sync-reboot.sos" 0.1 "[ws0] / "
    send_cmd "echo r2b1-reboot-begin" 0.1 "[ws0] / "
    send_cmd "caps system status" 0.1 "[ws0] / "
    send_cmd "caps template list" 0.1 "[ws0] / "
    send_cmd "call blk xdbg 1" 0.1 "[ws0] / "
    send_cmd "echo r2b1-reboot-end" 0.1 "[ws0] / "
    send_cmd "/mnt/disk/expand-reboot.sos" 0.2 "[ws0] / "
    send_cmd "/mnt/disk/env-net-reboot.sos" 0.2 "[ws0] / "
    send_cmd "/mnt/disk/vfs-decouple.sos" 0.3 "[ws0] / "
    send_cmd "/mnt/disk/track12-boot2.sos" 0.4 "[ws0] / "
    send_cmd "/mnt/disk/e2-qbox-boot2.sos" 0.4 "[ws0] / "
    send_cmd "lsdev" 0.1 "[ws0] / "
    send_cmd "sleep 30 &" 0.1 "[ws0] / "
    send_cmd "poweroff" 0.1
}

NET_PEER_SCRIPT="$MEDIA_DIR/net_peer.py"
cat > "$NET_PEER_SCRIPT" <<'PYNETPEER'
import socket, struct, sys, time

port = int(sys.argv[1])
inherited_fd = int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2] else -1
PEER_MAC = bytes([0x52, 0x55, 0x0A, 0x00, 0x02, 0x02])
PEER_IPS = {
    bytes([10, 0, 2, 2]),
    bytes([10, 0, 2, 3]),
    bytes([10, 0, 2, 100]),
}
DNS_A = {
    "example.sos": bytes([10, 0, 2, 100]),
    "gateway.sos": bytes([10, 0, 2, 2]),
    "dns.sos": bytes([10, 0, 2, 3]),
}

def csum(data: bytes) -> int:
    if len(data) & 1:
        data += b"\x00"
    s = sum(struct.unpack(f">{len(data)//2}H", data))
    while s >> 16:
        s = (s & 0xFFFF) + (s >> 16)
    return (~s) & 0xFFFF

def wrap_eth_ipv4(dst_mac: bytes, src_ip: bytes, dst_ip: bytes, proto: int, payload: bytes, ident: int = 1) -> bytes:
    total = 20 + len(payload)
    hdr = bytearray(struct.pack(">BBHHHBBH4s4s", 0x45, 0, total, ident & 0xFFFF, 0x4000, 64, proto, 0, src_ip, dst_ip))
    struct.pack_into(">H", hdr, 10, csum(bytes(hdr)))
    frame = dst_mac + PEER_MAC + b"\x08\x00" + bytes(hdr) + payload
    if len(frame) < 60:
        frame += b"\x00" * (60 - len(frame))
    return frame

def wrap_tcp(dst_mac: bytes, src_ip: bytes, dst_ip: bytes, sport: int, dport: int, seq: int, ack: int, flags: int, body: bytes = b"") -> bytes:
    off_flags = (5 << 12) | (flags & 0x3F)
    hdr = bytearray(struct.pack(">HHIIHHH", sport, dport, seq & 0xFFFFFFFF, ack & 0xFFFFFFFF, off_flags, 16384, 0) + b"\x00\x00")
    pseudo = struct.pack(">4s4sBBH", src_ip, dst_ip, 0, 6, len(hdr) + len(body))
    struct.pack_into(">H", hdr, 16, csum(pseudo + bytes(hdr) + body))
    return wrap_eth_ipv4(dst_mac, src_ip, dst_ip, 6, bytes(hdr) + body)

def recv_exact(sock: socket.socket, n: int) -> bytes:
    out = bytearray()
    while len(out) < n:
        chunk = sock.recv(n - len(out))
        if not chunk:
            return b""
        out.extend(chunk)
    return bytes(out)

def send_frame(sock: socket.socket, frame: bytes) -> None:
    sock.sendall(struct.pack(">I", len(frame)) + frame)

def parse_qname(msg: bytes, off: int):
    labels = []
    while off < len(msg):
        ln = msg[off]
        off += 1
        if ln == 0:
            return ".".join(labels).lower(), off
        if ln > 63 or off + ln > len(msg):
            return None, off
        labels.append(msg[off:off+ln].decode("ascii", "replace"))
        off += ln
    return None, off

def encode_name(name: str) -> bytes:
    return b"".join(bytes([len(p)]) + p.encode("ascii") for p in name.split(".") if p) + b"\x00"

sock = None
if inherited_fd >= 0:
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM, fileno=inherited_fd)
    sock.settimeout(None)
else:
    deadline = time.time() + 30.0
    while time.time() < deadline:
        try:
            s = socket.create_connection(("127.0.0.1", port), timeout=1.0)
            s.settimeout(None)
            sock = s
            break
        except OSError:
            time.sleep(0.05)
if sock is None:
    sys.exit(0)

tcp_sessions = {}
ident_seq = 100
try:
    while True:
        hdr = recv_exact(sock, 4)
        if not hdr:
            break
        (flen,) = struct.unpack(">I", hdr)
        if flen == 0 or flen > 4096:
            break
        frame = recv_exact(sock, flen)
        if len(frame) < 14:
            continue
        guest_mac = frame[6:12]
        etype = struct.unpack_from(">H", frame, 12)[0]
        if etype == 0x0806 and len(frame) >= 42:  # ARP
            oper = struct.unpack_from(">H", frame, 20)[0]
            sha, spa, tpa = frame[22:28], frame[28:32], frame[38:42]
            if oper == 1 and tpa in PEER_IPS:
                arp = struct.pack(">HHBBH", 1, 0x0800, 6, 4, 2) + PEER_MAC + tpa + sha + spa
                rep = sha + PEER_MAC + b"\x08\x06" + arp
                if len(rep) < 60:
                    rep += b"\x00" * (60 - len(rep))
                send_frame(sock, rep)
        elif etype == 0x0800 and len(frame) >= 34:  # IPv4
            ip = frame[14:]
            ihl = (ip[0] & 0x0F) * 4
            tlen = struct.unpack_from(">H", ip, 2)[0]
            if ihl < 20 or len(ip) < tlen:
                continue
            proto = ip[9]
            src_ip, dst_ip = ip[12:16], ip[16:20]
            if dst_ip not in PEER_IPS:
                continue
            pay = ip[ihl:tlen]
            ident_seq += 1
            if proto == 1 and len(pay) >= 8 and pay[0] == 8 and pay[1] == 0:  # ICMP Echo
                icmp = bytearray(pay)
                icmp[0] = 0
                icmp[2:4] = b"\x00\x00"
                struct.pack_into(">H", icmp, 2, csum(bytes(icmp)))
                send_frame(sock, wrap_eth_ipv4(guest_mac, dst_ip, src_ip, 1, bytes(icmp), ident_seq))
            elif proto == 17 and len(pay) >= 20:  # UDP
                sport, dport, ulen = struct.unpack_from(">HHH", pay, 0)
                if dport != 53 or ulen < 20:
                    continue
                dns_req = pay[8:ulen]
                txid = dns_req[0:2]
                qname, qend = parse_qname(dns_req, 12)
                if qname is None or qend + 4 > len(dns_req):
                    continue
                question = dns_req[12:qend+4]
                if qname in DNS_A:
                    ans = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 120, 4) + DNS_A[qname]
                    dns_rep = txid + struct.pack(">HHHHH", 0x8180, 1, 1, 0, 0) + question + ans
                elif qname == "api.sos":
                    target_wire = encode_name("example.sos")
                    ans1 = b"\xc0\x0c" + struct.pack(">HHIH", 5, 1, 120, len(target_wire)) + target_wire
                    target_off = 12 + len(question) + 12
                    ptr_target = struct.pack(">H", 0xC000 | target_off)
                    ans2 = ptr_target + struct.pack(">HHIH", 1, 1, 120, 4) + DNS_A["example.sos"]
                    dns_rep = txid + struct.pack(">HHHHH", 0x8180, 1, 2, 0, 0) + question + ans1 + ans2
                else:
                    dns_rep = txid + struct.pack(">HHHHH", 0x8183, 1, 0, 0, 0) + question
                uhdr = bytearray(struct.pack(">HHHH", 53, sport, 8 + len(dns_rep), 0))
                pseudo = struct.pack(">4s4sBBH", dst_ip, src_ip, 0, 17, 8 + len(dns_rep))
                uc = csum(pseudo + bytes(uhdr) + dns_rep)
                struct.pack_into(">H", uhdr, 6, uc or 0xFFFF)
                send_frame(sock, wrap_eth_ipv4(guest_mac, dst_ip, src_ip, 17, bytes(uhdr) + dns_rep, ident_seq))
            elif proto == 6 and len(pay) >= 20:  # TCP
                sport, dport, seq, ack, off_fl = struct.unpack_from(">HHIIH", pay, 0)
                thl = ((off_fl >> 12) & 0x0F) * 4
                fl = off_fl & 0x3F
                tdata = pay[thl:] if thl <= len(pay) else b""
                if fl & 0x04:
                    tcp_sessions.pop((src_ip, sport, dport), None)
                    continue
                if dport not in (80, 8080):
                    adv = max(1, len(tdata))
                    send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, 0, seq + adv, 0x14))
                    continue
                key = (src_ip, sport, dport)
                if fl & 0x02:
                    srv_seq = 0x534F5300
                    tcp_sessions[key] = {"seq": srv_seq + 1, "buf": bytearray(), "done": False}
                    send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, srv_seq, seq + 1, 0x12))
                    continue
                sess = tcp_sessions.get(key)
                if not sess:
                    continue
                if tdata:
                    sess["buf"].extend(tdata)
                    ack_no = seq + len(tdata)
                    if not sess["done"] and b"\r\n\r\n" in sess["buf"]:
                        first_line = sess["buf"].split(b"\r\n", 1)[0].decode("ascii", "replace")
                        parts = first_line.split()
                        method = parts[0] if len(parts) >= 1 else "GET"
                        path = parts[1] if len(parts) >= 2 else "/"
                        is_head = (method == "HEAD")
                        if path == "/":
                            body = b"ScriptOS network stack ok\nchannel: virtio\n"
                            hdrs = f"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
                            resp = hdrs if is_head else (hdrs + body)
                        elif path == "/status":
                            body = b'{"stack":"scriptos-net","channel":"virtio","ok":true}\n'
                            hdrs = f"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
                            resp = hdrs if is_head else (hdrs + body)
                        elif path == "/chunked":
                            hdrs = b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
                            cbody = b"9\r\nScriptOS-\r\nB\r\nchunked-ok\n\r\n0\r\n\r\n"
                            resp = hdrs if is_head else (hdrs + cbody)
                        else:
                            body = b"not found\n"
                            hdrs = f"HTTP/1.1 404 Not Found\r\nContent-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode()
                            resp = hdrs if is_head else (hdrs + body)
                        send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, sess["seq"], ack_no, 0x18, resp))
                        sess["seq"] += len(resp)
                        send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, sess["seq"], ack_no, 0x11))
                        sess["seq"] += 1
                        sess["done"] = True
                    else:
                        send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, sess["seq"], ack_no, 0x10))
                elif fl & 0x01:
                    send_frame(sock, wrap_tcp(guest_mac, dst_ip, src_ip, dport, sport, sess["seq"], seq + 1, 0x10))
                    tcp_sessions.pop(key, None)
except OSError:
    pass
finally:
    sock.close()
PYNETPEER

start_net_peer() {
    python3 "$NET_PEER_SCRIPT" "$NET_PORT" &
    NET_PEER_PID=$!
}

test_boot() {
    : > "$LOG"
    run_qemu < "$INPUT_FIFO" > "$LOG" 2>&1 &
    QEMU_PID=$!
    if [ "$USE_NET_SOCKETPAIR" != "1" ]; then
        start_net_peer
    fi
    python3 - "$QEMU_PID" <<'PYTIME' &
import os, signal, sys, time
time.sleep(420)
print("错误: QEMU 测试超时 (420s)", file=sys.stderr)
os.kill(int(sys.argv[1]), signal.SIGTERM)
PYTIME
    WATCHDOG_PID=$!
    (
        until grep -qE '\[ws0\].*>' "$LOG"; do
            kill -0 "$QEMU_PID" 2>/dev/null || exit 1
            sleep 0.25
        done
        "$1"
    ) > "$INPUT_FIFO" &
    INJECT_PID=$!
    if ! wait "$QEMU_PID"; then
        tail -n 80 "$LOG" >&2
        exit 1
    fi
    QEMU_PID=""
    for aux_pid in "$NET_PEER_PID" "$WATCHDOG_PID"; do
        if [ -n "$aux_pid" ]; then
            kill "$aux_pid" 2>/dev/null || :
            wait "$aux_pid" 2>/dev/null || :
        fi
    done
    NET_PEER_PID=""
    WATCHDOG_PID=""
    wait "$INJECT_PID"
    INJECT_PID=""
}

test_boot inject_regression

assert_log() {
    needle="$1"
    desc="$2"
    if ! grep -qF "$needle" "$LOG"; then
        echo "验收失败 [${desc}]: 未在日志中找到 '${needle}'" >&2
        tail -n 80 "$LOG" >&2
        exit 1
    fi
}

# 按前台命令截取输出区间（先剥离 ANSI 颜色码），避免输入回显或另一条命令的输出误通过。
assert_command_output() {
    if ! awk -v cmd="$1" -v expected="$2" -v mode="${3:-}" '
        BEGIN { active = (cmd == "") }
        {
            gsub(/\r/, "")
            gsub(/\033\[[0-9;?]*[A-Za-z]/, "")
        }
        sub(/^.*\[ws[0-7]\] \/[^>]*> /, "") { active = ($0 == cmd); next }
        active && (mode == "exact" ? $0 == expected : index($0, expected)) { found = 1 }
        END { exit (mode == "absent" ? found : !found) }
    ' "$LOG"; then
        echo "验收失败 [$1]: 输出未满足 ${3:-contains} '$2'" >&2
        tail -n 100 "$LOG" >&2
        exit 1
    fi
}

if grep -qE "PANIC|unwrap failed" "$LOG"; then
    echo "验收失败: 日志中出现 PANIC" >&2
    grep -nE "PANIC|unwrap failed" "$LOG" >&2
    exit 1
fi

assert_log "[ScriptOS boot] HS mode CONFIRMED" "HS Hypervisor 启动 (via dmesg)"
assert_log "[ws0]" "Workspace 0 Shell 就绪"
assert_command_output "" "ScriptOS v0.2 (riscv64, HiveBase, 512 MiB)" exact
assert_command_output "" "Workspace ws0 ready — type 'help' for commands, 'dmesg' for boot log." exact
assert_command_output "" "wc: /mnt/disk/missing.bin: no such file or directory" exact
assert_command_output "" "shell: init.sos returned 1" exact
# Batch UX-1: 静默纯净启动横幅、16 KiB dmesg 环 + dmesg -c、标准 echo/-n、80 列彩色多列 ls + 管道纯文本降级、红/绿状态码提示符与零旧噪声验收
python3 - "$LOG" <<'PYUX1'
from pathlib import Path
import re
import sys

raw = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
ansi_re = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
plain = ansi_re.sub("", raw)

# 0. Across the ENTIRE log, ZERO legacy test-harness noise may appear!
for forbidden in [
    "(structured, not silent)",
    "D40-3 interception at vfs",
    "[sos-services] apps-shell:",
    "echo: argc=",
    "pwd -> ",
    "clear -> ok",
]:
    if forbidden in plain:
        sys.exit(f"UX-1 验收失败: 终端日志仍出现旧测试夹具噪声 {forbidden!r}")

# 1. Quiet clean boot banner BEFORE first prompt (no raw [hivebase] / [sos-kernel] / [ScriptOS boot] spam at boot)
banner_pos = plain.find("ScriptOS v0.2 (riscv64, HiveBase, 512 MiB)\n")
if banner_pos < 0:
    sys.exit("UX-1 验收失败: 缺少干净 2 行启动欢迎横幅")
pre_banner = plain[:banner_pos]
for noisy in ("[ScriptOS boot]", "[hivebase]", "[sos-kernel] ready", "[service-vfs]"):
    if noisy in pre_banner:
        sys.exit(f"UX-1 验收失败: 启动横幅之前不应向 UART 输出 {noisy!r}")

# 2. Extract ux1-begin .. ux1-end section (both raw ANSI and plain stripped)
m_raw = re.search(r"ux1-begin\n(.*?)ux1-end\n", raw, re.S)
m_plain = re.search(r"^ux1-begin\n(.*?)^ux1-end\n", plain, re.M | re.S)
if not m_raw or not m_plain:
    sys.exit("UX-1 验收失败: 日志中缺少 ux1-begin..ux1-end 区间")
sec_raw = m_raw.group(1)
sec_plain = m_plain.group(1)

# 2a. dmesg captures boot/kernel/service logs, dmesg -c dumps and clears, second dmesg is empty
m_dmesg1 = re.search(r"\[ws0\] / > dmesg\n(.*?)\[ws0\] / > dmesg -c\n", sec_plain, re.S)
m_dmesg_c = re.search(r"\[ws0\] / > dmesg -c\n(.*?)\[ws0\] / > dmesg\n", sec_plain, re.S)
m_dmesg2 = re.search(r"\[ws0\] / > dmesg -c\n.*?\[ws0\] / > dmesg\n(.*?)\[ws0\] / > dmesg --help\n", sec_plain, re.S)
if not (m_dmesg1 and m_dmesg_c and m_dmesg2):
    sys.exit(f"UX-1 验收失败: 缺少 dmesg / dmesg -c 区间\n{sec_plain}")
for required in [
    "[ScriptOS boot] HS mode CONFIRMED",
    "[hivebase] ram:",
    "[hivebase] frames:",
    "[hivebase] plic: uart0 irq 10 enabled on hart",
    "[hivebase] smp:",
    "secondary started = 3, online harts = 4",
    "[sos-kernel] ready: 2 bootstrap services",
    "[service-pm] ready",
    "[service-vfs] ready",
    "[service-net] ready",
]:
    if required not in m_dmesg1.group(1):
        sys.exit(f"UX-1 验收失败: dmesg 缺少 {required!r}\n{m_dmesg1.group(1)}")
    if required not in m_dmesg_c.group(1):
        sys.exit(f"UX-1 验收失败: dmesg -c 缺少 {required!r}\n{m_dmesg_c.group(1)}")
if "[hivebase] ram:" in m_dmesg2.group(1) or "[sos-kernel] ready" in m_dmesg2.group(1):
    sys.exit(f"UX-1 验收失败: dmesg -c 未清空环形缓冲\n{m_dmesg2.group(1)}")
if "dmesg - Print or clear the workspace boot and kernel log" not in sec_plain:
    sys.exit("UX-1 验收失败: dmesg --help 输出缺失")

# 2b. Clean echo -n and quoted redirect
for pat, desc in [
    (r"\[ws0\] / > echo -n abc \| wc -c\n3\n", "echo -n abc | wc -c == 3"),
    (r"\[ws0\] / > cat /tmp/echo-cfg\.txt\nhello world\n", "echo redirect + cat exact hello world"),
    (r"\[ws0\] / > wc -c /tmp/echo-cfg\.txt\n12\n", "echo \"hello world\" is exact 12 bytes"),
    (r"\[ws0\] / > ls /bin \| wc -l\n56\n", "ls /bin | wc -l == 56"),
    (r"\[ws0\] / > wc -l /tmp/ls-pipe\.txt\n56\n", "ls /bin > file has 56 plain lines"),
    (r"\[ws0\] / > ls -1 /bin \| wc -l\n56\n", "ls -1 /bin | wc -l == 56"),
]:
    if not re.search(pat, sec_plain, re.M):
        sys.exit(f"UX-1 验收失败 [{desc}]: 未匹配 {pat!r}\n{sec_plain}")

# 2c. Interactive ls / (cyan trash/ & shadow/, bold blue data/) and ls /bin (green + multi-column ~8-10 rows)
m_ls_root = re.search(r"ls /\n(.*?)\x1b\[36m\[ws0\]", sec_raw, re.S)
if not m_ls_root:
    sys.exit("UX-1 验收失败: 缺少 ls / 输出区间")
ls_root_raw = m_ls_root.group(1)
if "\x1b[36mtrash/\x1b[0m" not in ls_root_raw or "\x1b[36mshadow/\x1b[0m" not in ls_root_raw:
    sys.exit(f"UX-1 验收失败: ls / 中 trash/ 与 shadow/ 应为青色\n{ls_root_raw!r}")
if "\x1b[1;34mbin/\x1b[0m" not in ls_root_raw or "\x1b[1;34mdata/\x1b[0m" not in ls_root_raw:
    sys.exit(f"UX-1 验收失败: ls / 中普通目录应为粗体蓝色\n{ls_root_raw!r}")

m_ls_bin = re.search(r"ls /bin\n(.*?)\x1b\[36m\[ws0\]", sec_raw, re.S)
if not m_ls_bin:
    sys.exit("UX-1 验收失败: 缺少 ls /bin 输出区间")
ls_bin_raw = m_ls_bin.group(1)
ls_bin_plain = ansi_re.sub("", ls_bin_raw).strip()
ls_bin_rows = [line for line in ls_bin_plain.splitlines() if line.strip()]
if "\x1b[32mdmesg\x1b[0m" not in ls_bin_raw or "\x1b[32mecho\x1b[0m" not in ls_bin_raw or "\x1b[32mkill\x1b[0m" not in ls_bin_raw:
    sys.exit(f"UX-1 验收失败: ls /bin 命令应为绿色且包含 dmesg/kill\n{ls_bin_raw!r}")
if not (4 <= len(ls_bin_rows) <= 10):
    sys.exit(f"UX-1 验收失败: ls /bin 应渲染为 4..10 行多列布局，实际 {len(ls_bin_rows)} 行\n{ls_bin_plain}")
for r in ls_bin_rows:
    if len(r) > 80:
        sys.exit(f"UX-1 验收失败: ls /bin 行宽超过 80 列 ({len(r)}): {r!r}")

# 2d. Verify piped/redirected ls /bin produced ZERO ANSI escape codes (exact byte count of 56 plain names + newlines)
bin_names = [
    "echo", "ls", "cat", "mkdir", "rm", "write", "ps", "snapshot", "rollback", "caps",
    "blktest", "run", "ws", "shell", "wc", "touch", "pwd", "clear", "sleep", "cmp",
    "blake3sum", "find", "cp", "mv", "head", "tail", "grep", "test", "lore", "netstat",
    "sort", "uniq", "dd", "tr", "cut", "top", "dmesg",
    "df", "which", "free", "uptime", "uname", "more", "edit", "kill",
    "env", "ifconfig", "ping", "dns", "curl", "shutdown", "lsdev", "du", "lz4", "stress", "fastfetch",
]
expected_ls_bin_bytes = sum(len(n) + 1 for n in bin_names)
if not re.search(rf"\[ws0\] / > wc -c /tmp/ls-pipe\.txt\n{expected_ls_bin_bytes}\n", sec_plain, re.M):
    sys.exit(
        f"UX-1 验收失败: 捕获的 ls /bin 字节数应精确等于 {expected_ls_bin_bytes} (零 ANSI 转义)\n{sec_plain}"
    )

m_badge = re.search(
    r"test 1 = 2\n\x1b\[36m\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[31m\[1\] >\x1b\[0m echo ux1-badge-recovered\nux1-badge-recovered\n\x1b\[36m\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[32m>\x1b\[0m ",
    sec_raw,
)
if not m_badge:
    sys.exit(f"UX-1 验收失败: 失败命令后应显示红色 [1] > 徽章，成功后恢复绿色 >\n{sec_raw}")

print(
    f"[UX-1] quiet boot banner, dmesg+clear (PLIC IRQ 10), echo -n, 80-col colored ls /bin "
    f"({len(ls_bin_rows)} rows, 56 plain piped), [ws0] red/green prompt verified"
)
PYUX1
# B 首次收到消息后启动。后台日志可能插在 A 提示符和 switch 命令之间。
if ! awk '
    { sub(/\r$/, ""); gsub(/\033\[[0-9;?]*[A-Za-z]/, "") }
    /ws send 1 wsA-to-wsB$/ { cold = 1 }
    cold && $0 == "status fail" { ran = 1 }
    $0 == "shell: init.sos returned 37" { total++; if (cold && ran) init++ }
    /\[ws1\] / { cold = 0 }
    END { exit !(init == 1 && total == 1) }
' "$LOG"; then
    echo "验收失败: B 首次提示符前的 init.sos 应返回 37，切回时应保留会话" >&2
    exit 1
fi
assert_command_output 'echo boot-a-$INIT' 'boot-a-alpha' exact
assert_command_output "echo sos-ready" "sos-ready" exact
assert_command_output "cd data/" "invalid path" absent
assert_command_output "pwd" "/data" exact
assert_command_output "cd .." "invalid path" absent
assert_command_output "pwd" "/" exact
assert_command_output "ls data/" "invalid path" absent
assert_command_output "test -d data/ && echo test-data-dir-ok" "test-data-dir-ok" exact
assert_command_output "test -d data/ && echo test-data-dir-ok" "invalid path" absent
assert_command_output "ps" "  pid 10	ps	running" exact
assert_command_output "ps" "ps -> 11 entries (list printed by service-pm)" exact
assert_log "ipc-reg schemas: 7 services" "类型化服务指令契约注册表"
assert_command_output "call blk size 0" "65536 512" exact
assert_command_output "call reg look vfs" "6 0" exact
assert_command_output "/mnt/disk/calls.sos" "65536 512" exact
assert_command_output "/mnt/disk/calls.sos" "10" exact
assert_command_output "/mnt/disk/calls.sos" "0" exact
assert_command_output "/mnt/disk/calls.sos" "call: error 2" exact
for result in alias-called bad-number invalid-disk unknown-op no-text-layout; do
    assert_command_output "/mnt/disk/calls.sos" "$result" exact
done
assert_command_output "blocks vfs" "6 0" exact
assert_command_output "write /bin/echo tamper" "write: /bin/echo: read-only file system" exact
assert_log "lore discard -> ok" "WorkspaceOverlay O(1) 增量丢弃"
assert_command_output "snapshot s1" "snapshot s1 -> ok (branch created, tip seq "
assert_log "merged-via-lww" "WorkspaceOverlay .lww 分支确定性合并"
assert_command_output "rollback s1" "rollback s1 -> ok (branch switched)" exact
assert_command_output "rollback main" "rollback main -> ok (branch switched)" exact
assert_command_output "cat /safe/key.txt" "safe-granted-ok" exact
assert_log "caps: handle-ipc verified (attenuated grant=ok, non-grant=CapDenied, pid-reuse ABA" "防 ABA 能力句柄与单调权限收窄"
assert_log "caps: kernel-isolation verified (proc/map/watch/mint-grant/ws-mutate=CapDenied)" "微内核根能力权限边界隔离"
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "mmio-fault-ok" exact
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "stval=0x0000000010000000"
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "caps: ERROR mmio readable" absent
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "ramdisk-fault-ok" exact
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "stval=0x000000008a000000"
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "caps: ERROR ramdisk readable" absent
assert_log "caps 9 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE}" "Capability 权限查询"
assert_log "blktest -> read/write roundtrip byte-exact" "块设备共享内存数据面"
assert_command_output "blktest" "blktest -> size ok (65536 blocks x 512B)" exact
assert_log "HELLO from package launch" "Cordis 包装配启动"
assert_command_output "run /safe/key.txt" "run: pm CMD_RUN failed (err 6)"
assert_log "pie-elf: relocated ok base=0x4" "RISC-V PIE ELF 4KiB 随机基址装载与重定位"
assert_log " arg=hello-wx" "RISC-V PIE ELF 参数传递"
assert_log "stval=0x00000000402efffc" "4KiB 硬件 Guard Page 越界拦截"
assert_command_output "run /mnt/disk/demo.wasm" "WASM42"
for carrier in elf wasm; do
    command_line="/mnt/disk/sdk.$carrier && echo sdk-$carrier-returned"
    assert_command_output "$command_line" "hello from sos-app" exact
    assert_command_output "$command_line" "sdk-$carrier-returned" exact
done
for line in 'args=[direct-elf][second] env=[direct]' 'args=[direct-wasm][second] env=[direct]' \
    'args=[run-elf][tail] env=[wrapped]' 'args=[run-wasm][tail] env=[wrapped]' \
    'args=[<none>][<none>] env=[]' 'args=[empty-wasm][<none>] env=[]' \
    'args=[<none>][<none>] env=[<none>]' 'args=[missing-elf][<none>] env=[<none>]'; do
    assert_command_output "/mnt/disk/context.sos" "$line" exact
done
for route in direct-elf direct-wasm wrapped-elf wrapped-wasm; do
    assert_command_output "/mnt/disk/context.sos" "$route resumed with monotonic ticks" exact
done
for result in '/tmp' '5' 'utils-cmp-ok' 'sleep: usage: sleep <secs>' \
    'sleep: invalid seconds' 'usage-handled' \
    'invalid-handled' 'args=[shadow-one][shadow-two] env=[<none>]'; do
    assert_command_output "/mnt/disk/utils.sos" "$result" exact
done
for result in 'start-limit-redir-clean' \
    'echo-cmp-ok' 'shell words' \
    'named words' '11'; do
    assert_command_output "/mnt/disk/echo.sos" "$result" exact
done
for captured in 'direct one two' 'split one two' 'pipe words'; do
    assert_command_output "/mnt/disk/echo.sos" "$captured" absent
done
for result in '48640' '190' \
    '0 0 /mnt/disk/empty.bin' '0' \
    '1 4 /mnt/disk/-edge' '4' \
    '2' 'wc: unknown option -z' \
    'wc: usage: wc [-l|-c] [path]' \
    'wc: /mnt/disk/missing.bin: no such file or directory' \
    'wc: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' \
    'start-option-conflict-usage-missing-denied'; do
    assert_command_output "/mnt/disk/wc.sos" "$result" exact
done
for result in '7 1' 'pkg-cmp-ok' \
    '32' '00000020 05e5ce65' \
    'wc: /mnt/disk/frame.bin: permission denied (CAP_FS_READ)' \
    '15' 'wc: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' \
    'shell: /pkg/count: read-only file system' \
    'start-unbound-hidden-inactive-ro-nomnt-caps-run-safe'; do
    assert_command_output "/mnt/disk/packages.sos" "$result" exact
done
assert_command_output "/mnt/disk/packages.sos" "sum"
assert_command_output "/mnt/disk/packages.sos" "count"
assert_command_output "/mnt/disk/packages.sos" "limited"
assert_command_output "/pkg/sum" "00000000 811c9dc5" exact
assert_command_output "run /pkg/count -c /mnt/disk/frame.bin" "32" exact
for result in 'pkg: no such file or directory' 'pkg: version or dependency missing' \
    'pkg: invalid graph' 'pkg: registration or access denied' \
    'boot-list-ok' 'native-list-ok' 'wasm-sum-ok' 'elf-sum-ok' '14' '00000020 05e5ce65' '7 1' '6 0' \
    'start-file-version-name-dep-clash-clean-update-repeat-empty-hidden-nocnt-nosum-gone-back'; do
    assert_command_output "/mnt/disk/graphs.sos" "$result" exact
done
for result in 'zero-lease-denied' 'unknown-package' \
    'set /safe/vault/key error 7' 'general-lease-denied' \
    'set /safe/vault/key = alpha' 'get /safe/vault/key = alpha' 'list /safe/vault = key' \
    'set /data/spaces = shared' 'get /data/spaces = shared' \
    'set /tmp/vault/live = one' 'get /tmp/vault/live error 1' \
    'ordinary-tmp' 'ordinary-safe' \
    'set /tmp/vault/fault = native' 'native-fault' 'get /tmp/vault/fault error 1' \
    'set /safe/peer/key = own' 'list /safe/vault error 7' 'list /safe error 7' \
    'get /safe/vault/key error 7' 'peer-read-denied' \
    'peer-write-denied' 'get /safe/peer/key error 7' 'vault-read-denied' \
    'set /tmp/vault/other error 7' 'peer-tmp-denied' \
    'set /tmp/peer/fault = wasm' 'wasm-fault' 'get /tmp/peer/fault error 1' \
    'set /safe/vault/ttl = initial' 'expiry /safe/vault/ttl error 7' \
    'revision-kept' 'revoked-denied'; do
    assert_command_output "/mnt/disk/spaces-a.sos" "$result" exact
done
assert_command_output "/mnt/disk/spaces-a.sos" "terminated unexpectedly (cause=Fault)"
assert_command_output "/mnt/disk/spaces-a.sos" "service-exec: interpreter error: Trap"
for result in 'get /safe/vault/key error 7' 'b-lease-missing' \
    'get /safe/vault/key error 1' 'set /safe/vault/key = beta' 'get /data/spaces error 1'; do
    assert_command_output "/mnt/disk/spaces-b.sos" "$result" exact
done
assert_command_output "/mnt/disk/spaces-back.sos" "get /safe/vault/key = alpha" exact
assert_command_output "cmp /pkg/sum /mnt/disk/checksum.wasm && echo b-wasm-ok" "b-wasm-ok" exact
assert_command_output "cmp /pkg/sum /mnt/disk/checksum.elf && echo a-elf-ok" "a-elf-ok" exact
for result in \
    'pkg-cache-fault-ok' \
    'vault-a 1.0 elf available [private]' \
    'ws0-hides-vault-b' \
    'pkg: version or dependency missing' \
    'ws0-apply-b-denied' \
    'ws0-apply-none-denied' \
    'caps: package lease vault-b -> NotFound' \
    'ws0-cap-b-denied' \
    'caps: package lease nonexistent -> NotFound' \
    'ws0-cap-none-denied' \
    'ws0-apply-a-ok' \
    'unqualified-alt-denied' \
    'qualified-alt-ok' \
    '/pkg/community/alt-only  (qualified package)' \
    'thirdparty-no-shadow' \
    'set /safe/vault/secret = official-only' \
    'get /safe/vault/secret error 7' \
    'cross-source-safe-denied' \
    'get /safe/community/vault/secret error 7' \
    'community-unleased-denied' \
    'set /safe/community/vault/secret = community-own' \
    'get /safe/vault/secret = official-only' \
    'sum 1.0 wasm active @2' \
    'community/sum 2.0 elf active @3' \
    'p2p4-cmp1-ok' \
    'p2p4-cmp2-ok' \
    'p2p4-cmp3-ok' \
    '00000020 05e5ce65' \
    'pkg export /tmp/env.graph -> ok (50 bytes)' \
    'p2p4-env-ok' \
    'realm2-gone'; do
    assert_command_output "/mnt/disk/pkg-p2p4.sos" "$result" exact
done
for entry in 'community/' 'alt-only' '@2/' '@3/'; do
    assert_command_output "/mnt/disk/pkg-p2p4.sos" "$entry"
done
assert_command_output "/mnt/disk/pkg-p2p4.sos" "scause=13"
assert_command_output "/mnt/disk/pkg-p2p4.sos" "stval=0x0000000089600000"
assert_command_output "/mnt/disk/pkg-p2p4.sos" "caps: ERROR pkg-cache readable" absent
assert_command_output "/mnt/disk/pkg-p2p4.sos" "vault-b 1.0" absent
for result in \
    'vault-b 1.0 elf available [private]' \
    'ws1-hides-vault-a' \
    'pkg: version or dependency missing' \
    'ws1-apply-a-denied' \
    'caps: package lease vault-a -> NotFound' \
    'ws1-cap-a-denied' \
    'caps: package lease nonexistent -> NotFound' \
    'ws1-cap-none-denied' \
    'ws1-apply-b-ok'; do
    assert_command_output "/mnt/disk/pkg-ws1.sos" "$result" exact
done
assert_command_output "/mnt/disk/pkg-ws1.sos" "vault-a 1.0" absent
# Phase 2.1b (W2 + W3 + W5) 端到端验收
for result in \
    'trash/' \
    'lore init shared-base tpl -> ws-shared ok (files=3, new_blobs=0)' \
    'lore init full-copy tpl -> ws-full ok (files=3, new_blobs=' \
    'lore init seed-copy tpl -> ws-seed ok (files=1, new_blobs=' \
    'seed-v1' \
    'extra-data' \
    'seed-filtered-ok' \
    'lore fork ws-child -> ok (captured=1, seq=' \
    'lore status -> branch=ws-shared dirty=1 ' \
    'fork-payload' \
    'lore handoff ws-child:/data/child-note.txt -> /data/handed.txt ok (8 bytes, zero-copy=1)' \
    'child-v1' \
    'lore merge ws-child -> ok (conflicts=0, dirty=2)' \
    'lore branches -> 7 branches' \
    'lore trash ws-full -> ok (archived to /trash/ws-full)' \
    'lore trash ws-seed -> ok (archived to /trash/ws-seed)' \
    'ws-full/' \
    'ws-seed/' \
    'lore trash list -> 2 trashed' \
    'write: /trash/ws-full/data/denied.txt: read-only file system' \
    'trash-ro-ok' \
    'mkdir: /trash/ws-full/data/nope: read-only file system' \
    'trash-mkdir-ro-ok' \
    'lore checkout trash/ws-full -> EINVAL' \
    'trash-checkout-denied' \
    'lore trash main -> InvalidArg' \
    'trash-main-denied' \
    'lore trash restore ws-full -> ws-restored ok' \
    'trash-restored-gone' \
    'full-edited' \
    'lore trash purge ws-ephemeral -> ok' \
    'purge-gone-ok'; do
    assert_command_output "/mnt/disk/ws-lifecycle.sos" "$result"
done
assert_command_output "/mnt/disk/ws-lifecycle.sos" "2" exact
assert_command_output "/mnt/disk/ws-lifecycle.sos" "1" exact
# Phase 2.3 (D2 + D3) 同步标记、离线归档、增量 CAS Delta 同步与只读 /shadow 端到端验收
for result in \
    'lore sync mark /data/cache -> local-only ok' \
    'lore sync class /data/cache/draft.tmp -> local-only' \
    'lore sync class /data/sync/doc.txt -> sync' \
    'local-only /data/cache' \
    'lore sync list -> 1 markers' \
    'mark /data/cache = local-only' \
    'sync-class /data/cache/draft.tmp = local-only' \
    'sync-class /data/sync/doc.txt = sync' \
    'lore archive export main -> /mnt/disk/ws-a.sosa ok (' \
    'bytes, excluded=1)' \
    'lore archive import /mnt/disk/ws-a.sosa -> restored-arc ok (new=0, dedup=' \
    'sync-v1' \
    'local-only-excluded-ok' \
    'lore archive import /tmp/bad.sosa -> bad-arc Store' \
    'bad-archive-rejected' \
    'lore sync export-delta peer-b (base main) -> /mnt/disk/peer-b.delta ok (' \
    'lore sync import-delta /mnt/disk/peer-b.delta -> shadow/peer-b ok (new=0, dedup=' \
    'shadow/' \
    'peer-b/' \
    'from-peer' \
    'shadow-local-only-excluded-ok' \
    'write: /shadow/peer-b/data/deny.txt: read-only file system' \
    'shadow-ro-ok' \
    'mkdir: /shadow/peer-b/data/nope: read-only file system' \
    'shadow-mkdir-ro-ok' \
    'lore checkout shadow/peer-b -> EINVAL' \
    'shadow-checkout-denied' \
    'lore merge peer-b -> ok (conflicts=0, dirty=2)' \
    'peer-lww-v2'; do
    assert_command_output "/mnt/disk/sync-d2d3.sos" "$result"
done
python3 - "$LOG" <<'PYD2D3'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
parts = re.split(r"\[ws0\] /[^>\n]*> /mnt/disk/sync-d2d3\.sos\n", log, maxsplit=1)
if len(parts) != 2:
    sys.exit("D2/D3 验收失败: 日志中缺少 /mnt/disk/sync-d2d3.sos 区间")
sec = re.split(r"\[ws[01]\] /[^>\n]*> ", parts[1], maxsplit=1)[0]

m_arc = re.search(r"^lore archive export main -> /mnt/disk/ws-a\.sosa ok \((\d+) bytes, excluded=(\d+)\)$", sec, re.M)
m_imp = re.search(r"^lore archive import /mnt/disk/ws-a\.sosa -> restored-arc ok \(new=(\d+), dedup=(\d+)\)$", sec, re.M)
m_full = re.search(r"^lore archive export peer-b -> /mnt/disk/peer-b\.full\.sosa ok \((\d+) bytes, excluded=(\d+)\)$", sec, re.M)
m_dlt = re.search(r"^lore sync export-delta peer-b \(base main\) -> /mnt/disk/peer-b\.delta ok \((\d+) bytes, objects=(\d+)\)$", sec, re.M)
m_dimp = re.search(r"^lore sync import-delta /mnt/disk/peer-b\.delta -> shadow/peer-b ok \(new=(\d+), dedup=(\d+)\)$", sec, re.M)
if not all((m_arc, m_imp, m_full, m_dlt, m_dimp)):
    sys.exit(f"D2/D3 验收失败: 缺少归档或增量输出锚点\n{sec}")
arc_bytes, arc_excl = int(m_arc[1]), int(m_arc[2])
imp_new, imp_dedup = int(m_imp[1]), int(m_imp[2])
full_bytes, full_excl = int(m_full[1]), int(m_full[2])
dlt_bytes, dlt_objs = int(m_dlt[1]), int(m_dlt[2])
dimp_new, dimp_dedup = int(m_dimp[1]), int(m_dimp[2])
if arc_bytes == 0 or arc_excl != 1:
    sys.exit(f"D2 验收失败: ws-a.sosa 应满足 bytes>0 且 excluded=1，实际 ({arc_bytes}, {arc_excl})")
if imp_new != 0 or imp_dedup == 0:
    sys.exit(f"D2 验收失败: 归档去重应满足 new=0 且 dedup>0，实际 (new={imp_new}, dedup={imp_dedup})")
if full_excl != 1 or dlt_bytes == 0 or dlt_bytes >= full_bytes or dlt_objs == 0:
    sys.exit(f"D3 验收失败: delta ({dlt_bytes}B, objs={dlt_objs}) 应严格小于全量归档 ({full_bytes}B)")
if dimp_new != 0 or dimp_dedup != dlt_objs:
    sys.exit(f"D3 验收失败: delta 导入计数不符 (new={dimp_new}, dedup={dimp_dedup}, objs={dlt_objs})")
print(
    f"[D2/D3] archive={arc_bytes}B (excluded={arc_excl}, dedup={imp_dedup}); "
    f"delta={dlt_bytes}B < full={full_bytes}B (objects={dlt_objs})"
)
PYD2D3
# Phase 2.4b (A5 Linux-Style /bin/top Monitor + A4 Opt-In WASI Preview 1 Adapter) 端到端验收
for result in \
    'ScriptOS top - Live System & Workspace Monitor' \
    'Workspaces (HS/VS)' \
    'Processes [sort: pid]' \
    'ws0' \
    'service-pm' \
    'shell' \
    '24' \
    'top-n2-ok' \
    'top-bad-flag-ok' \
    'wasi: hello world (clock>0)' \
    'wasi-stdin: ababab' \
    'wasi-write: ok' \
    'wasi-payload' \
    'wasi-cat: err=2' \
    'wasi-traversal-blocked' \
    'wasi-cap-blocked' \
    'wasi-write: err=69' \
    'wasi-erofs-blocked' \
    'wasi-exit-7'; do
    assert_command_output "/mnt/disk/top-wasi.sos" "$result"
done
assert_command_output "/mnt/disk/top-wasi.sos" "service-exec: interpreter error" absent
python3 - "$LOG" <<'PYTOPWASI'
from pathlib import Path
import re
import sys

raw = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
ansi_re = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
# Match raw prompt carrying /mnt/disk/top-wasi.sos while preserving raw ANSI in body
m_start = re.search(r"\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[3[12]m(?:\[\d+\] )?>\x1b\[0m /mnt/disk/top-wasi\.sos\n", raw)
if not m_start:
    sys.exit("A5/A4 验收失败: 日志中缺少 /mnt/disk/top-wasi.sos 区间")
rest = raw[m_start.end():]
m_end = re.search(r"\x1b\[36m\[ws[01]\]\x1b\[0m ", rest)
sec = rest[:m_end.start()] if m_end else rest

for pat, desc in [
    (r"up \d{2}:\d{2}:\d{2} \| ws0 \(\d+ ws\) \| \d+ procs \| 1\.0s \| ttl=\d+(?:s|ms) exp=(?:off|on)", "top -b 顶部实时状态栏"),
    (r"WS\s+TYPE\s+STATE\s+WT\s+H\s+SLICES\s+\+SLICE\s+ACTIVITY", "top -b Workspaces 列头"),
    (r"ws0\s+inter\s+FG\s+[1-9]\d*\s+h[0-3]\s+\d+\s+\+\d+", "top -b ws0 状态行"),
    (r"PID\s+NAME\s+SYS\s+\+SYS\s+IPC\(T/R\)\s+PAGES\s+STK\s+CAP\(C/D\)\s+MEM", "top -b Processes 列头"),
    (r"^24$", "top -b | wc -l 精确 24 行"),
    (r"\x1b\[\?25h\x1b\[\?1049l\x1b\[0mtop-n2-ok$", "top -n 2 -d 150 退出码为 0"),
]:
    if not re.search(pat, sec, re.M):
        sys.exit(f"A5 验收失败 [{desc}]: 未匹配 {pat!r}\n{sec}")

m_live = re.search(r"\x1b\[\?1049h\x1b\[\?25l(.*?)\x1b\[\?25h\x1b\[\?1049l\x1b\[0m", sec, re.S)
if not m_live:
    sys.exit(f"A5 验收失败: top -n 2 -d 150 缺少备用屏幕进入/退出控制序列\n{sec}")
live_body = m_live.group(1)
if "\n" in live_body:
    sys.exit("A5 验收失败: 全屏 live top 帧内出现换行符（会导致 80x24 终端滚屏）")
frame_end = live_body.find("h:help\x1b[0m")
if frame_end < 0:
    sys.exit("A5 验收失败: top -n 2 -d 150 首帧缺少底栏锚点")
frame0_len = frame_end + len("h:help\x1b[0m")
diff_part = live_body[frame0_len:]
if not re.search(r"\x1b\[\d+;[2-9]\d*H|\x1b\[\d+;1\d+H", diff_part):
    sys.exit(f"A5 验收失败: top -n 2 -d 150 第 2 帧缺少脏格差分光标定位更新\n{diff_part!r}")
if len(diff_part) >= frame0_len:
    sys.exit(f"A5 验收失败: 脏格差分输出({len(diff_part)}B)应小于首帧全量({frame0_len}B)")
print(
    f"[A5/A4] top -b (24 lines piped), top -n 2 -d 150 (alt-screen 0-newline, "
    f"frame0={frame0_len}B, frame1_diff={len(diff_part)}B); WASI Preview 1 verified"
)
PYTOPWASI
preview=$(head -c 1024 "$FAT_ROOT/prefix.txt")
assert_command_output "/mnt/disk/readers.sos" "$preview" exact
for result in 'a' 'bc' \
    'readers-cmp-ok' '0000be00 2bbd67c5' 'native-pipe-no-tmp' \
    'cat: /mnt/disk/missing.bin: no such file or directory' 'readers-empty-ok' \
    'head: /mnt/disk/window.bin: name too long' 'head: usage: head [-n N|-c N] <path>' \
    'tail: usage: tail [-n N|-c N] <path>' 'tail: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' \
    'start-missing-large-head-tail-denied'; do
    assert_command_output "/mnt/disk/readers.sos" "$result" exact
done
for result in 'grep-hit' 'grep-cmp-ok' 'grep-miss' \
    'grep: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' 'grep-denied' \
    'su-cmp-ok' 'cut-cmp-ok' 'tr-cmp-ok' \
    'tr: from/to length mismatch' 'tr-mismatch' \
    '6' '0' 'wc: usage: wc [-l|-c] [path]' 'count-usage' 'alpha 10'; do
    assert_command_output "/mnt/disk/textops.sos" "$result" exact
done
assert_command_output "/mnt/disk/fileutils.sos" "f 11"
assert_command_output "/mnt/disk/fileutils.sos" "clear -> ok" absent
for result in \
    'mkdir: /tmp/fu: file exists' 'mkdir-exists' \
    'cmp-same-ok' \
    'cmp: /tmp/fu/a /tmp/fu/empty differ: byte 0' 'cmp-diff-ok' \
    'mv-src-gone' 'mv-self-ok' \
    '11 bytes copied' 'dd-cmp-ok' \
    'dd: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' 'dd-cap-ok' \
    'd74981efa70a0c880b8d8c1985d075dbcbf679b99a5f9914e5aaf96b831a9e24  /tmp/fu/a' \
    'af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262  /tmp/fu/empty' \
    'fu-pipe-notmp' \
    'd74981efa70a0c880b8d8c1985d075dbcbf679b99a5f9914e5aaf96b831a9e24  <stdin>' \
    'af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262  <stdin>' \
    'blake3sum: /safe/key.txt: permission denied (CAP_SAFE_ACCESS)' 'b3-cap-ok' \
    '4' '/tmp/fu/sub/x.txt' '1' \
    'find: /tmp/fu/missing: no such file or directory' 'find-err-ok' \
    'test-dir-ok' 'test-file-ok' 'test-nofile-ok' \
    'test-eq-ok' 'test-ne-ok' 'test-n-ok' 'test-z-ok' \
    'rm: /tmp/fu: is a directory' 'rm-isdir-ok' 'rm-gone-ok'; do
    assert_command_output "/mnt/disk/fileutils.sos" "$result" exact
done
assert_command_output "/mnt/disk/fileutils.sos" "find: /tmp/fu/sub/x.txt" absent
assert_command_output "/mnt/disk/status.sos" "start-elf-fail-elf-trap-elf-ok-run-elf-fail-run-elf-trap-run-elf-ok-wasm-fail-wasm-trap-wasm-ok-run-wasm-fail-run-wasm-trap-run-wasm-ok-bad-elf-missing" exact
assert_command_output "/mnt/disk/status.sos" "status-cmp-ok" exact
assert_command_output "/mnt/disk/status.sos" "terminated unexpectedly (cause=Fault)"
assert_command_output "/mnt/disk/status.sos" "service-exec: interpreter error: Trap"
for payload in 'status ok' 'status fail' 'status fault'; do
    assert_command_output "/mnt/disk/status.sos" "$payload" absent
done
assert_command_output "run echo sealed after shadow" "sealed after shadow" exact
assert_command_output "cat plain-arg" "pie-elf: relocated ok base=0x4"
assert_command_output "cat plain-arg" " arg=plain-arg"
assert_command_output "echo shadow-fallback" "shell: cannot execute /tmp/echo"
assert_command_output "echo shadow-fallback" "shadow-fallback" absent
assert_command_output "/bin/echo after-failure" "after-failure" exact
assert_command_output "/mnt/disk/pie_demo.elf abs-pie" "pie-elf: relocated ok base=0x4"
assert_command_output "/mnt/disk/pie_demo.elf abs-pie" " arg=abs-pie"
for result in '19' '6' \
    '[shell] warning: pipe output truncated at 16376 bytes' \
    'bad-image-kept' 'cap-joined-ok' 'cap-elong-ok' 'cap-wlong-ok' '0'; do
    assert_command_output "/mnt/disk/capture.sos" "$result" exact
done
for payload in 'hello from sos-app' 'WASM42' 'abcabcabc' 'wasm: executed'; do
    assert_command_output "/mnt/disk/capture.sos" "$payload" absent
done
assert_command_output "./demo.wasm" "WASM42"
for result in '0000be00 2bbd67c5' '00000013 1361161a' '00000006 fc0da442' '00000000 811c9dc5' \
    'stdin-cmp1-ok' 'stdin-cmp2-ok' \
    'args=[/mnt/disk/input.bin][<none>] env=[<none>]' '48640' \
    'shell: /mnt/disk/missing.bin: no such file or directory' 'stdin-rejected' \
    'shell: /safe/key.txt: permission denied' 'stdin-denied'; do
    assert_command_output "/mnt/disk/stdin.sos" "$result" exact
done
assert_command_output "/mnt/disk/stdin.sos" "arg=stdin-must-not-start" absent
for result in '131 bytes copied' '4 bytes copied' '0 bytes copied' 'fs.bin' 'fs-dir/' 'fs-copy' \
    'fop-cmp1-ok' 'fop-cmp2-ok' 'fop-cmp3-ok' 'fop-cmp4-ok' \
    'read /mnt/disk/missing.bin error 1' 'read /mnt/disk/input.bin error 5' \
    'read /safe/fs.bin error 7' 'write /safe/fs.bin error 7' \
    'lease /safe/fs.bin read 131 then error 7'; do
    assert_command_output "/mnt/disk/fileop.sos" "$result" exact
done
for result in \
    'minimal [builtin] caps=0x02 ttl_ms=0' \
    'readonly [builtin] caps=0x07 ttl_ms=0' \
    'standard [builtin] caps=0x0f ttl_ms=0' \
    'caps template list -> 3 templates' \
    '[service-pm][audit] template apply readonly -> pid 9 caps=0x07' \
    'caps template apply readonly pid 9 -> ok (caps=0x07)' \
    'write: /tmp/ro-denied.txt: permission denied (CAP_FS_WRITE)' \
    'ro-write-denied' \
    '[service-pm][audit] template apply standard -> pid 9 caps=0x0f' \
    'caps template apply standard pid 9 -> ok (caps=0x0f)' \
    'yes' \
    '[service-pm][audit] template register safe-edit caps=0x1f ttl_ms=5000' \
    'caps template load /tmp/safe-edit.cap -> ok (safe-edit caps=0x1f ttl_ms=5000)' \
    'safe-edit [custom] caps=0x1f ttl_ms=5000' \
    'caps template list -> 4 templates' \
    '[service-pm][audit] template apply safe-edit -> pid 9 caps=0x1f' \
    'caps template apply safe-edit pid 9 -> ok (caps=0x1f)' \
    'ls: /safe: permission denied (CAP_SAFE_ACCESS)' \
    'safe-dropped-ok' \
    'caps template load /tmp/bad-safe.cap -> SafeRequiresTtl' \
    'bad-tmpl-rejected' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=off' \
    '[service-pm][audit] system max_safe_ttl_ms 60000 -> 10000' \
    'caps system set-max-safe-ttl 10000 -> ok (prev=60000)' \
    'caps system status -> max_safe_ttl_ms=10000 user_caps=0x03 experimental=off' \
    'caps template load /tmp/too-long.cap -> InvalidArg' \
    'ttl-policy-rejected' \
    'caps: grant-safe rejected' \
    'grant-safe-ceiling-rejected' \
    '[service-pm][audit] system max_safe_ttl_ms 10000 -> 60000' \
    'caps system set-max-safe-ttl 60000 -> ok (prev=10000)' \
    '[service-pm][audit] system user_caps 0x03 -> 0x07' \
    'caps system set-user-caps 0x07 -> ok (prev=0x03)' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x07 experimental=off' \
    '[service-pm][audit] system user_caps 0x07 -> 0x03' \
    'caps system set-user-caps 0x03 -> ok (prev=0x07)' \
    '[service-pm][audit] system ws_quota ws=2 max_blocks=16' \
    'caps system set-ws-quota 2 16 -> ok' \
    'caps system set-ws-quota 9 4 -> InvalidArg' \
    'ws-quota-invalid' \
    'caps system probe -> ok (6/6 adversarial checks passed)' \
    '[service-pm][audit] template register no-store caps=0x06 ttl_ms=0' \
    '[service-pm][audit] template apply no-store -> pid 9 caps=0x06' \
    'caps 10 -> {IPC_USE, FS_READ} (pm cap_query, D45)' \
    'caps 10 -> {STORE_READ, IPC_USE, FS_READ} (pm cap_query, D45)' \
    'ro-beats-user-caps' \
    'caps 10 -> {IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)' \
    '[service-pm][audit] template apply minimal -> pid 9 caps=0x02' \
    'ls: /tmp: permission denied (CAP_FS_READ)' \
    'minimal-ls-denied' \
    'caps 10 -> {IPC_USE} (pm cap_query, D45)' \
    'caps 10 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)' \
    '[service-pm][audit] system_ticket denied sender=10' \
    'caps system set-max-safe-ttl 15000 -> CapDenied' \
    'unsealed-sys-denied' \
    'caps template apply readonly pid 9 -> CapDenied' \
    'unsealed-tmpl-denied'; do
    assert_command_output "/mnt/disk/caps-s2.sos" "$result" exact
done
assert_command_output "/mnt/disk/caps-s2.sos" "key.txt"
# Phase 2.4a (K2 弹性用户栈 + K4 驱动接口通道治理 + S3 进程级低开销观测) 端到端验收
for result in \
    'caps probe-stack-grow -> ok (depth=6, 24KiB verified)' \
    'guard-fault-ok' \
    'drivers: blk v1.0 (mmio=2p ramdisk=16b), net v1.0 (mmio=1p dma=1b)' \
    '[service-ipc-reg][deprecated] blk.sz0 is deprecated' \
    '[service-ipc-reg][experimental] blk.xdbg blocked (policy off)' \
    'call: error 6' \
    'exp-blocked-ok' \
    '[service-pm][audit] system allow_experimental off -> on' \
    'caps system set-experimental on -> ok (prev=off)' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=on' \
    '[service-pm][audit] system allow_experimental on -> off' \
    'caps system set-experimental off -> ok (prev=on)' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=off' \
    'exp-relocked-ok' \
    'ps stats 9 -> CapDenied' \
    'unsealed-stats-denied' \
    'ps stats -> ok'; do
    assert_command_output "/mnt/disk/runtime-24a.sos" "$result" exact
done
assert_command_output "/mnt/disk/runtime-24a.sos" "stval=0x00000000402ef000"
assert_command_output "/mnt/disk/runtime-24a.sos" "caps: ERROR guard page writable" absent
assert_command_output "/mnt/disk/runtime-24a.sos" "size(u32->u64)[stable]"
assert_command_output "/mnt/disk/runtime-24a.sos" "sz0(u32->u64)[depr]"
assert_command_output "/mnt/disk/runtime-24a.sos" "xdbg(u32->u64)[exp]"
assert_command_output "/mnt/disk/runtime-24a.sos" "ps stats -> ok (10 procs)" exact
python3 - "$LOG" <<'PY24A'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
parts = re.split(r"\[ws0\] /[^>\n]*> /mnt/disk/runtime-24a\.sos\n", log, maxsplit=1)
if len(parts) != 2:
    sys.exit("Phase 2.4a 验收失败: 日志中缺少 /mnt/disk/runtime-24a.sos 区间")
sec = re.split(r"\[ws[01]\] /[^>\n]*> ", parts[1], maxsplit=1)[0]

grows = re.findall(r"^caps probe-stack-grow -> ok \(depth=6, 24KiB verified\)$", sec, re.M)
if len(grows) != 2:
    sys.exit(f"K2 验收失败: 期望 2 次弹性栈扩容成功，实际 {len(grows)}\n{sec}")

size_lines = re.findall(r"^(\d+) 512$", sec, re.M)
if len(size_lines) != 3 or len(set(size_lines)) != 1 or int(size_lines[0]) == 0:
    sys.exit(f"K4 验收失败: 期望 blk.size / blk.sz0 / blk.xdbg(on) 返回 3 次一致的非零扇区数，实际 {size_lines}\n{sec}")

m_shell = re.search(
    r"^pid 9 shell sys=(\d+) ipc=(\d+)/(\d+)\((\d+)B\) pf=(\d+) stk=(\d+) pages=(\d+) cap=(\d+)/(\d+) wt=(\d+)$",
    sec,
    re.M,
)
if not m_shell:
    sys.exit(f"S3 验收失败: 未找到 pid 9 shell 遥测行\n{sec}")
s_sys, s_tx, s_rx, s_bytes, s_pf, s_stk, s_pages, s_chk, s_deny, s_wt = map(int, m_shell.groups())
if s_sys == 0 or s_tx == 0 or s_rx == 0 or s_bytes == 0 or s_pages == 0 or s_chk == 0 or s_wt == 0:
    sys.exit(f"S3 验收失败: pid 9 shell 指标应非零，实际 {m_shell.group(0)}")
all_rows = re.findall(r"^pid (\d+) \S+ sys=\d+ ipc=\d+/\d+\(\d+B\) pf=\d+ stk=\d+ pages=\d+ cap=\d+/\d+ wt=\d+$", sec, re.M)
if len(all_rows) < 11:
    sys.exit(f"S3 验收失败: 期望 ps stats 9 (1行) + ps stats (10行) >= 11 行，实际 {len(all_rows)}\n{sec}")
print(
    f"[2.4a] K2 elastic-stack(2x24KiB + guard@0x402ef000) OK; "
    f"K4 blk(size/sz0/xdbg) sectors={size_lines[0]} OK; "
    f"S3 shell(sys={s_sys}, ipc={s_tx}/{s_rx} {s_bytes}B, pages={s_pages}, cap={s_chk}/{s_deny}) OK"
)
PY24A
for output in 'updated' 'child-nested' \
    '1' 'pipe-ok' 'empty-ok' \
    'depth-recovered' 'script-failed'; do
    assert_command_output '/mnt/disk/flow.sos || echo script-failed' "$output" exact
done
assert_command_output '/mnt/disk/flow.sos || echo script-failed' 'pie-elf: relocated ok base=0x4'
assert_command_output '/mnt/disk/flow.sos || echo script-failed' ' arg=script-cwd'
assert_command_output '/mnt/disk/flow.sos || echo script-failed' 'script-skipped' absent
assert_command_output 'echo session-$CHILD' 'session-nested' exact
assert_command_output "netstat" "netstat -> throughput 0 bps" exact
assert_log "net: channel=simulated frames=8 rx_bytes=8192" "按需网络渠道与指标抽象"
assert_log "terminated unexpectedly (cause=Fault) — reclaiming resources" "硬件 W^X / 异常隔离与页回收"
assert_command_output "ws status 2" "  sched: wt=50 (base 50), hart="
assert_log "ws: recv <- ws 2 (8B): ok:ping4" "跨核跨 Workspace 受控通道往返"
assert_log "ws: grew id 2, size 6 MiB" "动态 Workspace 扩容"
assert_log "ws: recv <- ws 0 (10B): wsA-to-wsB" "Workspace A -> Workspace B 跨实例受控消息投递"
for result in 'send 01 20 ok' 'send 01 12 ok' 'send 01 01 ok' 'send 01 21 error 04' 'send 01 00 error 04' \
    'send 09 04 error 04' 'send 01 04 error 02'; do
    assert_command_output "/mnt/disk/frame-a.sos" "$result" exact
done
assert_command_output "/mnt/disk/frame-b.sos" "send 00 20 ok" exact
assert_command_output "/mnt/disk/frame-b.sos" "send 00 12 ok" exact
assert_command_output "/mnt/disk/frame-b.sos" "ws: recv <- ws 0 (1B): j" exact
for i in 2 3 4 5 6; do
    assert_command_output "/mnt/disk/frame-b.sos" "ws: recv <- ws 0 (4B): pad$i" exact
done
for script in frame-b frame-back; do
    case "$script" in frame-b) src=00 ;; frame-back) src=01 ;; esac
    assert_command_output "/mnt/disk/$script.sos" "recv first $src 20 000102030405060708090a0b0c0d0e0ff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff" exact
    assert_command_output "/mnt/disk/$script.sos" "recv second $src 12 6c6f6e672066696c65206e616d65206f6b0a" exact
    assert_command_output "/mnt/disk/$script.sos" "recv empty error 08" exact
done
assert_log "ws: shrunk id 2, size 4 MiB" "动态 Workspace 缩容"
assert_command_output "ws recv" "ws: recv <- ws 0 (10B): wsA-to-wsB" exact
assert_command_output 'echo boot-b-$INIT' 'boot-b-beta' exact
assert_command_output 'echo resumed-a-$INIT' 'resumed-a-changed' exact
# Phase 2.1a W4 验收：前台禁冻、非 Daemon 后台自动冻结 0 CPU 切片、无感解冻、Daemon 保持与副核计算 Workspace 冻融。
python3 - "$LOG" <<'PYW4'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
m = re.search(
    r"^w4-begin\n(.*?)^w4-end\n",
    log,
    re.M | re.S,
)
if not m:
    sys.exit("W4 验收失败: 日志中缺少 w4-begin..w4-end 区间")
sec = m.group(1)

def require(pat, desc):
    if not re.search(pat, sec, re.M):
        sys.exit(f"W4 验收失败 [{desc}]: 未匹配 {pat!r}\n--- W4 section ---\n{sec}")

# 1. 前台禁止冻结
require(r"^ws freeze 0 -> InvalidArg$", "前台 ws 0 拒绝冻结")
require(r"^freeze-fg-denied$", "前台拒绝冻结返回非零退出码")

# 2. ws 1 切后台自动冻结且 0 CPU 切片（跨全部 4 核），ws 0 切片真实增长
ws0_chans = re.findall(r"^ws: chan id 0: .* hart=[0-3] slices=(\d+)$", sec, re.M)
ws1_chans = re.findall(r"^ws: chan id 1: .* hart=[0-3] slices=(\d+)$", sec, re.M)
if len(ws0_chans) != 2 or len(ws1_chans) != 2:
    sys.exit(f"W4 验收失败: 期望 2 次 ws chan 0/1 记录，实际 ws0={ws0_chans}, ws1={ws1_chans}\n{sec}")
ws0_before, ws0_after = int(ws0_chans[0]), int(ws0_chans[1])
ws1_before, ws1_after = int(ws1_chans[0]), int(ws1_chans[1])
if ws0_after == ws0_before:
    sys.exit(f"W4 验收失败: 前台 ws 0 切片计数未增长 ({ws0_before} -> {ws0_after})")
if ws1_before == 0:
    sys.exit(f"W4 验收失败: ws 1 冻结前历史切片应 > 0，实际为 0")
if ws1_after != ws1_before:
    sys.exit(f"W4 验收失败: 冻结中的 ws 1 消耗了非零 CPU 切片 ({ws1_before} -> {ws1_after})")

# 3. 状态顺序校验（含 ws list 表头/行、auto-thaw、ws 0 自动冻结、daemon 后台保活、关闭 daemon 后显式冻结）
require(r"^Workspaces \(foreground: ws 0\):$", "ws list 表头显示前台 ws 0")
require(r"^  ID NAME      TYPE        STATE       WT    HART MIG  MEM     SLICES$", "ws list 对齐列头")
require(r"^  0  ws0       interactive Foreground  \d+\s+h[0-3]\s+\d+\s+32 MiB  \d+$", "ws list 中 ws 0 为 interactive Foreground")
require(r"^  1  ws1       interactive Frozen      \d+\s+h[0-3]\s+\d+\s+32 MiB  \d+$", "ws list 中 ws 1 为 interactive Frozen")

ws1_states = re.findall(r"^ws: id 1: state ([^,]+), region ", sec, re.M)
expected_ws1 = ["Frozen", "Running", "Running [daemon]", "Frozen"]
if ws1_states != expected_ws1:
    sys.exit(f"W4 验收失败: ws 1 状态迁移序列不符，期望 {expected_ws1}，实际 {ws1_states}\n{sec}")

ws0_states = re.findall(r"^ws: id 0: state ([^,]+), region ", sec, re.M)
expected_ws0 = ["Frozen"]
if ws0_states != expected_ws0:
    sys.exit(f"W4 验收失败: ws 0 状态迁移序列不符，期望 {expected_ws0}，实际 {ws0_states}\n{sec}")

require(r"^w4-check$", "冻结后台期间前台命令正常执行")
require(r"^ws daemon 1 on -> ok$", "开启 ws 1 daemon 模式")
require(r"^ws daemon 1 off -> ok$", "关闭 ws 1 daemon 模式")
require(r"^ws freeze 1 -> ok$", "显式冻结 ws 1")

# 4. 副核 Hart 1 计算 Workspace (ws 2) 显式冻结 0 CPU 切片、邮箱挂起与解冻无损恢复
require(r"^ws freeze 2 -> ok$", "显式冻结副核计算 ws 2")
require(r"^ws thaw 2 -> ok$", "显式解冻副核计算 ws 2")
ws2_states = re.findall(r"^ws: id 2: state ([^,]+), region ", sec, re.M)
if ws2_states != ["Frozen", "Running"]:
    sys.exit(f"W4 验收失败: ws 2 状态序列应为 ['Frozen', 'Running']，实际 {ws2_states}\n{sec}")
ws2_chans = re.findall(r"^ws: chan id 2: .* hart=[0-3] slices=(\d+)$", sec, re.M)
if len(ws2_chans) != 2:
    sys.exit(f"W4 验收失败: 期望 2 次 ws chan 2 记录，实际 {ws2_chans}\n{sec}")
ws2_before, ws2_after = int(ws2_chans[0]), int(ws2_chans[1])
if ws2_after != ws2_before:
    sys.exit(f"W4 验收失败: 冻结中的副核 ws 2 消耗了非零 CPU 切片 ({ws2_before} -> {ws2_after})")
require(r"^ws: recv -> NoData \(mailbox empty\)$", "ws 2 冻结期间不处理新消息")
require(r"^ws: recv <- ws 2 \(8B\): ok:held5$", "ws 2 解冻后处理冻结期间暂存消息")
require(r"^ws: recv <- ws 2 \(8B\): ok:thaw1$", "ws 2 解冻后新消息往返正常")
require(r"^ws: destroyed id 2$", "销毁 ws 2")
print(
    f"[W4] 0-CPU freeze verified: ws0 active {ws0_before}->{ws0_after} slices; "
    f"ws1 frozen delta={ws1_after - ws1_before} ({ws1_before}); "
    f"ws2 frozen delta={ws2_after - ws2_before} ({ws2_before})"
)
PYW4
# 一等交互工作区（Standby ws 1 + 动态 64 MiB ws 2 [ws2] / >）、daemon 切回提示符重绘与统一 80 列 CLI 帮助菜单验收
assert_command_output "ws list" "  1  ws1       interactive Standby     100   -    0    32 MiB  0" exact
assert_command_output "ws switch 2 || echo switch-compute-denied" "ws: cannot switch to id 2 (compute worker; only interactive workspaces support shell switching)" exact
assert_command_output "ws switch 2 || echo switch-compute-denied" "switch-compute-denied" exact
assert_command_output "ws create" "ws: created interactive workspace id 1 (32 MiB, smp) — run 'ws switch 1' to enter" exact
python3 - "$LOG" <<'PYWSCLI'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
m = re.search(
    r"^ws-cli-begin\n(.*?)^ws-cli-end\n",
    log,
    re.M | re.S,
)
if not m:
    sys.exit("WS/CLI 验收失败: 日志中缺少 ws-cli-begin..ws-cli-end 区间")
sec = m.group(1)

def require(pat, desc):
    if not re.search(pat, sec, re.M):
        sys.exit(f"WS/CLI 验收失败 [{desc}]: 未匹配 {pat!r}\n--- ws-cli section ---\n{sec}")

# 1. Unified 80-column CLI help menus all exit 0 and print grouped sections
require(r"^ScriptOS Shell - Command Reference$", "shell help 标题")
require(r"^Workspaces & Monitor:$", "shell help Workspaces 分组")
require(r"^Packages & Security:$", "shell help Packages 分组")
require(r"^Storage & Sync \(Lore\):$", "shell help Storage 分组")
require(r"^Files & Text:$", "shell help Files 分组")
require(r"^Shell Builtins:$", "shell help Builtins 分组")
require(r"^ws - Manage ScriptOS workspaces$", "ws --help 标题")
require(r"^lore - WorkspaceOverlay, branches, trash & CAS sync$", "lore --help 标题")
require(r"^caps - Principal & scoped Grant Table, /safe leases, templates & policy$", "caps --help 标题")
require(r"^top - Live 80x24 Workspace & S3 Process Telemetry Monitor$", "top --help 标题")
require(r"^ps - Process & thread list, IPC schemas, PIE ASLR maps & telemetry$", "ps --help 标题")
require(r"^pkg - Cordis declarative package graph manager$", "pkg --help 标题")
require(r"^run - Execute built-in demos, PIE ELF binaries, or \.wasm modules$", "run --help 标题")
require(r"^dmesg - Print or clear the workspace boot and kernel log$", "dmesg --help 标题")
require(r"^all-helps-ok$", "全部工具 --help 退出码为 0")

# 2. Dynamic interactive ws 2 (32 MiB guest + 32 MiB private RAMDISK) creation, boot, storage & destroy
require(
    r"^ws: created interactive workspace id 2 \(32 MiB, smp\) — run 'ws switch 2' to enter$",
    "动态创建交互工作区 ws 2",
)
require(r"^  2  ws2       interactive Frozen      100   -    0    32 MiB  0$", "ws list 显示新建 ws 2 (interactive Frozen 32 MiB)")
require(r"^ws: switching to workspace 2\.\.\.$", "切入 ws 2 前提示")
require(r"Workspace ws2 ready — type 'help' for commands, 'dmesg' for boot log\.", "ws 2 干净 2 行启动横幅")
require(r"\[ws2\] / > ", "ws 2 引导至 [ws2] / > 提示符")
require(r"data/", "ws 2 内 ls 列出 /data")
require(r"^ws2-no-disk-ok$", "ws 2 访问 /mnt/disk 返回结构化错误且不 panic")
require(r"^/mnt/disk\s+fat32\s+rw\s+unavailable$", "ws 2 内 df 报告 /mnt/disk unavailable 且不报错")
require(r"^hello-from-ws2$", "ws 2 读取刚写入文件")
require(r"^lore commit -> ok \(", "ws 2 私有 RAMDISK-backed Lore 卷提交")
require(r"^blktest -> read/write roundtrip byte-exact", "ws 2 blktest 读写闭环")
require(r"^blktest -> size ok \(16384 blocks x 512B\)$", "ws 2 DISK_RAM 为 8 MiB (16384 扇区)")
require(r"^ws: id 2: state Frozen, region 0x[0-9a-f]+ \(interactive\)\n  sched: wt=\d+ \(base 100\), hart=[0-3], mig=\d+, slices=[1-9]\d*, nvcsw=\d+$", "切回 ws 0 后 ws 2 自动冻结")

# 3. Daemon on ws 0 -> switch ws 1 -> switch back ws 0 cleanly redraws [ws0] / >
require(r"^ws daemon 0 on -> ok$", "开启 ws 0 daemon 模式")
require(r"^ws: id 0: state Running \[daemon\], region 0x85000000 \(interactive\)\n  sched: wt=\d+ \(base 100\), hart=[0-3], mig=\d+, slices=[1-9]\d*, nvcsw=\d+$", "ws 1 观测到 ws 0 为 Running [daemon]")
require(r"^daemon-redraw-ok$", "daemon 模式下切回 ws 0 提示符重绘并正常接收命令")
require(r"^ws daemon 0 off -> ok$", "关闭 ws 0 daemon 模式")

# 4. Destroy ws 2 reclaims 64 MiB cleanly
require(r"^ws: destroyed id 2$", "销毁动态交互工作区 ws 2")
require(r"^ws: status id 2 -> InvalidArg$", "销毁后 ws 2 状态为 InvalidArg")
require(r"^ws2-reclaimed-ok$", "ws 2 销毁回收验收")
print("[WS/CLI] dynamic interactive ws 2 ([ws2] / >, RAMDISK Lore + blktest), daemon prompt redraw & all 80-col CLI help menus verified")
PYWSCLI
# Round 1 High-Impact Interactive UX Polish 端到端验收
python3 - "$LOG" <<'PYUXR1'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
m = re.search(
    r"^ux-r1-begin\n(.*?)^ux-r1-end\n",
    log,
    re.M | re.S,
)
if not m:
    sys.exit("UX-R1 验收失败: 日志中缺少 ux-r1-begin..ux-r1-end 区间")
sec = m.group(1)

def require(pat, desc, text=sec):
    if not re.search(pat, text, re.M):
        sys.exit(f"UX-R1 验收失败 [{desc}]: 未匹配 {pat!r}\n--- UX-R1 section ---\n{text}")

def forbid(pat, desc, text=sec):
    if re.search(pat, text, re.M):
        sys.exit(f"UX-R1 验收失败 [{desc}]: 不应出现 {pat!r}\n--- UX-R1 section ---\n{text}")

# 1. 16 KiB stdout pipe capture (no clipping on ls -l /bin or top -b)
require(r"^56$", "ls -l /bin | wc -l 完整捕获 56 行")
require(r"^24$", "top -b | wc -l 完整捕获 24 行")
forbid(r"pipe output truncated", "ls -l /bin 与 top -b 不应触发 16 KiB 截断警告")

# 2. Shell quoted arguments + unclosed quote error
require(r"^13$", "双引号空格参数写入精确 13 字节")
require(r"^hello   world$", "grep/echo 双引号保留多空格")
require(r"^a \| b$", "echo 单引号内管道符不切分")
require(r"^empty-quote-ok$", "test -z \"\" 空引号参数匹配为真")
require(r"^shell: syntax error: unclosed quote$", "未闭合引号输出结构化语法错误")

# 3. Unified -h / --help on file & text tools
require(r"^ls - List directory entries$", "ls --help 输出")
require(r"^grep - Search lines matching a literal substring$", "grep --help 输出")
require(r"^wc - Count lines and bytes in a file or stdin$", "wc --help 输出")
require(r"^cat - Display file or standard input contents$", "cat --help 输出")
require(r"^echo - Print arguments to standard output$", "echo --help 输出")
require(r"^pwd - Print the current working directory$", "pwd --help 输出")
require(r"^file-helps-ok$", "文件/文本工具 --help 均以退出码 0 返回")

# 4. Per-Workspace 4 KiB Virtual Console Ring Buffer + ws logs + switch auto-flush
fg_window = re.search(r"ws: switching to workspace 0\.\.\.\n(.*?)^fg-clean-marker\n", sec, re.M | re.S)
if not fg_window:
    sys.exit(f"UX-R1 验收失败: 未找到 ws 0 前台静默隔离窗口\n{sec}")
forbid(r"bg-from-ws1", "后台 daemon ws 1 输出绝不污染 ws 0 前台终端", fg_window.group(1))
require(r"^ws: logs id 1:\nbg-from-ws1\nws: logs id 1 -> \d+ bytes$", "ws logs 1 只读转储后台缓存输出")
require(r"^ws: logs id 1:\nbg-from-ws1\nws: logs id 1 -> \d+ bytes \(cleared\)$", "ws logs 1 --clear 转储并清空")
require(r"^ws: id 1 has no buffered output$", "清空后 ws logs 1 报告无缓存输出")
require(
    r"^--- \[ws 1 buffered output \(\d+B\)\] ---\nbg-flush-ws1\n--- \[end buffered output\] ---$",
    "ws switch 1 自动刷出后台缓存输出",
)

# 5. Global Ctrl-C (0x03) at prompt and interrupting foreground sleep 30 with zero leaked PIDs
require(r"\^C", "Ctrl-C 回显 ^C")
forbid(r"^prompt-abort-nope$", "提示符 Ctrl-C 取消输入行不执行")
require(r"^ps -> 11 entries \(list printed by service-pm\)$", "Ctrl-C 中断子进程后无残留 PID 泄漏")
require(r"^after-ctrl-c-ok$", "Ctrl-C 中断后 Shell 恢复正常命令执行")
print("[UX-R1] 16KiB pipe (42L ls / 24L top -b), quoted args, --help, per-ws VCon/logs & live Ctrl-C verified")
PYUXR1
# Round 2A + Round 2B-2 + Round 2B-1 (pre-reboot) 端到端验收
python3 - "$LOG" <<'PYR2'
from pathlib import Path
import re
import sys

raw = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
ansi_re = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
plain = ansi_re.sub("", raw)

def section_plain(start_tag, end_tag, label):
    m = re.search(
        rf"^{re.escape(start_tag)}\n(.*?)^{re.escape(end_tag)}\n",
        plain,
        re.M | re.S,
    )
    if not m:
        sys.exit(f"{label} 验收失败: 日志中缺少 {start_tag}..{end_tag} 区间")
    return m.group(1)

def section_raw(start_tag, end_tag, label):
    m = re.search(
        rf"\n{re.escape(start_tag)}\n(.*?)\n{re.escape(end_tag)}\n",
        raw,
        re.S,
    )
    if not m:
        sys.exit(f"{label} 验收失败: 原始日志中缺少 {start_tag}..{end_tag} 区间")
    return m.group(1)

def require(pat, desc, text, label):
    if not re.search(pat, text, re.M):
        sys.exit(f"{label} 验收失败 [{desc}]: 未匹配 {pat!r}\n--- {label} section ---\n{text}")

def forbid(pat, desc, text, label):
    if re.search(pat, text, re.M):
        sys.exit(f"{label} 验收失败 [{desc}]: 不应出现 {pat!r}\n--- {label} section ---\n{text}")

# 1. Round 2A: Shell Essentials & Interactive /bin/top + Live Ctrl-C Restore
s2a = section_plain("r2a-begin", "r2a-end", "Round-2A")
s2a_raw = section_raw("r2a-begin", "r2a-end", "Round-2A")
require(r"^scriptos 0$", 'export TAG=scriptos ; echo "$TAG" $?', s2a, "Round-2A")
require(r"^\$TAG \$\?$", "单引号保留字面 $TAG $?", s2a, "Round-2A")
require(r"^\s*\d+\s+echo r2a-begin$", "history 列出近期命令", s2a, "Round-2A")
require(r"^history: cleared$", "history -c 清空历史", s2a, "Round-2A")
require(r"^alpha 10\nbeta 20\ngamma 30$", "4 级管道 cat|grep|sort|uniq 干净输出", s2a, "Round-2A")
require(r"^2$", ">> 追加重定向产生 2 行", s2a, "Round-2A")
require(r"^after-semi 1$", "; 在失败后继续执行且 $? 捕获退出码 1", s2a, "Round-2A")
require(r"\[sort: sys\]", "top 按首次 s 切换至 sys 排序", s2a_raw, "Round-2A")
require(r"Processes \[sort: ipc\]", "top 按第二次 s 切换至 ipc 排序并完整渲染", s2a_raw, "Round-2A")
require(r"\[refreshed\]", "top 按 r 触发立即刷新重绘", s2a_raw, "Round-2A")
require(r"\x1b\[\?25h\x1b\[\?1049l\x1b\[0m", "top 退出恢复光标与主屏幕", s2a_raw, "Round-2A")
require(r"^top-exit 0$", "top 按 q 退出码为 0", s2a, "Round-2A")
require(
    r"\^C\n\x1b\[\?25h\x1b\[\?1049l\x1b\[0m\x1b\[36m\[ws0\]\x1b\[0m \x1b\[1;34m/\x1b\[0m \x1b\[31m\[130\] >\x1b\[0m ",
    "top Ctrl-C 硬中断后 Shell 自动恢复光标与主屏并显示红色 [130] >",
    s2a_raw,
    "Round-2A",
)
require(r"^top-ctrlc-exit 130$", "top Ctrl-C 退出码为 130", s2a, "Round-2A")
require(r"^ps -> 11 entries \(list printed by service-pm\)$", "top Ctrl-C 中断后无 PID 泄漏", s2a, "Round-2A")

# 2. Round 2B-2: Live Two-VM ws 1 -> ws 0 32B Mailbox Incremental CAS Sync
s2b2 = section_plain("r2b2-begin", "r2b2-end", "Round-2B-2")
m_pull = re.search(
    r"^lore sync pull-ws 1 -> shadow/ws1 ok \(new=(\d+), dedup=(\d+), bytes=(\d+)\)$",
    s2b2,
    re.M,
)
if not m_pull:
    sys.exit(f"Round-2B-2 验收失败: 未找到 lore sync pull-ws 1 -> shadow/ws1 ok\n{s2b2}")
pull_new, pull_dedup, pull_bytes = map(int, m_pull.groups())
if pull_new == 0 or pull_bytes == 0:
    sys.exit(f"Round-2B-2 验收失败: 首次跨 VM 增量同步应拉取新对象且 bytes>0，实际 new={pull_new} bytes={pull_bytes}")

fg_sync_win = re.search(
    r"ws: switching to workspace 0\.\.\.\n(.*?)^ws1-shadow-ro\n",
    s2b2,
    re.M | re.S,
)
if not fg_sync_win:
    sys.exit(f"Round-2B-2 验收失败: 未找到 ws 0 前台同步窗口\n{s2b2}")
forbid(r"lore sync serve-ws 0 main -> ok", "后台 ws 1 serve-ws 输出不污染 ws 0 前台终端", fg_sync_win.group(1), "Round-2B-2")

require(r"^live-ws1-to-ws0$", "/shadow/ws1/data/from-ws1.txt 内容逐字节一致", s2b2, "Round-2B-2")
require(r"^ws1-local-excluded$", "LocalOnly 文件在跨 VM 同步中被过滤", s2b2, "Round-2B-2")
require(r"^write: /shadow/ws1/data/deny\.txt: read-only file system$", "/shadow/ws1 严格只读 EROFS", s2b2, "Round-2B-2")
require(r"^ws1-shadow-ro$", "/shadow/ws1 写拒绝返回非零码", s2b2, "Round-2B-2")
m_serve = re.search(
    r"^lore sync serve-ws 0 main -> ok \(adv=(\d+)B, delta=(\d+)B, objects=(\d+)\)$",
    s2b2,
    re.M,
)
if not m_serve:
    sys.exit(f"Round-2B-2 验收失败: ws logs 1 中未找到 lore sync serve-ws 0 main -> ok\n{s2b2}")
adv_b, dlt_b, obj_n = map(int, m_serve.groups())
if adv_b == 0 or dlt_b != pull_bytes or obj_n == 0:
    sys.exit(
        f"Round-2B-2 验收失败: serve-ws ({adv_b}B adv, {dlt_b}B delta, {obj_n} objs) 与 pull-ws ({pull_bytes}B) 不一致"
    )
require(r"^ws daemon 1 off -> ok$", "清理关闭 ws 1 daemon", s2b2, "Round-2B-2")
require(r"^ws freeze 1 -> ok$", "清理冻结 ws 1", s2b2, "Round-2B-2")

# 3. Round 2B-1 (pre-reboot setup)
s2b1 = section_plain("r2b1-begin", "r2b1-end", "Round-2B-1-Pre")
require(r"^caps template load /tmp/persist-t\.cap -> ok \(persist-t caps=0x07 ttl_ms=0\)$", "注册自定义模板 persist-t", s2b1, "Round-2B-1-Pre")
require(r"^caps system set-max-safe-ttl 25000 -> ok \(prev=60000\)$", "更新 max_safe_ttl_ms=25000", s2b1, "Round-2B-1-Pre")
require(r"^caps system set-experimental on -> ok \(prev=off\)$", "开启 experimental=on", s2b1, "Round-2B-1-Pre")

# 4. Batch UX-2: df / which / free / uptime / uname, cd / cd -, alias / unalias & history -w
sux2 = section_plain("ux2-begin", "ux2-end", "Batch-UX-2")
require(r"^MOUNT\s+TYPE\s+ACCESS\s+DETAIL$", "df 表头", sux2, "Batch-UX-2")
require(r"^/data\s+lore\s+rw\s+branch=keep \d+/16383 KiB \(vol 32768 KiB, a0\)$", "df /data 真实 Lore 卷容量", sux2, "Batch-UX-2")
require(r"^/safe\s+lore-safe\s+rw\(lease\)\s+per-package timeboxed CAP_SAFE_ACCESS$", "df /safe 状态", sux2, "Batch-UX-2")
require(r"^/tmp\s+ramfs\s+rw\s+ephemeral per-app ramfs$", "df /tmp 状态", sux2, "Batch-UX-2")
require(r"^/mnt\s+mntfs\s+ro\(root\)\s+explicit external mount root$", "df /mnt 根状态", sux2, "Batch-UX-2")
require(r"^/mnt/disk\s+fat32\s+rw\s+[1-9]\d* KiB$", "df /mnt/disk 容量", sux2, "Batch-UX-2")
require(r"^/app\s+appfs\s+ro\s+current package manifest & payload$", "df /app 状态", sux2, "Batch-UX-2")
require(r"^/deps\s+depsfs\s+ro\s+direct-only dependency projection$", "df /deps 状态", sux2, "Batch-UX-2")
if re.search(r"^/disk\s", sux2, re.M):
    sys.exit(f"Batch-UX-2 验收失败: df 不应保留遗留 /disk 行\n{sux2}")
require(r"^/bin\s+sysimg\s+ro\s+56 system PIEs \([1-9]\d* KiB\)$", "df /bin 56 system PIEs", sux2, "Batch-UX-2")
require(r"^/pkg\s+pkgfs\s+ro\s+4 active packages$", "df /pkg 活动包计数", sux2, "Batch-UX-2")
require(r"^/trash\s+lore-ro\s+ro\s+1 archived workspaces$", "df /trash 归档计数", sux2, "Batch-UX-2")
require(r"^/shadow\s+lore-ro\s+ro\s+2 shadow views$", "df /shadow 视图计数", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > df \| grep /pkg\n/pkg\s+pkgfs\s+ro\s+4 active packages$", "df 管道过滤", sux2, "Batch-UX-2")
require(r"^df - Report ScriptOS mounted spaces, types and live status$", "df --help", sux2, "Batch-UX-2")

require(r"^cd: shell builtin$", "which builtin", sux2, "Batch-UX-2")
require(r"^/bin/ls  \(system PIE\)$", "which system PIE", sux2, "Batch-UX-2")
require(r"^/pkg/sum  \(official package\)$", "which official package", sux2, "Batch-UX-2")
require(r"^/pkg/@3/community/sum  \(qualified package\)$", "which qualified package", sux2, "Batch-UX-2")
require(r"^/pkg/@2/sum  \(package\)$", "which explicit /pkg path", sux2, "Batch-UX-2")
require(r"^which: nope: not found$", "which missing command error", sux2, "Batch-UX-2")
require(r"^which-exit-1$", "which exits 1 when any arg missing", sux2, "Batch-UX-2")
require(r"^which-ok$", "which exits 0 when all args resolve", sux2, "Batch-UX-2")
require(r"^which - Locate shell builtins, /bin system PIEs, or active /pkg packages$", "which --help", sux2, "Batch-UX-2")

require(r"^POOL\s+TOTAL\s+USED\s+FREE\s+UNIT$", "free 表头", sux2, "Batch-UX-2")
m_ux2_blk = re.search(r"^blocks \(2M\)\s+(\d+) MiB\s+\d+ MiB\s+\d+ MiB\s+\d+/(\d+) blocks$", sux2, re.M)
m_ux2_pg = re.search(r"^pages  \(4K\)\s+(\d+) KiB\s+[1-9]\d* KiB\s+\d+ KiB\s+[1-9]\d*/(\d+) pages$", sux2, re.M)
if not (m_ux2_blk and m_ux2_pg) or int(m_ux2_blk[2]) * 2 + (int(m_ux2_pg[2]) // 512) * 2 != 30:
    sys.exit(f"Batch-UX-2 验收失败: free 统一池总容量应等于 15 帧 (30 MiB = 32 MiB - 2 MiB kernel)\n{sux2}")
require(r"^ws quota\s+32 MiB\s+\(workspace ws0\)$", "free ws quota 行", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > free \| wc -l\n4$", "free 管道 4 行", sux2, "Batch-UX-2")
require(r"^free - Display service-mm 2MiB/4KiB memory pools and workspace quota$", "free --help", sux2, "Batch-UX-2")

require(r"^up \d{2}:\d{2}:\d{2}, [1-9]\d* workspaces \([1-9]\d* interactive\), [1-9]\d* procs$", "uptime 输出行", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > uptime \| wc -l\n1$", "uptime 管道 1 行", sux2, "Batch-UX-2")
require(r"^uptime - Show system uptime, active workspaces and live process count$", "uptime --help", sux2, "Batch-UX-2")

require(r"^\[ws0\] / > uname\nScriptOS$", "uname 默认输出", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > uname -s\nScriptOS$", "uname -s", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > uname -r\n0\.2$", "uname -r", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > uname -m\nriscv64$", "uname -m", sux2, "Batch-UX-2")
require(r"^\[ws0\] / > uname -a\nScriptOS 0\.2 riscv64 HiveBase$", "uname -a", sux2, "Batch-UX-2")
require(r"^uname: -z: invalid option$", "uname 非法选项报错", sux2, "Batch-UX-2")
require(r"^uname-bad-flag$", "uname 非法选项返回非零码", sux2, "Batch-UX-2")
require(r"^uname - Print ScriptOS system identification$", "uname --help", sux2, "Batch-UX-2")

require(r"^\[ws0\] /data > pwd\n/data$", "裸 cd 进入 /data", sux2, "Batch-UX-2")
require(r"^\[ws0\] /tmp > cd -\n/data\n\[ws0\] /data > pwd\n/data$", "cd - 返回 OLDPWD (/data) 并打印路径", sux2, "Batch-UX-2")

require(r"^alias blocks='reg look'$", "alias 列表展示已有别名", sux2, "Batch-UX-2")
require(r"^alias bsize='blk size'$", "alias 列表展示新建别名 bsize", sux2, "Batch-UX-2")
require(r"^65536 512$", "bsize 0 执行别名成功", sux2, "Batch-UX-2")
require(r"^unalias: nope: not found$", "unalias 未知别名报错", sux2, "Batch-UX-2")
require(r"^unalias-miss-ok$", "unalias 未知别名返回退出码 1", sux2, "Batch-UX-2")
require(r"^\(no aliases\)$", "unalias -a 清空后 alias 报告 (no aliases)", sux2, "Batch-UX-2")
require(r"^hist-persist-marker$", "写入冷重启历史标记命令", sux2, "Batch-UX-2")

# 5. Batch UX-3: Workspace naming, Ctrl-] global hotkeys, /bin/more pager & /bin/edit full-screen editor
sux3 = section_plain("ux3-begin", "ux3-end", "Batch-UX-3")
sux3_raw = section_raw("ux3-begin", "ux3-end", "Batch-UX-3")
require(
    r"^ws: created interactive workspace id 2 \(dev, 32 MiB, smp\) — run 'ws switch dev' to enter$",
    "ws create dev 创建命名交互工作区",
    sux3,
    "Batch-UX-3",
)
require(r"^  2  dev       interactive Frozen      100   -    0    32 MiB  0$", "ws list 显示 NAME 列 dev", sux3, "Batch-UX-3")
require(r"^\[dev\] / > ws rename dev lab$", "ws switch dev 提示符显示 [dev] / >", sux3, "Batch-UX-3")
require(r"^ws: renamed workspace 2 -> lab$", "ws rename dev lab 成功", sux3, "Batch-UX-3")
require(r"^\[lab\] / > ws switch 0$", "ws rename 后提示符即时更新为 [lab] / >", sux3, "Batch-UX-3")
require(r"^ws: destroyed id 2$", "ws destroy lab 按名称销毁", sux3, "Batch-UX-3")
require(r"^\[workspaces\] \*0:ws0\(FG\)  1:ws1\(FRZ\)$", "Ctrl-] l 输出紧凑工作区实时摘要", sux3, "Batch-UX-3")
require(r"\[ws1\] /tmp > ", "Ctrl-] 1 瞬时切换前台至 ws 1", sux3, "Batch-UX-3")
require(r"\[ws0\] / > more --help", "Ctrl-] 0 瞬时切换前台回 ws 0", sux3, "Batch-UX-3")
require(r"^more - Interactive terminal pager \(transparent pass-through when piped\)$", "more --help", sux3, "Batch-UX-3")
require(r"^\[ws0\] / > ls /bin \| more \| wc -l\n56$", "ls /bin | more | wc -l 管道透传精确 56 行", sux3, "Batch-UX-3")
require(r"--More--\(\d+%\)", "more 交互模式显示 --More-- 提示条", sux3, "Batch-UX-3")
require(r"^line 30 payload$", "more 按 Space 翻页显示到第 30 行", sux3, "Batch-UX-3")
require(r"^edit - Lightweight 80x24 full-screen text editor$", "edit --help", sux3, "Batch-UX-3")
require(r"\x1b\[\?1049h", "edit 进入备用屏幕", sux3_raw, "Batch-UX-3")
require(r"\x1b\[\?25h\x1b\[\?1049l\x1b\[0m", "edit 退出恢复光标与主屏幕", sux3_raw, "Batch-UX-3")
require(r"Saved 21 bytes", "edit Ctrl-S 保存 21 字节", sux3, "Batch-UX-3")
require(r"Save failed: read-only file system", "edit 保存只读文件显示 read-only file system", sux3, "Batch-UX-3")
require(r"\[ws0\] / > cat /tmp/edited\.txt\nhello editor\nline two$", "cat /tmp/edited.txt 验证编辑器保存内容逐字节一致", sux3, "Batch-UX-3")

print(
    f"[Round-2A/2B-2/UX-2/UX-3] Shell essentials + live top + ws1->ws0 sync OK; "
    f"56/56 PIEs, ws naming ([dev]/[lab]), Ctrl-] hotkeys, /bin/more & /bin/edit verified"
)

# 6. Foundation 1 & 2 (Boot 1): 4-Core Attention SMP + Live lore gc Dual-Arena Compaction
ssg = section_plain("smp-gc-begin", "smp-gc-end", "SMP-GC-Boot1")
require(r"^ws: attention id 1 -> ok \(base=400, eff=[4-9]\d{2}\)$", "ws attention 1 high 设置 400", ssg, "SMP-GC-Boot1")
require(r"^  sched: wt=[4-9]\d{2} \(base 400\), hart=[0-3], mig=\d+, slices=\d+, nvcsw=\d+$", "ws status 1 反映权重 400", ssg, "SMP-GC-Boot1")
require(r"^  1  ws1       interactive Daemon      [4-9]\d{2}\s+h[0-3]\s+\d+\s+32 MiB  \d+$", "ws list 反映 ws 1 权重 >=400", ssg, "SMP-GC-Boot1")
require(r"^ws: attention id 1 -> ok \(base=100, eff=\d+\)$", "ws attention 1 normal 恢复 100", ssg, "SMP-GC-Boot1")
require(r"^ws: attention id 1 -> ok \(base=150, eff=\d+\)$", "ws attention 1 150 设置自定义权重", ssg, "SMP-GC-Boot1")
require(r"^  sched: wt=\d+ \(base 150\), hart=[0-3], mig=\d+, slices=\d+, nvcsw=\d+$", "ws status 1 反映自定义权重 150", ssg, "SMP-GC-Boot1")
require(r"^att-zero-denied$", "ws attention 1 0 被拒绝", ssg, "SMP-GC-Boot1")
require(r"^att-over-denied$", "ws attention 1 10001 被拒绝", ssg, "SMP-GC-Boot1")
require(r"^ws: recv <- ws 2 \(8B\): ok:smp4$", "4 核并发下 ws 0 + daemon ws 1 + compute ws 2 往返正常", ssg, "SMP-GC-Boot1")
mig_counts = [int(x) for x in re.findall(r"mig=(\d+)", ssg)]
if not mig_counts or sum(mig_counts) == 0:
    sys.exit(f"SMP-GC-Boot1 验收失败: 期望 4 核对称无绑定调度产生跨核迁移 (mig>0)，实际 {mig_counts}\n{ssg}")
require(r"^volume: \d+/16383 KiB \(total 32768 KiB, arena 0, live [1-9]\d* objs\)$", "GC 前 lore status 报告 32 MiB 卷 (arena 0)", ssg, "SMP-GC-Boot1")
require(r"^/data\s+lore\s+rw\s+branch=keep \d+/16383 KiB \(vol 32768 KiB, a0\)$", "GC 前 df 报告 32 MiB 卷 (a0)", ssg, "SMP-GC-Boot1")
m_gc = re.search(
    r"^lore gc -> ok \(reclaimed (\d+) objs / (\d+) bytes, sectors (\d+) -> (\d+), arena (\d+)\)$",
    ssg,
    re.M,
)
if not m_gc:
    sys.exit(f"SMP-GC-Boot1 验收失败: 缺少 lore gc 成功输出\n{ssg}")
gc_objs, gc_bytes, gc_s_before, gc_s_after, gc_arena = map(int, m_gc.groups())
if gc_objs == 0 or gc_bytes == 0 or gc_s_after >= gc_s_before or gc_arena != 1:
    sys.exit(
        f"SMP-GC-Boot1 验收失败: lore gc 期望 reclaimed>0、sectors 下降且切至 arena 1，"
        f"实际 objs={gc_objs}, bytes={gc_bytes}, sectors={gc_s_before}->{gc_s_after}, arena={gc_arena}"
    )
require(r"^volume: \d+/16383 KiB \(total 32768 KiB, arena 1, live [1-9]\d* objs\)$", "GC 后 lore status 切至 arena 1", ssg, "SMP-GC-Boot1")
require(r"^/data\s+lore\s+rw\s+branch=keep \d+/16383 KiB \(vol 32768 KiB, a1\)$", "GC 后 df 切至 a1", ssg, "SMP-GC-Boot1")
print(
    f"[Foundation-1&2 Boot1] 4-core Attention SMP (ws attention high/normal/150) & "
    f"lore gc (reclaimed {gc_objs} objs / {gc_bytes}B, sectors {gc_s_before}->{gc_s_after}, arena {gc_arena}) OK"
)

# 7. Foundation 3 & 4 (Boot 1): MAX_PROCS=32, Attention Scheduler, Streaming Pipes, Background Jobs/fg/kill & PLIC UART0 RX IRQs
sf34 = section_plain("f3-f4-begin", "f3-f4-end", "Foundation-3&4")
require(r"^jobs: shell builtin$", "which jobs", sf34, "Foundation-3&4")
require(r"^fg: shell builtin$", "which fg", sf34, "Foundation-3&4")
require(r"^/bin/kill  \(system PIE\)$", "which kill (45th PIE)", sf34, "Foundation-3&4")
require(r"^jobs - List running and completed background jobs$", "jobs --help", sf34, "Foundation-3&4")
require(r"^fg - Bring a background job to the foreground \(weight 400\)$", "fg --help", sf34, "Foundation-3&4")
require(r"^kill - Terminate a running user process or background job$", "kill --help", sf34, "Foundation-3&4")
require(r"^shell: background pipeline unsupported$", "后台多级管道结构化拒绝", sf34, "Foundation-3&4")
require(r"^bg-pipe-rc-2$", "后台管道拒绝返回退出码 2", sf34, "Foundation-3&4")
require(r"^shell: cannot run builtin in background$", "后台内建命令结构化拒绝", sf34, "Foundation-3&4")
require(r"^bg-builtin-rc-2$", "后台内建拒绝返回退出码 2", sf34, "Foundation-3&4")
require(r"^\[1\] 10$", "sleep 2 & 启动后台作业 [1] pid 10", sf34, "Foundation-3&4")
require(r"^\[1\]  Running  pid 10  sleep$", "jobs 显示 [1] Running pid 10 sleep", sf34, "Foundation-3&4")
require(r"^pid 10 \S+ sys=\d+ ipc=\d+/\d+\(\d+B\) pf=\d+ stk=\d+ pages=\d+ cap=\d+/\d+ wt=50$", "后台作业权重 wt=50", sf34, "Foundation-3&4")
require(r"^fg-rc-0$", "fg %1 提升前台完成并返回 0", sf34, "Foundation-3&4")
require(r"^00000020 05e5ce65$", "后台 < file 私有 4KiB stdin 页免受并发前台 < file 覆盖", sf34, "Foundation-3&4")
require(r"^48640$", "并发前台 wc -c < /mnt/disk/input.bin 精确 48640 字节", sf34, "Foundation-3&4")
require(r"^\[1\]  Running  pid 10  sleep\n\[2\]  Running  pid 11  sleep$", "双并发后台作业 [1] 与 [2] 同时 Running", sf34, "Foundation-3&4")
require(r"^kill: terminated pid 10$", "kill %1 按作业号中止 pid 10", sf34, "Foundation-3&4")
require(r"^kill: terminated pid 11$", "kill 11 按 PID 中止 pid 11", sf34, "Foundation-3&4")
require(r"^\[1\]  Done\(137\)  pid 10  sleep\n\[2\]  Done\(137\)  pid 11  sleep$", "jobs 回收两个被 kill 作业 Done(137)", sf34, "Foundation-3&4")
require(r"^\(no jobs\)$", "回收后 jobs 显示 (no jobs)", sf34, "Foundation-3&4")
require(r"^kill: 1: permission denied \(protected system service\)$", "kill 1 系统服务保护拦截", sf34, "Foundation-3&4")
require(r"^kill-pm-denied$", "kill 1 返回非零退出码", sf34, "Foundation-3&4")
require(r"^kill: 9: permission denied \(protected system service\)$", "kill 9 Shell 保护拦截", sf34, "Foundation-3&4")
require(r"^kill-shell-denied$", "kill 9 返回非零退出码", sf34, "Foundation-3&4")
require(r"^kill: %9: no such job$", "kill %9 不存在作业报错", sf34, "Foundation-3&4")
require(r"^kill-nojob-ok$", "kill %9 返回非零退出码", sf34, "Foundation-3&4")
require(r"^0000be00 2bbd67c5$", "4 级 >16KiB (48640B) 原生流式环形管道零截断校验和一致", sf34, "Foundation-3&4")
require(r"^stream4-no-tmp$", "原生流式管道零 /tmp/.pipe 临时文件", sf34, "Foundation-3&4")
require(r"^32$", "cat | head -c 32 | wc -c 读端提前退出 BrokenPipe 正常收敛", sf34, "Foundation-3&4")
require(r"^ps -> 11 entries \(list printed by service-pm\)$", "流式管道与后台作业结束后零 PID 泄漏", sf34, "Foundation-3&4")
irq_samples = [int(x) for x in re.findall(r"^ws: uart0_irqs=(\d+)$", sf34, re.M)]
if len(irq_samples) != 2 or irq_samples[0] <= 0 or irq_samples[1] <= irq_samples[0]:
    sys.exit(
        f"Foundation-4 验收失败: 期望 PLIC UART0 RX 硬件中断计数 >0 且在后续交互唤醒后严格递增，实际 {irq_samples}\n{sf34}"
    )
print(
    f"[Foundation-3&4 Boot1] 45 PIEs (/bin/kill), bg jobs (wt=50->400, private stdin), "
    f"4-stage 48640B streaming pipe + BrokenPipe, & PLIC UART0 IRQs ({irq_samples[0]}->{irq_samples[1]}) OK"
)

# 8. Foundation 5 (Boot 1): 4 KiB W^X PIE Services, Unified service-mm + Online Interactive ws grow/shrink, & Supervision Tree
sf5 = section_plain("f5-begin", "f5-end", "Foundation-5")
require(r"^ws: grew id 0, size 40 MiB$", "交互式 ws 0 在线扩容至 40 MiB", sf5, "Foundation-5")
require(r"^ws: id 0, size 40 MiB$", "扩容后 ws quota 0 报告 40 MiB", sf5, "Foundation-5")
require(r"^ws quota\s+40 MiB\s+\(workspace ws0\)$", "扩容后 free 感知 ws quota 40 MiB", sf5, "Foundation-5")
require(r"^ws: shrunk id 0, size 32 MiB$", "MM 协同安全缩容交互式 ws 0 回 32 MiB", sf5, "Foundation-5")
free_blocks_rows = re.findall(r"^blocks \(2M\)\s+(\d+) MiB\s+(\d+) MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", sf5, re.M)
free_pages_rows = re.findall(r"^pages  \(4K\)\s+(\d+) KiB\s+(\d+) KiB\s+\d+ KiB\s+(\d+)/(\d+) pages$", sf5, re.M)
if len(free_blocks_rows) != 4 or len(free_pages_rows) != 4:
    sys.exit(f"Foundation-5 验收失败: 期望 4 次 free 采样，实际 blocks={len(free_blocks_rows)} pages={len(free_pages_rows)}\n{sf5}")
pools_mib = [int(b[3]) * 2 + (int(p[3]) // 512) * 2 for b, p in zip(free_blocks_rows, free_pages_rows)]
if pools_mib != [30, 38, 30, 30]:
    sys.exit(f"Foundation-5 验收失败: 统一池总帧容量序列应为 [30, 38, 30, 30] MiB，实际 {pools_mib}\n{sf5}")
require(r"^caps supervise-fault vfs -> CapDenied$", "非封存 caps 拒绝触发监督故障注入", sf5, "Foundation-5")
require(r"^unsealed-supervise-denied$", "非封存 caps 拒绝返回非零码", sf5, "Foundation-5")
require(r"^caps supervise-fault pm -> InvalidArg$", "根账本服务 PM 拒绝注入监督故障", sf5, "Foundation-5")
require(r"^root-supervise-rejected$", "根服务拒绝返回非零码", sf5, "Foundation-5")
for pid_n, svc_n in [
    (3, "service-ipc-reg"),
    (5, "service-blk"),
    (4, "service-store"),
    (6, "service-vfs"),
    (7, "service-assembler"),
    (8, "service-net"),
]:
    require(
        rf"^\[service-pm\]\[supervise\] service pid {pid_n} \({svc_n}\) terminated unexpectedly \(cause=Fault\) — reclaiming & respawning$",
        f"{svc_n} 故障捕获与回收重启审计",
        sf5,
        "Foundation-5",
    )
    require(
        rf"^\[service-pm\]\[supervise\] service pid {pid_n} \({svc_n}\) recovered \(respawn #1\)$",
        f"{svc_n} 恢复完成审计",
        sf5,
        "Foundation-5",
    )
    require(
        rf"^caps supervise-fault {svc_n} \(pid {pid_n}\) -> ok \(respawns=1, stale_handle=InvalidPid\)$",
        f"{svc_n} 确定性 PID 重生与旧能力句柄 ABA 失效验证",
        sf5,
        "Foundation-5",
    )
require(
    r"^\[service-pm\]\[supervise\] service-vfs remounting committed Lore tip \(uncommitted overlay/tmpfs discarded\)$",
    "service-vfs 重挂载已提交 Lore tip 审计",
    sf5,
    "Foundation-5",
)
require(r"^6 0$", "service-ipc-reg 重生后 call reg look vfs 恢复", sf5, "Foundation-5")
require(r"^ipc-reg schemas: 7 services$", "service-ipc-reg 重生后完整恢复 7 服务契约表", sf5, "Foundation-5")
require(r"^blktest -> read/write roundtrip byte-exact", "service-blk 重生后块数据面恢复", sf5, "Foundation-5")
require(r"^lore status -> branch=keep dirty=0 ", "service-store 重生后持久化分支状态恢复", sf5, "Foundation-5")
require(r"^vfs-uncommitted-discarded-ok$", "service-vfs 重生后丢弃未提交 Overlay 脏草稿", sf5, "Foundation-5")
require(r"^vfs-tmpfs-reset-ok$", "service-vfs 重生后重置易失 tmpfs", sf5, "Foundation-5")
require(r"^alpha-keep$", "service-vfs 重生后已提交 /data/reboot.txt 完好", sf5, "Foundation-5")
require(r"^00000020 05e5ce65$", "各服务重生后 Cordis /pkg/sum 正常执行", sf5, "Foundation-5")
require(r"^HELLO from package launch", "service-assembler 重生后 Cordis 包启动恢复", sf5, "Foundation-5")
require(r"^netstat -> throughput 0 bps$", "常驻 service-net 重生后 netstat 即时响应", sf5, "Foundation-5")
require(r"^net: channel=simulated frames=8 rx_bytes=8192", "常驻 service-net 重生后 run net 渠道往返正常", sf5, "Foundation-5")
require(r"^ps -> 11 entries \(list printed by service-pm\)$", "6 大受监督服务崩溃恢复后零 PID 泄漏", sf5, "Foundation-5")
if int(free_blocks_rows[3][2]) != int(free_blocks_rows[0][2]) or int(free_pages_rows[3][2]) > int(free_pages_rows[0][2]):
    sys.exit(
        f"Foundation-5 验收失败: 6 次受监督服务崩溃恢复前后内存池存在泄漏 "
        f"blocks {free_blocks_rows[0][2]}->{free_blocks_rows[3][2]}, "
        f"pages {free_pages_rows[0][2]}->{free_pages_rows[3][2]}\n{sf5}"
    )
print(
    f"[Foundation-5 Boot1] 9x 4KiB W^X PIE services, online ws0 grow/shrink (32->40->32 MiB, pools={pools_mib} MiB), "
    f"& 6/6 supervised service fault recovery (0 block/page leaks, ABA InvalidPid) OK"
)

# 9. ADR-T1 3-Tier Versioned Env + VirtIO/Simulated Network Micro-Stack & Tools (Boot 1)
sen = section_plain("env-net-begin", "env-net-end", "ADR-T1&Net-Boot1")
for bin_n in ("env", "ifconfig", "ping", "dns", "curl", "netstat"):
    require(rf"^/bin/{bin_n}  \(system PIE\)$", f"which {bin_n}", sen, "ADR-T1&Net-Boot1")
require(r"^env - Inspect and manage 3-tier versioned workspace environment \(ADR-T1\)$", "env --help", sen, "ADR-T1&Net-Boot1")
require(r"^ifconfig - Inspect and configure ScriptOS network interface & channels$", "ifconfig --help", sen, "ADR-T1&Net-Boot1")
require(r"^ping - Send ICMPv4 Echo Request probes via service-net$", "ping --help", sen, "ADR-T1&Net-Boot1")
require(r"^dns - Resolve IPv4 hostnames and manage service-net DNS cache$", "dns --help", sen, "ADR-T1&Net-Boot1")
require(r"^curl - Minimal zero-heap HTTP/1\.x client over service-net$", "curl --help", sen, "ADR-T1&Net-Boot1")
require(r"^netstat - Show service-net channel throughput and protocol statistics$", "netstat --help", sen, "ADR-T1&Net-Boot1")
require(r"^pkg-env-ro-ok$", "直接写入 /pkg/@env 被 EROFS 拦截", sen, "ADR-T1&Net-Boot1")
require(r"^env status -> base_rev=0 base=1 effective=\d+ overlay=\+\d+/-\d+$", "初始 env status base_rev=0", sen, "ADR-T1&Net-Boot1")
require(r"^  OVERLAY_ONLY=ephemeral \[overlay\]$", "export OVERLAY_ONLY 进入 Session Overlay", sen, "ADR-T1&Net-Boot1")
require(r"^env set -> ok \(rev 1, 3 vars\)$", "env set CAS 更新 Workspace Base 至 rev 1", sen, "ADR-T1&Net-Boot1")
require(r"^app-env-1-prod$", "Shell 自动同步 Base 更新 ($APP_ENV=prod)", sen, "ADR-T1&Net-Boot1")
require(r"^prod$", "env get APP_ENV 直读 Layer 3 快照", sen, "ADR-T1&Net-Boot1")
require(r"^app-env-2-staging$", "env set APP_ENV=staging 生效", sen, "ADR-T1&Net-Boot1")
require(r"^app-env-rb-prod$", "rollback env-s1 自动回滚 Workspace Base 至 APP_ENV=prod", sen, "ADR-T1&Net-Boot1")
require(r"^env commit -> ok \(rev 3, \d+ vars\)$", "env commit 将 Session Overlay 提升为 Workspace Base", sen, "ADR-T1&Net-Boot1")
require(r"^  PROMOTED=from-overlay \[base\]$", "env commit 后 PROMOTED 成为 [base] 且裁剪冗余 Overlay", sen, "ADR-T1&Net-Boot1")
require(r"^CLEAN_A=1\nCLEAN_B=2$", "env -i 构造纯净排序快照", sen, "ADR-T1&Net-Boot1")
require(r"^eth0: flags=UP channel=virtio mtu 1500$", "ifconfig 显示 eth0 UP channel=virtio", sen, "ADR-T1&Net-Boot1")
require(r"^      inet 10\.0\.2\.15/24  gw 10\.0\.2\.2  dns 10\.0\.2\.3$", "ifconfig 默认 IPv4/GW/DNS", sen, "ADR-T1&Net-Boot1")
require(r"^example\.sos -> 10\.0\.2\.100 \(ttl=120s, src=wire, time=\d+\.\dms\)$", "dns example.sos 首次经 UDP:53 wire 解析", sen, "ADR-T1&Net-Boot1")
require(r"^example\.sos -> 10\.0\.2\.100 \(ttl=\d+s, src=cache, time=0\.0ms\)$", "dns example.sos 二次命中本地 DNS 缓存", sen, "ADR-T1&Net-Boot1")
require(r"^api\.sos -> 10\.0\.2\.100 \(ttl=120s, src=wire, time=\d+\.\dms\)$", "dns api.sos CNAME 压缩指针链解析", sen, "ADR-T1&Net-Boot1")
require(r"^dns-nxdomain-ok$", "dns NXDOMAIN 返回非零码", sen, "ADR-T1&Net-Boot1")
require(r"^2 packets transmitted, 2 packets received, 0% packet loss$", "ping -c 2 10.0.2.2 零丢包往返", sen, "ADR-T1&Net-Boot1")
require(r"^40 bytes from 10\.0\.2\.100: icmp_seq=1 ttl=64 time=\d+\.\d ms$", "ping -c 1 example.sos DNS+ICMP 往返", sen, "ADR-T1&Net-Boot1")
require(r"^40 bytes from 127\.0\.0\.1: icmp_seq=1 ttl=64 time=0\.0 ms$", "ping 127.0.0.1 本地零帧回环", sen, "ADR-T1&Net-Boot1")
require(r"^channel: virtio$", "curl -> grep 4KiB 流式管道经真实 VirtIO-net 获取 HTTP 正文", sen, "ADR-T1&Net-Boot1")
require(r"^ScriptOS-chunked-ok$", "curl HTTP/1.1 Transfer-Encoding: chunked 解码", sen, "ADR-T1&Net-Boot1")
require(r"^HTTP/1\.1 200 OK$", "curl -I HEAD 请求流式管道输出", sen, "ADR-T1&Net-Boot1")
require(r"^curl-404-rc-22$", "curl -f 404 返回标准退出码 22", sen, "ADR-T1&Net-Boot1")
require(r"^curl-https-mvp-rc-2$", "curl https:// 按 MVP 无过度密码学策略明确提示并返回 2", sen, "ADR-T1&Net-Boot1")
require(r'^\{"stack":"scriptos-net","channel":"virtio","ok":true\}$', "curl -o 落盘至 VFS /tmp 文件无冲突", sen, "ADR-T1&Net-Boot1")
require(r"^10\.0\.2\.2 -> 52:55:0a:00:02:02 dev eth0$", "ifconfig arp 显示真实 L2 邻居学习结果", sen, "ADR-T1&Net-Boot1")
require(r"^      proto icmp_tx=\d+ icmp_rx=\d+ arp_hit=\d+ arp_miss=\d+ dns_q=\d+ tcp_conn=\d+$", "netstat -a 完整协议遥测", sen, "ADR-T1&Net-Boot1")
require(r"^net-down-blocked$", "ifconfig down 阻断网络发包", sen, "ADR-T1&Net-Boot1")
require(r"^ifconfig: channel -> simulated$", "ifconfig chan simulated 热切换渠道", sen, "ADR-T1&Net-Boot1")
require(r"^channel: simulated$", "SimulatedChannel 内置 VirtualPeer 响应 curl", sen, "ADR-T1&Net-Boot1")
require(r"^caps supervise-fault service-net \(pid 8\) -> ok \(respawns=2, stale_handle=InvalidPid\)$", "service-net 崩溃自愈 respawn #2", sen, "ADR-T1&Net-Boot1")
sen_free_b = re.findall(r"^blocks \(2M\)\s+\d+ MiB\s+\d+ MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", sen, re.M)
if len(sen_free_b) != 2 or sen_free_b[0] != sen_free_b[1]:
    sys.exit(f"ADR-T1&Net 验收失败: env/网络工具执行前后 2MiB 块池出现泄漏: {sen_free_b}\n{sen}")
print("[ADR-T1 & Net Boot1] 3-tier versioned env (/pkg/@env CAS + rollback) & VirtIO/Simulated ARP/ICMP/DNS/TCP-HTTP tools (56 PIEs, 0 leaks) OK")

# 10. ADR-T6 Reentrant Multi-Session Shell & /bin/shutdown + ADR-T9 FDT Discovery, PLIC User-Space IRQs & /bin/lsdev (Boot 1)
st69 = section_plain("t6-t9-begin", "t6-t9-end", "ADR-T6&T9-Boot1")
for bin_n in ("shell", "shutdown", "lsdev"):
    require(rf"^/bin/{bin_n}  \(system PIE\)$", f"which {bin_n}", st69, "ADR-T6&T9-Boot1")
require(r"^poweroff: shell builtin$", "which poweroff", st69, "ADR-T6&T9-Boot1")
require(r"^shutdown - Orderly system service teardown and SBI SRST poweroff$", "shutdown --help", st69, "ADR-T6&T9-Boot1")
require(r"^poweroff - Gracefully drain all workspaces, flush disks & power off OS$", "poweroff --help", st69, "ADR-T6&T9-Boot1")
require(r"^lsdev - Inspect FDT hardware topology, user-space drivers & PLIC IRQs$", "lsdev --help", st69, "ADR-T6&T9-Boot1")
require(r"^multichunk-elf-ok$", "service-pm 按偏移流式分块装载 >48KiB 未封存 VFS PIE ELF (/mnt/disk/unsealed-shell.elf)", st69, "ADR-T6&T7-Boot1")
require(r"^sub1-inherit=keep-me$", "子 Shell 继承父会话环境变量", st69, "ADR-T6&T9-Boot1")
require(r"^/tmp$", "子 Shell 独立修改 cwd 至 /tmp", st69, "ADR-T6&T9-Boot1")
require(r"^sub1-local=child-only$", "子 Shell 独立覆盖 Session Overlay", st69, "ADR-T6&T9-Boot1")
require(r"^/\nkeep-me$", "子 Shell 退出后父会话 cwd=/ 与 T6_PARENT=keep-me 完好隔离", st69, "ADR-T6&T9-Boot1")
require(r"^depth2-ok$", "多层嵌套 shell -c 可重入执行", st69, "ADR-T6&T9-Boot1")
require(r"^2$", "子 Shell 标准输出经管道完整捕获 2 行", st69, "ADR-T6&T9-Boot1")
require(r"^child-args=alpha-beta\nchild-done$", "shell <script.sos> 参数传递", st69, "ADR-T6&T9-Boot1")
require(r"^sub-script-rc=7$", "shell <script.sos> 退出状态码精确回传", st69, "ADR-T6&T9-Boot1")
for sub_guard, sub_desc in (
    ("subshell-escalate-blocked", "H1 子 Shell 单调降权后禁止 template apply 反向提权"),
    ("subshell-sys-blocked", "H1 子 Shell 严禁修改系统策略门控"),
    ("subshell-pkgsafe-blocked", "H1 子 Shell 严禁签发包保险库租约"),
    ("subshell-fault-blocked", "H1 子 Shell 严禁注入监督故障"),
    ("subshell-grant-blocked", "H1 子 Shell 严禁越出自身剩余权限委托 Grant"),
    ("subshell-bp-blocked", "H1 子 Shell 严禁篡改工作区冷启动蓝图"),
    ("subshell-ws-blocked", "R2 子 Shell 严禁创建/销毁/切换/扩缩容工作区"),
    ("subshell-halt-blocked", "R2 子 Shell 严禁触发整机 SBI SRST 关机"),
    ("subshell-poweroff-blocked", "R2 子 Shell 严禁触发内建 poweroff 整机关机"),
    ("subshell-pkg-blocked", "R2 子 Shell 严禁篡改工作区全局包装配图"),
    ("subshell-act-blocked", "R2 子 Shell 严禁篡改工作区全局 /bin 动作视图"),
    ("subshell-parent-intact", "H1 子 Shell 降权与拦截后父登录会话写权限完好无损"),
):
    require(rf"^{sub_guard}$", sub_desc, st69, "ADR-T5&T6-Boot1")
require(r"^caps: kernel-isolation verified", "caps check-handle 含 SYSCALL_IRQ/WS_OP_DEV_INFO 权限边界与 UART IRQ 10 隔离校验", st69, "ADR-T6&T9-Boot1")
require(r"^\d+\s+riscv-plic\s+0x0c000000\s+\S+\s+-\s+hs\s+hs:plic\s+0$", "lsdev 发现 FDT PLIC", st69, "ADR-T6&T9-Boot1")
require(r"^\d+\s+uart16550\s+0x10000000\s+\S+\s+10\s+hs\s+hs:uart\s+[1-9]\d*$", "lsdev 发现 UART0 且 PLIC IRQ 10 计数 > 0", st69, "ADR-T6&T9-Boot1")
require(r"^\d+\s+virtio-blk\s+0x1000[0-9a-f]{4}\s+4KiB\s+\d+\s+ws0\s+blk\(pid=5\)\s+[1-9]\d*$", "lsdev 发现 ws0 virtio-blk 用户态驱动与非零 PLIC IRQ 计数", st69, "ADR-T6&T9-Boot1")
require(r"^\d+\s+virtio-net\s+0x1000[0-9a-f]{4}\s+4KiB\s+\d+\s+ws0\s+net\(pid=8\)\s+[1-9]\d*$", "lsdev 发现 ws0 virtio-net 用户态驱动与非零 PLIC IRQ 计数", st69, "ADR-T6&T9-Boot1")
require(r"^fdt=dtb cpus=4 ram=512MiB timebase=\d+Hz ws=0 devs=[6-9]\d*$", "lsdev FDT 平台摘要行", st69, "ADR-T6&T9-Boot1")
require(r"^blktest -> size ok", "service-blk 崩溃自愈重绑 IRQ 后正常响应块请求", st69, "ADR-T6&T9-Boot1")
require(r"size\(u32->u64\)\[stable\]\[invk\]", "ADR-T4 ps ipc 展示 Invoke 同步调用三态契约", st69, "ADR-T4-Boot1")
require(r"send\(blk->u64\)\[stable\]\[send\]", "ADR-T4 ps ipc 展示 Send 单向三态契约", st69, "ADR-T4-Boot1")
require(r"read\(blk->u64\)\[stable\]\[strm\]", "ADR-T4 ps ipc 展示 Stream 流式三态契约", st69, "ADR-T4-Boot1")
require(r"^caps grants pid 9 -> principal=\(uid=0x75736572, ws=0, pkg=0, pid=9\) base=0x03 active=[1-9]\d*$", "ADR-T5 caps grants 展示正交四元组 Principal 与活跃作用域化 Grant", st69, "ADR-T5-Boot1")
require(r"^caps: grant-ipc verified \(handle-delegate=ok, hpa-spoof=CapDenied, path-prefix=ok, narrow-delegate=ok, svc-tag=ok, rollback-immunity=ok\)$", "ADR-T4/T5 代际句柄委托、HPA 伪造拦截、路径/服务作用域 Grant、单调收窄与回滚免疫自检", st69, "ADR-T4&T5-Boot1")
require(r"^caps: adr-t7 verified \(aslr=DegradedNoEntropy, distinct-bases=ok, overcommit=NoSpace, commit-ledger=ok\)$", "ADR-T7 PIE ASLR 与零超售承诺账本自检", st69, "ADR-T7-Boot1")
require(r"^caps: adr-t10 verified \(threads=3, isa=rv64gc\+rv64v\+accel, child-stack-grow=20KiB, futex\+vfs=ok, commit-reclaim=exact, coro=150\)$", "ADR-T10 1:1 抢占式线程、Futex、tp TLS、子线程弹性栈与无栈协程实机自检", st69, "ADR-T10-Boot1")
require(r"^TID\s+PID\s+NAME\s+STATE\s+WT\s+ISA$", "ps threads 列头输出", st69, "ADR-T10-Boot1")
require(r"^ps threads -> ok \([1-9]\d* threads\)$", "ps threads 汇总行输出", st69, "ADR-T10-Boot1")
require(r"^elf-coro: dual-track coro ok \(tasks=2, msgs=4, sum=50\)$", "ADR-T10 原生 PIE 轨无栈协程运行通过", st69, "ADR-T10-Boot1")
require(r"^wasm-coro: dual-track coro ok \(tasks=2, msgs=4, sum=50\)$", "ADR-T10 WASM 轨无栈协程运行通过", st69, "ADR-T10-Boot1")
require(r"^ps maps -> ok \(\d+ procs, arena=0x44000000\.\.0x4fe00000, entropy=DegradedNoEntropy\)$", "ps maps 展示 PIE ASLR 布局与熵源状态", st69, "ADR-T7-Boot1")
require(r"^commit \(4K\)\s+\d+ KiB\s+\d+ KiB\s+\d+ KiB\s+\d+/\d+ pages \(rsv=\d+p, no-overcommit\)$", "free -c 展示显式物理页承诺账本", st69, "ADR-T7-Boot1")
aslr_m1 = re.search(r"^pie-elf: relocated ok base=(0x4[4-9a-f][0-9a-f]{6}) arg=aslr-1$", st69, re.M)
aslr_m2 = re.search(r"^pie-elf: relocated ok base=(0x4[4-9a-f][0-9a-f]{6}) arg=aslr-2$", st69, re.M)
if not aslr_m1 or not aslr_m2 or aslr_m1.group(1) == aslr_m2.group(1):
    sys.exit(f"ADR-T7 验收失败: 连续两次 PIE 装载基址未随机分化: m1={aslr_m1} m2={aslr_m2}\n{st69}")
t69_free_b = re.findall(r"^blocks \(2M\)\s+\d+ MiB\s+\d+ MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", st69, re.M)
if len(t69_free_b) != 3 or t69_free_b[0] != t69_free_b[2]:
    sys.exit(f"ADR-T6&T9 验收失败: 嵌套 Shell 会话与设备查询前后 2MiB 块池出现泄漏: {t69_free_b}\n{st69}")
require(r"^interactive-subshell-ok$", "交互式子 Shell 执行命令", plain, "ADR-T6&T9-Boot1")
require(r"^back-in-parent-shell-ok$", "交互式子 Shell exit 返回父会话且不触发整机关机", plain, "ADR-T6&T9-Boot1")
require(r"^top-shell-respawned-ok$", "顶层 Shell exit 后由 service-pm 自动自愈重拉新顶层会话", plain, "ADR-T6&T9-Boot1")
print("[ADR-T6 & ADR-T7 & ADR-T9 Boot1] Reentrant multi-session shell, 4KiB PIE ASLR + explicit commitment, FDT discovery & PLIC user-space IRQs (56 PIEs) OK")

# 11. ADR-T2 (7-Root Namespace & Direct-Only /deps + Explicit /mnt Grant) & ADR-T3 (ActionView 4 Namespaces + 0-Wrapper TypedRpc) & ADR-T8 (Boot 1 Stage Isolation)
st238 = section_plain("t238-begin", "t238-end", "ADR-T2&T3&T8-Boot1")
m_root_ls = re.search(r"^(.*?)\n^root-ls-end$", st238, re.M | re.S)
root_ls_text = m_root_ls.group(1) if m_root_ls else st238
after_root_ls = st238[m_root_ls.end():] if m_root_ls else st238
for root_dir in ("bin/", "app/", "deps/", "data/", "safe/", "tmp/", "mnt/"):
    require(rf"^{re.escape(root_dir)}$", f"ADR-T2 根目录包含 {root_dir}", root_ls_text, "ADR-T2-Boot1")
if re.search(r"^disk/$", root_ls_text, re.M):
    sys.exit(f"ADR-T2 验收失败: 根目录不应再暴露遗留 /disk 挂载\n{root_ls_text}")
require(r"^disk/$", "ADR-T2 ls /mnt 列出外部卷 disk/", after_root_ls, "ADR-T2-Boot1")
require(r"^app-ro-shell$", "ADR-T2 /app 只读保护", st238, "ADR-T2-Boot1")
require(r"^deps-ro-shell$", "ADR-T2 /deps 只读保护", st238, "ADR-T2-Boot1")
require(r"^mnt-ro-root$", "ADR-T2 /mnt 根只读保护", st238, "ADR-T2-Boot1")
require(r"^list /app = manifest\npayload$", "ADR-T2 包上下文 /app 列举 manifest 与 payload", st238, "ADR-T2-Boot1")
require(r"^get /app/manifest = name=vault version=2\.0 source=official carrier=wasm realm=@1 deps=sum$", "ADR-T2 包上下文 /app/manifest 元数据准确", st238, "ADR-T2-Boot1")
require(r"^set /app/x error 11\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?app-ro-pkg$", "ADR-T2 包上下文写 /app 返回 EROFS(11)", st238, "ADR-T2-Boot1")
require(r"^list /deps = sum/$", "ADR-T2 /deps 严格只列出唯一直接依赖 sum/ (隐藏传递依赖 cnt/vfs 与同工作区 peer)", st238, "ADR-T2-Boot1")
require(r"^get /deps/sum/manifest = name=sum version=2\.0 source=official carrier=elf realm=@1 deps=cnt$", "ADR-T2 /deps/sum/manifest 可读", st238, "ADR-T2-Boot1")
require(r"^get /deps/cnt/manifest error 1\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?deps-hide-cnt$", "ADR-T2 1 跳传递依赖 cnt 返回 ENOENT(1)", st238, "ADR-T2-Boot1")
require(r"^get /deps/vfs/manifest error 1\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?deps-hide-vfs$", "ADR-T2 2 跳传递服务依赖 vfs 返回 ENOENT(1)", st238, "ADR-T2-Boot1")
require(r"^get /deps/peer/manifest error 1\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?deps-hide-peer$", "ADR-T2 同工作区非依赖活跃包 peer 返回 ENOENT(1)", st238, "ADR-T2-Boot1")
require(r"^get /mnt/disk/README\.TXT error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?mnt-pkg-denied-1$", "ADR-T2 无显式 /mnt PathPrefix 授权时包读取 /mnt/disk 被拒 CapDenied(8)", st238, "ADR-T2-Boot1")
require(r"^get /mnt/disk/README\.TXT = ScriptOS /mnt/disk FAT32 sample$", "ADR-T2 授予 path:/mnt/disk fs_read 后包可读外部卷", st238, "ADR-T2-Boot1")
require(r"^set /mnt/disk/probe\.txt error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?mnt-pkg-write-denied$", "ADR-T2 仅授予 fs_read 时包写 /mnt/disk 仍被拒 CapDenied(8)", st238, "ADR-T2-Boot1")
require(r"^get /mnt/disk/README\.TXT error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?mnt-pkg-denied-2$", "ADR-T2 撤销 path:/mnt/disk 授权后包立即失去访问权", st238, "ADR-T2-Boot1")
require(r"^get /pkg/sum/manifest error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?pkg-fence-pkg$", "H2 受限包严禁越界读取 /pkg/* 扁平缓存", st238, "ADR-T2-Boot1")
require(r"^get /bin/ls error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?pkg-fence-bin$", "H2 受限包严禁越界读取 /bin/* 系统控制面", st238, "ADR-T2-Boot1")
require(r"^list /trash error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?pkg-fence-trash$", "H2 受限包严禁越界列举 /trash 内部回收区", st238, "ADR-T2-Boot1")
require(r"^list /shadow error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?pkg-fence-shadow$", "H2 受限包严禁越界列举 /shadow 内部快照区", st238, "ADR-T2-Boot1")
require(r"^set /escape\.txt error 7\n+(?:wasm: executed \d+ instructions, \d+ host prints\n)?pkg-fence-root$", "H2 受限包严禁绕过 7 根在根命名空间写文件", st238, "ADR-T2-Boot1")

require(r"^pkg action: cannot shadow sealed /bin or access denied\nact-shadow-ls-denied$", "ADR-T3 严禁遮蔽封存 /bin/ls", st238, "ADR-T3-Boot1")
require(r"^/bin/blk-sectors -> rpc blk\.size$", "ADR-T3 >4B 动作名绑定类型化 RPC blk.size", st238, "ADR-T3-Boot1")
require(r"^/bin/mm-usage -> rpc mm\.stat$", "ADR-T3 >4B 动作名绑定无参类型化 RPC mm.stat", st238, "ADR-T3-Boot1")
require(r"^/bin/run-vault -> pkg /pkg/vault \(2\.0\)$", "ADR-T3 动作名绑定活跃包 /pkg/vault", st238, "ADR-T3-Boot1")
require(r"^/bin/blk-sectors  \(action -> rpc blk\.size\)$", "ADR-T3 which 识别 RPC 动作", st238, "ADR-T3-Boot1")
require(r"^/bin/run-vault  \(action -> package\)$", "ADR-T3 which 识别包动作", st238, "ADR-T3-Boot1")
require(r"^#!action rpc blk\.size$", "ADR-T3 VFS /bin/<action> 投影只读动作描述符", st238, "ADR-T3-Boot1")
require(r"^59$", "ADR-T3 绑定 3 条动作后 ls /bin 精确投影 59 项", st238, "ADR-T3-Boot1")
require(r"^/bin\s+sysimg\s+ro\s+56 system PIEs \(\d+ KiB\) \+ 3 actions$", "ADR-T3 df 展示动态动作计数", st238, "ADR-T3-Boot1")
require(r"^act-zero-proc-pages-ok$", "ADR-T3 ActionTarget::TypedRpc 与内建 call 物理页占用完全一致 (0 包装 ELF 进程派生)", st238, "ADR-T3-Boot1")
require(r"^131072 512$", "ADR-T3 TypedRpc 动作支持标准输出重定向且返回 64MiB 扇区数", st238, "ADR-T3-Boot1")
require(r"^1$", "ADR-T3 TypedRpc 动作支持管道组合 (mm-usage | wc -l == 1)", st238, "ADR-T3-Boot1")
for act_surv, act_desc in (
    ("act-asm-rpc-ok", "M1 service-assembler 故障重启后 TypedRpc 动作绑定无损存活"),
    ("act-asm-pkg-ok", "M1 service-assembler 故障重启后活跃包动作绑定无损存活"),
    ("act-reg-rpc-ok", "M1 service-ipc-reg 故障重启后由 service-pm 自动重放恢复 TypedRpc 动作绑定"),
    ("act-reg-pkg-ok", "M1 service-ipc-reg 故障重启后由 service-pm 自动重放恢复包动作绑定"),
):
    require(rf"^{act_surv}$", act_desc, st238, "ADR-T3-Boot1")
require(r"^act-pruned-ok$", "ADR-T3 切换装配图失活 vault 后自动清理包动作绑定", st238, "ADR-T3-Boot1")
require(r"^ws 0 local-control-plane: autonomous \(pm=1 mm=2 reg=3 store=4 blk=5 vfs=6 asm=7 net=8\)$", "ADR-T8 ws0 报告本地自治控制面", st238, "ADR-T8-Boot1")
require(r"^ws: restart id 5 -> InvalidArg\nws-restart-unocc-rejected$", "M2 ws restart 拒绝未占用动态槽位 id=5", st238, "ADR-T8-Boot1")
require(r"^ws: restarted id 3, region 0x[0-9a-f]{8} \(Frozen\)$", "M2 ws restart c3-keep 在 id=2 空闲时仍精确原槽位重建 id=3", st238, "ADR-T8-Boot1")
require(r"^  3  c3-keep   interactive Frozen      100   -    0    32 MiB  0$", "M2 ws restart 后工作区自定义名称 c3-keep 完整保留", st238, "ADR-T8-Boot1")
require(r"^ws: destroyed id 3$", "M2 ws destroy c3-keep 按保留名称销毁 id=3", st238, "ADR-T8-Boot1")
t238_free_b = re.findall(r"^blocks \(2M\)\s+\d+ MiB\s+\d+ MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", st238, re.M)
if len(t238_free_b) != 2 or t238_free_b[0] != t238_free_b[1]:
    sys.exit(f"ADR-T2&T3 验收失败: 执行前后 2MiB 块池不一致: {t238_free_b}\n{st238}")

st8_w1 = section_plain("t8-ws1-begin", "t8-ws1-end", "ADR-T8-WS1-Boot1")
require(r"^ws 1 local-control-plane: autonomous \(pm=1 mm=2 reg=3 store=4 blk=5 vfs=6 asm=7 net=8\)$", "ADR-T8 ws1 拥有独立本地自治控制面", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^bp-invalid-dep-rejected$", "ADR-T8 蓝图暂存期干跑拦截缺失依赖图", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^bp-tenant-a-rejected$", "ADR-T8 蓝图暂存期拦截跨租户私有包图", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^ws: staged next-boot blueprint rev=1 \(effective on next boot / ws restart\)$", "ADR-T8 暂存 rev=1 蓝图成功", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^pending_next_boot: rev=1 flags=0x07 exp=on max_safe_ttl_ms=45000 packages=\[count@1:1\.0, sum@1:2\.0\]$", "ADR-T8 待生效蓝图准确记录策略与包集合", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^ws: pending next-boot blueprint cleared$", "ADR-T8 ws blueprint clear 清除待生效蓝图", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^ws: staged next-boot blueprint rev=2 \(effective on next boot / ws restart\)$", "ADR-T8 暂存 rev=2 冷启动蓝图成功", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^running: applied_rev=0 exp=off max_safe_ttl_ms=60000 user_caps=0x03 packages=\[\]$", "ADR-T8 暂存蓝图绝不篡改当前运行态策略与包图", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^pending_next_boot: rev=2 flags=0x07 exp=on max_safe_ttl_ms=42000 packages=\[\]$", "ADR-T8 待生效 rev=2 空包图蓝图记录准确", st8_w1, "ADR-T8-WS1-Boot1")
require(r"^ws1-boot1-xdbg-blocked$", "ADR-T8 暂存 exp=on 在本次启动内未提前打开实验性 RPC 门控", st8_w1, "ADR-T8-WS1-Boot1")
print("[ADR-T2 & ADR-T3 & ADR-T8 Boot1] 7-root namespace (/app, direct-only /deps, gated /mnt), 0-wrapper ActionView RPC & Next-Boot Blueprint staging verified OK")

st12_b1 = section_plain("track12-b1-begin", "track12-b1-end", "Track12-Boot1")
for pat, desc in [
    (r"^wasi-stream40k: ok 40960B EEFF$", "WASI 40KiB 有状态 VFS FD 流式写读/seek/tell/stat 闭环"),
    (r"^40960$", "WASI 40KiB 输出文件字节数精确为 40960"),
    (r"^mount ramfs /mnt/work -> ok \(rw\)$", "动态挂载 /mnt/work ramfs 成功"),
    (r"^dyn-ramfs-ok$", "/mnt/work ramfs 读写闭环"),
    (r"^mount bind /tmp/bind-src -> /mnt/roview ok \(ro\)$", "只读 SubtreeFs bind-mount 成功"),
    (r"^ro-bind-payload$", "只读 bind-mount 读取源目录内容成功"),
    (r"^ro-bind-write-denied$", "只读 bind-mount 写入被 EROFS 拒绝"),
    (r"^bind-root-denied$", "禁止 bind-mount 根目录 / 防环护栏生效"),
    (r"^bind-safe-denied$", "禁止 bind-mount /safe 越权护栏生效"),
    (r"^bind-pkg-denied$", "禁止 bind-mount /pkg 护栏生效"),
    (r"^mount /mnt/disk -> ok \(ro\)$", "/mnt/disk 在线只读重挂成功"),
    (r"^disk-ro-denied$", "/mnt/disk 只读重挂后拒绝写入"),
    (r"^/mnt/disk\s+fat32\s+ro\s+[1-9]\d* KiB$", "df 实时反映 /mnt/disk ro 状态"),
    (r"^/mnt/work\s+ramfs\s+rw\s+source=ramfs \(\d+ files\)$", "df 实时展示动态 ramfs 挂载与文件计数"),
    (r"^/mnt/roview\s+bind\s+ro\s+source=/tmp/bind-src \(\d+ files\)$", "df 实时展示动态只读 bind 挂载"),
    (r"^3$", "mount 列出 3 个活跃动态与外部挂载项"),
    (r"^mount /mnt/disk -> ok \(rw\)$", "/mnt/disk 恢复读写重挂成功"),
    (r"^umount /mnt/work -> ok$", "动态卸载 /mnt/work 成功"),
    (r"^umount /mnt/roview -> ok$", "动态卸载 /mnt/roview 成功"),
    (r"^pkg install dyn-sdk@1\.0 -> ok \(slot 16 \[dyn\]\)$", "在线安装 ELF 动态包至 Lore CAS slot 16"),
    (r"^pkg install community/dyn-wasi@2\.0 -> ok \(slot 17 \[dyn\]\)$", "在线安装 WASM 动态包至 Lore CAS slot 17"),
    (r"^dyn-missing-dep-rejected$", "Cordis 依赖图校验拦截缺失静态依赖的动态包图"),
    (r"^dyn-sdk 1\.0 elf active \[dyn\]$", "pkg list 展示 [dyn] 活跃 ELF 动态包"),
    (r"^community/dyn-wasi 2\.0 wasm active @2 \[dyn\]$", "pkg list 展示 [dyn] 活跃 WASM 动态包"),
    (r"^hello from sos-app$", "从 Lore CAS 直接检出并执行在线 ELF 动态包"),
    (r"^/bin/dyn-hi  \(action -> package\)$", "which 识别绑定至在线动态包的 ActionView 命令"),
    (r"^wasi-stream40k: open err=2$", "ADR-T2 7 根围栏拒绝第三方动态 WASM 包越界写入全局 /tmp"),
    (r"^dyn-pkg-tmp-isolated$", "在线动态 WASM 包严格隔离在专属 PackageTemps 7 根命名空间内"),
    (r"^lore oci pack-tar /tmp/layer1\.tar -> ok \(files=4, dirs=5, markers=2\)$", "零分配 USTAR pack-tar 打包 Layer 1 成功"),
    (r"^lore oci pack-tar /tmp/layer2\.tar -> ok \(files=2, dirs=3, markers=2\)$", "零分配 USTAR pack-tar 打包 Layer 2 (含 whiteout/opaque) 成功"),
    (r"^lore oci ingest /data/app\.ocim -> ok \(inodes=\d+, unique_clusters=[1-9]\d*, dedup_clusters=[1-9]\d*, raw_bytes=[1-9]\d*, manifest_bytes=[1-9]\d*\)$", "多层 OCI Tar 拼接生成 EROFS v1 + Lore CAS 簇级去重成功"),
    (r"^format: SOSOCI/v1 \(EROFS 0xe0f5e1e2,", "lore oci inspect 验证 EROFS v1 超级块魔数 0xe0f5e1e2"),
    (r"^base-keep-v1$", "lore oci cat 稀疏读取下层保留文件"),
    (r"^oci-wh-gone-ok$", "OCI 单条目 .wh.secret.conf 成功遮蔽下层敏感文件"),
    (r"^oci-opq-gone-ok$", "OCI 不透明目录 .wh..wh..opq 成功清空下层旧缓存"),
    (r"^fresh-after-opaque$", "OCI 不透明目录保留上层新增文件"),
    (r"^line 01 payload$", "OCI usrmerge (bin -> usr/bin) 跨层软链路径拼接与稀疏读取成功"),
    (r"^RUNTIME=ScriptOS-oci-erofs$", "OCI 合成期无侵入虚拟文件注入与跨目录软链解析成功"),
    (r"^SOS-DISTROLESS-FALLBACK-SH$", "OCI Distroless /bin/sh 自动兜底垫片注入成功"),
    (r"^line 30 payload$", "lore gc 双区段压缩后 OCI 共享数据簇仍完整存活可读"),
]:
    require(pat, desc, st12_b1, "Track12-Boot1")
print("[Track1 & Track2 Boot1] WASI 40KiB FD streaming, dynamic mount/umount, online Lore CAS ELF/WASM packages & E3 oci-erofs->Lore CAS verified OK")

se2q_b1 = section_plain("e2-qbox-b1-begin", "e2-qbox-b1-end", "E2-QBox-Boot1")
for pat, desc in [
    (r"^free: dropped \d+ discardable cache pages$", "顶层会话 free --drop-caches 清理可丢弃缓存页"),
    (r"^tier   \(4K\)\s+1024 KiB\s+[1-9]\d* KiB\s+\d+ KiB\s+[1-9]\d*/256 slots \(pin=\d+p hit=[1-9]\d* miss=[1-9]\d* evict=\d+ reclaim=\d+f drop=\d+\)$", "E2 CAS/OCI 不可变 4KiB 可丢弃页缓存命中与统计闭环"),
    (r"^tier   \(4K\)\s+1024 KiB\s+0 KiB\s+1024 KiB\s+0/256 slots \(pin=\d+p hit=[1-9]\d* miss=[1-9]\d* evict=[1-9]\d* reclaim=[1-9]\d*f drop=\d+\)$", "ws shrink 触发顶部扩展帧纯可丢弃页自动驱逐与整帧回收"),
    (r"^free: drop-caches -> CapDenied\nsubshell-drop-denied$", "嵌套子会话调用 free --drop-caches 被零信任拦截"),
    (r"^ws: shrunk id 0, size 32 MiB$", "ws shrink 0 2 自动无损驱逐顶部扩展帧内的可丢弃缓存页"),
    (r"^pkg install community/q-pie@1\.0 -> ok \(slot 18 \[dyn,quarantine\]\)$", "pkg install -q 写入 [dyn,quarantine] 隔离态 ELF 包"),
    (r"^pkg install community/q-probe@1\.0 -> ok \(slot 19 \[dyn,quarantine\]\)$", "pkg install --quarantine 写入 [dyn,quarantine] 隔离态 WASM 包"),
    (r"^pkg install community/q-unverified@1\.0 -> ok \(slot 20 \[dyn,quarantine\]\)$", "pkg install -q 写入未验证对照包 slot 20"),
    (r"^pkg: registration or access denied\nqbox-apply-blocked$", "未通过检疫沙盒试跑前硬阻断 pkg apply 激活"),
    (r"^qbox-bp-blocked$", "未通过检疫沙盒试跑前硬阻断 ws blueprint stage 暂存"),
    (r"^pkg verify community/q-pie@1\.0 -> REJECT\(cap_denied\) \(ws=qbox-\d+ destroyed=1 carrier=elf exit=0 sys=\d+ ipc=\d+ pf=\d+ cap=[1-9]\d*/[1-9]\d* time=\d+ms\)\nqbox-ws-escape-caught$", "HS 逃逸围栏精准捕获绕过 PM 的直接 WS_OP_LIST 超权枚举"),
    (r"^pkg verify community/q-pie@1\.0 -> REJECT\(cap_denied\) \(ws=qbox-\d+ destroyed=1 carrier=elf exit=0 sys=\d+ ipc=\d+ pf=\d+ cap=[1-9]\d*/[1-9]\d* time=\d+ms\)\nqbox-chan-spoof-caught$", "128-bit BLAKE3 通道 MAC 精准捕获伪造 QBRP(PASS) 注入攻击"),
    (r"^pkg verify community/q-pie@1\.0 -> REJECT\(fault\) \(ws=qbox-\d+ destroyed=1 carrier=elf ", "检疫沙盒捕获硬件 Guard Page 违例故障并安全销毁沙盒"),
    (r"^pkg verify community/q-pie@1\.0 -> REJECT\(timeout\) \(ws=qbox-\d+ destroyed=1 carrier=elf exit=137 ", "检疫沙盒看门狗在 300ms 期限精准强杀死循环候选进程并回收 64MiB HPA"),
    (r"^pkg verify community/q-probe@1\.0 -> REJECT\(cap_denied\) \(ws=qbox-\d+ destroyed=1 carrier=wasm .* cap=[1-9]\d*/[1-9]\d* time=\d+ms\)\nqbox-wasm-safe-caught$", "检疫沙盒阻断并审计 WASM 候选包越权读取 /safe"),
    (r"^pkg verify community/q-probe@1\.0 -> REJECT\(cap_denied\) \(ws=qbox-\d+ destroyed=1 carrier=wasm .* cap=[1-9]\d*/[1-9]\d* time=\d+ms\)\nqbox-wasm-bin-caught$", "检疫沙盒 7 根围栏阻断并审计 WASM 候选包访问 /bin"),
    (r"^pkg verify community/q-unverified@1\.0 -> REJECT\(exit_nonzero\) \(ws=qbox-\d+ destroyed=1 carrier=elf exit=37 ", "检疫沙盒拦截非零退出码候选包"),
    (r"^qbox-still-blocked$", "7 次对抗试跑失败后候选包仍保持隔离不可激活态"),
    (r"^pkg verify community/q-pie@1\.0 -> PASS \(ws=qbox-\d+ destroyed=1 carrier=elf exit=0 sys=\d+ ipc=\d+ pf=\d+ cap=0/0 time=\d+ms\) \[promoted -> verified\]$", "零违例 ELF 候选包通过沙盒试跑并原子晋升为 [dyn,verified]"),
    (r"^pkg verify community/q-probe@1\.0 -> PASS \(ws=qbox-\d+ destroyed=1 carrier=wasm exit=0 sys=[1-9]\d* ipc=[1-9]\d* pf=\d+ cap=[1-9]\d*/0 time=\d+ms\) \[promoted -> verified\]$", "零违例 WASM 候选包在一次性 RAMDISK 内通过试跑并原子晋升为 [dyn,verified]"),
    (r"^qbox-ramdisk-isolated$", "检疫沙盒一次性 RAMDISK 写入对宿主工作区 VFS 零污染"),
    (r"^community/q-pie 1\.0 elf available \[dyn,verified\]$", "pkg list 显示晋升后的 [dyn,verified] ELF 包"),
    (r"^community/q-probe 1\.0 wasm available \[dyn,verified\]$", "pkg list 显示晋升后的 [dyn,verified] WASM 包"),
    (r"^community/q-unverified 1\.0 elf available \[dyn,quarantine\]$", "未通过检疫的对照包保持 [dyn,quarantine]"),
    (r"^pie-elf: relocated ok base=0x4[0-9a-f]{7} arg=host-verified$", "晋升为 [dyn,verified] 后在宿主工作区成功激活并运行"),
]:
    require(pat, desc, se2q_b1, "E2-QBox-Boot1")
e2q_free_b = re.findall(r"^blocks \(2M\)\s+\d+ MiB\s+\d+ MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", se2q_b1, re.M)
if len(e2q_free_b) != 6 or e2q_free_b[0] != e2q_free_b[-1] or int(e2q_free_b[3][1]) != int(e2q_free_b[0][1]) + 2:
    sys.exit(f"E2 & E3-S4 验收失败: 9 次 64MiB 检疫沙盒创建销毁及分级缓存伸缩前后 2MiB 块池不一致: {e2q_free_b}\n{se2q_b1}")
print("[Phase3 E2 & E3-S4 Boot1] Tiered discardable 4KiB cache (hit/drop/ws-shrink refetch) & 9-trial native quarantine sandbox verified OK")

smt = section_plain("mt-apps-begin", "mt-apps-end", "MT-Apps-Boot1")
smt_raw = section_raw("mt-apps-begin", "mt-apps-end", "MT-Apps-Boot1")
for pat, desc in [
    (r"^/bin/du  \(system PIE\)$", "which du 识别第 53 个封存 PIE"),
    (r"^/bin/lz4  \(system PIE\)$", "which lz4 识别第 54 个封存 PIE"),
    (r"^/bin/stress  \(system PIE\)$", "which stress 识别第 55 个封存 PIE"),
    (r"^/bin/fastfetch  \(system PIE\)$", "which fastfetch 识别第 56 个封存 PIE"),
    (r"^grep - Search lines matching a literal substring$", "grep --help"),
    (r"^blake3sum - Compute or verify BLAKE3 cryptographic digests in parallel$", "blake3sum --help"),
    (r"^sort - Sort, deduplicate, or merge text lines in parallel$", "sort --help"),
    (r"^du - Estimate file and directory space usage in parallel$", "du --help"),
    (r"^lz4 - Multi-threaded block LZ4 compressor and decompressor$", "lz4 --help"),
    (r"^stress - Multi-threaded SMP, memory, Futex & VFS workload generator$", "stress --help"),
    (r"^fastfetch - Display ScriptOS logo & live architectural telemetry$", "fastfetch --help"),
    (r"HS \| VS \| VU", "fastfetch ScriptOS 专属双层六边形 Logo 特权级徽记"),
    (r"Hive::Lore", "fastfetch ScriptOS 专属 Logo Hive::Lore 徽记"),
    (r"W\^X  PIE", "fastfetch ScriptOS 专属 Logo W^X PIE 徽记"),
    (r"user@ws0", "fastfetch 标题行 user@ws0"),
    (r"OS: ScriptOS 0\.2 riscv64 \(M/HS/VS/VU\)", "fastfetch 四级特权栈 OS 行"),
    (r"Host: QEMU Virt FDT \(512 MiB, [1-9]\d* devs, [1-9]\d*(?:\.\d)?[kMGT]? IRQs\)", "fastfetch FDT Host 与 PLIC 全设备累计中断行"),
    (r"Hypervisor: HiveBase hgatp \([1-8]ws: 1fg", "fastfetch HiveBase hgatp 多工作区状态分布行"),
    (r"Workspace: ws0 \[FG\] \(wt=[1-9]\d*, h(?:[0-3]|-), mig=\d+(?:\.\d)?[kMGT]?\)", "fastfetch 当前工作区注意力权重与跨核迁移行"),
    (r"Kernel: sos-kernel 0\.2 \(28 syscalls, Sv39 W\^X\)", "fastfetch 28 系统调用 W^X 微内核行"),
    (r"Shell: sos-shell 0\.2 \(56 PIEs, \d+ act, env r\d+\)", "fastfetch Shell 56 PIEs + ActionView + @env 修订号行"),
    (r"CPU: RV64GC \(4 harts, Attention SMP\) @ 10 MHz", "fastfetch 4 核 RV64GC Attention SMP CPU 行"),
    (r"Memory: \d+\.\d{2} MiB / 32\.00 MiB \(\d+%\)", "fastfetch 两位小数工作区 Memory 配额与百分比"),
    (r"Commit: \d+\.\d{2} (?:KiB|MiB) / \d+\.\d{2} MiB \(\d+%, E2 \d+(?:\.\d)?[KMGT]\)", "fastfetch ADR-T7 零超售物理页承诺账本与 E2 可丢弃缓存行"),
    (r"Lore CAS: \d+\.\d{2} (?:KiB|MiB) / 16\.00 MiB \(\d+%\) \[[A-Za-z0-9_-]+@a[01] \+\d+(?:\.\d)?[kMGT]?\]", "fastfetch Lore CAS 双区活跃用量、分支、区号与脏对象行"),
    (r"^Threads: \d+ procs / (?:1[7-9]|[2-9]\d) thr \(\d+gc [1-9]\d*v [1-9]\d*acc\)$", "后台 stress 运行期间 fastfetch -a -l none 实时报告 >=17 个 1:1 内核线程及异构 IsaTag 分布"),
    (r"^Packages: \d+ cordis \(\d+ realms?\), 8 svc, 56 bin$", "fastfetch 报告跨 @realm 活跃 Cordis 包、8 个系统服务与 56 个 /bin PIE"),
    (r"^Lore Vol: 32\.00 MiB dual-arena \([1-9]\d*(?:\.\d)?[kMGT]? live CAS\)$", "fastfetch -a 报告 32MiB 双区总卷与存活 CAS 对象数"),
    (r"^Tier Cache: \d+/256p \(hit=\d+(?:\.\d)?[kMGT]? miss=\d+(?:\.\d)?[kMGT]? ev=\d+(?:\.\d)?[kMGT]?\)$", "fastfetch -a 报告 Phase 3 E2 分级缓存槽位与命中统计"),
    (r"^Network: 10\.0\.2\.15/24 \(eth0 up, virtio\)$", "fastfetch -a 报告真实 VirtIO IPv4 网络微栈状态"),
    (r"^Security: W\^X ASLR, caps=0x[0-9a-f]{2,4} grants=\d+ exp=(?:on|off)$", "fastfetch -a 报告 ADR-T5 W^X ASLR 与能力位图/授权摘要"),
    (r"^/tmp/mt/d1/a\.log:2:Fatal ERROR alpha\n/tmp/mt/d2/c\.log:1:minor error gamma\n/tmp/mt/d2/c\.log:2:ERROR delta$", "grep -rni -j 4 多线程递归大小写无关行号匹配"),
    (r"^/tmp/mt/d1/a\.log:1\n/tmp/mt/d1/b\.log:0\n/tmp/mt/d2/c\.log:2$", "grep -rci -j 4 多线程递归计数"),
    (r"^/tmp/mt/d1/a\.log\n/tmp/mt/d2/c\.log$", "grep -rli -j 4 多线程递归仅匹配文件名"),
    (r"^3$", "blake3sum -r -j 4 递归生成 3 条清单"),
    (r"^/tmp/mt/d1/a\.log: OK\n/tmp/mt/d1/b\.log: OK\n/tmp/mt/d2/c\.log: OK$", "blake3sum -c -j 4 多线程并行清单校验通过"),
    (r"^/tmp/mt/d1/b\.log: FAILED$", "blake3sum -c -j 4 检测文件篡改"),
    (r"^blake3sum: WARNING: 1 computed checksum\(s\) did NOT match\nb3-tamper-caught$", "blake3sum -c 篡改告警与非零退出码"),
    (r"^67\t/tmp/mt$", "du -sb -j 4 多线程精确字节汇总"),
    (r"^67B\t/tmp/mt$", "du -sh -j 4 多线程人类可读汇总"),
    (r"^27\t/tmp/mt/d1/a\.log\n10\t/tmp/mt/d1/b\.log\n37\t/tmp/mt/d1\n30\t/tmp/mt/d2/c\.log\n30\t/tmp/mt/d2\n67\t/tmp/mt$", "du -ab -j 4 多线程自底向上后序确定性输出"),
    (r"^48K\t/mnt/disk/input\.bin$", "du -sh 48KiB 文件人类可读格式"),
    (r"^-7 neg\n0 zero\n3 low\n7 pos\n9 mid\n42 beta\n88 high\n100 top$", "sort -nu -j 4 4 线程分块并行数值归并去重"),
    (r"^100 top\n88 high\n42 beta$", "sort -nru -j 4 4 线程并行逆序数值归并去重"),
    (r"^lz4: /tmp/in\.lz4: file exists \(use -f to overwrite\)\nlz4-exists-protected$", "lz4 默认覆盖保护"),
    (r"^/tmp/in\.lz4: OK \(48640 bytes verified\)$", "lz4 -t -j 4 6x8KiB 并行块解压与 256-bit BLAKE3 帧尾校验"),
    (r"^lz4-roundtrip-cmp-ok$", "lz4 -df -j 4 48640B 并行往返逐字节一致"),
    (r"^lz4-corrupt-caught$", "lz4 -t 拒绝损坏帧并返回非零码"),
    (r"^stress: spawning 6 threads \(cpu=2 mem=1 futex=2 io=1\) for 150ms\nstress: done in \d+ms - cpu=[1-9]\d* mem=[1-9]\d* futex=[1-9]\d* io=[1-9]\d* errors=0$", "前台 stress 异构 6 线程压测零错误完成"),
    (r"^\s*\d+\s+\d+\s+stress\s+\S+\s+\d+\s+rv64v$", "后台 stress 运行期间 ps threads 实时观测到 rv64v 计算线程"),
    (r"^\s*\d+\s+\d+\s+stress\s+\S+\s+\d+\s+accel$", "后台 stress 运行期间 ps threads 实时观测到 accel 弹性栈线程"),
    (r"\| (?:1[7-9]|[2-9]\d) thr", "后台 stress 运行期间 top -b 顶部状态栏实时显示 >=17 个活跃内核线程"),
    (r"\|\s*10\s+stress\s+", "后台 stress 运行期间 top -b 进程面板实时显示 stress 真实命令名"),
    (r"^stress: done in \d+ms - cpu=[1-9]\d* mem=[1-9]\d* futex=[1-9]\d* io=[1-9]\d* errors=0\nstress-fg-rc-0$", "fg 回收后台异构多线程 stress 作业零错误退出"),
    (r"^ps -> 11 entries \(list printed by service-pm\)$", "多线程应用套件退出后零残留 PID/线程"),
]:
    require(pat, desc, smt, "MT-Apps-Boot1")
mt_stress_tids = re.findall(r"^\s*(\d+)\s+\d+\s+stress\s+\S+\s+\d+\s+(?:rv64gc|rv64v|accel)$", smt, re.M)
if len(mt_stress_tids) != 7:
    sys.exit(f"MT-Apps 验收失败: 期望后台 stress 同时存活 7 个 1:1 线程 (1 主 + 6 工作线程)，实际 {len(mt_stress_tids)}: {mt_stress_tids}\n{smt}")
mt_free_b = re.findall(r"^blocks \(2M\)\s+\d+ MiB\s+\d+ MiB\s+\d+ MiB\s+(\d+)/(\d+) blocks$", smt, re.M)
mt_commit = re.findall(r"^commit \(4K\)\s+\d+ KiB\s+\d+ KiB\s+\d+ KiB\s+(\d+)/(\d+) pages \(rsv=(\d+)p, no-overcommit\)$", smt, re.M)
if "\x1b[1;36m" not in smt_raw or "\x1b[1;37m" not in smt_raw:
    sys.exit(f"fastfetch 验收失败: 缺少 ScriptOS 双色青白 ANSI 徽标着色序列\n{smt_raw}")
if "\x1b[40m   \x1b[41m   " not in smt_raw or "\x1b[100m   \x1b[101m   " not in smt_raw:
    sys.exit(f"fastfetch 验收失败: 缺少 2x8 ANSI 背景调色板色块\n{smt_raw}")
if len(mt_free_b) != 2 or mt_free_b[0] != mt_free_b[1] or len(mt_commit) != 2 or mt_commit[0] != mt_commit[1]:
    sys.exit(f"MT-Apps 验收失败: 多线程应用执行前后物理块或 4KiB 承诺账本不一致: blocks={mt_free_b} commit={mt_commit}\n{smt}")
print("[MT-Apps & Fastfetch Boot1] 56 PIEs: fastfetch (ScriptOS dual-color hex logo + 2x8 palette + native telemetry) & multi-threaded grep/blake3sum/sort/du/lz4/stress (0 errors, 0 leaks) verified OK")

spaste = section_plain("paste-burst-begin", "paste-burst-end", "Paste-Burst-Boot1")
for bad_pat, bad_desc in [
    (r"shell: syntax error: unclosed quote", "突发粘贴不应因截断或注释内单引号报 unclosed quote"),
    (r"200~|201~|\b0~|\b1~", "Bracketed Paste 序列不应泄漏残留字符"),
    (r"\[ws0\] / \[\d+\] >", "突发粘贴全部命令均应以退出码 0 成功执行"),
]:
    forbid(bad_pat, bad_desc, spaste, "Paste-Burst-Boot1")
for pat, desc in [
    (r"^58$", "超过旧 64B 环容量的带引号长 write 命令零截断写入精确 58 字节"),
    (r"^340$", "超过旧 256B LINE_CAP 的 340B 单行长参数命令零截断写入精确 340 字节"),
    (r"^-7 beta\n42 alpha\n100 KernelThread$", "多行突发粘贴 CRLF/LF 混合命令流经 4 线程 sort -nu 精确输出"),
    (r"^4:100 KernelThread$", "多行突发粘贴 grep -ni 精确命中第 4 行"),
]:
    require(pat, desc, spaste, "Paste-Burst-Boot1")
print("[Paste-Burst Boot1] Unthrottled >5.4KiB one-shot Bracketed Paste burst (4KiB RX ring + 16550A/PLIC backpressure, 512B LINE_CAP, CRLF & # comments, 0 byte loss) verified OK")
PYR2
assert_log "[sos-kernel] all userland processes exited, requesting workspace shutdown" "内核全部用户进程有序退出"
assert_log "[hivebase] graceful poweroff: drained 3/3 interactive workspace(s)" "HiveBase 协同排空全部 3 个存活交互工作区 (ws0+ws1+ws2)"
assert_log "[hivebase] system shutdown (SBI SRST)" "HiveBase SBI SRST 整机关机"

for ws in a b; do
    case "$ws" in a) side=alpha ;; b) side=beta ;; esac
    for value in "$side-draft" "$side-tmp" "$side-token" "first-$ws" \
        "ls: /mnt/disk/bin: no such file or directory"; do
        assert_command_output "/mnt/disk/save-$ws.sos" "$value" exact
    done
done

# Replace one command in the second release. Both boots keep the same user disks.
NEXT_COMMANDS="$MEDIA_DIR/next-commands"
mkdir "$NEXT_COMMANDS"
for artifact in "$REL_DIR"/*; do
    [ -f "$artifact" ] || continue
    name=${artifact##*/}
    if [ "$name" = pwd ]; then artifact="$REL_DIR/echo"; fi
    ln -s "$artifact" "$NEXT_COMMANDS/$name"
done
SYSTEM_IMAGE="$MEDIA_DIR/system-next.bin"
"$ROOT_DIR/target/release/pkgimg" --system-bin "$NEXT_COMMANDS" "$SYSTEM_IMAGE"
# Live On-Demand Lore Volume Expansion: expand lore-a.img from 32 MiB -> 48 MiB before Boot 2!
python3 - "$MEDIA_DIR/lore-a.img" <<'PYGROW'
import os, sys
p = sys.argv[1]
old_sz = os.path.getsize(p)
if old_sz != 32 * 1024 * 1024:
    raise SystemExit(f"expected 32 MiB lore-a.img before growth, got {old_sz}")
with open(p, "r+b") as f:
    f.truncate(48 * 1024 * 1024)
assert os.path.getsize(p) == 48 * 1024 * 1024
PYGROW
FIRST_LOG="$LOG"
LOG=target/reboot.log
test_boot inject_recovery
if grep -qE "PANIC|unwrap failed" "$LOG"; then
    echo "验收失败: 重启日志中出现 PANIC" >&2
    grep -nE "PANIC|unwrap failed" "$LOG" >&2
    exit 1
fi
assert_log "[hivebase] graceful poweroff: drained 2/2 interactive workspace(s)" "Boot 2 poweroff 协同排空 ws0+ws1"
assert_log "[hivebase] system shutdown (SBI SRST)" "重启后有序关机"
for ws in a b; do
    case "$ws" in a) side=alpha ;; b) side=beta ;; esac
    cmd="/mnt/disk/read-$ws.sos"
    case "$ws" in a) active=keep; other=main ;; b) active=main; other=keep ;; esac
    assert_command_output "$cmd" "restored-$ws-$active v2" exact
    assert_command_output "$cmd" "switched-$ws-$other v2" exact
    for value in "$side-main" "$side-keep" "$side-exchange" \
        'draft-gone' 'tmp-gone' \
        'cat: /safe/token: permission denied (CAP_SAFE_ACCESS)'; do
        assert_command_output "$cmd" "$value" exact
    done
done
assert_command_output "/mnt/disk/read-a.sos" "4" exact
assert_command_output "/mnt/disk/read-a.sos" "ra-cmp1" exact
assert_command_output "/mnt/disk/read-a.sos" "ra-cmp2" exact
assert_command_output "/mnt/disk/read-a.sos" "ra-cmp3" exact
assert_command_output "/mnt/disk/read-a.sos" "00000020 05e5ce65" exact
assert_command_output "/mnt/disk/read-b.sos" "0" exact
assert_command_output "/mnt/disk/read-b.sos" "rb-nosum" exact
assert_command_output "/mnt/disk/read-b.sos" "rb-nocount" exact
assert_command_output "/mnt/disk/read-b.sos" "rb-cmp-ok" exact
assert_command_output "cat /mnt/disk/slot.txt" "alpha-exchange" exact
assert_command_output "cat /data/reboot.txt" "alpha-keep" exact
for result in \
    'ws-seed/' \
    '1' \
    'ws-seed' \
    'lore trash list -> 1 trashed' \
    'seed-v1' \
    'child-v1' \
    'purged-stays-deleted' \
    'write: /trash/ws-seed/data/denied2.txt: read-only file system' \
    'reboot-trash-ro-ok'; do
    assert_command_output "/mnt/disk/trash-reboot.sos" "$result" exact
done
assert_command_output "/mnt/disk/trash-reboot.sos" "ws-ephemeral/" absent
for result in \
    'lore sync class /data/cache/draft.tmp -> local-only' \
    'lore sync class /data/sync/doc.txt -> sync' \
    'local-only /data/cache' \
    'lore sync list -> 1 markers' \
    '2' \
    'from-peer' \
    'sync-v1' \
    'live-ws1-to-ws0' \
    'ws1-local-excluded' \
    'write: /shadow/peer-b/data/deny2.txt: read-only file system' \
    'reboot-shadow-ro-ok' \
    'lore checkout shadow/peer-b -> EINVAL' \
    'reboot-shadow-checkout-denied'; do
    assert_command_output "/mnt/disk/sync-reboot.sos" "$result" exact
done
assert_command_output "/mnt/disk/sync-reboot.sos" "peer-b/"
assert_command_output "/mnt/disk/sync-reboot.sos" "ws1/"
# Round 2B-1 (post-reboot): S2 Policy & Custom CAP Template Cold-Reboot Persistence
python3 - "$LOG" <<'PYR2REBOOT'
from pathlib import Path
import re
import sys

log = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", Path(sys.argv[1]).read_text(errors="replace").replace("\r", ""))
for forbidden in [
    "(structured, not silent)",
    "D40-3 interception at vfs",
    "[sos-services] apps-shell:",
    "echo: argc=",
    "pwd -> ",
    "clear -> ok",
]:
    if forbidden in log:
        sys.exit(f"UX-1 重启验收失败: reboot.log 仍出现旧测试夹具噪声 {forbidden!r}")

if not re.search(
    r"^\[service-pm\]\[audit\] policy restored max_safe_ttl_ms=25000 user_caps=0x03 exp=on custom_templates=[1-9]\d*$",
    log,
    re.M,
):
    sys.exit("Round-2B-1 冷重启验收失败: 未在 reboot.log 中找到 service-pm 策略恢复审计行")

m = re.search(
    r"^r2b1-reboot-begin\n(.*?)^r2b1-reboot-end\n",
    log,
    re.M | re.S,
)
if not m:
    sys.exit("Round-2B-1 冷重启验收失败: reboot.log 中缺少 r2b1-reboot-begin..r2b1-reboot-end 区间")
sec = m.group(1)

def require(pat, desc):
    if not re.search(pat, sec, re.M):
        sys.exit(f"Round-2B-1 冷重启验收失败 [{desc}]: 未匹配 {pat!r}\n--- reboot section ---\n{sec}")

require(
    r"^caps system status -> max_safe_ttl_ms=25000 user_caps=0x03 experimental=on$",
    "冷重启后保留 max_safe_ttl_ms=25000 与 experimental=on",
)
require(
    r"^persist-t \[custom\] caps=0x07 ttl_ms=0$",
    "冷重启后保留自定义 CAP 模板 persist-t",
)
m_xdbg = re.search(r"^([1-9]\d*) 512$", sec, re.M)
if not m_xdbg:
    sys.exit(f"Round-2B-1 冷重启验收失败: 冷重启后 call blk xdbg 1 应成功返回非零扇区数\n{sec}")
if re.search(r"blocked \(policy off\)|call: error", sec):
    sys.exit(f"Round-2B-1 冷重启验收失败: call blk xdbg 1 被意外拦截\n{sec}")
m_ux2_rb = re.search(
    r"^ux2-reboot-begin\n(.*?)^ux2-reboot-end\n",
    log,
    re.M | re.S,
)
if not m_ux2_rb:
    sys.exit("UX-2 冷重启验收失败: reboot.log 中缺少 ux2-reboot-begin..ux2-reboot-end 区间")
if not re.search(r"^\s*\d+\s+echo hist-persist-marker$", m_ux2_rb.group(1), re.M):
    sys.exit(
        f"UX-2 冷重启验收失败: /mnt/disk/.history 中的 'echo hist-persist-marker' 未在冷重启后恢复\n{m_ux2_rb.group(1)}"
    )
if not re.search(r"^\s*\d+\s+echo top-shell-respawned-ok$", m_ux2_rb.group(1), re.M):
    sys.exit(
        f"优雅 Poweroff 验收失败: ws0 关机前未自动将脏历史 'echo top-shell-respawned-ok' 刷写至 disk-a.img\n{m_ux2_rb.group(1)}"
    )
m_pwr_ws1 = re.search(r"^pwr-ws1-rb-begin\n(.*?)^pwr-ws1-rb-end\n", log, re.M | re.S)
if not m_pwr_ws1 or not re.search(r"^\s*\d+\s+echo ws1-poweroff-hist-saved$", m_pwr_ws1.group(1), re.M):
    sys.exit(
        f"优雅 Poweroff 验收失败: 冻结后台 ws1 在全机下电时未被唤醒自动刷写脏历史 'echo ws1-poweroff-hist-saved' 至 disk-b.img\n{m_pwr_ws1.group(1) if m_pwr_ws1 else log[-1200:]}"
    )
print(
    f"[Round-2B-1/UX-2] S2 policy cold-reboot persistence OK "
    f"(max_safe_ttl_ms=25000, experimental=on, persist-t retained, blk.xdbg sectors={m_xdbg[1]}); "
    f"ws0 & frozen-ws1 graceful poweroff .history flush + VirtIO FLUSH/quiesce OK"
)

# Foundation 2 (Boot 2): Live On-Demand Lore Volume Growth (32 MiB -> 48 MiB) + Dual-Arena Rebalance Compaction
m_exp = re.search(
    r"^expand-reboot-begin\n(.*?)^expand-reboot-end\n",
    log,
    re.M | re.S,
)
if not m_exp:
    sys.exit("Foundation-2 冷重启扩容验收失败: reboot.log 中缺少 expand-reboot-begin..expand-reboot-end 区间")
exp_sec = m_exp.group(1)
for pat, desc in [
    (r"^volume: \d+/\d+ KiB \(total 49152 KiB, arena 1, live [1-9]\d* objs\)$", "重启后 lore status 自动识别 48 MiB (49152 KiB) 卷"),
    (r"^/data\s+lore\s+rw\s+branch=keep \d+/\d+ KiB \(vol 49152 KiB, a1\)$", "重启后 df 自动识别 48 MiB (49152 KiB) 卷"),
    (r"^volume: \d+/24575 KiB \(total 49152 KiB, arena 1, live [1-9]\d* objs\)$", "首次扩容 GC 重平衡至 48 MiB 平衡区 (24575 KiB, arena 1)"),
    (r"^volume: \d+/24575 KiB \(total 49152 KiB, arena 0, live [1-9]\d* objs\)$", "二次 GC 干净翻转至 48 MiB 平衡区 (24575 KiB, arena 0)"),
    (r"^/data\s+lore\s+rw\s+branch=keep \d+/24575 KiB \(vol 49152 KiB, a0\)$", "扩容重平衡后 df 报告 24575 KiB / vol 49152 KiB, a0"),
    (r"^alpha-keep$", "扩容与双区压缩后 /data/reboot.txt 零丢数完好"),
]:
    if not re.search(pat, exp_sec, re.M):
        sys.exit(f"Foundation-2 扩容验收失败 [{desc}]: 未匹配 {pat!r}\n--- expand section ---\n{exp_sec}")
gc_hits = re.findall(r"^lore gc -> ok \(reclaimed \d+ objs / \d+ bytes, sectors \d+ -> \d+, arena ([01])\)$", exp_sec, re.M)
if gc_hits != ["1", "0"]:
    sys.exit(f"Foundation-2 扩容验收失败: 期望扩容后 2 次 lore gc 依次落入 arena 1 -> 0，实际 {gc_hits}\n{exp_sec}")
print("[Foundation-2 Boot2] Live 32 MiB -> 48 MiB volume growth (49152 KiB, balanced 24575 KiB dual-arena, 0 data loss) OK")

# ADR-T1 & Net (Boot 2): Cold-Reboot & Post-GC Persistence of Branch-Scoped /pkg/@env + VirtIO Stack Ready
m_en_rb = re.search(r"^env-net-reboot-begin\n(.*?)^env-net-reboot-end\n", log, re.M | re.S)
if not m_en_rb:
    sys.exit("ADR-T1&Net 冷重启验收失败: reboot.log 缺少 env-net-reboot-begin..env-net-reboot-end 区间")
en_rb = m_en_rb.group(1)
for pat, desc in [
    (r"^keep-v1$", "冷重启并完成双区 GC 后切入 env-br 分支自动恢复 APP_ENV=keep-v1"),
    (r"^from-overlay$", "冷重启后恢复 env commit 提升的 PROMOTED=from-overlay"),
    (r"^env status -> base_rev=3 base=\d+ effective=\d+ overlay=\+0/-0$", "冷重启后 env-br base_rev=3 零脏覆盖"),
    (r"^env status -> base_rev=0 base=1 effective=1 overlay=\+0/-0$", "切回 keep 分支后自动恢复其独立基线 base_rev=0"),
    (r"^1 packets transmitted, 1 packets received, 0% packet loss$", "冷重启后 VirtIO ping 正常往返"),
    (r"^channel: virtio$", "冷重启后 VirtIO curl 流式管道正常往返"),
]:
    if not re.search(pat, en_rb, re.M):
        sys.exit(f"ADR-T1&Net 冷重启验收失败 [{desc}]: 未匹配 {pat!r}\n--- env-net reboot ---\n{en_rb}")
print("[ADR-T1 & Net Boot2] Cold-reboot + post-GC branch-scoped /pkg/@env persistence & VirtIO HTTP/ICMP verified OK")

# ADR-T8 (Boot 2): Atomic Next-Boot Blueprint Promotion & Pending Slot Clearing in Autonomous Workspace 1
m_t8_rb = re.search(r"^t8-ws1-reboot-begin\n(.*?)^t8-ws1-reboot-end\n", log, re.M | re.S)
if not m_t8_rb:
    sys.exit("ADR-T8 冷重启验收失败: reboot.log 缺少 t8-ws1-reboot-begin..t8-ws1-reboot-end 区间")
t8_rb = m_t8_rb.group(1)
for pat, desc in [
    (r"^ws 1 local-control-plane: autonomous \(pm=1 mm=2 reg=3 store=4 blk=5 vfs=6 asm=7 net=8\)$", "Boot 2 ws1 本地自治控制面就绪"),
    (r"^running: applied_rev=2 exp=on max_safe_ttl_ms=42000 user_caps=0x03 packages=\[count@1:1\.0, sum@1:2\.0\]$", "Boot 2 启动早期原子晋升 rev=2 蓝图策略 (applied_rev=2, exp=on, max_safe_ttl_ms=42000)"),
    (r"^pending_next_boot: none$", "Boot 2 晋升后原子清空 pending_next_boot 槽位"),
    (r"^caps system status -> max_safe_ttl_ms=42000 user_caps=0x03 experimental=on$", "Boot 2 ws1 运行态策略与晋升蓝图一致"),
    (r"^[1-9]\d* 512$", "Boot 2 ws1 实验性 RPC 门控随晋升蓝图 exp=on 在启动期同步生效"),
]:
    if not re.search(pat, t8_rb, re.M):
        sys.exit(f"ADR-T8 冷重启验收失败 [{desc}]: 未匹配 {pat!r}\n--- t8-ws1-reboot ---\n{t8_rb}")
print("[ADR-T8 Boot2] Autonomous ws1 Next-Boot Blueprint atomic promotion (applied_rev=2, pending=none) verified OK")

# VFS Decoupling E2E: >48,640B Multi-Chunk FD Streaming, Dedicated 512KiB Store DMA CAS Commit/Checkout, Atomic Dir Rename & EXDEV Move
m_vfs_dec = re.search(r"^vfs-decouple-begin\n(.*?)^vfs-decouple-end\n", log, re.M | re.S)
if not m_vfs_dec:
    sys.exit("VFS 解耦验收失败: reboot.log 缺少 vfs-decouple-begin..vfs-decouple-end 区间")
vfs_dec = m_vfs_dec.group(1)
m_dd_big = re.search(r"^(\d+) bytes copied$", vfs_dec, re.M)
if not m_dd_big or int(m_dd_big.group(1)) <= 48640:
    sys.exit(f"VFS 解耦验收失败: 期望流式 dd 复制 > 48640B PIE 映像，实际匹配 {m_dd_big}\n{vfs_dec}")
for pat, desc in [
    (r"^vfs-big-dd-cmp-ok$", ">48KiB 流式 cp/dd/cmp 逐字节一致"),
    (r"^lore commit -> ok \(flushed 2 dirty entries, tip seq \d+\)$", ">48KiB 文件与原子重命名目录经独立 512KiB Store DMA 窗口成功提交 CAS"),
    (r"^vfs-cas-checkout-cmp-ok$", "跨分支切换重挂载后从 Lore CAS 检出 >48KiB 文件逐字节一致"),
    (r"^shell - Reentrant ScriptOS interactive & script command interpreter$", "从 /data 直接分块加载并执行 >48KiB (79KiB) shell PIE 映像成功"),
    (r"^vfs-xdev-src-gone$", "跨挂载 EXDEV mv 后源路径已原子移除"),
    (r"^vfs-xdev-cmp-ok$", "跨挂载 EXDEV mv 流式落地 /tmp (256KiB RamFs) 逐字节一致"),
    (r"^vfs-ro-mv-denied$", "只读挂载源 mv 立即返回 EROFS 拒绝"),
    (r"^vfs-ro-no-pollute$", "只读挂载源 mv 被拒后未在目标挂载残留空文件"),
]:
    if not re.search(pat, vfs_dec, re.M):
        sys.exit(f"VFS 解耦验收失败 [{desc}]: 未匹配 {pat!r}\n--- vfs-decouple ---\n{vfs_dec}")
print(f"[VFS-Decouple Boot2] >48KiB FD streaming ({m_dd_big.group(1)}B), 512KiB Store DMA CAS commit/checkout, atomic dir rename & EXDEV mv verified OK")

m_t12_b2 = re.search(r"^track12-b2-begin\n(.*?)^track12-b2-end\n", log, re.M | re.S)
if not m_t12_b2:
    sys.exit("Track1&2 冷重启验收失败: reboot.log 缺少 track12-b2-begin..track12-b2-end 区间")
t12_b2 = m_t12_b2.group(1)
for pat, desc in [
    (r"^dyn-sdk 1\.0 elf available \[dyn\]$", "冷重启及 48MiB 扩容 GC 后在线 ELF 动态包元数据持久化存活"),
    (r"^community/dyn-wasi 2\.0 wasm available \[dyn\]$", "冷重启及 48MiB 扩容 GC 后在线 WASM 动态包元数据持久化存活"),
    (r"^hello from sos-app$", "冷重启后激活并执行在线 Lore CAS ELF 动态包成功"),
    (r"^wasi-stream40k: ok 40960B EEFF$", "冷重启后激活并执行在线 Lore CAS WASM 动态包 40KiB 流式 I/O 成功"),
    (r"^dyn-uninstall-active-denied$", "拒绝卸载处于激活态的动态包"),
    (r"^static-uninstall-denied$", "拒绝卸载只读启动静态包"),
    (r"^pkg uninstall dyn-sdk@1\.0 -> ok \(slot 16 freed\)$", "去激活后在线卸载 dyn-sdk@1.0 释放 slot 16"),
    (r"^pkg uninstall community/dyn-wasi -> ok \(slot 17 freed\)$", "去激活后在线卸载 community/dyn-wasi 释放 slot 17"),
    (r"^format: SOSOCI/v1 \(EROFS 0xe0f5e1e2,", "冷重启及 48MiB 扩容 GC 后 .ocim EROFS v1 镜像头仍完整可读"),
    (r"^30$", "冷重启及 GC 后从 Lore CAS 稀疏流式检出 OCI 镜像文件行数精确为 30"),
    (r"^SOS-DISTROLESS-FALLBACK-SH$", "冷重启后 OCI Distroless 兜底 /bin/sh 仍完整可读"),
]:
    if not re.search(pat, t12_b2, re.M):
        sys.exit(f"Track1&2 冷重启验收失败 [{desc}]: 未匹配 {pat!r}\n--- track12-b2 ---\n{t12_b2}")
print("[Track1 & Track2 Boot2] Cold-reboot persistence of online Lore CAS packages, safe uninstall & E3 OCI-EROFS CAS clusters verified OK")

m_e2q_b2 = re.search(r"^e2-qbox-b2-begin\n(.*?)^e2-qbox-b2-end\n", log, re.M | re.S)
if not m_e2q_b2:
    sys.exit("Phase3 E2&E3-S4 冷重启验收失败: reboot.log 缺少 e2-qbox-b2-begin..e2-qbox-b2-end 区间")
e2q_b2 = m_e2q_b2.group(1)
for pat, desc in [
    (r"^community/q-pie 1\.0 elf available \[dyn,verified\]$", "冷重启后 [dyn,verified] ELF 准入状态持久化保留"),
    (r"^community/q-probe 1\.0 wasm available \[dyn,verified\]$", "冷重启后 [dyn,verified] WASM 准入状态持久化保留"),
    (r"^community/q-unverified 1\.0 elf available \[dyn,quarantine\]$", "冷重启后 [dyn,quarantine] 隔离状态持久化保留"),
    (r"^pkg: registration or access denied\nqbox-rb-quarantine-still-blocked$", "冷重启后未验证 [dyn,quarantine] 包仍被硬阻断激活"),
    (r"^pie-elf: relocated ok base=0x4[0-9a-f]{7} arg=reboot-verified$", "冷重启后已验证 [dyn,verified] 包可直接激活执行"),
    (r"^pkg uninstall community/q-pie@1\.0 -> ok \(slot 18 freed\)$", "在线卸载已验证包释放 slot 18"),
    (r"^pkg uninstall community/q-probe@1\.0 -> ok \(slot 19 freed\)$", "在线卸载已验证包释放 slot 19"),
    (r"^pkg uninstall community/q-unverified@1\.0 -> ok \(slot 20 freed\)$", "在线卸载检疫隔离包释放 slot 20"),
    (r"^tier   \(4K\)\s+1024 KiB\s+\d+ KiB\s+\d+ KiB\s+\d+/256 slots \(pin=\d+p hit=\d+ miss=\d+ evict=\d+ reclaim=\d+f drop=\d+\)$", "冷重启后 free -c 分级内存统计完整可用"),
]:
    if not re.search(pat, e2q_b2, re.M):
        sys.exit(f"Phase3 E2&E3-S4 冷重启验收失败 [{desc}]: 未匹配 {pat!r}\n--- e2-qbox-b2 ---\n{e2q_b2}")
print("[Phase3 E2 & E3-S4 Boot2] Cold-reboot persistence of [dyn,verified]/[dyn,quarantine] admission flags & tiered cache telemetry verified OK")
PYR2REBOOT
python3 - "$FIRST_LOG" "$LOG" <<'PY'
from pathlib import Path
import re
import sys

ansi_re = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")

def state(log, action, ws, active):
    ws_num = 0 if ws == "a" else 1
    prompt = rf"\[ws{ws_num}\] /[^>\n]*> /mnt/disk/{action}-{ws}\.sos\n"
    after = re.split(prompt, log, maxsplit=1)
    if len(after) != 2:
        sys.exit(f"missing {action}-{ws} prompt")
    section = re.split(r"\[ws[01]\] /[^>\n]*> ", after[1], maxsplit=1)[0]
    root = re.search(rf"^lore status -> branch={active} dirty=0 base=(0x[0-9a-f]+) ", section, re.M)
    tips = re.findall(r"^lore log (main|keep) -> tip seq ([1-9][0-9]*)$", section, re.M)
    if not root or [branch for branch, _ in tips] != ["main", "keep"]:
        sys.exit(f"missing clean {active} root or branch history in {action}-{ws}")
    return root[1], tips

before, after = [ansi_re.sub("", Path(p).read_text(errors="replace").replace("\r", "")) for p in sys.argv[1:]]
for ws, branch in (("a", "keep"), ("b", "main")):
    saved, recovered = state(before, "save", ws, branch), state(after, "read", ws, branch)
    if saved != recovered:
        sys.exit(f"workspace {ws}: saved {saved}, recovered {recovered}")
PY

echo "PASS: ScriptOS 两次 QEMU 冷启动与端到端全功能验收通过（退出码 0）。"
