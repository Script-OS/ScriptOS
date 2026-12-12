//! 用户态网络工具集（`/bin/ifconfig`、`/bin/ping`、`/bin/dns`、`/bin/curl` 与增强版 `/bin/netstat`）。
//!
//! 设计纪律（契合 ScriptOS 哲学）：
//! - **零内核膨胀**：全部经 40B IPC 控制面 + 2 MiB 共享数据面区块（`NET_APP_DATA_VA = 0x4060_0000`）
//!   调用常驻受监督 `service-net`（PID 8）；
//! - **与 `app_vfs::Client` 零地址冲突**：`NET_APP_DATA_VA`（`0x4060_0000`）与 `app_fs::WORK_VA`
//!   （`0x4040_0000`）严格正交，`curl -o <path>` 可在同一进程内安全将 HTTP 响应落盘到 VFS；
//! - **全流式可管道化**：所有标准输出均经 `sos_app::write` 输出，原生支持 4 KiB 内核流式管道。

use crate::client;
use crate::cmd::{
    is_help_flag, parse_curl_args, parse_dns_args, parse_ipv4_addr, parse_ipv4_cidr,
    parse_netstat_args, parse_ping_args, vfs_err_msg, CurlArgErr, CurlCmd, DnsCmd, NetstatCmd,
    PingCmd, ARGC_MAX, CURL_HELP, DNS_HELP, IFCONFIG_HELP, NETSTAT_HELP, PING_HELP,
};
use shared::{Error, Message};
use sos_services::app_vfs::Client;
use sos_services::console::putstr;
use sos_services::endpoint::BlockLease;
use sos_services::net_protocol::{
    NetIfSnapshot, CHANNEL_SIMULATED, CHANNEL_VIRTIO, CMD_DNS, CMD_HTTP, CMD_IFCONFIG, CMD_METRICS,
    CMD_PING, CMD_SWITCH, DNS_OP_RESOLVE, DNS_SRC_CACHE, DNS_SRC_LITERAL, DNS_SRC_WIRE,
    ERR_BAD_CHANNEL, ERR_BUF_TOO_SMALL, ERR_CAP_DENIED, ERR_CONN_REFUSED, ERR_DEVICE,
    ERR_DNS_NXDOMAIN, ERR_INVALID_ARG, ERR_NET_DOWN, ERR_PROTOCOL, ERR_SUCCESS, ERR_TIMEOUT,
    ERR_UNREACHABLE, HTTP_METHOD_GET, HTTP_METHOD_HEAD, IFCFG_OP_FLUSH_ARP, IFCFG_OP_FLUSH_DNS,
    IFCFG_OP_GET, IFCFG_OP_SET_DNS, IFCFG_OP_SET_GW, IFCFG_OP_SET_IPV4, IFCFG_OP_SET_LINK,
};
use sos_services::syscall;

/// 网络工具专用 2 MiB 临时共享块映射 VA（与 `app_fs::WORK_VA = 0x4040_0000` 正交）。
const NET_APP_DATA_VA: usize = 0x4060_0000;
/// `curl` 请求元数据偏移与响应接收窗口（256 KiB，完全落在 `NET_APP_DATA_VA` 2 MiB 块内）。
const HTTP_REQ_OFF: usize = 0;
const HTTP_RESP_OFF: usize = 0x1000;
const HTTP_RESP_CAP: usize = 0x4_0000;

fn out_str(s: &str) {
    sos_app::write(s.as_bytes());
}

fn out_bytes(b: &[u8]) {
    sos_app::write(b);
}

fn out_u64(mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    sos_app::write(&buf[i..]);
}

fn out_hex_byte(b: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let pair = [HEX[(b >> 4) as usize], HEX[(b & 0x0f) as usize]];
    sos_app::write(&pair);
}

fn out_mac(mac: &[u8; 6]) {
    for (i, &b) in mac.iter().enumerate() {
        if i > 0 {
            out_str(":");
        }
        out_hex_byte(b);
    }
}

fn out_ipv4(ip: &[u8; 4]) {
    for (i, &b) in ip.iter().enumerate() {
        if i > 0 {
            out_str(".");
        }
        out_u64(u64::from(b));
    }
}

/// 将微秒延迟格式化为 `<ms>.<tenths>`（如 `1250 us -> "1.2"`，`380 us -> "0.3"`）。
fn out_rtt_ms(rtt_us: u32) {
    let ms = rtt_us / 1000;
    let tenths = (rtt_us % 1000) / 100;
    out_u64(u64::from(ms));
    out_str(".");
    out_u64(u64::from(tenths));
}

fn channel_label(ch: u32) -> &'static str {
    match ch {
        CHANNEL_VIRTIO => "virtio",
        CHANNEL_SIMULATED => "simulated",
        _ => "unknown",
    }
}

fn net_err_msg(code: u32) -> &'static str {
    match code {
        ERR_SUCCESS => "ok",
        ERR_INVALID_ARG => "invalid argument",
        ERR_BAD_CHANNEL => "unknown network channel",
        ERR_DEVICE => "network device unavailable",
        ERR_BUF_TOO_SMALL => "response buffer too small",
        ERR_CAP_DENIED => "permission denied (CAP_IPC_USE required)",
        ERR_NET_DOWN => "network link is down",
        ERR_TIMEOUT => "request timed out",
        ERR_UNREACHABLE => "destination host unreachable",
        ERR_DNS_NXDOMAIN => "name or service not known (NXDOMAIN)",
        ERR_CONN_REFUSED => "connection refused",
        ERR_PROTOCOL => "protocol error",
        _ => "service error",
    }
}

fn collect_args(out: &mut [&'static str; ARGC_MAX], tool: &str) -> Result<usize, u32> {
    let mut n = 0usize;
    for raw in (0..).map_while(sos_app::arg) {
        if n >= ARGC_MAX {
            putstr(tool);
            putstr(": too many arguments\n");
            return Err(2);
        }
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr(tool);
            putstr(": invalid utf-8 argument\n");
            return Err(2);
        };
        out[n] = s;
        n += 1;
    }
    Ok(n)
}

fn fetch_if_snapshot() -> Result<NetIfSnapshot, u32> {
    let Some(hpa) = client::alloc_block(NET_APP_DATA_VA) else {
        return Err(ERR_BUF_TOO_SMALL);
    };
    let snap_size = core::mem::size_of::<NetIfSnapshot>();
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_IFCONFIG;
    msg.payload[1] = IFCFG_OP_GET;
    msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
    msg.payload[20..24].copy_from_slice(&0u32.to_le_bytes());
    msg.payload[24..28].copy_from_slice(&(snap_size as u32).to_le_bytes());
    let Ok(net_pid) = client::send_to_net(msg) else {
        client::free_block(hpa);
        return Err(ERR_DEVICE);
    };
    let rep = client::wait_reply(net_pid, CMD_IFCONFIG);
    let err = client::vu32(&rep, 4);
    if err != ERR_SUCCESS {
        client::free_block(hpa);
        return Err(err);
    }
    let mut raw = [0u8; core::mem::size_of::<NetIfSnapshot>()];
    for (i, slot) in raw.iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((NET_APP_DATA_VA + i) as *const u8) };
    }
    client::free_block(hpa);
    // SAFETY: `NetIfSnapshot` 为 `#[repr(C)]` 纯标量/字节数组 POD 结构，任意位模式合法且尺寸精确相等。
    Ok(unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const NetIfSnapshot) })
}

fn ifconfig_scalar_op(sub_op: u8, arg_byte: u8, ip: [u8; 4]) -> Result<(), u32> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_IFCONFIG;
    msg.payload[1] = sub_op;
    msg.payload[2] = arg_byte;
    msg.payload[16..20].copy_from_slice(&ip);
    let Ok(net_pid) = client::send_to_net(msg) else {
        return Err(ERR_DEVICE);
    };
    let rep = client::wait_reply(net_pid, CMD_IFCONFIG);
    let err = client::vu32(&rep, 4);
    if err == ERR_SUCCESS {
        Ok(())
    } else {
        Err(err)
    }
}

struct DnsReply {
    ip: [u8; 4],
    ttl_secs: u32,
    rtt_us: u32,
    source: u8,
}

fn rpc_resolve_dns(host: &str, override_srv: [u8; 4], timeout_ms: u32) -> Result<DnsReply, u32> {
    if let Some(ip) = parse_ipv4_addr(host) {
        return Ok(DnsReply {
            ip,
            ttl_secs: 0,
            rtt_us: 0,
            source: DNS_SRC_LITERAL,
        });
    }
    let hb = host.as_bytes();
    if hb.is_empty() || hb.len() > 127 {
        return Err(ERR_INVALID_ARG);
    }
    let Some(hpa) = client::alloc_block(NET_APP_DATA_VA) else {
        return Err(ERR_BUF_TOO_SMALL);
    };
    for (i, &b) in hb.iter().enumerate() {
        unsafe { core::ptr::write_volatile((NET_APP_DATA_VA + i) as *mut u8, b) };
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_DNS;
    msg.payload[1] = DNS_OP_RESOLVE;
    msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
    msg.payload[12..16].copy_from_slice(&0u32.to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(hb.len() as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&override_srv);
    msg.payload[24..28].copy_from_slice(&timeout_ms.to_le_bytes());
    let Ok(net_pid) = client::send_to_net(msg) else {
        client::free_block(hpa);
        return Err(ERR_DEVICE);
    };
    let rep = client::wait_reply(net_pid, CMD_DNS);
    client::free_block(hpa);
    let err = client::vu32(&rep, 4);
    if err != ERR_SUCCESS {
        return Err(err);
    }
    Ok(DnsReply {
        ip: [rep.payload[8], rep.payload[9], rep.payload[10], rep.payload[11]],
        ttl_secs: client::vu32(&rep, 12),
        rtt_us: client::vu32(&rep, 16),
        source: rep.payload[20],
    })
}

fn print_if_overview(snap: &NetIfSnapshot) {
    out_str("eth0: flags=");
    out_str(if snap.link_up != 0 { "UP" } else { "DOWN" });
    out_str(" channel=");
    out_str(channel_label(snap.active_channel));
    out_str(" mtu ");
    out_u64(u64::from(snap.mtu));
    out_str("\n      ether ");
    out_mac(&snap.mac);
    out_str("\n      inet ");
    out_ipv4(&snap.ipv4);
    out_str("/");
    out_u64(u64::from(snap.prefix_len));
    out_str("  gw ");
    out_ipv4(&snap.gateway);
    out_str("  dns ");
    out_ipv4(&snap.dns_server);
    out_str("\n      RX frames ");
    out_u64(snap.rx_frames);
    out_str("  bytes ");
    out_u64(snap.rx_bytes);
    out_str("  throughput ");
    out_u64(snap.throughput_bps);
    out_str(" bps\n      TX frames ");
    out_u64(snap.tx_frames);
    out_str("  bytes ");
    out_u64(snap.tx_bytes);
    out_str("  drops ");
    out_u64(u64::from(snap.drops));
    out_str("\n      cache arp=");
    out_u64(u64::from(snap.arp_count));
    out_str("  dns=");
    out_u64(u64::from(snap.dns_count));
    out_str("\n");
}

fn print_arp_table(snap: &NetIfSnapshot) {
    if snap.arp_count == 0 {
        out_str("(arp cache empty)\n");
        return;
    }
    for e in &snap.arp_entries[..usize::from(snap.arp_count)] {
        if e.valid != 0 {
            out_ipv4(&e.ip);
            out_str(" -> ");
            out_mac(&e.mac);
            out_str(" dev eth0\n");
        }
    }
}

fn print_dns_table(snap: &NetIfSnapshot) {
    if snap.dns_count == 0 {
        out_str("(dns cache empty)\n");
        return;
    }
    for e in &snap.dns_entries[..usize::from(snap.dns_count)] {
        if e.valid != 0 {
            let nlen = usize::from(e.name_len).min(e.name.len());
            out_bytes(&e.name[..nlen]);
            out_str(" -> ");
            out_ipv4(&e.ip);
            out_str(" (ttl=");
            out_u64(u64::from(e.ttl_secs));
            out_str("s)\n");
        }
    }
}

fn report_net_err(tool: &str, code: u32) -> u32 {
    putstr(tool);
    putstr(": ");
    putstr(net_err_msg(code));
    putstr("\n");
    1
}

// ---------------------------------------------------------------------------
// 1. /bin/ifconfig
// ---------------------------------------------------------------------------

pub fn ifconfig() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let argc = match collect_args(&mut argv, "ifconfig") {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let mut args = &argv[..argc];
    if args.len() == 1 && is_help_flag(args[0]) {
        out_str(IFCONFIG_HELP);
        return 0;
    }
    if !args.is_empty() && args[0] == "eth0" {
        args = &args[1..];
    }

    match args {
        [] | ["status"] => match fetch_if_snapshot() {
            Ok(snap) => {
                print_if_overview(&snap);
                0
            }
            Err(code) => report_net_err("ifconfig", code),
        },
        ["up"] => match ifconfig_scalar_op(IFCFG_OP_SET_LINK, 1, [0; 4]) {
            Ok(()) => {
                out_str("ifconfig: eth0 link up\n");
                0
            }
            Err(code) => report_net_err("ifconfig", code),
        },
        ["down"] => match ifconfig_scalar_op(IFCFG_OP_SET_LINK, 0, [0; 4]) {
            Ok(()) => {
                out_str("ifconfig: eth0 link down\n");
                0
            }
            Err(code) => report_net_err("ifconfig", code),
        },
        ["inet" | "ip", cidr] | [cidr] if cidr.contains('/') => {
            let Some((ip, prefix)) = parse_ipv4_cidr(cidr) else {
                putstr("ifconfig: invalid IPv4 CIDR (expected <ip>/<0..32>)\n");
                return 2;
            };
            match ifconfig_scalar_op(IFCFG_OP_SET_IPV4, prefix, ip) {
                Ok(()) => {
                    out_str("ifconfig: eth0 inet ");
                    out_ipv4(&ip);
                    out_str("/");
                    out_u64(u64::from(prefix));
                    out_str("\n");
                    0
                }
                Err(code) => report_net_err("ifconfig", code),
            }
        }
        ["gw" | "gateway", ip_str] => {
            let Some(gw) = parse_ipv4_addr(ip_str) else {
                putstr("ifconfig: invalid gateway IPv4 address\n");
                return 2;
            };
            match ifconfig_scalar_op(IFCFG_OP_SET_GW, 0, gw) {
                Ok(()) => {
                    out_str("ifconfig: gateway ");
                    out_ipv4(&gw);
                    out_str("\n");
                    0
                }
                Err(code) => report_net_err("ifconfig", code),
            }
        }
        ["dns", ip_str] => {
            let Some(dns) = parse_ipv4_addr(ip_str) else {
                putstr("ifconfig: invalid DNS server IPv4 address\n");
                return 2;
            };
            match ifconfig_scalar_op(IFCFG_OP_SET_DNS, 0, dns) {
                Ok(()) => {
                    out_str("ifconfig: dns ");
                    out_ipv4(&dns);
                    out_str("\n");
                    0
                }
                Err(code) => report_net_err("ifconfig", code),
            }
        }
        ["chan" | "channel", ch_name] => {
            let target = match *ch_name {
                "virtio" => CHANNEL_VIRTIO,
                "simulated" | "sim" => CHANNEL_SIMULATED,
                _ => {
                    putstr("ifconfig: channel must be 'virtio' or 'simulated'\n");
                    return 2;
                }
            };
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_SWITCH;
            msg.payload[4..8].copy_from_slice(&target.to_le_bytes());
            let Ok(net_pid) = client::send_to_net(msg) else {
                return report_net_err("ifconfig", ERR_DEVICE);
            };
            let rep = client::wait_reply(net_pid, CMD_SWITCH);
            let err = client::vu32(&rep, 4);
            if err != ERR_SUCCESS {
                return report_net_err("ifconfig", err);
            }
            out_str("ifconfig: channel -> ");
            out_str(channel_label(target));
            out_str("\n");
            0
        }
        ["arp"] => match fetch_if_snapshot() {
            Ok(snap) => {
                print_arp_table(&snap);
                0
            }
            Err(code) => report_net_err("ifconfig", code),
        },
        ["arp", "flush"] => match ifconfig_scalar_op(IFCFG_OP_FLUSH_ARP, 0, [0; 4]) {
            Ok(()) => {
                out_str("ifconfig: arp cache flushed\n");
                0
            }
            Err(code) => report_net_err("ifconfig", code),
        },
        _ => {
            putstr("ifconfig: invalid arguments (run 'ifconfig --help' for usage)\n");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// 2. /bin/dns
// ---------------------------------------------------------------------------

pub fn dns() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let argc = match collect_args(&mut argv, "dns") {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let cmd = match parse_dns_args(&argv[..argc]) {
        Ok(c) => c,
        Err(()) => {
            putstr("dns: invalid arguments (run 'dns --help' for usage)\n");
            return 2;
        }
    };

    match cmd {
        DnsCmd::Help => {
            out_str(DNS_HELP);
            0
        }
        DnsCmd::Cache => match fetch_if_snapshot() {
            Ok(snap) => {
                print_dns_table(&snap);
                0
            }
            Err(code) => report_net_err("dns", code),
        },
        DnsCmd::Flush => match ifconfig_scalar_op(IFCFG_OP_FLUSH_DNS, 0, [0; 4]) {
            Ok(()) => {
                out_str("dns: cache flushed\n");
                0
            }
            Err(code) => report_net_err("dns", code),
        },
        DnsCmd::ServerGet => match fetch_if_snapshot() {
            Ok(snap) => {
                out_str("dns server: ");
                out_ipv4(&snap.dns_server);
                out_str("\n");
                0
            }
            Err(code) => report_net_err("dns", code),
        },
        DnsCmd::ServerSet(ip) => match ifconfig_scalar_op(IFCFG_OP_SET_DNS, 0, ip) {
            Ok(()) => {
                out_str("dns server -> ");
                out_ipv4(&ip);
                out_str("\n");
                0
            }
            Err(code) => report_net_err("dns", code),
        },
        DnsCmd::Resolve { host, server } => match rpc_resolve_dns(host, server, 1500) {
            Ok(res) => {
                let src_label = match res.source {
                    DNS_SRC_LITERAL => "literal",
                    DNS_SRC_CACHE => "cache",
                    DNS_SRC_WIRE => "wire",
                    _ => "unknown",
                };
                out_str(host);
                out_str(" -> ");
                out_ipv4(&res.ip);
                out_str(" (ttl=");
                out_u64(u64::from(res.ttl_secs));
                out_str("s, src=");
                out_str(src_label);
                out_str(", time=");
                out_rtt_ms(res.rtt_us);
                out_str("ms)\n");
                0
            }
            Err(code) => {
                putstr("dns: ");
                putstr(host);
                putstr(": ");
                putstr(net_err_msg(code));
                putstr("\n");
                1
            }
        },
    }
}

// ---------------------------------------------------------------------------
// 3. /bin/ping
// ---------------------------------------------------------------------------

fn check_ctrl_c() -> bool {
    if sos_app::is_stdout_captured() {
        return false;
    }
    while let (Error::Success, ch) = syscall::getchar() {
        if ch == 0x03 {
            return true;
        }
    }
    false
}

pub fn ping() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let argc = match collect_args(&mut argv, "ping") {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let opts = match parse_ping_args(&argv[..argc]) {
        Ok(PingCmd::Help) => {
            out_str(PING_HELP);
            return 0;
        }
        Ok(PingCmd::Run(o)) => o,
        Err(()) => {
            putstr("ping: usage: ping [-c count] [-W timeout_ms] [-s bytes] <host|ipv4>\n");
            return 2;
        }
    };

    let dst_ip = match rpc_resolve_dns(opts.target, [0, 0, 0, 0], opts.timeout_ms) {
        Ok(res) => res.ip,
        Err(code) => {
            putstr("ping: ");
            putstr(opts.target);
            putstr(": ");
            putstr(net_err_msg(code));
            putstr("\n");
            return 1;
        }
    };

    out_str("PING ");
    out_str(opts.target);
    out_str(" (");
    out_ipv4(&dst_ip);
    out_str("): ");
    out_u64(opts.payload_len as u64);
    out_str(" data bytes\n");

    let ident = ((sos_app::monotonic_ticks() as u16) ^ 0x534f) | 1;
    let mut tx_count = 0u32;
    let mut rx_count = 0u32;
    let mut min_us = u32::MAX;
    let mut max_us = 0u32;
    let mut sum_us = 0u64;
    let mut interrupted = false;

    for seq in 1..=opts.count {
        if check_ctrl_c() {
            interrupted = true;
            break;
        }
        tx_count += 1;
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_PING;
        msg.payload[4..8].copy_from_slice(&dst_ip);
        msg.payload[8..10].copy_from_slice(&ident.to_le_bytes());
        msg.payload[10..12].copy_from_slice(&seq.to_le_bytes());
        msg.payload[12..16].copy_from_slice(&opts.timeout_ms.to_le_bytes());
        msg.payload[16..20].copy_from_slice(&(opts.payload_len as u32).to_le_bytes());
        let Ok(net_pid) = client::send_to_net(msg) else {
            return report_net_err("ping", ERR_DEVICE);
        };
        let rep = client::wait_reply(net_pid, CMD_PING);
        let err = client::vu32(&rep, 4);
        match err {
            ERR_SUCCESS => {
                let rtt_us = client::vu32(&rep, 8);
                let ttl = rep.payload[12];
                let reply_bytes = u16::from_le_bytes([rep.payload[13], rep.payload[14]]);
                let src_ip = [
                    rep.payload[16],
                    rep.payload[17],
                    rep.payload[18],
                    rep.payload[19],
                ];
                rx_count += 1;
                min_us = min_us.min(rtt_us);
                max_us = max_us.max(rtt_us);
                sum_us += u64::from(rtt_us);

                out_u64(u64::from(reply_bytes));
                out_str(" bytes from ");
                out_ipv4(&src_ip);
                out_str(": icmp_seq=");
                out_u64(u64::from(seq));
                out_str(" ttl=");
                out_u64(u64::from(ttl));
                out_str(" time=");
                out_rtt_ms(rtt_us);
                out_str(" ms\n");
            }
            ERR_NET_DOWN | ERR_CAP_DENIED => {
                return report_net_err("ping", err);
            }
            ERR_TIMEOUT => {
                out_str("Request timeout for icmp_seq ");
                out_u64(u64::from(seq));
                out_str("\n");
            }
            other => {
                out_str("From ");
                out_ipv4(&dst_ip);
                out_str(" icmp_seq=");
                out_u64(u64::from(seq));
                out_str(" ");
                out_str(net_err_msg(other));
                out_str("\n");
            }
        }

        if seq < opts.count {
            for _ in 0..5 {
                if check_ctrl_c() {
                    interrupted = true;
                    break;
                }
                syscall::yield_wait(100_000);
            }
            if interrupted {
                break;
            }
        }
    }

    let loss = if tx_count == 0 {
        0
    } else {
        ((tx_count - rx_count) * 100) / tx_count
    };
    out_str("--- ");
    out_str(opts.target);
    out_str(" ping statistics ---\n");
    out_u64(u64::from(tx_count));
    out_str(" packets transmitted, ");
    out_u64(u64::from(rx_count));
    out_str(" packets received, ");
    out_u64(u64::from(loss));
    out_str("% packet loss\n");
    if rx_count > 0 {
        let avg_us = (sum_us / u64::from(rx_count)) as u32;
        out_str("rtt min/avg/max = ");
        out_rtt_ms(min_us);
        out_str("/");
        out_rtt_ms(avg_us);
        out_str("/");
        out_rtt_ms(max_us);
        out_str(" ms\n");
    }

    if interrupted {
        130
    } else if rx_count > 0 {
        0
    } else {
        1
    }
}

// ---------------------------------------------------------------------------
// 4. /bin/curl
// ---------------------------------------------------------------------------

pub fn curl() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let argc = match collect_args(&mut argv, "curl") {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let opts = match parse_curl_args(&argv[..argc]) {
        Ok(CurlCmd::Help) => {
            out_str(CURL_HELP);
            return 0;
        }
        Ok(CurlCmd::Run(o)) => o,
        Err(CurlArgErr::UnsupportedHttps) => {
            putstr("curl: https:// is not enabled in MVP (use http://)\n");
            return 2;
        }
        Err(CurlArgErr::InvalidUrl) => {
            putstr("curl: invalid URL (expected http://host[:port][/path])\n");
            return 2;
        }
        Err(CurlArgErr::Usage) => {
            putstr("curl: usage: curl [-s] [-i] [-I] [-f] [-m ms] [-o path] <http://url>\n");
            return 2;
        }
    };

    let hb = opts.url.host.as_bytes();
    let pb = opts.url.path.as_bytes();
    let req_len = hb.len() + 1 + pb.len();
    if req_len > 512 {
        putstr("curl: URL host/path too long\n");
        return 2;
    }

    let Some(hpa) = client::alloc_block(NET_APP_DATA_VA) else {
        putstr("curl: out of 2MiB data-plane blocks\n");
        return 1;
    };

    for (i, &b) in hb.iter().enumerate() {
        unsafe { core::ptr::write_volatile((NET_APP_DATA_VA + HTTP_REQ_OFF + i) as *mut u8, b) };
    }
    unsafe {
        core::ptr::write_volatile((NET_APP_DATA_VA + HTTP_REQ_OFF + hb.len()) as *mut u8, 0);
    }
    for (i, &b) in pb.iter().enumerate() {
        unsafe {
            core::ptr::write_volatile(
                (NET_APP_DATA_VA + HTTP_REQ_OFF + hb.len() + 1 + i) as *mut u8,
                b,
            );
        }
    }

    let timeout_div10 = ((opts.timeout_ms / 10).clamp(10, u32::from(u16::MAX))) as u16;
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_HTTP;
    msg.payload[1] = if opts.head_only {
        HTTP_METHOD_HEAD
    } else {
        HTTP_METHOD_GET
    };
    msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(HTTP_REQ_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(req_len as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(HTTP_RESP_OFF as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&(HTTP_RESP_CAP as u32).to_le_bytes());
    msg.payload[28..30].copy_from_slice(&opts.url.port.to_le_bytes());
    msg.payload[30..32].copy_from_slice(&timeout_div10.to_le_bytes());

    let Ok(net_pid) = client::send_to_net(msg) else {
        client::free_block(hpa);
        return report_net_err("curl", ERR_DEVICE);
    };
    let rep = client::wait_reply(net_pid, CMD_HTTP);
    let err = client::vu32(&rep, 4);
    if err != ERR_SUCCESS {
        client::free_block(hpa);
        return report_net_err("curl", err);
    }

    let status_code = client::vu32(&rep, 8) as u16;
    let header_len = (client::vu32(&rep, 12) as usize).min(HTTP_RESP_CAP);
    let body_len = (client::vu32(&rep, 16) as usize).min(HTTP_RESP_CAP.saturating_sub(header_len));

    if opts.fail_on_error && status_code >= 400 {
        client::free_block(hpa);
        if !opts.silent {
            putstr("curl: (22) HTTP error ");
            let mut db = [0u8; 20];
            let s = sos_services::console::decimal_bytes(usize::from(status_code), &mut db);
            if let Ok(txt) = core::str::from_utf8(s) {
                putstr(txt);
            }
            putstr("\n");
        }
        return 22;
    }

    let (slice_off, slice_len) = if opts.head_only {
        (0usize, header_len)
    } else if opts.include_headers {
        (0usize, header_len + body_len)
    } else {
        (header_len, body_len)
    };

    // SAFETY: `HTTP_RESP_OFF + slice_off + slice_len <= HTTP_RESP_OFF + HTTP_RESP_CAP < 2 MiB`，
    // 且 `service-net` 已完成写入并解除自身映射，当前进程在 `free_block` 前只读独占访问。
    let out_slice = unsafe {
        core::slice::from_raw_parts(
            (NET_APP_DATA_VA + HTTP_RESP_OFF + slice_off) as *const u8,
            slice_len,
        )
    };

    if let Some(dest) = opts.out_path {
        let write_res = Client::new().write(dest.as_bytes(), out_slice);
        client::free_block(hpa);
        match write_res {
            Ok(written) => {
                if !opts.silent {
                    out_str("curl: HTTP ");
                    out_u64(u64::from(status_code));
                    out_str(" -> ");
                    out_str(dest);
                    out_str(" (");
                    out_u64(written as u64);
                    out_str(" bytes)\n");
                }
                0
            }
            Err(vfs_err) => {
                putstr("curl: ");
                putstr(dest);
                putstr(": ");
                putstr(vfs_err_msg(vfs_err));
                putstr("\n");
                1
            }
        }
    } else {
        let mut off = 0usize;
        while off < out_slice.len() {
            if sos_app::is_stdout_broken_pipe() {
                break;
            }
            let take = (out_slice.len() - off).min(2048);
            sos_app::write(&out_slice[off..off + take]);
            off += take;
        }
        client::free_block(hpa);
        0
    }
}

// ---------------------------------------------------------------------------
// 5. /bin/netstat (compact legacy line + `-a`/`-i` full protocol telemetry)
// ---------------------------------------------------------------------------

pub fn netstat() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let argc = match collect_args(&mut argv, "netstat") {
        Ok(n) => n,
        Err(rc) => return rc,
    };
    let mode = match parse_netstat_args(&argv[..argc]) {
        Ok(m) => m,
        Err(()) => {
            putstr("netstat: usage: netstat [-a|-i|-h|--help]\n");
            return 2;
        }
    };

    match mode {
        NetstatCmd::Help => {
            out_str(NETSTAT_HELP);
            0
        }
        NetstatCmd::Compact => {
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_METRICS;
            let Ok(net_pid) = client::send_to_net(msg) else {
                out_str("netstat -> not running\n");
                return 0;
            };
            let reply = client::wait_reply(net_pid, CMD_METRICS);
            let err = client::vu32(&reply, 4);
            let bps = client::vu64(&reply, 8);
            if err == 0 {
                out_str("netstat -> throughput ");
                out_u64(bps);
                out_str(" bps\n");
            } else {
                out_str("netstat -> err ");
                out_u64(u64::from(err));
                out_str("\n");
            }
            0
        }
        NetstatCmd::Full => match fetch_if_snapshot() {
            Ok(snap) => {
                print_if_overview(&snap);
                out_str("      proto icmp_tx=");
                out_u64(u64::from(snap.icmp_tx));
                out_str(" icmp_rx=");
                out_u64(u64::from(snap.icmp_rx));
                out_str(" arp_hit=");
                out_u64(u64::from(snap.arp_hits));
                out_str(" arp_miss=");
                out_u64(u64::from(snap.arp_misses));
                out_str(" dns_q=");
                out_u64(u64::from(snap.dns_queries));
                out_str(" tcp_conn=");
                out_u64(u64::from(snap.tcp_conns));
                out_str("\nARP Table:\n  ");
                if snap.arp_count == 0 {
                    out_str("(empty)\n");
                } else {
                    for (idx, e) in snap.arp_entries[..usize::from(snap.arp_count)]
                        .iter()
                        .enumerate()
                    {
                        if idx > 0 {
                            out_str("  ");
                        }
                        out_ipv4(&e.ip);
                        out_str(" -> ");
                        out_mac(&e.mac);
                        out_str("\n");
                    }
                }
                out_str("DNS Cache:\n  ");
                if snap.dns_count == 0 {
                    out_str("(empty)\n");
                } else {
                    for (idx, e) in snap.dns_entries[..usize::from(snap.dns_count)]
                        .iter()
                        .enumerate()
                    {
                        if idx > 0 {
                            out_str("  ");
                        }
                        let nlen = usize::from(e.name_len).min(e.name.len());
                        out_bytes(&e.name[..nlen]);
                        out_str(" -> ");
                        out_ipv4(&e.ip);
                        out_str(" (ttl=");
                        out_u64(u64::from(e.ttl_secs));
                        out_str("s)\n");
                    }
                }
                0
            }
            Err(code) => report_net_err("netstat", code),
        },
    }
}
