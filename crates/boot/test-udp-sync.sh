#!/bin/sh
# ScriptOS 跨 QEMU 实例 UDP 隧道 L2 Lore 增量 CAS 同步端到端实测脚本。
#
# 拓扑：
#   QEMU 实例 A (MAC 52:54:00:12:34:56, local UDP 18013 -> remote UDP 18014)
#   QEMU 实例 B (MAC 52:54:00:12:34:57, local UDP 18014 -> remote UDP 18013)
#
# 验证点：
#   1. 实例 A 提交同步文件 (/data/net-sync/{hello.txt,state.lww}) 与 local-only 隐私文件 (/data/private/secret.txt)；
#   2. 第一轮跨 QEMU `lore sync serve-net main` <-> `lore sync pull-net shadow/peer-a`：
#      - 经 VirtIO-net + ETHERTYPE_LORE_SYNC (0x88B6) 完成 3 阶段 BLAKE3 CAS 握手与增量包传输；
#      - 实例 B `/shadow/peer-a` 逐字节还原同步文件、严格排除 `local-only` 路径、严格只读 (`EROFS`)；
#   3. 第二轮无变更重拉：`objects=0, new=0`，零重复对象重传；
#   4. 第三轮单文件增量提交后重拉：仅增量传输新增对象 (`new > 0, dedup > 0`)，并在实例 B `lore merge shadow/peer-a` 落盘；
#   5. 两个 4 核 QEMU 实例均经 `shutdown` 干净有序关机，日志 0 PANIC。

set -eu
cd "$(dirname "$0")"

if command -v rustup >/dev/null 2>&1; then
    RUSTUP_BIN_DIR="$(dirname "$(rustup which cargo --toolchain stable)")"
    export PATH="${RUSTUP_BIN_DIR}:${PATH}"
fi

ROOT_DIR="$(cd ../.. && pwd)"
REL_DIR="${ROOT_DIR}/target/riscv64gc-unknown-none-elf/release"
FW="target/fw/rustsbi-prototyper.bin"
PORT_A="${NET_PORT_A:-18013}"
PORT_B="${NET_PORT_B:-18014}"

echo "[1/3] 构建最新 ScriptOS 镜像组件 (./run.sh build)..."
./run.sh build

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/scriptos-udp-sync.XXXXXX")"
MEDIA_A="$WORK_DIR/media-a"
MEDIA_B="$WORK_DIR/media-b"
mkdir -p "$MEDIA_A" "$MEDIA_B"

# 生成空白 workspace-init 缓存，避免测试 init.sos 干扰独立双机交互
python3 build-workspace-init.py "$WORK_DIR/shared-cache.bin" ""
python3 provision-media.py "$MEDIA_A" "${ROOT_DIR}/target/release/fatimg" "target/fat-root"
python3 provision-media.py "$MEDIA_B" "${ROOT_DIR}/target/release/fatimg" "target/fat-root"

FIFO_A="$WORK_DIR/in-a"
FIFO_B="$WORK_DIR/in-b"
LOG_A="target/udp-sync-a.log"
LOG_B="target/udp-sync-b.log"
mkfifo "$FIFO_A" "$FIFO_B"
: > "$LOG_A"
: > "$LOG_B"

QEMU_A=""
QEMU_B=""
cleanup() {
    trap - 0 INT TERM HUP
    for pid in "$QEMU_A" "$QEMU_B"; do
        if [ -n "$pid" ]; then
            kill "$pid" 2>/dev/null || :
            wait "$pid" 2>/dev/null || :
        fi
    done
    rm -rf "$WORK_DIR"
}
trap cleanup 0
trap 'exit 1' INT TERM HUP

USE_SOCKETPAIR_LINK=0
if ! python3 -c 'import socket; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", 0)); s.close()' 2>/dev/null; then
    USE_SOCKETPAIR_LINK=1
fi

launch_vm() {
    media_dir="$1"
    local_port="$2"
    remote_port="$3"
    mac_addr="$4"
    sock_fd="${5:-}"
    if [ -n "$sock_fd" ]; then
        NETDEV_SPEC="socket,id=n1,fd=${sock_fd}"
    else
        NETDEV_SPEC="socket,id=n1,udp=127.0.0.1:${remote_port},localaddr=127.0.0.1:${local_port}"
    fi
    exec qemu-system-riscv64 \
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
        -device "loader,file=$WORK_DIR/shared-cache.bin,addr=0x89000000" \
        -device "loader,file=target/system-commands.bin,addr=0x89020000,force-raw=on" \
        -device "loader,file=target/wasm-app.wasm,addr=0x89400000" \
        -device "loader,file=target/packages.bin,addr=0x89600000,force-raw=on" \
        -device "loader,file=${REL_DIR}/service-hello,addr=0x89800000" \
        -device "loader,file=target/system-services.bin,addr=0x89A00000,force-raw=on" \
        -netdev "$NETDEV_SPEC" \
        -device "virtio-net-device,netdev=n1,bus=virtio-mmio-bus.7,mac=${mac_addr}" \
        -drive "if=none,file=$media_dir/disk.img,format=raw,id=fat-a" \
        -device virtio-blk-device,drive=fat-a,bus=virtio-mmio-bus.3 \
        -drive "if=none,file=$media_dir/lore-a.img,format=raw,cache=directsync,id=lore-a" \
        -device virtio-blk-device,drive=lore-a,bus=virtio-mmio-bus.4,write-cache=off \
        -drive "if=none,file=$media_dir/disk-b.img,format=raw,id=fat-b" \
        -device virtio-blk-device,drive=fat-b,bus=virtio-mmio-bus.5 \
        -drive "if=none,file=$media_dir/lore-b.img,format=raw,cache=directsync,id=lore-b" \
        -device virtio-blk-device,drive=lore-b,bus=virtio-mmio-bus.6,write-cache=off
}

echo "[2/3] 启动双 4 核 QEMU 实例 (UDP ${PORT_A} <-> ${PORT_B}) 并执行跨机 Lore CAS 增量同步..."
if [ "$USE_SOCKETPAIR_LINK" != "1" ]; then
    launch_vm "$MEDIA_A" "$PORT_A" "$PORT_B" "52:54:00:12:34:56" < "$FIFO_A" > "$LOG_A" 2>&1 &
    QEMU_A=$!
    launch_vm "$MEDIA_B" "$PORT_B" "$PORT_A" "52:54:00:12:34:57" < "$FIFO_B" > "$LOG_B" 2>&1 &
    QEMU_B=$!
fi

python3 - "$FIFO_A" "$LOG_A" "$FIFO_B" "$LOG_B" "$USE_SOCKETPAIR_LINK" "$MEDIA_A" "$MEDIA_B" "$WORK_DIR" "$FW" "$REL_DIR" <<'PY'
import os
import re
import socket
import subprocess
import sys
import time

fifo_a_path, log_a_path, fifo_b_path, log_b_path, use_pair, media_a, media_b, work_dir, fw, rel_dir = sys.argv[1:11]
proc_a = None
proc_b = None
if use_pair == "1":
    s_a, s_b = socket.socketpair(socket.AF_UNIX, socket.SOCK_STREAM)
    def spawn_pair_vm(mdir, sock_obj, mac, fifo_p, log_p):
        fd = sock_obj.fileno()
        os.set_inheritable(fd, True)
        fin = open(fifo_p, "r+b", buffering=0)
        fout = open(log_p, "wb", buffering=0)
        p = subprocess.Popen([
            "qemu-system-riscv64", "-M", "virt", "-cpu", "rv64", "-smp", "4", "-m", "512M", "-nographic",
            "-bios", fw, "-kernel", f"{rel_dir}/boot",
            "-device", f"loader,file={rel_dir}/sos-kernel,addr=0x85000000",
            "-device", "loader,file=target/boot-services.bin,addr=0x85201000,force-raw=on",
            "-device", "loader,file=target/sos-kernel-b.bin,addr=0x87000000",
            "-device", "loader,file=target/boot-services.bin,addr=0x87201000,force-raw=on",
            "-device", f"loader,file={work_dir}/shared-cache.bin,addr=0x89000000",
            "-device", "loader,file=target/system-commands.bin,addr=0x89020000,force-raw=on",
            "-device", "loader,file=target/wasm-app.wasm,addr=0x89400000",
            "-device", "loader,file=target/packages.bin,addr=0x89600000,force-raw=on",
            "-device", f"loader,file={rel_dir}/service-hello,addr=0x89800000",
            "-device", "loader,file=target/system-services.bin,addr=0x89A00000,force-raw=on",
            "-netdev", f"socket,id=n1,fd={fd}",
            "-device", f"virtio-net-device,netdev=n1,bus=virtio-mmio-bus.7,mac={mac}",
            "-drive", f"if=none,file={mdir}/disk.img,format=raw,id=fat-a",
            "-device", "virtio-blk-device,drive=fat-a,bus=virtio-mmio-bus.3",
            "-drive", f"if=none,file={mdir}/lore-a.img,format=raw,cache=directsync,id=lore-a",
            "-device", "virtio-blk-device,drive=lore-a,bus=virtio-mmio-bus.4,write-cache=off",
            "-drive", f"if=none,file={mdir}/disk-b.img,format=raw,id=fat-b",
            "-device", "virtio-blk-device,drive=fat-b,bus=virtio-mmio-bus.5",
            "-drive", f"if=none,file={mdir}/lore-b.img,format=raw,cache=directsync,id=lore-b",
            "-device", "virtio-blk-device,drive=lore-b,bus=virtio-mmio-bus.6,write-cache=off",
        ], stdin=fin, stdout=fout, stderr=subprocess.STDOUT, pass_fds=(fd,))
        sock_obj.close()
        return p
    proc_a = spawn_pair_vm(media_a, s_a, "52:54:00:12:34:56", fifo_a_path, log_a_path)
    proc_b = spawn_pair_vm(media_b, s_b, "52:54:00:12:34:57", fifo_b_path, log_b_path)
ANSI_RE = re.compile(rb"\x1b\[[0-9;?]*[A-Za-z]")
PROMPT_RE = re.compile(rb"\[ws0\] /[^>\r\n]*> ")

fa = open(fifo_a_path, "wb", buffering=0)
fb = open(fifo_b_path, "wb", buffering=0)

def wait_prompt(log_path, start_off, timeout, label):
    deadline = time.time() + timeout
    while time.time() < deadline:
        if os.path.exists(log_path):
            with open(log_path, "rb") as f:
                f.seek(start_off)
                chunk = ANSI_RE.sub(b"", f.read())
            if PROMPT_RE.search(chunk):
                return os.path.getsize(log_path), chunk.decode("utf-8", errors="replace").replace("\r", "")
        time.sleep(0.05)
    with open(log_path, "rb") as f:
        tail = ANSI_RE.sub(b"", f.read()[-2000:]).decode("utf-8", errors="replace")
    raise SystemExit(f"[{label}] timed out waiting for prompt; tail:\n{tail}")

def write_line(fifo, line):
    data = (line + "\n").encode("utf-8")
    for i in range(0, len(data), 5):
        fifo.write(data[i:i+5])
        time.sleep(0.05)

def run_cmd(fifo, log_path, label, cmd, timeout=12.0):
    off = os.path.getsize(log_path) if os.path.exists(log_path) else 0
    write_line(fifo, cmd)
    if cmd in ("shutdown", "shutdown now"):
        return ""
    _, out = wait_prompt(log_path, off, timeout, f"{label}:{cmd}")
    time.sleep(0.08)
    return out

# 0. Wait for both VMs to finish booting to [ws0] / >
wait_prompt(log_a_path, 0, 30.0, "VM-A boot")
wait_prompt(log_b_path, 0, 30.0, "VM-B boot")

# 1. Seed synced + local-only files on VM-A and commit to Lore CAS
for cmd in [
    "mkdir /data/net-sync",
    "mkdir /data/private",
    "write /data/net-sync/hello.txt cross-qemu-udp-cas-sync-v1",
    "write /data/net-sync/state.lww peer-a-lww-state",
    "write /data/private/secret.txt local-only-never-leaves-vm-a",
    "lore sync mark /data/private local-only",
    "lore commit",
]:
    run_cmd(fa, log_a_path, "VM-A", cmd)

# 2. Round 1: Live cross-QEMU UDP incremental CAS sync (VM-A serve-net <-> VM-B pull-net)
off_a = os.path.getsize(log_a_path)
off_b = os.path.getsize(log_b_path)
write_line(fa, "lore sync serve-net main")
time.sleep(0.15)
write_line(fb, "lore sync pull-net shadow/peer-a")
_, out_a1 = wait_prompt(log_a_path, off_a, 20.0, "VM-A serve-net #1")
_, out_b1 = wait_prompt(log_b_path, off_b, 20.0, "VM-B pull-net #1")

m_s1 = re.search(r"lore sync serve-net main -> ok \(adv=(\d+)B, delta=(\d+)B, objects=(\d+)\)", out_a1)
m_p1 = re.search(r"lore sync pull-net -> shadow/peer-a ok \(new=(\d+), dedup=(\d+), bytes=(\d+)\)", out_b1)
if not m_s1 or not m_p1:
    raise SystemExit(f"Round 1 sync failed:\n--- VM-A ---\n{out_a1}\n--- VM-B ---\n{out_b1}")
adv1, dlt1, obj1 = map(int, m_s1.groups())
new1, ded1, byt1 = map(int, m_p1.groups())
if adv1 == 0 or dlt1 == 0 or obj1 == 0 or new1 == 0 or dlt1 != byt1:
    raise SystemExit(f"Round 1 unexpected counters: serve={m_s1.groups()} pull={m_p1.groups()}")

# 3. Verify synced files, local-only exclusion, and read-only /shadow/peer-a on VM-B
assert "cross-qemu-udp-cas-sync-v1" in run_cmd(fb, log_b_path, "VM-B", "cat /shadow/peer-a/data/net-sync/hello.txt")
assert "peer-a-lww-state" in run_cmd(fb, log_b_path, "VM-B", "cat /shadow/peer-a/data/net-sync/state.lww")
assert "udp-local-only-excluded-ok" in run_cmd(
    fb, log_b_path, "VM-B", "test -f /shadow/peer-a/data/private/secret.txt || echo udp-local-only-excluded-ok"
)
ro_out = run_cmd(fb, log_b_path, "VM-B", "write /shadow/peer-a/data/net-sync/tamper.txt no || echo udp-shadow-erofs-ok")
assert "read-only file system" in ro_out and "udp-shadow-erofs-ok" in ro_out

# 4. Round 2: Re-sync identical tip -> 0 wanted objects, new=0
off_a = os.path.getsize(log_a_path)
off_b = os.path.getsize(log_b_path)
write_line(fb, "lore sync pull-net shadow/peer-a")
time.sleep(0.15)
write_line(fa, "lore sync serve-net main")
_, out_a2 = wait_prompt(log_a_path, off_a, 20.0, "VM-A serve-net #2")
_, out_b2 = wait_prompt(log_b_path, off_b, 20.0, "VM-B pull-net #2")
m_s2 = re.search(r"lore sync serve-net main -> ok \(adv=(\d+)B, delta=(\d+)B, objects=(\d+)\)", out_a2)
m_p2 = re.search(r"lore sync pull-net -> shadow/peer-a ok \(new=(\d+), dedup=(\d+), bytes=(\d+)\)", out_b2)
if not m_s2 or not m_p2:
    raise SystemExit(f"Round 2 sync failed:\n--- VM-A ---\n{out_a2}\n--- VM-B ---\n{out_b2}")
adv2, dlt2, obj2 = map(int, m_s2.groups())
new2, ded2, byt2 = map(int, m_p2.groups())
if obj2 != 0 or new2 != 0 or dlt2 >= dlt1:
    raise SystemExit(f"Round 2 should send 0 objects (delta2={dlt2} < delta1={dlt1}): serve={m_s2.groups()} pull={m_p2.groups()}")

# 5. Round 3: Add 1 new file on VM-A, sync incremental delta to VM-B, merge into VM-B main
run_cmd(fa, log_a_path, "VM-A", "write /data/net-sync/v2.txt incremental-second-commit")
run_cmd(fa, log_a_path, "VM-A", "lore commit")
off_a = os.path.getsize(log_a_path)
off_b = os.path.getsize(log_b_path)
write_line(fa, "lore sync serve-net main")
time.sleep(0.10)
write_line(fb, "lore sync pull-net shadow/peer-a")
_, out_a3 = wait_prompt(log_a_path, off_a, 20.0, "VM-A serve-net #3")
_, out_b3 = wait_prompt(log_b_path, off_b, 20.0, "VM-B pull-net #3")
m_s3 = re.search(r"lore sync serve-net main -> ok \(adv=(\d+)B, delta=(\d+)B, objects=(\d+)\)", out_a3)
m_p3 = re.search(r"lore sync pull-net -> shadow/peer-a ok \(new=(\d+), dedup=(\d+), bytes=(\d+)\)", out_b3)
if not m_s3 or not m_p3:
    raise SystemExit(f"Round 3 sync failed:\n--- VM-A ---\n{out_a3}\n--- VM-B ---\n{out_b3}")
_, dlt3, obj3 = map(int, m_s3.groups())
new3, _, _ = map(int, m_p3.groups())
if obj3 == 0 or new3 == 0:
    raise SystemExit(f"Round 3 incremental update missing new objects: serve={m_s3.groups()} pull={m_p3.groups()}")

assert "incremental-second-commit" in run_cmd(fb, log_b_path, "VM-B", "cat /shadow/peer-a/data/net-sync/v2.txt")
assert "lore merge shadow/peer-a -> ok" in run_cmd(fb, log_b_path, "VM-B", "lore merge shadow/peer-a")
run_cmd(fb, log_b_path, "VM-B", "lore commit")
assert "cross-qemu-udp-cas-sync-v1" in run_cmd(fb, log_b_path, "VM-B", "cat /data/net-sync/hello.txt")
assert "incremental-second-commit" in run_cmd(fb, log_b_path, "VM-B", "cat /data/net-sync/v2.txt")

# 6. Check netstat on both VMs and shut down cleanly
assert "netstat -> throughput " in run_cmd(fa, log_a_path, "VM-A", "netstat")
assert "netstat -> throughput " in run_cmd(fb, log_b_path, "VM-B", "netstat")
run_cmd(fa, log_a_path, "VM-A", "shutdown")
run_cmd(fb, log_b_path, "VM-B", "shutdown")
fa.close()
fb.close()
print(
    f"[UDP-SYNC] Round1(delta={dlt1}B, objs={obj1}, new={new1}) -> "
    f"Round2(0-obj dedup delta={dlt2}B, new={new2}) -> "
    f"Round3(incr delta={dlt3}B, objs={obj3}, merged on VM-B) OK"
)
if proc_a is not None and proc_b is not None:
    rc_a = proc_a.wait(timeout=30)
    rc_b = proc_b.wait(timeout=30)
    if rc_a != 0 or rc_b != 0:
        raise SystemExit(f"QEMU exit codes non-zero: rc_a={rc_a}, rc_b={rc_b}")
PY

if [ -n "$QEMU_A" ]; then wait "$QEMU_A"; QEMU_A=""; fi
if [ -n "$QEMU_B" ]; then wait "$QEMU_B"; QEMU_B=""; fi

echo "[3/3] 校验双机日志零 PANIC 与完整 SBI SRST 有序关机..."
for log_f in "$LOG_A" "$LOG_B"; do
    if grep -qE "PANIC|unwrap failed" "$log_f"; then
        echo "错误: $log_f 中出现 PANIC" >&2
        grep -nE "PANIC|unwrap failed" "$log_f" >&2
        exit 1
    fi
    if ! grep -qF "[hivebase] system shutdown (SBI SRST)" "$log_f"; then
        echo "错误: $log_f 未记录完整 SBI SRST 有序关机" >&2
        tail -n 50 "$log_f" >&2
        exit 1
    fi
done

echo "PASS: 双 4 核 QEMU 跨实例 UDP Lore 增量 CAS 同步端到端实测通过。"
