#!/usr/bin/env python3
"""ScriptOS Task H 宿主 echo helper（net_echo.py，D16）。

QEMU `-netdev socket,listen=:18001` 后端对端：QEMU 监听、本 helper 主动
连接（连接失败循环重试——对 helper 启动顺序宽容）。连接阶段超时仅用于
connect；数据阶段禁止超时（空闲超时关闭连接会触发重连循环——QEMU socket
后端每 accept 新连接即关闭旧连接，连接反复拍断并可能丢帧，实测踩坑）。

流格式（QEMU 11.0.3 net/socket.c 行级实证 + helper hex 日志复核）：
socket 后端 TX/RX 均为 **[4B 大端长度前缀][包体]** 成帧
（net_socket_receive：`htonl(size)` 前缀 + iov；net_socket_send：
net_fill_rstate 按同构前缀解析——**RX 方向同样要求长度前缀**，回显纯帧
字节会被首 4 字节误读为巨型长度、永不完整、零帧交付——实测踩坑）。
本 helper 读 4B 长度 → 读该长度字节 → **原包回显**（长度前缀 + 帧字节，
sendall；字节内容不变、帧序不变）。QEMU RX 侧解析出 1024B 包后由
virtio-net 加回 10B guest hdr 写入 RX 描述符（驱动侧剥 10B 取帧——
byte-exact 闭环）。

帧间 sleep（FRAME_GAP_S）使 QEMU 主循环 poll 周期内在间隔内读走上一个
回显包 → 每 recv 恰一包（防跨包拼接/半包撕裂）。若实测仍有撕裂（RX 包长
≠ 1024 的证据），升级路径 = 驱动/服务侧流重组（802.3 长度字段切帧）——
见 PLAN Task H 实现记录。

日志：一行一帧（计数 + 字节数 + 帧头 16B hex，纯 ASCII），写入 stderr
（run.sh 重定向到 target/net-echo.log）。
"""
import socket
import struct
import sys
import time

HOST = "127.0.0.1"
PORT = 18001
FRAME_GAP_S = 0.060  # 60ms：QEMU 每 recv 一包的确定性间隔


def recv_exact(conn, n):
    """读满 n 字节；连接关闭/出错 → None。"""
    buf = b""
    while len(buf) < n:
        try:
            chunk = conn.recv(n - len(buf))
        except OSError:
            return None
        if not chunk:
            return None
        buf += chunk
    return buf


def serve(conn) -> int:
    """按 [4B 大端长度][包体] 读包、原包回显；返回回显包数。"""
    frames = 0
    while True:
        head = recv_exact(conn, 4)
        if head is None:
            break
        (plen,) = struct.unpack(">I", head)
        if plen == 0 or plen > 65536:
            print(f"net-echo: bad length {plen} — closing", file=sys.stderr, flush=True)
            break
        body = recv_exact(conn, plen)
        if body is None:
            break
        conn.sendall(head + body)
        frames += 1
        print(
            f"net-echo: frame {frames} echoed ({plen} bytes, head "
            + "".join(f"{b:02x}" for b in body[:16]) + ")",
            file=sys.stderr,
            flush=True,
        )
        time.sleep(FRAME_GAP_S)
    return frames


def main() -> int:
    total = 0
    conns = 0
    while True:
        try:
            sock = socket.create_connection((HOST, PORT), timeout=5.0)
        except OSError as e:
            print(f"net-echo: connect to {HOST}:{PORT} failed ({e}) — retry in 1s", file=sys.stderr, flush=True)
            time.sleep(1.0)
            continue
        # 连接阶段超时仅用于 connect；数据阶段禁止超时（见模块头）
        sock.settimeout(None)
        conns += 1
        print(f"net-echo: connected to QEMU socket backend ({HOST}:{PORT}), [4B len][frame] framing, gap {FRAME_GAP_S}s", file=sys.stderr, flush=True)
        try:
            total += serve(sock)
        finally:
            sock.close()
        print(f"net-echo: connection {conns} closed (total frames {total})", file=sys.stderr, flush=True)


if __name__ == "__main__":
    sys.exit(main())
