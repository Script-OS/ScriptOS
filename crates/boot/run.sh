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
NET_PORT="${SOS_NET_PORT:-18001}"

if [ ! -f "$FW" ]; then
    echo "错误: 未找到固件 $FW，请先运行 ./build-fw.sh" >&2
    exit 1
fi

echo "[1/3] 编译 HiveBase / sos-kernel / sos-services / apps / fatimg..."
(cd "${ROOT_DIR}/crates/boot" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-kernel" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/sos-services" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(cd "${ROOT_DIR}/crates/apps" && cargo build --target riscv64gc-unknown-none-elf --release -q)
(
    cd "$ROOT_DIR"
    for name in echo pwd sleep wc cat head tail; do
        RUSTFLAGS="-C relocation-model=pic -C panic=abort -C opt-level=s" \
            cargo rustc -q -p apps --features sos-app --bin "$name" --release --target riscv64gc-unknown-none-elf -- \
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
check_max_size "${REL_DIR}/service-vfs" 262144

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
    for path in ("bin/echo", "bin/pwd", "bin/sleep", "bin/wc", "bin/cat", "bin/head", "bin/tail"):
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
limited 2.0 elf active
absent 1.0 wasm available
conflict 1.0 elf available
vault 1.0 elf available
peer 1.0 wasm available
vault 2.0 wasm available
LIST
    cat > "$FAT_ROOT/native-list.txt" <<'LIST'
sum 1.0 wasm available
count 1.0 elf active
sum 2.0 elf active
limited 2.0 elf available
absent 1.0 wasm available
conflict 1.0 elf available
vault 1.0 elf available
peer 1.0 wasm available
vault 2.0 wasm available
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
    for ws in a b; do
        case "$ws" in
            a) side=alpha; active=keep; other=main; graph=native.graph ;;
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
    cat > "$FAT_ROOT/capture.sos" <<'SOS'
/disk/repeat.elf 900 abc > /tmp/elong
/disk/demo.wasm > /tmp/joined
/disk/repeat.elf 0 abc > /tmp/eempty
run /disk/repeat.wasm 900 abc > /tmp/wlong
run /disk/sdk.elf >> /tmp/joined
run /disk/repeat.wasm 0 abc > /tmp/wempty
/disk/sdk.wasm | wc -c
run /disk/repeat.elf 3 xy | wc -c
/disk/broken.elf > /tmp/joined || echo bad-image-kept
cmp /tmp/joined /disk/joined.txt
cmp /tmp/elong /disk/prefix.txt
cmp /tmp/wlong /disk/prefix.txt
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
        -m 256M \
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
    prompt = re.escape(switch_prompt) if switch_prompt else rb"\[[AB]\]sos:/[^>\r\n]*>"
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

inject_regression() {
    send_cmd "echo sos-ready" 0.8
    send_cmd 'echo boot-a-$INIT' 0.1
    send_cmd 'export INIT=changed' 0.1
    send_cmd "ps" 1.0
    send_cmd "ps ipc" 1.2
    send_cmd "call blk size 0" 0.1
    send_cmd "call reg look vfs" 0.1
    send_cmd "alias blocks blk size" 0.1
    send_cmd "/disk/calls.sos" 0.1
    send_cmd "blocks vfs" 0.1
    send_cmd "write /bin/echo tamper" 1.0
    send_cmd "write /data/draft.txt uncommitted" 1.0
    send_cmd "lore discard" 1.0
    send_cmd "cat /data/draft.txt" 1.0
    send_cmd "write /note.txt layerfs-ok" 1.0
    send_cmd "snapshot s1" 1.2
    send_cmd "write /data/merge.txt merged-via-lww" 1.0
    send_cmd "lore commit" 1.2
    send_cmd "lore checkout main" 1.2
    send_cmd "lore merge s1" 1.2
    send_cmd "cat /data/merge.txt" 1.0
    send_cmd "write /safe/key.txt denied" 1.0
    send_cmd "caps grant-safe 8000" 1.0
    send_cmd "write /safe/key.txt safe-granted-ok" 1.0
    send_cmd "cat /safe/key.txt" 1.0
    send_cmd "caps revoke-safe" 1.0
    send_cmd "run /safe/key.txt"
    send_cmd "caps check-handle" 1.5
    send_cmd "cat /disk/README.TXT" 1.0
    send_cmd "caps" 1.0
    send_cmd "blktest" 1.2
    send_cmd "run hello" 1.2
    send_cmd "run /disk/pie_demo.elf hello-wx" 1.2
    send_cmd "run /disk/pie_demo.elf wx-fault" 1.2
    send_cmd "run /disk/pie_demo.elf guard-fault" 1.2
    send_cmd "run /disk/demo.wasm" 1.2
    send_cmd "/disk/sdk.elf && echo sdk-elf-returned" 0.1
    send_cmd "/disk/sdk.wasm && echo sdk-wasm-returned" 0.1
    send_cmd "/disk/context.sos" 0.1
    send_cmd "/disk/utils.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/echo.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/wc.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/packages.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/graphs.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/spaces-a.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/readers.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/status.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/capture.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/stdin.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/fileop.sos" 0.1 "[A]sos:/> "
    send_cmd "write /tmp/echo invalid-image"
    send_cmd "export PATH=/tmp:/disk:/bin"
    send_cmd "cat plain-arg"
    send_cmd "echo shadow-fallback"
    send_cmd "run echo sealed after shadow" 0.1
    send_cmd "/bin/echo after-failure"
    send_cmd "/disk/pie_demo.elf abs-pie"
    send_cmd "cd /disk"
    send_cmd "./demo.wasm"
    send_cmd '/disk/flow.sos || echo script-failed' 0.1
    send_cmd 'echo session-$CHILD' 0.1
    send_cmd "cd /"
    send_cmd "export PATH=/bin"
    send_cmd "run net" 1.8
    send_cmd "run crash" 1.2
    send_cmd "ws create" 1.0
    send_cmd "ws status 2" 1.0
    send_cmd "ws send 2 ping4" 1.0
    send_cmd "ws recv" 1.0
    send_cmd "ws grow 2 2" 1.0
    send_cmd "ws shrink 2 1" 1.0
    send_cmd "ws destroy 2" 1.0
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
    send_cmd "/disk/save-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd 'echo boot-b-$INIT' 0.1
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "cmp /pkg/sum /disk/checksum.elf" 0.1 "[A]sos:/> "
    send_cmd "/disk/spaces-back.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/frame-back.sos" 0.1 "[A]sos:/> "
    send_cmd "/disk/save-a.sos" 0.1 "[A]sos:/> "
    send_cmd 'echo resumed-a-$INIT' 0.1
    send_cmd "exit" 2.2
}

inject_recovery() {
    send_cmd "/disk/read-a.sos" 0.1 "[A]sos:/> "
    send_cmd "ws send 1 wake" 0.1 "[A]sos:/> "
    send_cmd "ws switch 1" 0.1 "[B]sos:/tmp> "
    send_cmd "/disk/read-b.sos" 0.1 "[B]sos:/tmp> "
    send_cmd "ws switch 0" 0.1 "[A]sos:/> "
    send_cmd "cat /disk/slot.txt" 0.1 "[A]sos:/> "
    send_cmd "cat /data/reboot.txt" 0.1 "[A]sos:/> "
    send_cmd "exit" 0.1
}

test_boot() {
    : > "$LOG"
    run_qemu < "$INPUT_FIFO" > "$LOG" 2>&1 &
    QEMU_PID=$!
    python3 - "$QEMU_PID" <<'PYTIME' &
import os, signal, sys, time
time.sleep(120)
print("错误: QEMU 测试超时 (120s)", file=sys.stderr)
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
        sub(/^.*\[[AB]\]sos:\/[^>]*> /, "") { active = ($0 == cmd); next }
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
assert_log "merged-via-lww" "WorkspaceOverlay .lww 分支确定性合并"
assert_log "safe-granted-ok" "/safe 高敏空间时限租约授权读写"
assert_log "caps: handle-ipc verified (attenuated grant=ok, non-grant=CapDenied, pid-reuse ABA" "防 ABA 能力句柄与单调权限收窄"
assert_log "caps 8 -> {STORE_READ, IPC_USE, FS_READ, FS_WRITE}" "Capability 权限查询"
assert_log "blktest -> read/write roundtrip byte-exact" "块设备共享内存数据面"
assert_log "HELLO from package launch" "Cordis 包装配启动"
assert_command_output "run /safe/key.txt" "run: pm CMD_RUN failed (err 6)"
assert_log "pie-elf: relocated ok base=0x40100000 arg=hello-wx" "RISC-V PIE ELF 4KiB 装载与重定位"
assert_log "stval=0x00000000402fbffc" "4KiB 硬件 Guard Page 越界拦截"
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
    'cmp /pkg/sum /disk/checksum.elf -> identical' 'wc /tmp/.pipe -> 9 lines' '00000020 05e5ce65' '7 1' '6 0' \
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
preview=$(head -c 1024 "$FAT_ROOT/prefix.txt")
assert_command_output "/disk/readers.sos" "$preview" exact
for result in 'cat /disk/prefix.txt -> 2048 bytes' 'a' 'bctail /disk/-edge -> 2 bytes' 'cat /disk/frame.bin -> 32 bytes' \
    'head /disk/window.bin -> 32 bytes' 'tail /disk/window.bin -> 4 bytes' 'head /disk/empty.bin -> 0 bytes' \
    'cmp /tmp/readers /disk/selected.bin -> identical' 'cat /disk/input.bin -> 48640 bytes' '00000800 93aa75c5' \
    'cat /disk/missing.bin -> ENOENT (structured, not silent)' 'cmp /tmp/readers /disk/empty.bin -> identical' \
    'head /disk/window.bin -> ENAMETOOLONG (structured, not silent)' 'head: usage: head [-n N|-c N] <path>' \
    'tail: usage: tail [-n N|-c N] <path>' 'tail /safe/key.txt -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)' \
    'start-missing-large-head-tail-denied'; do
    assert_command_output "/disk/readers.sos" "$result" exact
done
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
    'echo: argc=1 argv[1]=bad-image-kept' 'cmp /tmp/joined /disk/joined.txt -> identical' \
    'cmp /tmp/elong /disk/prefix.txt -> identical' 'cmp /tmp/wlong /disk/prefix.txt -> identical' \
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
assert_command_output "/disk/read-a.sos" "ls -> 2 entries" exact
assert_command_output "/disk/read-a.sos" "cmp /pkg/sum /disk/checksum.elf -> identical" exact
assert_command_output "/disk/read-a.sos" "00000020 05e5ce65" exact
assert_command_output "/disk/read-b.sos" "ls -> 0 entries" exact
assert_command_output "/disk/read-b.sos" "test -f /pkg/sum -> 1" exact
assert_command_output "/disk/read-b.sos" "test -f /pkg/count -> 1" exact
assert_command_output "/disk/read-b.sos" "cmp /pkg/sum /disk/checksum.elf -> identical" exact
assert_command_output "cat /disk/slot.txt" "alpha-exchange" exact
assert_command_output "cat /data/reboot.txt" "alpha-keep" exact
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
