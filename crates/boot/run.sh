#!/bin/sh
# ScriptOS 构建、启动与端到端验证脚本。
#
# 用法：
#   ./run.sh              构建全部组件并进入交互式 Shell（[A]sos:/>）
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

# 优先使用 rustup stable 工具链（确保自带 riscv64gc-unknown-none-elf 目标库）
if command -v rustup >/dev/null 2>&1; then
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

echo "[1/3] 编译 HiveBase / sos-kernel / sos-services / apps / fatimg..."
(cd "${ROOT_DIR}/crates/boot" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-kernel" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-services" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(
    cd "$ROOT_DIR"
    for name in echo pwd sleep wc cat head tail grep sort uniq cut tr \
        clear touch mkdir blake3sum cp dd mv write test cmp rm ls find \
        netstat snapshot rollback lore ps caps ws blktest run shell ui; do
        RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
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
    cargo build -q -p sos-services --features pkgimg --bin pkgimg --release
)
(cd "${ROOT_DIR}" && cargo build -p fs --features fatimg --bin fatimg --release -q)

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
vault 2.0 wasm - vfs fs_read,fs_write,safe_access ../../target/wasm32v1-none/release/examples/space_probe.wasm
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
    printf '%s\n' 'export INIT=alpha' 'run /bin/wc /disk/missing.bin' > "$INIT_DIR/0.sos"
    printf '%s\n' 'export INIT=beta' 'cd /tmp' 'run /disk/status.wasm fail' > "$INIT_DIR/1.sos"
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
check_max_size "${REL_DIR}/service-hello" 32768
check_max_size "${REL_DIR}/service-vfs" 524288
check_max_size "${REL_DIR}/service-store" 524288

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
        "bin/ui",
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
# 编译标准 RISC-V 64 位位置无关 ELF (ET_DYN PIE) 并连同 .wasm 模块放入 /disk，验证双轨透明执行与 4KiB W^X
rustc --edition 2021 --target riscv64gc-unknown-none-elf \
    -C opt-level=s -C panic=abort -C relocation-model=pic \
    -C link-arg=-pie -C link-arg=--no-dynamic-linker \
    -o "$FAT_ROOT/pie_demo.elf" "${ROOT_DIR}/crates/apps/examples/pie_demo.rs"
check_max_size "$FAT_ROOT/pie_demo.elf" 48641
cp target/wasm-app.wasm "$FAT_ROOT/demo.wasm"
cp "${ROOT_DIR}/target/wasm32v1-none/release/examples/wasi_demo.wasm" "$FAT_ROOT/wasi_demo.wasm"
check_max_size "$FAT_ROOT/wasi_demo.wasm" 48641
if [ "$MODE" = "test" ]; then
    (
        cd "$ROOT_DIR"
        for example in hello context repeat checksum fileop schedule frame status; do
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
    cat > "$FAT_ROOT/status.sos" <<'SOS'
export CASES=start
/disk/status.elf fail > /tmp/status || export CASES=$CASES-elf-fail
/disk/status.elf fault >> /tmp/status || export CASES=$CASES-elf-trap
/disk/status.elf >> /tmp/status && export CASES=$CASES-elf-ok
run /disk/status.elf fail >> /tmp/status || export CASES=$CASES-run-elf-fail
run /disk/status.elf fault >> /tmp/status || export CASES=$CASES-run-elf-trap
run /disk/status.elf ok >> /tmp/status && export CASES=$CASES-run-elf-ok
/disk/status.wasm fail >> /tmp/status || export CASES=$CASES-wasm-fail
/disk/status.wasm fault >> /tmp/status || export CASES=$CASES-wasm-trap
/disk/status.wasm >> /tmp/status && export CASES=$CASES-wasm-ok
run /disk/status.wasm fail >> /tmp/status || export CASES=$CASES-run-wasm-fail
run /disk/status.wasm fault >> /tmp/status || export CASES=$CASES-run-wasm-trap
run /disk/status.wasm ok >> /tmp/status && export CASES=$CASES-run-wasm-ok
/disk/broken.elf > /tmp/status || export CASES=$CASES-bad-elf
run /disk/missing.elf || export CASES=$CASES-missing
cmp /tmp/status /disk/status.txt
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
    printf '%s\n' 'echo: argc=0' 'echo: argc=1 argv[1]=direct one two' \
        'echo: argc=0' 'echo: argc=3 argv[1]=split argv[2]=one argv[3]=two' \
        'echo: argc=1 argv[1]=a b c d e f g h i j k l m n o p q r' \
        'echo: argc=15 argv[1]=a argv[2]=b argv[3]=c argv[4]=d argv[5]=e argv[6]=f argv[7]=g argv[8]=h argv[9]=i argv[10]=j argv[11]=k argv[12]=l argv[13]=m argv[14]=n argv[15]=o' > "$FAT_ROOT/echo.txt"
    cat > "$FAT_ROOT/echo.sos" <<'SOS'
echo > /tmp/echo-out
/bin/echo direct one two >> /tmp/echo-out
run echo >> /tmp/echo-out
run /bin/echo split one two >> /tmp/echo-out
echo a b c d e f g h i j k l m n o p q r >> /tmp/echo-out
run /bin/echo a b c d e f g h i j k l m n o >> /tmp/echo-out
export ARGTEST=start
/disk/fileop.elf copy /disk/broken.elf /tmp/arg-side 1 2 3 4 5 6 7 8 9 10 11 12 13 14 > /tmp/echo-out || export ARGTEST=$ARGTEST-limit
touch /tmp/arg-side | wc -c > || export ARGTEST=$ARGTEST-redir
test -f /tmp/arg-side || export ARGTEST=$ARGTEST-clean
printenv ARGTEST
unset ARGTEST
cmp /tmp/echo-out /disk/echo.txt
rm /tmp/echo-out
echo shell words
run echo named words
run echo pipe words | wc -c
SOS
    printf 'a\nbc' > "$FAT_ROOT/-edge"
    cat > "$FAT_ROOT/wc.sos" <<'SOS'
cd /disk
wc -c input.bin
/bin/wc -l input.bin
wc empty.bin
wc -l broken.elf
wc -- -edge
wc -c -- -edge > /tmp/wc-report
grep bytes /tmp/wc-report
rm /tmp/wc-report
wc -c < empty.bin | wc -c
export CASES=start
wc -z input.bin || export CASES=$CASES-option
wc -c -l input.bin || export CASES=$CASES-conflict
wc || export CASES=$CASES-usage
run /bin/wc /disk/missing.bin || export CASES=$CASES-missing
wc /safe/key.txt || export CASES=$CASES-denied
printenv CASES
unset CASES
cd /
SOS
    printf '%s\n' 'pwd -> /tmp' 'sleep 001 -> ok' > "$FAT_ROOT/utils.txt"
    cat > "$FAT_ROOT/utils.sos" <<'SOS'
cd /tmp
pwd > /tmp/utils
/bin/pwd
pwd | wc -c
sleep 0
/bin/sleep 001 >> /tmp/utils
cmp /tmp/utils /disk/utils.txt
sleep 0 1 && echo usage-handled
/bin/sleep nope && echo invalid-handled
export PATH=/disk:/bin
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
    cp "$REL_DIR/examples/frame" "$FAT_ROOT/frame.elf"
    cp "$ROOT_DIR/target/wasm32v1-none/release/examples/frame.wasm" "$FAT_ROOT/frame.wasm"
    cat > "$FAT_ROOT/frame-a.sos" <<'SOS'
/disk/frame.elf send 1 < /disk/frame.bin
run /disk/frame.wasm send 1 < /disk/LONGNAME.TXT
/disk/frame.wasm send 1 < /disk/demo.wasm
run /disk/frame.elf send 1 < /disk/empty.bin
/disk/frame.elf send 9 < /disk/broken.elf
/disk/repeat.elf 1 j | /disk/frame.elf send 1
ws send 1 pad2
ws send 1 pad3
ws send 1 pad4
ws send 1 pad5
ws send 1 pad6
/disk/frame.wasm send 1 < /disk/broken.elf
SOS
    cat > "$FAT_ROOT/frame-b.sos" <<'SOS'
/disk/frame.wasm recv first
run /disk/frame.elf recv second
ws recv
ws recv
ws recv
ws recv
ws recv
ws recv
/disk/frame.wasm recv empty
run /disk/frame.wasm send 0 < /disk/frame.bin
/disk/frame.elf send 0 < /disk/LONGNAME.TXT
SOS
    cat > "$FAT_ROOT/frame-back.sos" <<'SOS'
/disk/frame.elf recv first
run /disk/frame.wasm recv second
/disk/frame.elf recv empty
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
cmp /pkg/count /pkg/limited
export PATH=/pkg:/bin
count -c /disk/frame.bin > /tmp/pkg-out
cat /tmp/pkg-out
run /pkg/sum < /disk/frame.bin
/pkg/limited -c /disk/frame.bin || export PKGTEST=$PKGTEST-caps
run /pkg/limited -c /disk/frame.bin || export PKGTEST=$PKGTEST-run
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
cd /disk
export GRAPH=start
pkg apply missing.graph || export GRAPH=$GRAPH-file
pkg apply unknown.graph || export GRAPH=$GRAPH-version
pkg apply duplicate.graph || export GRAPH=$GRAPH-name
pkg apply invalid-dep.graph || export GRAPH=$GRAPH-dep
pkg apply key-clash.graph || export GRAPH=$GRAPH-clash
call reg look part || export GRAPH=$GRAPH-clean
pkg list > /tmp/graph-list
cmp /tmp/graph-list /disk/boot-list.txt
cmp /pkg/sum /disk/checksum.wasm
call reg look sum
call reg look lim
pkg apply native.graph && export GRAPH=$GRAPH-update
pkg apply native.graph && export GRAPH=$GRAPH-repeat
pkg list > /tmp/graph-list
cmp /tmp/graph-list /disk/native-list.txt
pkg list | wc -l
cmp /pkg/sum /disk/checksum.elf
run /pkg/sum < frame.bin
pkg apply empty.bin && export GRAPH=$GRAPH-empty
test -f /pkg/sum || export GRAPH=$GRAPH-hidden
call reg look cnt || export GRAPH=$GRAPH-nocnt
call reg look sum || export GRAPH=$GRAPH-nosum
call reg look vfs
run /pkg/count -c /disk/frame.bin || export GRAPH=$GRAPH-gone
pkg apply native.graph && export GRAPH=$GRAPH-back
printenv GRAPH
unset GRAPH
rm /tmp/graph-list
cd /
SOS
    printf '%s\n' 'vault 1.0' 'peer 1.0' > "$FAT_ROOT/spaces.graph"
    printf '%s\n' 'vault 2.0' 'peer 1.0' 'sum 2.0' 'count 1.0' > "$FAT_ROOT/upgrade.graph"
    cat > "$FAT_ROOT/spaces-a.sos" <<'SOS'
pkg apply /disk/spaces.graph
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
pkg apply /disk/upgrade.graph
run /pkg/vault /safe/vault/key && echo revision-kept
caps revoke-pkg-safe vault
run /pkg/vault /safe/vault/key || echo revoked-denied
caps revoke-pkg-safe peer
caps grant-safe 8000
cat /safe/vault/key
caps revoke-safe
SOS
    cat > "$FAT_ROOT/spaces-b.sos" <<'SOS'
pkg apply /disk/spaces.graph
run /pkg/vault /safe/vault/key || echo b-lease-missing
caps grant-pkg-safe vault 8000
run /pkg/vault /safe/vault/key
/pkg/vault /safe/vault/key beta
/pkg/vault /data/spaces
caps revoke-pkg-safe vault
pkg apply /disk/packages.graph
SOS
    cat > "$FAT_ROOT/spaces-back.sos" <<'SOS'
run /pkg/vault /safe/vault/key
caps revoke-pkg-safe vault
pkg apply /disk/native.graph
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
pkg apply /disk/tenant-b.graph || echo ws0-apply-b-denied
pkg apply /disk/nonexistent.graph || echo ws0-apply-none-denied
caps grant-pkg-safe vault-b 5000 || echo ws0-cap-b-denied
caps grant-pkg-safe nonexistent 5000 || echo ws0-cap-none-denied
pkg apply /disk/tenant-a.graph && echo ws0-apply-a-ok
pkg apply /disk/unqualified-alt.graph || echo unqualified-alt-denied
pkg apply /disk/qualified-alt.graph && echo qualified-alt-ok
ls /pkg
ls /pkg/community
test -f /pkg/alt-only || echo thirdparty-no-shadow
/pkg/community/alt-only < /disk/frame.bin
pkg apply /disk/cross-source-vault.graph
caps grant-pkg-safe vault 8000
/pkg/vault /safe/vault/secret official-only
/pkg/community/vault /safe/vault/secret || echo cross-source-safe-denied
/pkg/community/vault /safe/community/vault/secret || echo community-unleased-denied
caps grant-pkg-safe community/vault 8000
/pkg/community/vault /safe/community/vault/secret community-own
/pkg/vault /safe/vault/secret
caps revoke-pkg-safe vault
caps revoke-pkg-safe community/vault
pkg apply /disk/multi-realm-input.graph
pkg list > /tmp/multi-list
grep @2 /tmp/multi-list
grep @3 /tmp/multi-list
ls /pkg
ls /pkg/@2
ls /pkg/@3
ls /pkg/@3/community
cmp /pkg/sum /disk/checksum.elf
cmp /pkg/@2/sum /disk/checksum.wasm
cmp /pkg/@3/community/sum /disk/checksum.elf
/pkg/sum < /disk/frame.bin
/pkg/@2/sum < /disk/frame.bin
/pkg/@3/community/sum < /disk/frame.bin
pkg export /tmp/env.graph
cmp /tmp/env.graph /disk/multi-realm.graph
pkg apply /disk/native.graph
test -f /pkg/@2/sum || echo realm2-gone
pkg apply /tmp/env.graph
/pkg/@2/sum < /disk/frame.bin
/pkg/@3/community/sum < /disk/frame.bin
rm /tmp/env.graph
rm /tmp/multi-list
rm /tmp/ws0-list
pkg apply /disk/native.graph
SOS
    cat > "$FAT_ROOT/pkg-ws1.sos" <<'SOS'
pkg list > /tmp/ws1-list
grep vault-b /tmp/ws1-list
grep vault-a /tmp/ws1-list || echo ws1-hides-vault-a
pkg apply /disk/tenant-a.graph || echo ws1-apply-a-denied
caps grant-pkg-safe vault-a 5000 || echo ws1-cap-a-denied
caps grant-pkg-safe nonexistent 5000 || echo ws1-cap-none-denied
pkg apply /disk/tenant-b.graph && echo ws1-apply-b-ok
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
pkg apply /disk/$graph
lore status
lore log main
lore log keep
run /bin/pwd first-$ws
ls /disk/bin
write /disk/slot.txt $side-exchange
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
run /bin/pwd restored-$ws-$active
cat /data/reboot.txt
cat /disk/slot.txt
ls /pkg
test -f /data/draft.txt
test -f /tmp/volatile.txt
cat /safe/token
lore checkout $other
run /bin/pwd switched-$ws-$other
cat /data/reboot.txt
lore checkout $active
SOS
    done
    cat >> "$FAT_ROOT/read-a.sos" <<'SOS'
cmp /pkg/sum /disk/checksum.elf
run /pkg/sum < /disk/frame.bin
cmp /pkg/@2/sum /disk/checksum.wasm
run /pkg/@2/sum < /disk/frame.bin
cmp /pkg/@3/community/sum /disk/checksum.elf
run /pkg/@3/community/sum < /disk/frame.bin
SOS
    cat >> "$FAT_ROOT/read-b.sos" <<'SOS'
test -f /pkg/sum
test -f /pkg/count
pkg apply /disk/native.graph
cmp /pkg/sum /disk/checksum.elf
SOS
    cat > "$FAT_ROOT/fileop.sos" <<'SOS'
caps grant-safe 8000
/disk/fileop.elf copy /disk/demo.wasm /safe/fs.bin
run /disk/fileop.wasm copy /safe/fs.bin /tmp/fs-copy
/disk/fileop.wasm list /safe
cmp /tmp/fs-copy /disk/demo.wasm
caps revoke-safe
mkdir /tmp/fs-dir
/disk/fileop.wasm copy /disk/broken.elf /tmp/fs-copy
run /disk/fileop.elf copy /tmp/fs-copy /tmp/fs-dir/short
cmp /tmp/fs-dir/short /disk/broken.elf
/disk/fileop.elf copy /disk/empty.bin /tmp/fs-empty
cmp /tmp/fs-empty /disk/empty.bin
/disk/fileop.elf list /tmp
/disk/fileop.elf copy /disk/missing.bin /tmp/fs-copy
run /disk/fileop.wasm copy /disk/input.bin /tmp/fs-copy
/disk/fileop.wasm copy /safe/fs.bin /tmp/fs-copy
run /disk/fileop.elf copy /disk/broken.elf /safe/fs.bin
cmp /tmp/fs-copy /disk/broken.elf
caps grant-safe 1000
run /disk/fileop.wasm lease /safe/fs.bin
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
cd /disk
/bin/cat prefix.txt
head -n 1 -- -edge
tail -n 1 -- -edge
cat frame.bin > /tmp/readers
head -c 32 window.bin >> /tmp/readers
run /bin/tail -c 4 /disk/window.bin >> /tmp/readers
head -n 1 -- -edge >> /tmp/readers
tail -n 1 -- -edge >> /tmp/readers
tail -c 99 -- -edge >> /tmp/readers
head empty.bin >> /tmp/readers
head wc.sos >> /tmp/readers
tail wc.sos >> /tmp/readers
cmp /tmp/readers /disk/selected.bin
cat input.bin | /disk/checksum.elf
rm /tmp/.pipe
export READTEST=start
cat missing.bin > /tmp/readers || export READTEST=$READTEST-missing
cmp /tmp/readers /disk/empty.bin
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
grep beta /disk/textops.txt > /tmp/grep-out && echo grep-hit
cmp /tmp/grep-out /disk/grep-expect.txt
grep missing /disk/textops.txt || echo grep-miss
grep x /safe/key.txt || echo grep-denied
sort /disk/textops.txt | uniq > /tmp/su-out
cmp /tmp/su-out /disk/su-expect.txt
cut -f 2 /tmp/su-out > /tmp/cut-out
cmp /tmp/cut-out /disk/cut-expect.txt
tr ab AB /tmp/su-out > /tmp/tr-out
cmp /tmp/tr-out /disk/tr-expect.txt
tr a xy /disk/empty.bin || echo tr-mismatch
run /disk/repeat.elf 3 xy | /pkg/count -c
echo hello | /pkg/count -c
run /pkg/count -c < /disk/empty.bin
/pkg/count || echo count-usage
run /bin/cat < /disk/empty.bin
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
cmp /tmp/fu/a /tmp/fu/d
dd if=/safe/key.txt of=/tmp/fu/x || echo dd-cap-ok
blake3sum /tmp/fu/a
blake3sum /tmp/fu/empty
cat /tmp/fu/a | blake3sum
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
cd /disk
./checksum.elf < input.bin > /tmp/in-native
cd /
run /disk/checksum.wasm < /disk/input.bin > /tmp/in-wasm
/disk/sdk.elf | /disk/checksum.wasm
/disk/repeat.wasm 3 xy | run /disk/checksum.elf
/disk/checksum.wasm /disk/input.bin > /tmp/in-positional
run /disk/checksum.elf < /disk/empty.bin > /tmp/in-empty
run /disk/context.wasm /disk/input.bin < /disk/empty.bin
wc -c < /disk/input.bin
/disk/pie_demo.elf stdin-must-not-start < /disk/missing.bin > /tmp/in-native || echo stdin-rejected
run /disk/pie_demo.elf stdin-must-not-start < /safe/key.txt > /tmp/in-wasm || echo stdin-denied
cmp /tmp/in-native /tmp/in-wasm
cat /tmp/in-native
cmp /tmp/in-positional /tmp/in-empty
cat /tmp/in-empty
SOS
    printf '\177ELF' > "$FAT_ROOT/broken.elf"
    printf 'WASM42hello from sos-app\n' > "$FAT_ROOT/joined.txt"
    awk 'BEGIN { for (i = 0; i < 682; i++) printf "abc"; printf "ab" }' > "$FAT_ROOT/prefix.txt"
    awk 'BEGIN { for (i = 0; i < 5458; i++) printf "abc"; printf "ab" }' > "$FAT_ROOT/prefix16k.txt"
    cat > "$FAT_ROOT/capture.sos" <<'SOS'
/disk/repeat.elf 5500 abc > /tmp/elong
/disk/demo.wasm > /tmp/joined
/disk/repeat.elf 0 abc > /tmp/eempty
run /disk/repeat.wasm 5500 abc > /tmp/wlong
run /disk/sdk.elf >> /tmp/joined
run /disk/repeat.wasm 0 abc > /tmp/wempty
/disk/sdk.wasm | wc -c
run /disk/repeat.elf 3 xy | wc -c
/disk/broken.elf > /tmp/joined || echo bad-image-kept
cmp /tmp/joined /disk/joined.txt
cmp /tmp/elong /disk/prefix16k.txt
cmp /tmp/wlong /disk/prefix16k.txt
rm /tmp/elong
rm /tmp/wlong
wc -c /tmp/eempty
wc -c /tmp/wempty
SOS
    cat > "$FAT_ROOT/context.sos" <<'SOS'
export SDK_CONTEXT=direct
/disk/context.elf direct-elf second
/disk/context.wasm direct-wasm second
export SDK_CONTEXT=wrapped
run /disk/context.elf run-elf tail
run /disk/context.wasm run-wasm tail
export SDK_CONTEXT=
/disk/context.elf
run /disk/context.wasm empty-wasm
unset SDK_CONTEXT
/disk/context.wasm
run /disk/context.elf missing-elf
/disk/schedule.elf direct-elf
/disk/schedule.wasm direct-wasm
run /disk/schedule.elf wrapped-elf
run /disk/schedule.wasm wrapped-wasm
SOS
    cp "$FAT_ROOT/pie_demo.elf" "$FAT_ROOT/cat"
    printf '%s\r\n' '#!sos' 'export CHILD=$1' 'cd /' 'exit 7' 'echo script-skipped' > "$FAT_ROOT/worker"
    printf '%s\n' '/disk/depth.sos' > "$FAT_ROOT/depth.sos"
    cat > "$FAT_ROOT/flow.sos" <<'SOS'
# Resolve the nested script from PATH, then continue in its working directory.
export PATH=/bin:/disk
export FLOW=updated && echo $FLOW
worker nested && echo script-skipped || echo child-$CHILD
./disk/pie_demo.elf script-cwd

echo sample | wc -l && echo pipe-ok
test yes = yes || echo script-skipped
touch /tmp/empty.sos
/tmp/empty.sos && echo empty-ok
/disk/depth.sos || echo depth-recovered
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
cp /disk/safe-edit.cap /tmp/safe-edit.cap
caps template load /tmp/safe-edit.cap
caps template list
caps template apply safe-edit
ls /safe
caps template apply standard
ls /safe || echo safe-dropped-ok
cp /disk/bad-safe.cap /tmp/bad-safe.cap
caps template load /tmp/bad-safe.cap || echo bad-tmpl-rejected
caps system status
caps system set-max-safe-ttl 10000
caps system status
cp /disk/too-long.cap /tmp/too-long.cap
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
cp /disk/no-store.cap /tmp/no-store.cap
caps template load /tmp/no-store.cap
caps template apply no-store
caps 9
caps system set-user-caps 0x0f
caps template apply readonly
caps 9
write /tmp/ro-denied2.txt nope || echo ro-beats-user-caps
caps template apply standard
caps system set-user-caps 0x02
caps 9
caps system set-user-caps 0x03
caps template apply minimal
ls /tmp || echo minimal-ls-denied
caps 9
caps template apply standard
caps 9
/disk/unsealed-caps.elf system set-max-safe-ttl 15000 || echo unsealed-sys-denied
/disk/unsealed-caps.elf template apply readonly || echo unsealed-tmpl-denied
rm /tmp/no-store.cap
rm /tmp/ro-ok.txt
rm /tmp/safe-edit.cap
rm /tmp/bad-safe.cap
rm /tmp/too-long.cap
SOS
    cp "$REL_DIR/ps" "$FAT_ROOT/unsealed-ps.elf"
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
/disk/unsealed-ps.elf stats 8 || echo unsealed-stats-denied
ps stats 8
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
lore checkout main
SOS
    cat > "$FAT_ROOT/trash-reboot.sos" <<'SOS'
ls /trash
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
/disk/fileop.wasm mark /data/cache local-only
/disk/fileop.wasm sync-class /data/cache/draft.tmp
/disk/fileop.elf sync-class /data/sync/doc.txt
lore archive export /disk/ws-a.sosa
lore archive import /disk/ws-a.sosa restored-arc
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
lore archive export /disk/peer-b.full.sosa peer-b
lore sync export-delta peer-b main /disk/peer-b.delta
lore sync import-delta /disk/peer-b.delta shadow/peer-b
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
cat /shadow/peer-b/data/sync/peer.txt
cat /shadow/peer-b/data/sync/doc.txt
cat /shadow/ws1/data/from-ws1.txt
test -f /shadow/ws1/data/cache/local-ws1.tmp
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
    cat > "$FAT_ROOT/ui-wasi.sos" <<'SOS'
ui snapshot
ui snapshot | wc -l
ui render
ui watch 2
run /disk/wasi_demo.wasm greet world
run /disk/repeat.elf 3 ab | run /disk/wasi_demo.wasm stdin
run /disk/wasi_demo.wasm write tmp/wasi-out.txt wasi-payload
run /disk/wasi_demo.wasm cat tmp/wasi-out.txt
run /disk/wasi_demo.wasm cat ../etc/passwd || echo wasi-traversal-blocked
run /disk/wasi_demo.wasm cat safe/key.txt || echo wasi-cap-blocked
run /disk/wasi_demo.wasm write trash/ws-seed/data/x deny || echo wasi-erofs-blocked
run /disk/wasi_demo.wasm exit 7 || echo wasi-exit-7
rm /tmp/wasi-out.txt
SOS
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

run_qemu() {
    exec qemu-system-riscv64 \
        -M virt \
        -cpu rv64 \
        -smp 2 \
        -m 512M \
        -nographic \
        -bios "$FW" \
        -kernel "${REL_DIR}/boot" \
        -device "loader,file=${REL_DIR}/sos-kernel,addr=0x85000000" \
        -device "loader,file=${REL_DIR}/service-pm,addr=0x85400000" \
        -device "loader,file=${REL_DIR}/service-mm,addr=0x85600000" \
        -device "loader,file=${REL_DIR}/service-ipc-reg,addr=0x85800000" \
        -device "loader,file=${REL_DIR}/service-store,addr=0x85A00000" \
        -device "loader,file=${REL_DIR}/service-assembler,addr=0x85C00000" \
        -device "loader,file=target/sos-kernel-b.bin,addr=0x87000000" \
        -device "loader,file=${REL_DIR}/service-pm,addr=0x87400000" \
        -device "loader,file=${REL_DIR}/service-mm,addr=0x87600000" \
        -device "loader,file=${REL_DIR}/service-ipc-reg,addr=0x87800000" \
        -device "loader,file=${REL_DIR}/service-store,addr=0x87A00000" \
        -device "loader,file=${REL_DIR}/service-assembler,addr=0x87C00000" \
        -device "loader,file=target/shared-cache.bin,addr=0x89000000" \
        -device "loader,file=$SYSTEM_IMAGE,addr=0x89020000,force-raw=on" \
        -device "loader,file=${REL_DIR}/service-exec,addr=0x89200000" \
        -device "loader,file=target/wasm-app.wasm,addr=0x89400000" \
        -device "loader,file=target/packages.bin,addr=0x89600000,force-raw=on" \
        -device "loader,file=${REL_DIR}/service-hello,addr=0x89800000" \
        -device "loader,file=${REL_DIR}/service-blk,addr=0x89A00000" \
        -device "loader,file=${REL_DIR}/service-net,addr=0x89C00000" \
        -device "loader,file=${REL_DIR}/service-vfs,addr=0x89E00000" \
        -netdev "socket,id=n1,listen=:${NET_PORT}" \
        -device virtio-net-device,netdev=n1,bus=virtio-mmio-bus.7 \
        -drive "if=none,file=$MEDIA_DIR/disk.img,format=raw,id=fat-a" \
        -device virtio-blk-device,drive=fat-a,bus=virtio-mmio-bus.3 \
        -drive "if=none,file=$MEDIA_DIR/lore-a.img,format=raw,cache=directsync,id=lore-a" \
        -device virtio-blk-device,drive=lore-a,bus=virtio-mmio-bus.4,write-cache=off \
        -drive "if=none,file=$MEDIA_DIR/disk-b.img,format=raw,id=fat-b" \
        -device virtio-blk-device,drive=fat-b,bus=virtio-mmio-bus.5 \
        -drive "if=none,file=$MEDIA_DIR/lore-b.img,format=raw,cache=directsync,id=lore-b" \
        -device virtio-blk-device,drive=lore-b,bus=virtio-mmio-bus.6,write-cache=off
}

if [ "$MODE" = "interactive" ]; then
    echo "[3/3] 启动 ScriptOS 交互模式（输入 exit 有序关机）..."
    run_qemu
    exit $?
fi

echo "[3/3] 执行 QEMU 端到端功能验收测试..."
INPUT_FIFO="$MEDIA_DIR/in"
mkfifo "$INPUT_FIFO"

QEMU_PID=""
INJECT_PID=""
WATCHDOG_PID=""
cleanup() {
    trap - 0 INT TERM HUP
    for pid in "$WATCHDOG_PID" "$INJECT_PID" "$QEMU_PID"; do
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
cmd_line, log_path, post_wait = sys.argv[1], sys.argv[2], float(sys.argv[3])
switch_prompt = sys.argv[4].encode()
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
s = cmd_line + "\n"
for i in range(0, len(s), 5):
    sys.stdout.write(s[i:i+5])
    sys.stdout.flush()
    time.sleep(0.07)
if cmd_line != "exit":
    prompt = re.escape(switch_prompt) if switch_prompt else rb"\[[A-H]\]sos:/[^>\r\n]*>"
    deadline = time.time() + (30.0 if switch_prompt else 6.0)
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(before_sz)
                tail = f.read()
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
mode, cmd_text, log_path = sys.argv[1], sys.argv[2], sys.argv[3]
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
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
prompt = re.escape(b"[A]sos:/> ")
deadline = t0 + 3.0
while time.time() < deadline:
    if os.path.exists(log_path):
        with open(log_path, "rb") as f:
            f.seek(before_intr)
            tail = f.read()
        if re.search(prompt, tail):
            dt = time.time() - t0
            print(f"[Ctrl-C:{mode}] interrupted and returned prompt in {dt:.2f}s", file=sys.stderr)
            break
    time.sleep(0.05)
else:
    raise SystemExit(f"Ctrl-C ({mode}) failed to return [A]sos:/> within 3.0s for {cmd_text!r}")
time.sleep(0.15)
PY
}

# 启动无帧数上限的交互式 `ui watch`，依次注入 s（切至 sys 排序）、r（强制重绘）、q（退出）并验证返回提示符。
send_ui_watch() {
    python3 - "$LOG" <<'PY'
import os, re, sys, time
log_path = sys.argv[1]
before_sz = os.path.getsize(log_path) if os.path.exists(log_path) else 0
s = "ui watch\n"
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
                tail = f.read()
            if re.search(pattern, tail):
                return os.path.getsize(log_path)
        time.sleep(0.05)
    raise SystemExit(f"ui watch timed out waiting for {desc}")

# Wait for initial frame
off = wait_for(rb"keys: \[q\] quit", before_sz, 8.0, "initial watch frame")
# Send 's' -> cycle sort pid -> sys
sys.stdout.write("s")
sys.stdout.flush()
off = wait_for(rb"\[sort: sys\]", off, 5.0, "[sort: sys] after 's'")
# Send 'r' -> force full redraw
sys.stdout.write("r")
sys.stdout.flush()
off = wait_for(rb"\[redrawn\]", off, 5.0, "[redrawn] after 'r'")
# Send 'q' -> quit cleanly back to [A]sos:/>
sys.stdout.write("q")
sys.stdout.flush()
wait_for(rb"\[A\]sos:/> ", off, 5.0, "[A]sos:/> prompt after 'q'")
time.sleep(0.15)
PY
}

inject_regression() {
    send_cmd "echo sos-ready" 0.1
    send_cmd 'echo boot-a-$INIT' 0.1
    send_cmd 'export INIT=changed' 0.1
    send_cmd "cd data/" 0.1 "[A]sos:/data> "
    send_cmd "pwd" 0.1 "[A]sos:/data> "
    send_cmd "cd .." 0.1 "[A]sos:/> "
    send_cmd "pwd" 0.1 "[A]sos:/> "
    send_cmd "ls data/" 0.1 "[A]sos:/> "
    send_cmd "test -d data/" 0.1 "[A]sos:/> "
    send_cmd "ps" 0.1
    send_cmd "ps ipc" 0.1
    send_cmd "call blk size 0" 0.1
    send_cmd "call reg look vfs" 0.1
    send_cmd "alias blocks blk size" 0.1
    send_cmd "/disk/calls.sos" 0.1 "[A]sos:/> "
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
    send_cmd "cat /disk/README.TXT" 0.1
    send_cmd "caps" 0.1
    send_cmd "blktest" 0.1
    send_cmd "run hello" 0.1
    send_cmd "run /disk/pie_demo.elf hello-wx" 0.1
    send_cmd "run /disk/pie_demo.elf wx-fault" 0.1
    send_cmd "run /disk/pie_demo.elf guard-fault" 0.1
    send_cmd "run /disk/demo.wasm" 0.1
    send_cmd "/disk/sdk.elf && echo sdk-elf-returned" 0.1
    send_cmd "/disk/sdk.wasm && echo sdk-wasm-returned" 0.1
    send_cmd "/disk/context.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/utils.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/echo.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/wc.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/packages.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/graphs.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/spaces-a.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/readers.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/textops.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/fileutils.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/status.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/capture.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/stdin.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/fileop.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/caps-s2.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/runtime-24a.sos" 0.1 "[A]sos:/> "
    send_cmd "write /tmp/echo invalid-image" 0.1
    send_cmd "export PATH=/tmp:/disk:/bin" 0.1
    send_cmd "cat plain-arg" 0.1
    send_cmd "echo shadow-fallback" 0.1
    send_cmd "run echo sealed after shadow" 0.1
    send_cmd "/bin/echo after-failure" 0.1
    send_cmd "/disk/pie_demo.elf abs-pie" 0.1
    send_cmd "cd /disk" 0.1
    send_cmd "./demo.wasm" 0.1
    send_cmd '/disk/flow.sos || echo script-failed' 0.1 "[A]sos:/> "
    send_cmd 'echo session-$CHILD' 0.1
    send_cmd "cd /" 0.1
    send_cmd "export PATH=/bin" 0.1
    send_cmd "netstat" 0.1
    send_cmd "run net" 0.1
    send_cmd "run crash" 0.1
    send_cmd "ws list" 0.1 "[A]sos:/> "
    send_cmd "ws create --compute" 0.2
    send_cmd "ws switch 2 || echo switch-compute-denied" 0.1 "[A]sos:/> "
    send_cmd "ws status 2" 0.1
    send_cmd "ws send 2 ping4" 0.4
    send_cmd "ws recv" 0.1
    send_cmd "ws grow 2 2" 0.1
    send_cmd "ws shrink 2 1" 0.1
    send_cmd "ws destroy 2" 0.1
    send_cmd "ws create" 0.2 "[A]sos:/> "
    send_cmd "ws send 1 wsA-to-wsB" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.1 "[B]sos:/tmp> "
    send_cmd "ws recv" 0.1 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "/disk/frame-a.sos" 0.1 "[A]sos:/> "
    send_cmd "caps grant-pkg-safe vault 30000" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/frame-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd 'cmp /pkg/sum /disk/checksum.wasm' 0.1 "[B]sos:/tmp> "
    send_cmd '/pkg/sum' 0.1 "[B]sos:/tmp> "
    send_cmd 'run /pkg/count -c /disk/frame.bin' 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/spaces-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/pkg-ws1.sos" 0.1 "[B]sos:/tmp> "
    # Pre-seed ws 1 main branch for Round 2B-2 live cross-VM sync before save-b snapshots main/keep
    send_cmd "mkdir /data/cache" 0.1 "[B]sos:/tmp> "
    send_cmd "write /data/from-ws1.txt live-ws1-to-ws0" 0.1 "[B]sos:/tmp> "
    send_cmd "write /data/cache/local-ws1.tmp never-sync" 0.1 "[B]sos:/tmp> "
    send_cmd "lore sync mark /data/cache local-only" 0.1 "[B]sos:/tmp> "
    send_cmd "lore commit" 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/save-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd 'echo boot-b-$INIT' 0.1
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "cmp /pkg/sum /disk/checksum.elf" 0.1 "[A]sos:/> "
    send_cmd "/disk/spaces-back.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/frame-back.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/pkg-p2p4.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/ws-lifecycle.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/sync-d2d3.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/ui-wasi.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/save-a.sos" 0.1 "[A]sos:/> "
    send_cmd 'echo resumed-a-$INIT' 0.1
    # Phase 2.1a W4: Background Non-Daemon Freeze / Thaw / Daemon 端到端验收
    send_cmd "echo w4-begin" 0.1 "[A]sos:/> "
    send_cmd "ws freeze 0 || echo freeze-fg-denied" 0.1 "[A]sos:/> "
    send_cmd "ws status 1" 0.1 "[A]sos:/> "
    send_cmd "ws list" 0.1 "[A]sos:/> "
    send_cmd "ws chan 0" 0.1 "[A]sos:/> "
    send_cmd "ws chan 1" 0.1 "[A]sos:/> "
    send_cmd "sleep 5" 0.1 "[A]sos:/> "
    send_cmd "echo w4-check" 0.1 "[A]sos:/> "
    send_cmd "ls /tmp" 0.1 "[A]sos:/> "
    send_cmd "ws chan 0" 0.1 "[A]sos:/> "
    send_cmd "ws chan 1" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.1 "[B]sos:/tmp> "
    send_cmd "ws status 1" 0.1 "[B]sos:/tmp> "
    send_cmd "ws status 0" 0.1 "[B]sos:/tmp> "
    send_cmd "ws daemon 1 on" 0.1 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "ws status 1" 0.1 "[A]sos:/> "
    send_cmd "ws daemon 1 off" 0.1 "[A]sos:/> "
    send_cmd "ws freeze 1" 0.1 "[A]sos:/> "
    send_cmd "ws status 1" 0.1 "[A]sos:/> "
    send_cmd "ws create --compute" 0.2 "[A]sos:/> "
    send_cmd "ws send 2 ping4" 0.3 "[A]sos:/> "
    send_cmd "ws recv" 0.1 "[A]sos:/> "
    send_cmd "ws freeze 2" 0.1 "[A]sos:/> "
    send_cmd "ws status 2" 0.1 "[A]sos:/> "
    send_cmd "ws chan 2" 0.1 "[A]sos:/> "
    send_cmd "ws send 2 held5" 0.1 "[A]sos:/> "
    send_cmd "sleep 5" 0.1 "[A]sos:/> "
    send_cmd "ws recv" 0.1 "[A]sos:/> "
    send_cmd "ws chan 2" 0.1 "[A]sos:/> "
    send_cmd "ws thaw 2" 0.2 "[A]sos:/> "
    send_cmd "ws status 2" 0.1 "[A]sos:/> "
    send_cmd "ws recv" 0.1 "[A]sos:/> "
    send_cmd "ws send 2 thaw1" 0.3 "[A]sos:/> "
    send_cmd "ws recv" 0.1 "[A]sos:/> "
    send_cmd "ws destroy 2" 0.1 "[A]sos:/> "
    send_cmd "echo w4-end" 0.1 "[A]sos:/> "
    # First-class interactive ws 2 + daemon prompt redraw + unified 80-col CLI help E2E
    send_cmd "echo ws-cli-begin" 0.1 "[A]sos:/> "
    send_cmd "help" 0.1 "[A]sos:/> "
    send_cmd "ws --help && lore --help && caps --help && ui --help && ps --help && pkg --help && run --help && echo all-helps-ok" 0.2 "[A]sos:/> "
    send_cmd "ws create" 0.3 "[A]sos:/> "
    send_cmd "ws list" 0.1 "[A]sos:/> "
    send_cmd "ws switch 2" 0.2 "[C]sos:/> "
    send_cmd "ls" 0.1 "[C]sos:/> "
    send_cmd "ls /disk || echo ws2-no-disk-ok" 0.1 "[C]sos:/> "
    send_cmd "write /data/ws2.txt hello-from-ws2" 0.1 "[C]sos:/> "
    send_cmd "cat /data/ws2.txt" 0.1 "[C]sos:/> "
    send_cmd "lore commit" 0.2 "[C]sos:/> "
    send_cmd "blktest" 0.2 "[C]sos:/> "
    send_cmd "ws switch 0" 0.2 "[A]sos:/> "
    send_cmd "ws status 2" 0.1 "[A]sos:/> "
    send_cmd "ws daemon 0 on" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.2 "[B]sos:/tmp> "
    send_cmd "ws status 0" 0.1 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.2 "[A]sos:/> "
    send_cmd "echo daemon-redraw-ok" 0.1 "[A]sos:/> "
    send_cmd "ws daemon 0 off" 0.1 "[A]sos:/> "
    send_cmd "ws destroy 2" 0.2 "[A]sos:/> "
    send_cmd "ws status 2 || echo ws2-reclaimed-ok" 0.1 "[A]sos:/> "
    send_cmd "echo ws-cli-end" 0.1 "[A]sos:/> "
    # Round 1 High-Impact Interactive UX Polish E2E:
    # 16 KiB stdout pipe, quoted args, unified -h/--help, per-ws VCon + ws logs, global Ctrl-C
    send_cmd "echo ux-r1-begin" 0.1 "[A]sos:/> "
    send_cmd "ls -l /bin | wc -l" 0.1 "[A]sos:/> "
    send_cmd "ui snapshot | wc -l" 0.1 "[A]sos:/> "
    send_cmd 'write /tmp/quoted.txt "hello   world"' 0.1 "[A]sos:/> "
    send_cmd 'grep "hello   world" /tmp/quoted.txt' 0.1 "[A]sos:/> "
    send_cmd 'echo "hello   world"' 0.1 "[A]sos:/> "
    send_cmd "echo 'a | b'" 0.1 "[A]sos:/> "
    send_cmd 'test -z "" && echo empty-quote-ok' 0.1 "[A]sos:/> "
    send_cmd 'echo "unclosed' 0.1 "[A]sos:/> "
    send_cmd "rm /tmp/quoted.txt" 0.1 "[A]sos:/> "
    send_cmd "ls --help && grep --help && wc --help && cat --help && echo --help && pwd --help && echo file-helps-ok" 0.2 "[A]sos:/> "
    send_cmd "ws daemon 1 on" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.2 "[B]sos:/tmp> "
    send_cmd "ws switch 0 && echo bg-from-ws1" 0.2 "[A]sos:/> "
    send_cmd "sleep 1" 0.1 "[A]sos:/> "
    send_cmd "echo fg-clean-marker" 0.1 "[A]sos:/> "
    send_cmd "ws logs 1" 0.1 "[A]sos:/> "
    send_cmd "ws logs 1 --clear" 0.1 "[A]sos:/> "
    send_cmd "ws logs 1" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.2 "[B]sos:/tmp> "
    send_cmd "ws switch 0 && echo bg-flush-ws1" 0.2 "[A]sos:/> "
    send_cmd "sleep 1" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.2 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.2 "[A]sos:/> "
    send_cmd "ws daemon 1 off" 0.1 "[A]sos:/> "
    send_cmd "ws freeze 1" 0.1 "[A]sos:/> "
    send_ctrl_c prompt "echo prompt-abort-nope"
    send_ctrl_c child "sleep 30"
    send_cmd "ps" 0.1 "[A]sos:/> "
    send_cmd "echo after-ctrl-c-ok" 0.1 "[A]sos:/> "
    send_cmd "echo ux-r1-end" 0.1 "[A]sos:/> "
    # Round 2A: Shell Essentials ($?/$VAR, history, 4-stage pipeline, >>, ;) & Interactive ui watch
    send_cmd "echo r2a-begin" 0.1 "[A]sos:/> "
    send_cmd 'export TAG=scriptos ; echo "$TAG" $?' 0.1 "[A]sos:/> "
    send_cmd "echo '\$TAG \$?'" 0.1 "[A]sos:/> "
    send_cmd "history" 0.1 "[A]sos:/> "
    send_cmd "history -c" 0.1 "[A]sos:/> "
    send_cmd "cat /disk/textops.txt | grep a | sort | uniq" 0.1 "[A]sos:/> "
    send_cmd "echo first > /tmp/append.txt ; echo second >> /tmp/append.txt ; wc -l /tmp/append.txt" 0.1 "[A]sos:/> "
    send_cmd "test -f /tmp/no-such-file ; echo after-semi \$?" 0.1 "[A]sos:/> "
    send_ui_watch
    send_cmd "echo ui-watch-exit \$?" 0.1 "[A]sos:/> "
    send_cmd "rm /tmp/append.txt ; unset TAG" 0.1 "[A]sos:/> "
    send_cmd "echo r2a-end" 0.1 "[A]sos:/> "
    # Round 2B-2: Live Two-VM ws 1 -> ws 0 32B Mailbox Incremental CAS Sync
    send_cmd "echo r2b2-begin" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.2 "[B]sos:/tmp> "
    send_cmd "cp /disk/serve-ws1.sos /tmp/serve.sos" 0.1 "[B]sos:/tmp> "
    send_cmd "/tmp/serve.sos" 0.2 "[A]sos:/> "
    send_cmd "lore sync pull-ws 1 shadow/ws1" 0.2 "[A]sos:/> "
    send_cmd "cat /shadow/ws1/data/from-ws1.txt" 0.1 "[A]sos:/> "
    send_cmd "test -f /shadow/ws1/data/cache/local-ws1.tmp" 0.1 "[A]sos:/> "
    send_cmd "write /shadow/ws1/data/deny.txt no || echo ws1-shadow-ro" 0.2 "[A]sos:/> "
    send_cmd "ws logs 1" 0.1 "[A]sos:/> "
    send_cmd "ws daemon 1 off" 0.1 "[A]sos:/> "
    send_cmd "ws freeze 1" 0.1 "[A]sos:/> "
    send_cmd "echo r2b2-end" 0.1 "[A]sos:/> "
    # Round 2B-1 (pre-reboot): S2 Policy & Custom CAP Template Cold-Reboot Persistence
    send_cmd "echo r2b1-begin" 0.1 "[A]sos:/> "
    send_cmd "cp /disk/persist-t.cap /tmp/persist-t.cap" 0.1 "[A]sos:/> "
    send_cmd "caps template load /tmp/persist-t.cap" 0.1 "[A]sos:/> "
    send_cmd "caps system set-max-safe-ttl 25000" 0.1 "[A]sos:/> "
    send_cmd "caps system set-experimental on" 0.1 "[A]sos:/> "
    send_cmd "echo r2b1-end" 0.1 "[A]sos:/> "
    send_cmd "exit" 0.2
}

inject_recovery() {
    send_cmd "/disk/read-a.sos" 0.1 "[A]sos:/> "
    send_cmd "ws send 1 wake" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/read-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "cat /disk/slot.txt" 0.1 "[A]sos:/> "
    send_cmd "cat /data/reboot.txt" 0.1 "[A]sos:/> "
    send_cmd "/disk/trash-reboot.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/sync-reboot.sos" 0.1 "[A]sos:/> "
    send_cmd "echo r2b1-reboot-begin" 0.1 "[A]sos:/> "
    send_cmd "caps system status" 0.1 "[A]sos:/> "
    send_cmd "caps template list" 0.1 "[A]sos:/> "
    send_cmd "call blk xdbg 1" 0.1 "[A]sos:/> "
    send_cmd "echo r2b1-reboot-end" 0.1 "[A]sos:/> "
    send_cmd "exit" 0.1
}

test_boot() {
    : > "$LOG"
    run_qemu < "$INPUT_FIFO" > "$LOG" 2>&1 &
    QEMU_PID=$!
    python3 - "$QEMU_PID" <<'PYTIME' &
import os, signal, sys, time
time.sleep(300)
print("错误: QEMU 测试超时 (300s)", file=sys.stderr)
os.kill(int(sys.argv[1]), signal.SIGTERM)
PYTIME
    WATCHDOG_PID=$!
    (
        until grep -qF '[A]sos:/>' "$LOG"; do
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
    kill "$WATCHDOG_PID" 2>/dev/null || :
    wait "$WATCHDOG_PID" 2>/dev/null || :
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

# 按前台命令截取输出区间，避免输入回显或另一条命令的输出误通过。
assert_command_output() {
    if ! awk -v cmd="$1" -v expected="$2" -v mode="${3:-}" '
        BEGIN { active = (cmd == "") }
        { sub(/\r$/, "") }
        sub(/^.*\[[A-H]\]sos:\/[^>]*> /, "") { active = ($0 == cmd); next }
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

assert_log "[ScriptOS boot] HS mode CONFIRMED" "HS Hypervisor 启动"
assert_log "[A]sos:/>" "Workspace A Shell 就绪"
assert_command_output "" "wc /disk/missing.bin -> ENOENT (structured, not silent)" exact
assert_command_output "" "shell: init.sos returned 1" exact
# B 首次收到消息后启动。后台日志可能插在 A 提示符和 switch 命令之间。
if ! awk '
    { sub(/\r$/, "") }
    /ws send 1 wsA-to-wsB$/ { cold = 1 }
    cold && $0 == "status fail" { ran = 1 }
    $0 == "shell: init.sos returned 37" { total++; if (cold && ran) init++ }
    /\[B\]sos:/ { cold = 0 }
    END { exit !(init == 1 && total == 1) }
' "$LOG"; then
    echo "验收失败: B 首次提示符前的 init.sos 应返回 37，切回时应保留会话" >&2
    exit 1
fi
assert_command_output 'echo boot-a-$INIT' 'echo: argc=1 argv[1]=boot-a-alpha'
assert_log "sos-ready" "命令执行与输出"
assert_command_output "cd data/" "EINVAL" absent
assert_command_output "pwd" "pwd -> /data" exact
assert_command_output "cd .." "EINVAL" absent
assert_command_output "pwd" "pwd -> /" exact
assert_command_output "ls data/" "ls -> "
assert_command_output "ls data/" "EINVAL" absent
assert_command_output "test -d data/" "test -d /data -> 0" exact
assert_command_output "test -d data/" "EINVAL" absent
assert_command_output "ps" "  pid 9	ps	running" exact
assert_command_output "ps" "ps -> 10 entries (list printed by service-pm)" exact
assert_log "ipc-reg schemas: 6 services" "类型化服务指令契约注册表"
assert_command_output "call blk size 0" "65536 512" exact
assert_command_output "call reg look vfs" "6 0" exact
assert_command_output "/disk/calls.sos" "65536 512" exact
assert_command_output "/disk/calls.sos" "wc /tmp/.pipe -> 10 bytes" exact
assert_command_output "/disk/calls.sos" "wc /tmp/call-good -> 10 bytes" exact
assert_command_output "/disk/calls.sos" "wc /tmp/call-error -> 0 bytes" exact
assert_command_output "/disk/calls.sos" "size disk 2 = InvalidArg (unknown disk_id)"
for result in alias-called bad-number invalid-disk unknown-op no-text-layout; do
    assert_command_output "/disk/calls.sos" "echo: argc=1 argv[1]=$result" exact
done
assert_command_output "blocks vfs" "6 0" exact
assert_command_output "write /bin/echo tamper" "write /bin/echo -> EROFS (structured, not silent)" exact
assert_log "lore discard -> ok" "WorkspaceOverlay O(1) 增量丢弃"
assert_command_output "snapshot s1" "snapshot s1 -> ok (branch created, tip seq "
assert_log "merged-via-lww" "WorkspaceOverlay .lww 分支确定性合并"
assert_command_output "rollback s1" "rollback s1 -> ok (branch switched)" exact
assert_command_output "rollback main" "rollback main -> ok (branch switched)" exact
assert_log "safe-granted-ok" "/safe 高敏空间时限租约授权读写"
assert_log "caps: handle-ipc verified (attenuated grant=ok, non-grant=CapDenied, pid-reuse ABA" "防 ABA 能力句柄与单调权限收窄"
assert_log "caps: kernel-isolation verified (proc/map/watch/mint-grant/ws-mutate=CapDenied)" "微内核根能力权限边界隔离"
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "echo: argc=1 argv[1]=mmio-fault-ok" exact
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "stval=0x0000000010000000"
assert_command_output "caps probe-mmio || echo mmio-fault-ok" "caps: ERROR mmio readable" absent
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "echo: argc=1 argv[1]=ramdisk-fault-ok" exact
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "stval=0x000000008a000000"
assert_command_output "caps probe-ramdisk || echo ramdisk-fault-ok" "caps: ERROR ramdisk readable" absent
assert_log "caps 8 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE}" "Capability 权限查询"
assert_log "blktest -> read/write roundtrip byte-exact" "块设备共享内存数据面"
assert_command_output "blktest" "blktest -> size ok (65536 blocks x 512B)" exact
assert_log "HELLO from package launch" "Cordis 包装配启动"
assert_command_output "run /safe/key.txt" "run: pm CMD_RUN failed (err 6)"
assert_log "pie-elf: relocated ok base=0x40100000 arg=hello-wx" "RISC-V PIE ELF 4KiB 装载与重定位"
assert_log "stval=0x00000000402efffc" "4KiB 硬件 Guard Page 越界拦截"
assert_command_output "run /disk/demo.wasm" "WASM42"
for carrier in elf wasm; do
    command_line="/disk/sdk.$carrier && echo sdk-$carrier-returned"
    assert_command_output "$command_line" "hello from sos-app" exact
    assert_command_output "$command_line" "echo: argc=1 argv[1]=sdk-$carrier-returned" exact
done
for line in 'args=[direct-elf][second] env=[direct]' 'args=[direct-wasm][second] env=[direct]' \
    'args=[run-elf][tail] env=[wrapped]' 'args=[run-wasm][tail] env=[wrapped]' \
    'args=[<none>][<none>] env=[]' 'args=[empty-wasm][<none>] env=[]' \
    'args=[<none>][<none>] env=[<none>]' 'args=[missing-elf][<none>] env=[<none>]'; do
    assert_command_output "/disk/context.sos" "$line" exact
done
for route in direct-elf direct-wasm wrapped-elf wrapped-wasm; do
    assert_command_output "/disk/context.sos" "$route resumed with monotonic ticks" exact
done
for result in 'pwd -> /tmp' 'wc /tmp/.pipe -> 12 bytes' 'sleep 0 -> ok' \
    'cmp /tmp/utils /disk/utils.txt -> identical' 'sleep: usage: sleep <secs>' \
    'sleep: invalid seconds (structured, not silent)' 'echo: argc=1 argv[1]=usage-handled' \
    'echo: argc=1 argv[1]=invalid-handled' 'args=[shadow-one][shadow-two] env=[<none>]'; do
    assert_command_output "/disk/utils.sos" "$result" exact
done
assert_command_output "/disk/utils.sos" "sleep 001 -> ok" absent
for result in 'test -f /tmp/arg-side -> 1' 'start-limit-redir-clean' \
    'cmp /tmp/echo-out /disk/echo.txt -> identical' 'echo: argc=1 argv[1]=shell words' \
    'echo: argc=2 argv[1]=named argv[2]=words' 'wc /tmp/.pipe -> 40 bytes'; do
    assert_command_output "/disk/echo.sos" "$result" exact
done
for captured in 'echo: argc=0' 'argv[1]=direct one two' 'argv[1]=split' 'argv[1]=pipe'; do
    assert_command_output "/disk/echo.sos" "$captured" absent
done
for result in 'wc /disk/input.bin -> 48640 bytes' 'wc /disk/input.bin -> 190 lines' \
    'wc /disk/empty.bin -> 0 lines' 'wc /disk/broken.elf -> 0 lines' \
    'wc /disk/-edge -> 1 lines' 'wc /disk/-edge -> 4 bytes' 'grep bytes /tmp/wc-report -> 1 matches' \
    'wc /tmp/.pipe -> 30 bytes' 'wc: unknown option -z (structured, not silent)' \
    'wc: usage: wc [-c|-l] <path> (structured, not silent)' 'wc: usage: wc [-c|-l] <path>' \
    'wc /disk/missing.bin -> ENOENT (structured, not silent)' \
    'wc /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'start-option-conflict-usage-missing-denied'; do
    assert_command_output "/disk/wc.sos" "$result" exact
done
for result in 'sum' 'count' 'limited' 'ls -> 3 entries' '7 1' 'cmp /pkg/count /pkg/limited -> identical' \
    'wc /disk/frame.bin -> 32 bytes' '00000020 05e5ce65' \
    'wc /disk/frame.bin -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'wc /safe/key.txt -> 15 bytes' 'wc /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'start-unbound-hidden-inactive-ro-caps-run-safe'; do
    assert_command_output "/disk/packages.sos" "$result" exact
done
assert_command_output "/disk/packages.sos" "/pkg/count = EROFS"
assert_command_output "/disk/packages.sos" "[sos-services] service-vfs: stat /pkg/absent -> ENOENT (structured, not silent)" exact
assert_command_output "/pkg/sum" "00000000 811c9dc5" exact
assert_command_output "run /pkg/count -c /disk/frame.bin" "wc /disk/frame.bin -> 32 bytes" exact
for result in 'pkg: ENOENT' 'pkg: version or dependency missing' \
    'pkg: invalid graph' 'pkg: registration or access denied' \
    'cmp /tmp/graph-list /disk/boot-list.txt -> identical' \
    'cmp /tmp/graph-list /disk/native-list.txt -> identical' 'cmp /pkg/sum /disk/checksum.wasm -> identical' \
    'cmp /pkg/sum /disk/checksum.elf -> identical' 'wc /tmp/.pipe -> 14 lines' '00000020 05e5ce65' '7 1' '6 0' \
    'start-file-version-name-dep-clash-clean-update-repeat-empty-hidden-nocnt-nosum-gone-back'; do
    assert_command_output "/disk/graphs.sos" "$result" exact
done
for result in 'echo: argc=1 argv[1]=zero-lease-denied' 'echo: argc=1 argv[1]=unknown-package' \
    'set /safe/vault/key error 7' 'echo: argc=1 argv[1]=general-lease-denied' \
    'set /safe/vault/key = alpha' 'get /safe/vault/key = alpha' 'list /safe/vault = key' \
    'set /data/spaces = shared' 'get /data/spaces = shared' \
    'set /tmp/vault/live = one' 'get /tmp/vault/live error 1' \
    'ordinary-tmp' 'ordinary-safe' \
    'set /tmp/vault/fault = native' 'echo: argc=1 argv[1]=native-fault' 'get /tmp/vault/fault error 1' \
    'set /safe/peer/key = own' 'list /safe/vault error 7' 'list /safe error 7' \
    'get /safe/vault/key error 7' 'echo: argc=1 argv[1]=peer-read-denied' \
    'echo: argc=1 argv[1]=peer-write-denied' 'get /safe/peer/key error 7' 'echo: argc=1 argv[1]=vault-read-denied' \
    'set /tmp/vault/other error 7' 'echo: argc=1 argv[1]=peer-tmp-denied' \
    'set /tmp/peer/fault = wasm' 'echo: argc=1 argv[1]=wasm-fault' 'get /tmp/peer/fault error 1' \
    'set /safe/vault/ttl = initial' 'expiry /safe/vault/ttl error 7' \
    'echo: argc=1 argv[1]=revision-kept' 'echo: argc=1 argv[1]=revoked-denied'; do
    assert_command_output "/disk/spaces-a.sos" "$result" exact
done
assert_command_output "/disk/spaces-a.sos" "terminated unexpectedly (cause=Fault)"
assert_command_output "/disk/spaces-a.sos" "service-exec: interpreter error: Trap"
for result in 'get /safe/vault/key error 7' 'echo: argc=1 argv[1]=b-lease-missing' \
    'get /safe/vault/key error 1' 'set /safe/vault/key = beta' 'get /data/spaces error 1'; do
    assert_command_output "/disk/spaces-b.sos" "$result" exact
done
assert_command_output "/disk/spaces-back.sos" "get /safe/vault/key = alpha" exact
assert_command_output "cmp /pkg/sum /disk/checksum.wasm" "cmp /pkg/sum /disk/checksum.wasm -> identical" exact
assert_command_output "cmp /pkg/sum /disk/checksum.elf" "cmp /pkg/sum /disk/checksum.elf -> identical" exact
for result in \
    'echo: argc=1 argv[1]=pkg-cache-fault-ok' \
    'vault-a 1.0 elf available [private]' \
    'grep vault-a /tmp/ws0-list -> 1 matches' \
    'grep vault-b /tmp/ws0-list -> 0 matches' \
    'echo: argc=1 argv[1]=ws0-hides-vault-b' \
    'pkg: version or dependency missing' \
    'echo: argc=1 argv[1]=ws0-apply-b-denied' \
    'echo: argc=1 argv[1]=ws0-apply-none-denied' \
    'caps: package lease vault-b -> NotFound' \
    'echo: argc=1 argv[1]=ws0-cap-b-denied' \
    'caps: package lease nonexistent -> NotFound' \
    'echo: argc=1 argv[1]=ws0-cap-none-denied' \
    'echo: argc=1 argv[1]=ws0-apply-a-ok' \
    'echo: argc=1 argv[1]=unqualified-alt-denied' \
    'echo: argc=1 argv[1]=qualified-alt-ok' \
    'community/' \
    'alt-only' \
    'echo: argc=1 argv[1]=thirdparty-no-shadow' \
    'set /safe/vault/secret = official-only' \
    'get /safe/vault/secret error 7' \
    'echo: argc=1 argv[1]=cross-source-safe-denied' \
    'get /safe/community/vault/secret error 7' \
    'echo: argc=1 argv[1]=community-unleased-denied' \
    'set /safe/community/vault/secret = community-own' \
    'get /safe/vault/secret = official-only' \
    'sum 1.0 wasm active @2' \
    'community/sum 2.0 elf active @3' \
    '@2/' \
    '@3/' \
    'cmp /pkg/sum /disk/checksum.elf -> identical' \
    'cmp /pkg/@2/sum /disk/checksum.wasm -> identical' \
    'cmp /pkg/@3/community/sum /disk/checksum.elf -> identical' \
    '00000020 05e5ce65' \
    'pkg export /tmp/env.graph -> ok (50 bytes)' \
    'cmp /tmp/env.graph /disk/multi-realm.graph -> identical' \
    'echo: argc=1 argv[1]=realm2-gone'; do
    assert_command_output "/disk/pkg-p2p4.sos" "$result" exact
done
assert_command_output "/disk/pkg-p2p4.sos" "scause=13"
assert_command_output "/disk/pkg-p2p4.sos" "stval=0x0000000089600000"
assert_command_output "/disk/pkg-p2p4.sos" "caps: ERROR pkg-cache readable" absent
assert_command_output "/disk/pkg-p2p4.sos" "vault-b 1.0" absent
for result in \
    'vault-b 1.0 elf available [private]' \
    'grep vault-b /tmp/ws1-list -> 1 matches' \
    'grep vault-a /tmp/ws1-list -> 0 matches' \
    'echo: argc=1 argv[1]=ws1-hides-vault-a' \
    'pkg: version or dependency missing' \
    'echo: argc=1 argv[1]=ws1-apply-a-denied' \
    'caps: package lease vault-a -> NotFound' \
    'echo: argc=1 argv[1]=ws1-cap-a-denied' \
    'caps: package lease nonexistent -> NotFound' \
    'echo: argc=1 argv[1]=ws1-cap-none-denied' \
    'echo: argc=1 argv[1]=ws1-apply-b-ok'; do
    assert_command_output "/disk/pkg-ws1.sos" "$result" exact
done
assert_command_output "/disk/pkg-ws1.sos" "vault-a 1.0" absent
# Phase 2.1b (W2 + W3 + W5) 端到端验收
for result in \
    'trash/' \
    'lore init shared-base tpl -> ws-shared ok (files=3, new_blobs=0)' \
    'lore init full-copy tpl -> ws-full ok (files=3, new_blobs=' \
    'lore init seed-copy tpl -> ws-seed ok (files=1, new_blobs=' \
    'seed-v1' \
    'cat /data/seed/cfg.txt -> 7 bytes' \
    'extra-data' \
    'cat /data/extra.txt -> 10 bytes' \
    'test -f /data/extra.txt -> 1' \
    'echo: argc=1 argv[1]=seed-filtered-ok' \
    'lore fork ws-child -> ok (captured=1, seq=' \
    'lore status -> branch=ws-shared dirty=1 ' \
    'fork-payload' \
    'cat /data/from-parent.txt -> 12 bytes' \
    'lore handoff ws-child:/data/child-note.txt -> /data/handed.txt ok (8 bytes, zero-copy=1)' \
    'child-v1' \
    'cat /data/handed.txt -> 8 bytes' \
    'lore merge ws-child -> ok (conflicts=0, dirty=2)' \
    'cat /data/child-note.txt -> 8 bytes' \
    'lore branches -> 7 branches' \
    'lore trash ws-full -> ok (archived to /trash/ws-full)' \
    'lore trash ws-seed -> ok (archived to /trash/ws-seed)' \
    'ws-full/' \
    'ws-seed/' \
    'ls -> 2 entries' \
    'lore trash list -> 2 trashed' \
    'cat /trash/ws-full/data/seed/cfg.txt -> 7 bytes' \
    'write /trash/ws-full/data/denied.txt -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=trash-ro-ok' \
    'mkdir /trash/ws-full/data/nope -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=trash-mkdir-ro-ok' \
    'lore checkout trash/ws-full -> EINVAL' \
    'echo: argc=1 argv[1]=trash-checkout-denied' \
    'lore trash main -> InvalidArg' \
    'echo: argc=1 argv[1]=trash-main-denied' \
    'lore trash restore ws-full -> ws-restored ok' \
    'test -d /trash/ws-full -> 1' \
    'echo: argc=1 argv[1]=trash-restored-gone' \
    'full-edited' \
    'cat /data/extra.txt -> 11 bytes' \
    'lore trash purge ws-ephemeral -> ok' \
    'test -d /trash/ws-ephemeral -> 1' \
    'echo: argc=1 argv[1]=purge-gone-ok' \
    'ls -> 1 entries'; do
    assert_command_output "/disk/ws-lifecycle.sos" "$result"
done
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
    'lore archive export main -> /disk/ws-a.sosa ok (' \
    'bytes, excluded=1)' \
    'lore archive import /disk/ws-a.sosa -> restored-arc ok (new=0, dedup=' \
    'sync-v1' \
    'cat /data/sync/doc.txt -> 7 bytes' \
    'test -f /data/cache/draft.tmp -> 1' \
    'echo: argc=1 argv[1]=local-only-excluded-ok' \
    'lore archive import /tmp/bad.sosa -> bad-arc Store' \
    'echo: argc=1 argv[1]=bad-archive-rejected' \
    'lore sync export-delta peer-b (base main) -> /disk/peer-b.delta ok (' \
    'lore sync import-delta /disk/peer-b.delta -> shadow/peer-b ok (new=0, dedup=' \
    'shadow/' \
    'peer-b/' \
    'from-peer' \
    'cat /shadow/peer-b/data/sync/peer.txt -> 9 bytes' \
    'cat /shadow/peer-b/data/sync/doc.txt -> 7 bytes' \
    'test -f /shadow/peer-b/data/cache/draft.tmp -> 1' \
    'echo: argc=1 argv[1]=shadow-local-only-excluded-ok' \
    'write /shadow/peer-b/data/deny.txt -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=shadow-ro-ok' \
    'mkdir /shadow/peer-b/data/nope -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=shadow-mkdir-ro-ok' \
    'lore checkout shadow/peer-b -> EINVAL' \
    'echo: argc=1 argv[1]=shadow-checkout-denied' \
    'lore merge peer-b -> ok (conflicts=0, dirty=2)' \
    'peer-lww-v2' \
    'cat /data/sync/state.lww -> 11 bytes'; do
    assert_command_output "/disk/sync-d2d3.sos" "$result"
done
python3 - "$LOG" <<'PYD2D3'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
parts = re.split(r"\[A\]sos:/[^>\n]*> /disk/sync-d2d3\.sos\n", log, maxsplit=1)
if len(parts) != 2:
    sys.exit("D2/D3 验收失败: 日志中缺少 /disk/sync-d2d3.sos 区间")
sec = re.split(r"\[[AB]\]sos:/[^>\n]*> ", parts[1], maxsplit=1)[0]

m_arc = re.search(r"^lore archive export main -> /disk/ws-a\.sosa ok \((\d+) bytes, excluded=(\d+)\)$", sec, re.M)
m_imp = re.search(r"^lore archive import /disk/ws-a\.sosa -> restored-arc ok \(new=(\d+), dedup=(\d+)\)$", sec, re.M)
m_full = re.search(r"^lore archive export peer-b -> /disk/peer-b\.full\.sosa ok \((\d+) bytes, excluded=(\d+)\)$", sec, re.M)
m_dlt = re.search(r"^lore sync export-delta peer-b \(base main\) -> /disk/peer-b\.delta ok \((\d+) bytes, objects=(\d+)\)$", sec, re.M)
m_dimp = re.search(r"^lore sync import-delta /disk/peer-b\.delta -> shadow/peer-b ok \(new=(\d+), dedup=(\d+)\)$", sec, re.M)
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
# Phase 2.4b (A5 ANSI/VT100 Display Monitor + A4 Opt-In WASI Preview 1 Adapter) 端到端验收
for result in \
    'ScriptOS Workspace & Telemetry Monitor' \
    'Workspaces (HS/VS)' \
    'Processes (S3 Telemetry)' \
    'ws0' \
    'service-pm' \
    'shell' \
    'ui snapshot -> ok (80x24,' \
    'wc /tmp/.pipe -> 24 lines' \
    'ui render -> ok (80x24,' \
    'ui watch -> ok (2 frames,' \
    'wasi: hello world (clock>0)' \
    'wasi-stdin: ababab' \
    'wasi-write: ok' \
    'wasi-payload' \
    'wasi-cat: err=2' \
    'echo: argc=1 argv[1]=wasi-traversal-blocked' \
    'echo: argc=1 argv[1]=wasi-cap-blocked' \
    'wasi-write: err=69' \
    'echo: argc=1 argv[1]=wasi-erofs-blocked' \
    'echo: argc=1 argv[1]=wasi-exit-7'; do
    assert_command_output "/disk/ui-wasi.sos" "$result"
done
assert_command_output "/disk/ui-wasi.sos" "service-exec: interpreter error" absent
python3 - "$LOG" <<'PYUIWASI'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
parts = re.split(r"\[A\]sos:/[^>\n]*> /disk/ui-wasi\.sos\n", log, maxsplit=1)
if len(parts) != 2:
    sys.exit("A5/A4 验收失败: 日志中缺少 /disk/ui-wasi.sos 区间")
sec = re.split(r"\[[AB]\]sos:/[^>\n]*> ", parts[1], maxsplit=1)[0]

m_snap = re.search(r"^ui snapshot -> ok \(80x24, (\d+) bytes\)$", sec, re.M)
m_rend = re.search(r"^ui render -> ok \(80x24, (\d+) bytes\)$", sec, re.M)
m_watch = re.search(r"^ui watch -> ok \(2 frames, (\d+) dirty cells, (\d+) diff bytes\)$", sec, re.M)
if not all((m_snap, m_rend, m_watch)):
    sys.exit(f"A5 验收失败: 缺少 /bin/ui 输出锚点\n{sec}")
snap_bytes = int(m_snap[1])
rend_bytes = int(m_rend[1])
dirty_cells, diff_bytes = int(m_watch[1]), int(m_watch[2])
if snap_bytes == 0 or rend_bytes == 0:
    sys.exit(f"A5 验收失败: 无效帧字节数 snap={snap_bytes} rend={rend_bytes}")
if dirty_cells == 0 or diff_bytes == 0 or diff_bytes >= rend_bytes:
    sys.exit(
        f"A5 验收失败: 脏格差分更新异常 dirty={dirty_cells} diff={diff_bytes}B full={rend_bytes}B"
    )
print(
    f"[A5/A4] ui snapshot={snap_bytes}B (24 lines piped), render={rend_bytes}B, "
    f"watch(2f) dirty={dirty_cells} cells ({diff_bytes}B < {rend_bytes}B); WASI Preview 1 verified"
)
PYUIWASI
preview=$(head -c 1024 "$FAT_ROOT/prefix.txt")
assert_command_output "/disk/readers.sos" "$preview" exact
for result in 'cat /disk/prefix.txt -> 2048 bytes' 'a' 'bctail /disk/-edge -> 2 bytes' 'cat /disk/frame.bin -> 32 bytes' \
    'head /disk/window.bin -> 32 bytes' 'tail /disk/window.bin -> 4 bytes' 'head /disk/empty.bin -> 0 bytes' \
    'cmp /tmp/readers /disk/selected.bin -> identical' 'cat /disk/input.bin -> 48640 bytes' \
    '[shell] warning: pipe output truncated at 16376 bytes' '00003ff8 013a4ccd' \
    'cat /disk/missing.bin -> ENOENT (structured, not silent)' 'cmp /tmp/readers /disk/empty.bin -> identical' \
    'head /disk/window.bin -> ENAMETOOLONG (structured, not silent)' 'head: usage: head [-n N|-c N] <path>' \
    'tail: usage: tail [-n N|-c N] <path>' 'tail /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'start-missing-large-head-tail-denied'; do
    assert_command_output "/disk/readers.sos" "$result" exact
done
for result in 'grep beta /disk/textops.txt -> 2 matches' 'echo: argc=1 argv[1]=grep-hit' \
    'cmp /tmp/grep-out /disk/grep-expect.txt -> identical' \
    'grep missing /disk/textops.txt -> 0 matches' 'echo: argc=1 argv[1]=grep-miss' \
    'grep x /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'echo: argc=1 argv[1]=grep-denied' \
    'sort /disk/textops.txt -> 4 lines' 'uniq /tmp/.pipe -> 3 lines' \
    'cmp /tmp/su-out /disk/su-expect.txt -> identical' \
    'cut /tmp/su-out -> 3 lines' 'cmp /tmp/cut-out /disk/cut-expect.txt -> identical' \
    'tr ab AB /tmp/su-out -> 26 bytes' 'cmp /tmp/tr-out /disk/tr-expect.txt -> identical' \
    'tr: from/to length mismatch (structured, not silent)' 'echo: argc=1 argv[1]=tr-mismatch' \
    'wc <stdin> -> 6 bytes' 'wc <stdin> -> 27 bytes' 'wc <stdin> -> 0 bytes' \
    'wc: usage: wc [-c|-l] <path>' 'echo: argc=1 argv[1]=count-usage' \
    'cat <stdin> -> 0 bytes' 'head <stdin> -> 9 bytes' 'grep alpha <stdin> -> 1 matches'; do
    assert_command_output "/disk/textops.sos" "$result" exact
done
assert_command_output "/disk/fileutils.sos" "clear -> ok"
assert_command_output "/disk/fileutils.sos" "f 11 a @"
for result in 'mkdir /tmp/fu -> ok' \
    'mkdir /tmp/fu -> EEXIST (structured, not silent)' 'echo: argc=1 argv[1]=mkdir-exists' \
    'touch /tmp/fu/empty -> ok' 'write /tmp/fu/a -> ok (11 bytes)' \
    'cp /tmp/fu/a /tmp/fu/b -> ok' \
    'cmp /tmp/fu/a /tmp/fu/b -> identical' 'echo: argc=1 argv[1]=cmp-same-ok' \
    'cmp /tmp/fu/a /tmp/fu/empty -> differ at byte 0' 'echo: argc=1 argv[1]=cmp-diff-ok' \
    'mv /tmp/fu/b /tmp/fu/c -> ok' 'test -f /tmp/fu/b -> 1' 'echo: argc=1 argv[1]=mv-src-gone' \
    'mv /tmp/fu/c /tmp/fu/c -> ok' 'test -f /tmp/fu/c -> 0' 'echo: argc=1 argv[1]=mv-self-ok' \
    'dd if=/tmp/fu/c of=/tmp/fu/d -> 11 bytes' 'cmp /tmp/fu/a /tmp/fu/d -> identical' \
    'dd if=/safe/key.txt of=/tmp/fu/x -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'echo: argc=1 argv[1]=dd-cap-ok' \
    'blake3sum /tmp/fu/a -> d74981efa70a0c880b8d8c1985d075dbcbf679b99a5f9914e5aaf96b831a9e24' \
    'blake3sum /tmp/fu/empty -> af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262' \
    'blake3sum /tmp/.pipe -> d74981efa70a0c880b8d8c1985d075dbcbf679b99a5f9914e5aaf96b831a9e24' \
    'blake3sum <stdin> -> d74981efa70a0c880b8d8c1985d075dbcbf679b99a5f9914e5aaf96b831a9e24' \
    'blake3sum <stdin> -> af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262' \
    'blake3sum /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'echo: argc=1 argv[1]=b3-cap-ok' \
    'ls -> 4 entries' 'wc /tmp/.pipe -> 4 lines' 'ls -l /tmp/fu -> 4 entries' \
    'mkdir /tmp/fu/sub -> ok' 'write /tmp/fu/sub/x.txt -> ok (2 bytes)' \
    'find: /tmp/fu/sub/x.txt' 'find /tmp/fu -> 1 matches' 'wc /tmp/.pipe -> 1 lines' \
    'find /tmp/fu/sub -> 1 matches' \
    'find /tmp/fu/missing -> ENOENT (structured, not silent)' 'echo: argc=1 argv[1]=find-err-ok' \
    'test -d /tmp/fu -> 0' 'echo: argc=1 argv[1]=test-dir-ok' \
    'test -f /tmp/fu/a -> 0' 'echo: argc=1 argv[1]=test-file-ok' \
    'test -f /tmp/fu/nope -> 1' 'echo: argc=1 argv[1]=test-nofile-ok' \
    'test foo = foo -> 0' 'echo: argc=1 argv[1]=test-eq-ok' \
    'test foo != bar -> 0' 'echo: argc=1 argv[1]=test-ne-ok' \
    'test -n hi -> 0' 'echo: argc=1 argv[1]=test-n-ok' \
    'test -z hi -> 1' 'echo: argc=1 argv[1]=test-z-ok' \
    'rm /tmp/fu -> EISDIR (structured, not silent)' 'echo: argc=1 argv[1]=rm-isdir-ok' \
    'rm -r /tmp/fu -> ok' 'test -d /tmp/fu -> 1' 'echo: argc=1 argv[1]=rm-gone-ok'; do
    assert_command_output "/disk/fileutils.sos" "$result" exact
done
assert_command_output "/disk/fileutils.sos" "find /tmp/fu/missing -> 0 matches" absent
assert_command_output "/disk/status.sos" "start-elf-fail-elf-trap-elf-ok-run-elf-fail-run-elf-trap-run-elf-ok-wasm-fail-wasm-trap-wasm-ok-run-wasm-fail-run-wasm-trap-run-wasm-ok-bad-elf-missing" exact
assert_command_output "/disk/status.sos" "cmp /tmp/status /disk/status.txt -> identical" exact
assert_command_output "/disk/status.sos" "terminated unexpectedly (cause=Fault)"
assert_command_output "/disk/status.sos" "service-exec: interpreter error: Trap"
for payload in 'status ok' 'status fail' 'status fault'; do
    assert_command_output "/disk/status.sos" "$payload" absent
done
assert_command_output "run echo sealed after shadow" "echo: argc=3 argv[1]=sealed argv[2]=after argv[3]=shadow" exact
assert_command_output "cat plain-arg" "pie-elf: relocated ok base=0x40100000 arg=plain-arg"
assert_command_output "echo shadow-fallback" "cannot execute /tmp/echo"
if grep -qF "echo: argc=1 argv[1]=shadow-fallback" "$LOG"; then
    echo "验收失败: 无效的同名文件回落到了 /bin/echo" >&2
    exit 1
fi
assert_command_output "/bin/echo after-failure" "echo: argc=1 argv[1]=after-failure"
assert_command_output "/disk/pie_demo.elf abs-pie" "pie-elf: relocated ok base=0x40100000 arg=abs-pie"
for result in 'wc /tmp/.pipe -> 19 bytes' 'wc /tmp/.pipe -> 6 bytes' \
    '[shell] warning: pipe output truncated at 16376 bytes' \
    'echo: argc=1 argv[1]=bad-image-kept' 'cmp /tmp/joined /disk/joined.txt -> identical' \
    'cmp /tmp/elong /disk/prefix16k.txt -> identical' 'cmp /tmp/wlong /disk/prefix16k.txt -> identical' \
    'wc /tmp/eempty -> 0 bytes' 'wc /tmp/wempty -> 0 bytes'; do
    assert_command_output "/disk/capture.sos" "$result" exact
done
for payload in 'hello from sos-app' 'WASM42' 'abcabcabc' 'wasm: executed'; do
    assert_command_output "/disk/capture.sos" "$payload" absent
done
assert_command_output "./demo.wasm" "WASM42"
for result in '0000be00 2bbd67c5' '00000013 1361161a' '00000006 fc0da442' '00000000 811c9dc5' \
    'cmp /tmp/in-native /tmp/in-wasm -> identical' 'cmp /tmp/in-positional /tmp/in-empty -> identical' \
    'args=[/disk/input.bin][<none>] env=[<none>]' 'wc /disk/input.bin -> 48640 bytes' \
    'shell: input /disk/missing.bin ENOENT' 'echo: argc=1 argv[1]=stdin-rejected' \
    'shell: input /safe/key.txt CapDenied' 'echo: argc=1 argv[1]=stdin-denied'; do
    assert_command_output "/disk/stdin.sos" "$result" exact
done
assert_command_output "/disk/stdin.sos" "arg=stdin-must-not-start" absent
for result in '131 bytes copied' '4 bytes copied' '0 bytes copied' 'fs.bin' 'fs-dir/' 'fs-copy' \
    'cmp /tmp/fs-copy /disk/demo.wasm -> identical' 'cmp /tmp/fs-dir/short /disk/broken.elf -> identical' \
    'cmp /tmp/fs-empty /disk/empty.bin -> identical' 'cmp /tmp/fs-copy /disk/broken.elf -> identical' \
    'read /disk/missing.bin error 1' 'read /disk/input.bin error 5' \
    'read /safe/fs.bin error 7' 'write /safe/fs.bin error 7' \
    'lease /safe/fs.bin read 131 then error 7'; do
    assert_command_output "/disk/fileop.sos" "$result" exact
done
for result in \
    'minimal [builtin] caps=0x02 ttl_ms=0' \
    'readonly [builtin] caps=0x07 ttl_ms=0' \
    'standard [builtin] caps=0x0f ttl_ms=0' \
    'caps template list -> 3 templates' \
    '[service-pm][audit] template apply readonly -> pid 8 caps=0x07' \
    'caps template apply readonly pid 8 -> ok (caps=0x07)' \
    '[sos-services] service-vfs: write CapDenied: pid 9 lacks CAP_FS_WRITE (pm cap_query, D40-3 interception at vfs)' \
    'write /tmp/ro-denied.txt -> CapDenied (structured, not silent)' \
    'echo: argc=1 argv[1]=ro-write-denied' \
    '[service-pm][audit] template apply standard -> pid 8 caps=0x0f' \
    'caps template apply standard pid 8 -> ok (caps=0x0f)' \
    'write /tmp/ro-ok.txt -> ok (3 bytes)' \
    'yes' \
    'cat /tmp/ro-ok.txt -> 3 bytes' \
    '[service-pm][audit] template register safe-edit caps=0x1f ttl_ms=5000' \
    'caps template load /tmp/safe-edit.cap -> ok (safe-edit caps=0x1f ttl_ms=5000)' \
    'safe-edit [custom] caps=0x1f ttl_ms=5000' \
    'caps template list -> 4 templates' \
    '[service-pm][audit] template apply safe-edit -> pid 8 caps=0x1f' \
    'caps template apply safe-edit pid 8 -> ok (caps=0x1f)' \
    'key.txt' \
    '[sos-services] service-vfs: /safe CapDenied: pid 9 lacks timeboxed CAP_SAFE_ACCESS' \
    'ls /safe -> CapDenied (structured, not silent)' \
    'echo: argc=1 argv[1]=safe-dropped-ok' \
    'caps template load /tmp/bad-safe.cap -> SafeRequiresTtl' \
    'echo: argc=1 argv[1]=bad-tmpl-rejected' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=off' \
    '[service-pm][audit] system max_safe_ttl_ms 60000 -> 10000' \
    'caps system set-max-safe-ttl 10000 -> ok (prev=60000)' \
    'caps system status -> max_safe_ttl_ms=10000 user_caps=0x03 experimental=off' \
    'caps template load /tmp/too-long.cap -> InvalidArg' \
    'echo: argc=1 argv[1]=ttl-policy-rejected' \
    'caps: grant-safe rejected' \
    'echo: argc=1 argv[1]=grant-safe-ceiling-rejected' \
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
    'echo: argc=1 argv[1]=ws-quota-invalid' \
    'caps system probe -> ok (6/6 adversarial checks passed)' \
    '[service-pm][audit] template register no-store caps=0x06 ttl_ms=0' \
    '[service-pm][audit] template apply no-store -> pid 8 caps=0x06' \
    'caps 9 -> {IPC_USE, FS_READ} (pm cap_query, D45)' \
    'caps 9 -> {STORE_READ, IPC_USE, FS_READ} (pm cap_query, D45)' \
    'echo: argc=1 argv[1]=ro-beats-user-caps' \
    'caps 9 -> {IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)' \
    '[service-pm][audit] template apply minimal -> pid 8 caps=0x02' \
    'echo: argc=1 argv[1]=minimal-ls-denied' \
    'caps 9 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)' \
    '[service-pm][audit] system_ticket denied sender=9' \
    'caps system set-max-safe-ttl 15000 -> CapDenied' \
    'echo: argc=1 argv[1]=unsealed-sys-denied' \
    'caps template apply readonly pid 8 -> CapDenied' \
    'echo: argc=1 argv[1]=unsealed-tmpl-denied'; do
    assert_command_output "/disk/caps-s2.sos" "$result" exact
done
# Phase 2.4a (K2 弹性用户栈 + K4 驱动接口通道治理 + S3 进程级低开销观测) 端到端验收
for result in \
    'caps probe-stack-grow -> ok (depth=6, 24KiB verified)' \
    'echo: argc=1 argv[1]=guard-fault-ok' \
    'drivers: blk v1.0 (mmio=2p ramdisk=16b), net v1.0 (mmio=1p dma=1b)' \
    '[service-ipc-reg][deprecated] blk.sz0 is deprecated' \
    '[service-ipc-reg][experimental] blk.xdbg blocked (policy off)' \
    'call: error 6' \
    'echo: argc=1 argv[1]=exp-blocked-ok' \
    '[service-pm][audit] system allow_experimental off -> on' \
    'caps system set-experimental on -> ok (prev=off)' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=on' \
    '[service-pm][audit] system allow_experimental on -> off' \
    'caps system set-experimental off -> ok (prev=on)' \
    'caps system status -> max_safe_ttl_ms=60000 user_caps=0x03 experimental=off' \
    'echo: argc=1 argv[1]=exp-relocked-ok' \
    'ps stats 8 -> CapDenied' \
    'echo: argc=1 argv[1]=unsealed-stats-denied' \
    'ps stats -> ok'; do
    assert_command_output "/disk/runtime-24a.sos" "$result" exact
done
assert_command_output "/disk/runtime-24a.sos" "stval=0x00000000402ef000"
assert_command_output "/disk/runtime-24a.sos" "caps: ERROR guard page writable" absent
assert_command_output "/disk/runtime-24a.sos" "size(u32->u64)[stable]"
assert_command_output "/disk/runtime-24a.sos" "sz0(u32->u64)[depr]"
assert_command_output "/disk/runtime-24a.sos" "xdbg(u32->u64)[exp]"
assert_command_output "/disk/runtime-24a.sos" "ps stats -> ok (9 procs)" exact
python3 - "$LOG" <<'PY24A'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
parts = re.split(r"\[A\]sos:/[^>\n]*> /disk/runtime-24a\.sos\n", log, maxsplit=1)
if len(parts) != 2:
    sys.exit("Phase 2.4a 验收失败: 日志中缺少 /disk/runtime-24a.sos 区间")
sec = re.split(r"\[[AB]\]sos:/[^>\n]*> ", parts[1], maxsplit=1)[0]

grows = re.findall(r"^caps probe-stack-grow -> ok \(depth=6, 24KiB verified\)$", sec, re.M)
if len(grows) != 2:
    sys.exit(f"K2 验收失败: 期望 2 次弹性栈扩容成功，实际 {len(grows)}\n{sec}")

size_lines = re.findall(r"^(\d+) 512$", sec, re.M)
if len(size_lines) != 3 or len(set(size_lines)) != 1 or int(size_lines[0]) == 0:
    sys.exit(f"K4 验收失败: 期望 blk.size / blk.sz0 / blk.xdbg(on) 返回 3 次一致的非零扇区数，实际 {size_lines}\n{sec}")

m_shell = re.search(
    r"^pid 8 shell sys=(\d+) ipc=(\d+)/(\d+)\((\d+)B\) pf=(\d+) stk=(\d+) pages=(\d+) cap=(\d+)/(\d+)$",
    sec,
    re.M,
)
if not m_shell:
    sys.exit(f"S3 验收失败: 未找到 pid 8 shell 遥测行\n{sec}")
s_sys, s_tx, s_rx, s_bytes, s_pf, s_stk, s_pages, s_chk, s_deny = map(int, m_shell.groups())
if s_sys == 0 or s_tx == 0 or s_rx == 0 or s_bytes == 0 or s_pages == 0 or s_chk == 0:
    sys.exit(f"S3 验收失败: pid 8 shell 指标应非零，实际 {m_shell.group(0)}")
all_rows = re.findall(r"^pid (\d+) \S+ sys=\d+ ipc=\d+/\d+\(\d+B\) pf=\d+ stk=\d+ pages=\d+ cap=\d+/\d+$", sec, re.M)
if len(all_rows) < 10:
    sys.exit(f"S3 验收失败: 期望 ps stats 8 (1行) + ps stats (9行) >= 10 行，实际 {len(all_rows)}\n{sec}")
print(
    f"[2.4a] K2 elastic-stack(2x24KiB + guard@0x402ef000) OK; "
    f"K4 blk(size/sz0/xdbg) sectors={size_lines[0]} OK; "
    f"S3 shell(sys={s_sys}, ipc={s_tx}/{s_rx} {s_bytes}B, pages={s_pages}, cap={s_chk}/{s_deny}) OK"
)
PY24A
for output in 'argv[1]=updated' 'argv[1]=child-nested' \
    'pie-elf: relocated ok base=0x40100000 arg=script-cwd' \
    'wc /tmp/.pipe -> 1 lines' 'argv[1]=pipe-ok' 'argv[1]=empty-ok' \
    'argv[1]=depth-recovered' 'test end = fail -> 1' 'argv[1]=script-failed'; do
    assert_command_output '/disk/flow.sos || echo script-failed' "$output"
done
if grep -qF 'echo: argc=1 argv[1]=script-skipped' "$LOG"; then
    echo "验收失败: 脚本短路或 exit 后的命令被执行" >&2
    exit 1
fi
assert_command_output 'echo session-$CHILD' 'echo: argc=1 argv[1]=session-nested'
assert_command_output "netstat" "netstat -> not running" exact
assert_log "net: channel=simulated frames=8 rx_bytes=8192" "按需网络渠道与指标抽象"
assert_log "terminated unexpectedly (cause=Fault) — reclaiming resources" "硬件 W^X / 异常隔离与页回收"
assert_log "parallel hart 1" "副核 Hart 1 并行执行动态计算 Workspace"
assert_log "ws: recv <- ws 2 (8B): ok:ping4" "跨核跨 Workspace 受控通道往返"
assert_log "ws: grew id 2, size 6 MiB" "动态 Workspace 扩容"
assert_log "ws: recv <- ws 0 (10B): wsA-to-wsB" "Workspace A -> Workspace B 跨实例受控消息投递"
for result in 'send 01 20 ok' 'send 01 12 ok' 'send 01 01 ok' 'send 01 21 error 04' 'send 01 00 error 04' \
    'send 09 04 error 04' 'send 01 04 error 02'; do
    assert_command_output "/disk/frame-a.sos" "$result" exact
done
assert_command_output "/disk/frame-b.sos" "send 00 20 ok" exact
assert_command_output "/disk/frame-b.sos" "send 00 12 ok" exact
assert_command_output "/disk/frame-b.sos" "ws: recv <- ws 0 (1B): j" exact
for i in 2 3 4 5 6; do
    assert_command_output "/disk/frame-b.sos" "ws: recv <- ws 0 (4B): pad$i" exact
done
for script in frame-b frame-back; do
    case "$script" in frame-b) src=00 ;; frame-back) src=01 ;; esac
    assert_command_output "/disk/$script.sos" "recv first $src 20 000102030405060708090a0b0c0d0e0ff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff" exact
    assert_command_output "/disk/$script.sos" "recv second $src 12 6c6f6e672066696c65206e616d65206f6b0a" exact
    assert_command_output "/disk/$script.sos" "recv empty error 08" exact
done
assert_log "ws: shrunk id 2, size 4 MiB" "动态 Workspace 缩容"
assert_log "[B]sos:/tmp> ws recv" "Workspace B 首次提示符使用启动模板的目录"
assert_command_output 'echo boot-b-$INIT' 'echo: argc=1 argv[1]=boot-b-beta'
assert_command_output 'echo resumed-a-$INIT' 'echo: argc=1 argv[1]=resumed-a-changed'
# Phase 2.1a W4 验收：前台禁冻、非 Daemon 后台自动冻结 0 CPU 切片、无感解冻、Daemon 保持与副核计算 Workspace 冻融。
python3 - "$LOG" <<'PYW4'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
m = re.search(
    r"echo: argc=1 argv\[1\]=w4-begin\n(.*?)echo: argc=1 argv\[1\]=w4-end\n",
    log,
    re.S,
)
if not m:
    sys.exit("W4 验收失败: 日志中缺少 w4-begin..w4-end 区间")
sec = m.group(1)

def require(pat, desc):
    if not re.search(pat, sec, re.M):
        sys.exit(f"W4 验收失败 [{desc}]: 未匹配 {pat!r}\n--- W4 section ---\n{sec}")

# 1. 前台禁止冻结
require(r"^ws freeze 0 -> InvalidArg$", "前台 ws 0 拒绝冻结")
require(r"^echo: argc=1 argv\[1\]=freeze-fg-denied$", "前台拒绝冻结返回非零退出码")

# 2. ws 1 切后台自动冻结且 0 CPU 切片，ws 0 切片真实增长
ws0_chans = re.findall(r"^ws: chan id 0: .* hart=0 slices=(\d+)$", sec, re.M)
ws1_chans = re.findall(r"^ws: chan id 1: .* hart=0 slices=(\d+)$", sec, re.M)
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
require(r"^  ID  TYPE         STATE       HART    MEM     SLICES$", "ws list 对齐列头")
require(r"^  0   interactive  Foreground  hart 0  32 MiB  \d+$", "ws list 中 ws 0 为 interactive Foreground")
require(r"^  1   interactive  Frozen      hart 0  32 MiB  \d+$", "ws list 中 ws 1 为 interactive Frozen")

ws1_states = re.findall(r"^ws: id 1: state ([^,]+), region ", sec, re.M)
# 出现次序: ws status 1 (Frozen), 切入 ws 1 后 ws status 1 (Running),
# daemon on 切回 ws 0 后 ws status 1 (Running [daemon]), daemon off + freeze 1 后 ws status 1 (Frozen)
expected_ws1 = ["Frozen", "Running", "Running [daemon]", "Frozen"]
if ws1_states != expected_ws1:
    sys.exit(f"W4 验收失败: ws 1 状态迁移序列不符，期望 {expected_ws1}，实际 {ws1_states}\n{sec}")

ws0_states = re.findall(r"^ws: id 0: state ([^,]+), region ", sec, re.M)
# 出现次序: 切入 ws 1 后 ws status 0 (Frozen)
expected_ws0 = ["Frozen"]
if ws0_states != expected_ws0:
    sys.exit(f"W4 验收失败: ws 0 状态迁移序列不符，期望 {expected_ws0}，实际 {ws0_states}\n{sec}")

require(r"^echo: argc=1 argv\[1\]=w4-check$", "冻结后台期间前台命令正常执行")
require(r"^ws daemon 1 on -> ok$", "开启 ws 1 daemon 模式")
require(r"^ws daemon 1 off -> ok$", "关闭 ws 1 daemon 模式")
require(r"^ws freeze 1 -> ok$", "显式冻结 ws 1")

# 4. 副核 Hart 1 计算 Workspace (ws 2) 显式冻结 0 CPU 切片、邮箱挂起与解冻无损恢复
require(r"^ws freeze 2 -> ok$", "显式冻结副核计算 ws 2")
require(r"^ws thaw 2 -> ok$", "显式解冻副核计算 ws 2")
ws2_states = re.findall(r"^ws: id 2: state ([^,]+), region ", sec, re.M)
if ws2_states != ["Frozen", "Running"]:
    sys.exit(f"W4 验收失败: ws 2 状态序列应为 ['Frozen', 'Running']，实际 {ws2_states}\n{sec}")
ws2_chans = re.findall(r"^ws: chan id 2: .* hart=1 slices=(\d+)$", sec, re.M)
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
# 一等交互工作区（Standby ws 1 + 动态 64 MiB ws 2 [C]sos:/>）、daemon 切回提示符重绘与统一 80 列 CLI 帮助菜单验收
assert_command_output "ws list" "  1   interactive  Standby     hart 0  32 MiB  0" exact
assert_command_output "ws switch 2 || echo switch-compute-denied" "ws: cannot switch to id 2 (compute worker on hart 1; only interactive workspaces support shell switching)" exact
assert_command_output "ws switch 2 || echo switch-compute-denied" "echo: argc=1 argv[1]=switch-compute-denied" exact
assert_command_output "ws create" "ws: created interactive workspace id 1 (32 MiB, hart 0) — run 'ws switch 1' to enter" exact
python3 - "$LOG" <<'PYWSCLI'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
m = re.search(
    r"echo: argc=1 argv\[1\]=ws-cli-begin\n(.*?)echo: argc=1 argv\[1\]=ws-cli-end\n",
    log,
    re.S,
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
require(r"^caps - Capability inspection, /safe leases, templates & policy$", "caps --help 标题")
require(r"^ui - 80x24 Workspace & S3 Process Telemetry Monitor$", "ui --help 标题")
require(r"^ps - Process list, IPC schemas & kernel telemetry$", "ps --help 标题")
require(r"^pkg - Cordis declarative package graph manager$", "pkg --help 标题")
require(r"^run - Execute built-in demos, PIE ELF binaries, or \.wasm modules$", "run --help 标题")
require(r"^echo: argc=1 argv\[1\]=all-helps-ok$", "全部工具 --help 退出码为 0")

# 2. Dynamic interactive ws 2 (32 MiB guest + 32 MiB private RAMDISK) creation, boot, storage & destroy
require(
    r"^ws: created interactive workspace id 2 \(32 MiB, hart 0\) — run 'ws switch 2' to enter$",
    "动态创建交互工作区 ws 2",
)
require(r"^  2   interactive  Frozen      hart 0  32 MiB  0$", "ws list 显示新建 ws 2 (interactive Frozen 32 MiB)")
require(r"^ws: switching to workspace 2\.\.\.$", "切入 ws 2 前提示")
require(r"\[C\]sos:/> ", "ws 2 引导至 [C]sos:/> 提示符")
require(r"^data/$", "ws 2 内 ls 列出 /data")
require(r"^echo: argc=1 argv\[1\]=ws2-no-disk-ok$", "ws 2 访问 /disk 返回结构化错误且不 panic")
require(r"^write /data/ws2\.txt -> ok \(14 bytes\)$", "ws 2 私有 Lore 卷写入文件")
require(r"^hello-from-ws2$", "ws 2 读取刚写入文件")
require(r"^lore commit -> ok \(", "ws 2 私有 RAMDISK-backed Lore 卷提交")
require(r"^blktest -> read/write roundtrip byte-exact", "ws 2 blktest 读写闭环")
require(r"^blktest -> size ok \(16384 blocks x 512B\)$", "ws 2 DISK_RAM 为 8 MiB (16384 扇区)")
require(r"^ws: id 2: state Frozen, region 0x[0-9a-f]+ \(interactive, hart 0, slices \d+\)$", "切回 ws 0 后 ws 2 自动冻结")

# 3. Daemon on ws 0 -> switch ws 1 -> switch back ws 0 cleanly redraws [A]sos:/>
require(r"^ws daemon 0 on -> ok$", "开启 ws 0 daemon 模式")
require(r"^ws: id 0: state Running \[daemon\], region 0x85000000 \(interactive, hart 0, slices \d+\)$", "ws 1 观测到 ws 0 为 Running [daemon]")
require(r"^echo: argc=1 argv\[1\]=daemon-redraw-ok$", "daemon 模式下切回 ws 0 提示符重绘并正常接收命令")
require(r"^ws daemon 0 off -> ok$", "关闭 ws 0 daemon 模式")

# 4. Destroy ws 2 reclaims 64 MiB cleanly
require(r"^ws: destroyed id 2$", "销毁动态交互工作区 ws 2")
require(r"^ws: status id 2 -> InvalidArg", "销毁后 ws 2 状态为 InvalidArg")
require(r"^echo: argc=1 argv\[1\]=ws2-reclaimed-ok$", "ws 2 销毁回收验收")
print("[WS/CLI] dynamic interactive ws 2 ([C]sos:/>, RAMDISK Lore + blktest), daemon prompt redraw & all 80-col CLI help menus verified")
PYWSCLI
# Round 1 High-Impact Interactive UX Polish 端到端验收
python3 - "$LOG" <<'PYUXR1'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
m = re.search(
    r"echo: argc=1 argv\[1\]=ux-r1-begin\n(.*?)echo: argc=1 argv\[1\]=ux-r1-end\n",
    log,
    re.S,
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

# 1. 16 KiB stdout pipe capture (no clipping on ls -l /bin or ui snapshot)
require(r"^wc /tmp/\.pipe -> 36 lines$", "ls -l /bin | wc -l 完整捕获 36 行")
require(r"^wc /tmp/\.pipe -> 24 lines$", "ui snapshot | wc -l 完整捕获 24 行")
forbid(r"pipe output truncated", "ls -l /bin 与 ui snapshot 不应触发 16 KiB 截断警告")

# 2. Shell quoted arguments + unclosed quote error
require(r"^write /tmp/quoted\.txt -> ok \(13 bytes\)$", "双引号空格参数写入精确 13 字节")
require(r"^hello   world$", "grep 双引号含空格模式命中正文")
require(r"^grep hello   world /tmp/quoted\.txt -> 1 matches$", "grep 双引号含空格模式命中计数")
require(r"^echo: argc=1 argv\[1\]=hello   world$", "echo 双引号保留多空格单参数")
require(r"^echo: argc=1 argv\[1\]=a \| b$", "echo 单引号内管道符不切分")
require(r"^echo: argc=1 argv\[1\]=empty-quote-ok$", "test -z \"\" 空引号参数匹配为真")
require(r"^shell: syntax error: unclosed quote$", "未闭合引号输出结构化语法错误")

# 3. Unified -h / --help on file & text tools
require(r"^ls - List directory entries$", "ls --help 输出")
require(r"^grep - Search lines matching a literal substring$", "grep --help 输出")
require(r"^wc - Count lines or bytes in a file or stdin$", "wc --help 输出")
require(r"^cat - Display file or standard input contents$", "cat --help 输出")
require(r"^echo - Print arguments to standard output$", "echo --help 输出")
require(r"^pwd - Print the current working directory$", "pwd --help 输出")
require(r"^echo: argc=1 argv\[1\]=file-helps-ok$", "文件/文本工具 --help 均以退出码 0 返回")

# 4. Per-Workspace 4 KiB Virtual Console Ring Buffer + ws logs + switch auto-flush
# Verify bg-from-ws1 did NOT leak onto ws 0 before ws logs 1
fg_window = re.search(r"ws: switching to workspace 0\.\.\.\n(.*?)echo: argc=1 argv\[1\]=fg-clean-marker\n", sec, re.S)
if not fg_window:
    sys.exit(f"UX-R1 验收失败: 未找到 ws 0 前台静默隔离窗口\n{sec}")
forbid(r"bg-from-ws1", "后台 daemon ws 1 输出绝不污染 ws 0 前台终端", fg_window.group(1))
require(r"^ws: logs id 1:\necho: argc=1 argv\[1\]=bg-from-ws1\nws: logs id 1 -> \d+ bytes$", "ws logs 1 只读转储后台缓存输出")
require(r"^ws: logs id 1:\necho: argc=1 argv\[1\]=bg-from-ws1\nws: logs id 1 -> \d+ bytes \(cleared\)$", "ws logs 1 --clear 转储并清空")
require(r"^ws: id 1 has no buffered output$", "清空后 ws logs 1 报告无缓存输出")
require(
    r"^--- \[ws 1 buffered output \(\d+B\)\] ---\necho: argc=1 argv\[1\]=bg-flush-ws1\n--- \[end buffered output\] ---$",
    "ws switch 1 自动刷出后台缓存输出",
)

# 5. Global Ctrl-C (0x03) at prompt and interrupting foreground sleep 30 with zero leaked PIDs
require(r"\^C", "Ctrl-C 回显 ^C")
forbid(r"echo: argc=1 argv\[1\]=prompt-abort-nope", "提示符 Ctrl-C 取消输入行不执行")
forbid(r"sleep 30 -> ok", "sleep 30 被 Ctrl-C 中断而非自然结束")
require(r"^ps -> 10 entries \(list printed by service-pm\)$", "Ctrl-C 中断子进程后无残留 PID 泄漏")
require(r"^echo: argc=1 argv\[1\]=after-ctrl-c-ok$", "Ctrl-C 中断后 Shell 恢复正常命令执行")
print("[UX-R1] 16KiB pipe (36L ls / 24L ui), quoted args, --help, per-ws VCon/logs & live Ctrl-C verified")
PYUXR1
# Round 2A + Round 2B-2 + Round 2B-1 (pre-reboot) 端到端验收
python3 - "$LOG" <<'PYR2'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")

def section(start_tag, end_tag, label):
    m = re.search(
        rf"echo: argc=1 argv\[1\]={re.escape(start_tag)}\n(.*?)echo: argc=1 argv\[1\]={re.escape(end_tag)}\n",
        log,
        re.S,
    )
    if not m:
        sys.exit(f"{label} 验收失败: 日志中缺少 {start_tag}..{end_tag} 区间")
    return m.group(1)

def require(pat, desc, text, label):
    if not re.search(pat, text, re.M):
        sys.exit(f"{label} 验收失败 [{desc}]: 未匹配 {pat!r}\n--- {label} section ---\n{text}")

def forbid(pat, desc, text, label):
    if re.search(pat, text, re.M):
        sys.exit(f"{label} 验收失败 [{desc}]: 不应出现 {pat!r}\n--- {label} section ---\n{text}")

# 1. Round 2A: Shell Essentials & Interactive ui watch
s2a = section("r2a-begin", "r2a-end", "Round-2A")
require(r"^echo: argc=2 argv\[1\]=scriptos argv\[2\]=0$", 'export TAG=scriptos ; echo "$TAG" $?', s2a, "Round-2A")
require(r"^echo: argc=1 argv\[1\]=\$TAG \$\?$", "单引号保留字面 $TAG $?", s2a, "Round-2A")
require(r"^\s*\d+\s+echo r2a-begin$", "history 列出近期命令", s2a, "Round-2A")
require(r"^history: cleared$", "history -c 清空历史", s2a, "Round-2A")
require(r"^grep a /tmp/\.pipe -> 4 matches$", "4 级管道第 2 级 grep a", s2a, "Round-2A")
require(r"^sort /tmp/\.pipe1 -> 4 lines$", "4 级管道第 3 级 sort（交替 /tmp/.pipe1）", s2a, "Round-2A")
require(r"^alpha 10\nbeta 20\ngamma 30\nuniq /tmp/\.pipe -> 3 lines$", "4 级管道第 4 级 uniq 去重输出", s2a, "Round-2A")
require(r"^wc /tmp/append\.txt -> 2 lines$", ">> 追加重定向产生 2 行", s2a, "Round-2A")
require(r"^test -f /tmp/no-such-file -> 1$", "test -f 不存在文件返回 1", s2a, "Round-2A")
require(r"^echo: argc=1 argv\[1\]=after-semi 1$", "; 在失败后继续执行且 $? 捕获退出码 1", s2a, "Round-2A")
require(r"\[sort: sys\]", "ui watch 按 s 切换至 sys 排序", s2a, "Round-2A")
require(r"\[redrawn\]", "ui watch 按 r 触发全量重绘", s2a, "Round-2A")
require(r"^ui watch -> ok \(\d+ frames, \d+ dirty cells, \d+ diff bytes\)$", "ui watch 按 q 干净退出", s2a, "Round-2A")
require(r"^echo: argc=1 argv\[1\]=ui-watch-exit 0$", "ui watch 退出码为 0", s2a, "Round-2A")

# 2. Round 2B-2: Live Two-VM ws 1 -> ws 0 32B Mailbox Incremental CAS Sync
s2b2 = section("r2b2-begin", "r2b2-end", "Round-2B-2")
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

# Confirm ws 1's background serve-ws output stayed inside VCon until ws logs 1
fg_sync_win = re.search(
    r"ws: switching to workspace 0\.\.\.\n(.*?)echo: argc=1 argv\[1\]=ws1-shadow-ro\n",
    s2b2,
    re.S,
)
if not fg_sync_win:
    sys.exit(f"Round-2B-2 验收失败: 未找到 ws 0 前台同步窗口\n{s2b2}")
forbid(r"lore sync serve-ws 0 main -> ok", "后台 ws 1 serve-ws 输出不污染 ws 0 前台终端", fg_sync_win.group(1), "Round-2B-2")

require(r"^live-ws1-to-ws0$", "/shadow/ws1/data/from-ws1.txt 内容逐字节一致", s2b2, "Round-2B-2")
require(r"^cat /shadow/ws1/data/from-ws1\.txt -> 15 bytes$", "/shadow/ws1/data/from-ws1.txt 字节数", s2b2, "Round-2B-2")
require(r"^test -f /shadow/ws1/data/cache/local-ws1\.tmp -> 1$", "LocalOnly 文件在跨 VM 同步中被过滤", s2b2, "Round-2B-2")
require(r"^write /shadow/ws1/data/deny\.txt -> EROFS \(structured, not silent\)$", "/shadow/ws1 严格只读 EROFS", s2b2, "Round-2B-2")
require(r"^echo: argc=1 argv\[1\]=ws1-shadow-ro$", "/shadow/ws1 写拒绝返回非零码", s2b2, "Round-2B-2")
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
s2b1 = section("r2b1-begin", "r2b1-end", "Round-2B-1-Pre")
require(r"^caps template load /tmp/persist-t\.cap -> ok \(persist-t caps=0x07 ttl_ms=0\)$", "注册自定义模板 persist-t", s2b1, "Round-2B-1-Pre")
require(r"^caps system set-max-safe-ttl 25000 -> ok \(prev=60000\)$", "更新 max_safe_ttl_ms=25000", s2b1, "Round-2B-1-Pre")
require(r"^caps system set-experimental on -> ok \(prev=off\)$", "开启 experimental=on", s2b1, "Round-2B-1-Pre")

print(
    f"[Round-2A/2B-2] Shell essentials + ui watch (s/r/q) OK; "
    f"live ws1->ws0 32B mailbox CAS sync OK (adv={adv_b}B, delta={dlt_b}B, new={pull_new}, dedup={pull_dedup}, objs={obj_n})"
)
PYR2
assert_log "[sos-kernel] all userland processes exited, requesting workspace shutdown" "内核全部用户进程有序退出"
assert_log "[hivebase] system shutdown (SBI SRST)" "HiveBase SBI SRST 整机关机"

for ws in a b; do
    case "$ws" in a) side=alpha ;; b) side=beta ;; esac
    for value in "$side-draft" "$side-tmp" "$side-token" "pwd -> first-$ws" \
        "ls /disk/bin -> ENOENT (structured, not silent)"; do
        assert_command_output "/disk/save-$ws.sos" "$value" exact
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
FIRST_LOG="$LOG"
LOG=target/reboot.log
test_boot inject_recovery
if grep -qE "PANIC|unwrap failed" "$LOG"; then
    echo "验收失败: 重启日志中出现 PANIC" >&2
    grep -nE "PANIC|unwrap failed" "$LOG" >&2
    exit 1
fi
assert_log "[hivebase] system shutdown (SBI SRST)" "重启后有序关机"
for ws in a b; do
    case "$ws" in a) side=alpha ;; b) side=beta ;; esac
    cmd="/disk/read-$ws.sos"
    case "$ws" in a) active=keep; other=main ;; b) active=main; other=keep ;; esac
    assert_command_output "$cmd" "echo: argc=1 argv[1]=restored-$ws-$active" exact
    assert_command_output "$cmd" "echo: argc=1 argv[1]=switched-$ws-$other" exact
    for value in "$side-main" "$side-keep" "$side-exchange" \
        'test -f /data/draft.txt -> 1' 'test -f /tmp/volatile.txt -> 1' \
        'cat /safe/token -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)'; do
        assert_command_output "$cmd" "$value" exact
    done
done
assert_command_output "/disk/read-a.sos" "ls -> 4 entries" exact
assert_command_output "/disk/read-a.sos" "cmp /pkg/sum /disk/checksum.elf -> identical" exact
assert_command_output "/disk/read-a.sos" "cmp /pkg/@2/sum /disk/checksum.wasm -> identical" exact
assert_command_output "/disk/read-a.sos" "cmp /pkg/@3/community/sum /disk/checksum.elf -> identical" exact
assert_command_output "/disk/read-a.sos" "00000020 05e5ce65" exact
assert_command_output "/disk/read-b.sos" "ls -> 0 entries" exact
assert_command_output "/disk/read-b.sos" "test -f /pkg/sum -> 1" exact
assert_command_output "/disk/read-b.sos" "test -f /pkg/count -> 1" exact
assert_command_output "/disk/read-b.sos" "cmp /pkg/sum /disk/checksum.elf -> identical" exact
assert_command_output "cat /disk/slot.txt" "alpha-exchange" exact
assert_command_output "cat /data/reboot.txt" "alpha-keep" exact
for result in \
    'ws-seed/' \
    'ls -> 1 entries' \
    'ws-seed' \
    'lore trash list -> 1 trashed' \
    'seed-v1' \
    'cat /trash/ws-seed/data/seed/cfg.txt -> 7 bytes' \
    'child-v1' \
    'cat /trash/ws-seed/data/handed.txt -> 8 bytes' \
    'test -d /trash/ws-ephemeral -> 1' \
    'echo: argc=1 argv[1]=purged-stays-deleted' \
    'write /trash/ws-seed/data/denied2.txt -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=reboot-trash-ro-ok'; do
    assert_command_output "/disk/trash-reboot.sos" "$result" exact
done
assert_command_output "/disk/trash-reboot.sos" "ws-ephemeral/" absent
for result in \
    'lore sync class /data/cache/draft.tmp -> local-only' \
    'lore sync class /data/sync/doc.txt -> sync' \
    'local-only /data/cache' \
    'lore sync list -> 1 markers' \
    'peer-b/' \
    'ws1/' \
    'ls -> 2 entries' \
    'from-peer' \
    'cat /shadow/peer-b/data/sync/peer.txt -> 9 bytes' \
    'sync-v1' \
    'cat /shadow/peer-b/data/sync/doc.txt -> 7 bytes' \
    'live-ws1-to-ws0' \
    'cat /shadow/ws1/data/from-ws1.txt -> 15 bytes' \
    'test -f /shadow/ws1/data/cache/local-ws1.tmp -> 1' \
    'write /shadow/peer-b/data/deny2.txt -> EROFS (structured, not silent)' \
    'echo: argc=1 argv[1]=reboot-shadow-ro-ok' \
    'lore checkout shadow/peer-b -> EINVAL' \
    'echo: argc=1 argv[1]=reboot-shadow-checkout-denied'; do
    assert_command_output "/disk/sync-reboot.sos" "$result" exact
done
# Round 2B-1 (post-reboot): S2 Policy & Custom CAP Template Cold-Reboot Persistence
python3 - "$LOG" <<'PYR2REBOOT'
from pathlib import Path
import re
import sys

log = Path(sys.argv[1]).read_text(errors="replace").replace("\r", "")
if not re.search(
    r"^\[service-pm\]\[audit\] policy restored max_safe_ttl_ms=25000 user_caps=0x03 exp=on custom_templates=[1-9]\d*$",
    log,
    re.M,
):
    sys.exit("Round-2B-1 冷重启验收失败: 未在 reboot.log 中找到 service-pm 策略恢复审计行")

m = re.search(
    r"echo: argc=1 argv\[1\]=r2b1-reboot-begin\n(.*?)echo: argc=1 argv\[1\]=r2b1-reboot-end\n",
    log,
    re.S,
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
print(
    f"[Round-2B-1] S2 policy cold-reboot persistence OK "
    f"(max_safe_ttl_ms=25000, experimental=on, persist-t retained, blk.xdbg sectors={m_xdbg[1]})"
)
PYR2REBOOT
python3 - "$FIRST_LOG" "$LOG" <<'PY'
from pathlib import Path
import re
import sys

def state(log, action, ws, active):
    prompt = rf"\[{ws.upper()}\]sos:/[^>\n]*> /disk/{action}-{ws}\.sos\n"
    after = re.split(prompt, log, maxsplit=1)
    if len(after) != 2:
        sys.exit(f"missing {action}-{ws} prompt")
    section = re.split(r"\[[AB]\]sos:/[^>\n]*> ", after[1], maxsplit=1)[0]
    root = re.search(rf"^lore status -> branch={active} dirty=0 base=(0x[0-9a-f]+) ", section, re.M)
    tips = re.findall(r"^lore log (main|keep) -> tip seq ([1-9][0-9]*)$", section, re.M)
    if not root or [branch for branch, _ in tips] != ["main", "keep"]:
        sys.exit(f"missing clean {active} root or branch history in {action}-{ws}")
    return root[1], tips

before, after = [Path(p).read_text(errors="replace") for p in sys.argv[1:]]
for ws, branch in (("a", "keep"), ("b", "main")):
    saved, recovered = state(before, "save", ws, branch), state(after, "read", ws, branch)
    if saved != recovered:
        sys.exit(f"workspace {ws}: saved {saved}, recovered {recovered}")
PY

echo "PASS: ScriptOS 两次 QEMU 冷启动与端到端全功能验收通过（退出码 0）。"
