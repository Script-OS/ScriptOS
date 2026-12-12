//! 纯 `no_std` 零堆分配微协议引擎（Ethernet II / ARP / IPv4 / ICMP / UDP-DNS / 单流 TCP + HTTP/1.x）。
//!
//! 契合 ScriptOS 设计哲学：
//! - **零内核膨胀**：完整运行在 VU 用户态 `service-net`（以及 `SimulatedChannel` 内置虚拟对端）中，
//!   `sos-kernel` 零网络代码、零新增 syscall；
//! - **零堆分配、有界状态**：固定容量 ARP 缓存（8 项）、DNS 缓存（8 项）、单活动 TCP 客户端流与有界
//!   压缩指针跳转（`<= 16` 跳），彻底杜绝畸形报文导致的内存放大或死循环；
//! - **渠道无关**：仅依赖 L2 以太网帧收发回调与注入时钟 `fn() -> u64`，在真实 `VirtioChannel` DMA
//!   与 `SimulatedChannel` 虚拟网关对端上共享完全一致的线协议状态机。

use crate::channel::TICKS_PER_SEC;

pub const ETH_HDR_LEN: usize = 14;
pub const ETH_BROADCAST: [u8; 6] = [0xff; 6];
pub const ETHERTYPE_IPV4: u16 = 0x0800;
pub const ETHERTYPE_ARP: u16 = 0x0806;

pub const ARP_OP_REQUEST: u16 = 1;
pub const ARP_OP_REPLY: u16 = 2;
pub const ARP_PKT_LEN: usize = 28;

pub const IPV4_HDR_LEN: usize = 20;
pub const IPV4_PROTO_ICMP: u8 = 1;
pub const IPV4_PROTO_TCP: u8 = 6;
pub const IPV4_PROTO_UDP: u8 = 17;

pub const ICMP_ECHO_REPLY: u8 = 0;
pub const ICMP_ECHO_REQUEST: u8 = 8;

pub const UDP_HDR_LEN: usize = 8;
pub const DNS_PORT: u16 = 53;

pub const TCP_HDR_MIN_LEN: usize = 20;
pub const TCP_FIN: u8 = 0x01;
pub const TCP_SYN: u8 = 0x02;
pub const TCP_RST: u8 = 0x04;
pub const TCP_PSH: u8 = 0x08;
pub const TCP_ACK: u8 = 0x10;

pub const ARP_CACHE_CAP: usize = 8;
pub const DNS_CACHE_CAP: usize = 8;
pub const DNS_NAME_MAX: usize = 48;
pub const MAX_FRAME_BYTES: usize = 1536;

pub const DEFAULT_GUEST_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x0f];
pub const DEFAULT_GUEST_IPV4: [u8; 4] = [10, 0, 2, 15];
pub const DEFAULT_PREFIX_LEN: u8 = 24;
pub const DEFAULT_GATEWAY_IPV4: [u8; 4] = [10, 0, 2, 2];
pub const DEFAULT_DNS_IPV4: [u8; 4] = [10, 0, 2, 3];
pub const DEFAULT_EXAMPLE_IPV4: [u8; 4] = [10, 0, 2, 100];

/// 微协议栈结构化错误码（与 `sos_services::net_protocol::ERR_*` 一一映射）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackError {
    InvalidArg,
    DeviceError,
    BufferTooSmall,
    NetDown,
    Timeout,
    Unreachable,
    DnsNxDomain,
    ConnRefused,
    Protocol,
}

/// 网卡与 IPv4 路由配置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetConfig {
    pub mac: [u8; 6],
    pub ipv4: [u8; 4],
    pub prefix_len: u8,
    pub gateway: [u8; 4],
    pub dns_server: [u8; 4],
    pub mtu: u16,
    pub link_up: bool,
}

impl NetConfig {
    pub const DEFAULT: Self = Self {
        mac: DEFAULT_GUEST_MAC,
        ipv4: DEFAULT_GUEST_IPV4,
        prefix_len: DEFAULT_PREFIX_LEN,
        gateway: DEFAULT_GATEWAY_IPV4,
        dns_server: DEFAULT_DNS_IPV4,
        mtu: 1500,
        link_up: true,
    };

    pub const fn netmask(&self) -> u32 {
        if self.prefix_len == 0 {
            0
        } else if self.prefix_len >= 32 {
            u32::MAX
        } else {
            u32::MAX << (32 - self.prefix_len)
        }
    }

    pub fn is_loopback_or_self(&self, ip: [u8; 4]) -> bool {
        ip[0] == 127 || ip == self.ipv4
    }

    pub fn same_subnet(&self, a: [u8; 4], b: [u8; 4]) -> bool {
        let mask = self.netmask();
        (u32::from_be_bytes(a) & mask) == (u32::from_be_bytes(b) & mask)
    }

    /// 计算发往 `dst` 所需的二层下一跳 IPv4 地址。
    pub fn next_hop(&self, dst: [u8; 4]) -> Option<[u8; 4]> {
        if dst == [0, 0, 0, 0] {
            return None;
        }
        if dst == [255, 255, 255, 255] || self.same_subnet(self.ipv4, dst) {
            Some(dst)
        } else if self.gateway != [0, 0, 0, 0] {
            Some(self.gateway)
        } else {
            None
        }
    }
}

/// 解析点分十进制 IPv4 字面量（如 `b"10.0.2.15"`）。
pub fn parse_ipv4_literal(s: &[u8]) -> Option<[u8; 4]> {
    if s.is_empty() || s.len() > 15 {
        return None;
    }
    let mut out = [0u8; 4];
    let mut part = 0usize;
    let mut acc = 0u16;
    let mut digits = 0usize;
    for &b in s {
        if b == b'.' {
            if digits == 0 || part >= 3 {
                return None;
            }
            out[part] = u8::try_from(acc).ok()?;
            part += 1;
            acc = 0;
            digits = 0;
        } else if b.is_ascii_digit() {
            if digits > 0 && acc == 0 {
                // 拒绝前导零歧义（如 `01`）
                return None;
            }
            acc = acc * 10 + u16::from(b - b'0');
            if acc > 255 {
                return None;
            }
            digits += 1;
        } else {
            return None;
        }
    }
    if part != 3 || digits == 0 {
        return None;
    }
    out[3] = u8::try_from(acc).ok()?;
    Some(out)
}

/// 解析 `A.B.C.D/prefix` 或裸 `A.B.C.D`（默认 `/24`）。
pub fn parse_cidr_v4(s: &[u8]) -> Option<([u8; 4], u8)> {
    if let Some(slash) = s.iter().position(|&b| b == b'/') {
        let ip = parse_ipv4_literal(&s[..slash])?;
        let pfx_bytes = &s[slash + 1..];
        if pfx_bytes.is_empty() || pfx_bytes.len() > 2 {
            return None;
        }
        let mut pfx = 0u8;
        for &b in pfx_bytes {
            if !b.is_ascii_digit() {
                return None;
            }
            pfx = pfx.checked_mul(10)?.checked_add(b - b'0')?;
        }
        if pfx > 32 {
            return None;
        }
        Some((ip, pfx))
    } else {
        let ip = parse_ipv4_literal(s)?;
        Some((ip, 24))
    }
}

/// 格式化 IPv4 地址至 `out`，返回写入字节数（最长 15B）。
pub fn format_ipv4(ip: [u8; 4], out: &mut [u8]) -> usize {
    let mut pos = 0usize;
    for (idx, &octet) in ip.iter().enumerate() {
        if idx > 0 && pos < out.len() {
            out[pos] = b'.';
            pos += 1;
        }
        pos += write_u32_dec(u32::from(octet), &mut out[pos..]);
    }
    pos
}

/// 格式化 6 字节 MAC 地址为 `xx:xx:xx:xx:xx:xx`（17B）。
pub fn format_mac(mac: [u8; 6], out: &mut [u8]) -> usize {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    if out.len() < 17 {
        return 0;
    }
    let mut pos = 0usize;
    for (idx, &b) in mac.iter().enumerate() {
        if idx > 0 {
            out[pos] = b':';
            pos += 1;
        }
        out[pos] = HEX[(b >> 4) as usize];
        out[pos + 1] = HEX[(b & 0x0f) as usize];
        pos += 2;
    }
    pos
}

fn write_u32_dec(mut n: u32, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 10];
    let mut i = 10usize;
    loop {
        i -= 1;
        tmp[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let digits = &tmp[i..];
    let ncopy = digits.len().min(out.len());
    out[..ncopy].copy_from_slice(&digits[..ncopy]);
    ncopy
}

/// RFC 1071 16-bit 一补数校验和。
pub fn internet_checksum(chunks: &[&[u8]]) -> u16 {
    let mut sum = 0u32;
    let mut carry_byte: Option<u8> = None;
    for chunk in chunks {
        let mut slice = *chunk;
        if let Some(prev) = carry_byte.take() {
            if let Some((&first, rest)) = slice.split_first() {
                sum += u32::from(u16::from_be_bytes([prev, first]));
                slice = rest;
            } else {
                carry_byte = Some(prev);
                continue;
            }
        }
        let mut iter = slice.chunks_exact(2);
        for pair in &mut iter {
            sum += u32::from(u16::from_be_bytes([pair[0], pair[1]]));
        }
        if let Some(&rem) = iter.remainder().first() {
            carry_byte = Some(rem);
        }
    }
    if let Some(last) = carry_byte {
        sum += u32::from(u16::from_be_bytes([last, 0]));
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn ipv4_pseudo_checksum(src: [u8; 4], dst: [u8; 4], proto: u8, l4_payload: &[u8]) -> u16 {
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&src);
    pseudo[4..8].copy_from_slice(&dst);
    pseudo[8] = 0;
    pseudo[9] = proto;
    pseudo[10..12].copy_from_slice(&(l4_payload.len() as u16).to_be_bytes());
    let csum = internet_checksum(&[&pseudo, l4_payload]);
    if proto == IPV4_PROTO_UDP && csum == 0 {
        0xffff
    } else {
        csum
    }
}

pub fn ethertype_of(frame: &[u8]) -> Option<u16> {
    if frame.len() < ETH_HDR_LEN {
        return None;
    }
    Some(u16::from_be_bytes([frame[12], frame[13]]))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpPacket {
    pub op: u16,
    pub sha: [u8; 6],
    pub spa: [u8; 4],
    pub tha: [u8; 6],
    pub tpa: [u8; 4],
}

pub fn encode_arp_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    pkt: &ArpPacket,
    out: &mut [u8],
) -> Option<usize> {
    const MIN_ETH_LEN: usize = 60;
    if out.len() < MIN_ETH_LEN {
        return None;
    }
    out[..MIN_ETH_LEN].fill(0);
    out[0..6].copy_from_slice(&dst_mac);
    out[6..12].copy_from_slice(&src_mac);
    out[12..14].copy_from_slice(&ETHERTYPE_ARP.to_be_bytes());
    let arp = &mut out[ETH_HDR_LEN..ETH_HDR_LEN + ARP_PKT_LEN];
    arp[0..2].copy_from_slice(&1u16.to_be_bytes()); // HTYPE = Ethernet
    arp[2..4].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes()); // PTYPE = IPv4
    arp[4] = 6;
    arp[5] = 4;
    arp[6..8].copy_from_slice(&pkt.op.to_be_bytes());
    arp[8..14].copy_from_slice(&pkt.sha);
    arp[14..18].copy_from_slice(&pkt.spa);
    arp[18..24].copy_from_slice(&pkt.tha);
    arp[24..28].copy_from_slice(&pkt.tpa);
    Some(MIN_ETH_LEN)
}

pub fn decode_arp_frame(frame: &[u8]) -> Option<ArpPacket> {
    if frame.len() < ETH_HDR_LEN + ARP_PKT_LEN || ethertype_of(frame)? != ETHERTYPE_ARP {
        return None;
    }
    let arp = &frame[ETH_HDR_LEN..ETH_HDR_LEN + ARP_PKT_LEN];
    let htype = u16::from_be_bytes([arp[0], arp[1]]);
    let ptype = u16::from_be_bytes([arp[2], arp[3]]);
    if htype != 1 || ptype != ETHERTYPE_IPV4 || arp[4] != 6 || arp[5] != 4 {
        return None;
    }
    let op = u16::from_be_bytes([arp[6], arp[7]]);
    let mut sha = [0u8; 6];
    let mut spa = [0u8; 4];
    let mut tha = [0u8; 6];
    let mut tpa = [0u8; 4];
    sha.copy_from_slice(&arp[8..14]);
    spa.copy_from_slice(&arp[14..18]);
    tha.copy_from_slice(&arp[18..24]);
    tpa.copy_from_slice(&arp[24..28]);
    Some(ArpPacket {
        op,
        sha,
        spa,
        tha,
        tpa,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ipv4View<'a> {
    pub src_mac: [u8; 6],
    pub src_ip: [u8; 4],
    pub dst_ip: [u8; 4],
    pub proto: u8,
    pub ttl: u8,
    pub payload: &'a [u8],
}

pub fn decode_ipv4_frame(frame: &[u8]) -> Option<Ipv4View<'_>> {
    if frame.len() < ETH_HDR_LEN + IPV4_HDR_LEN || ethertype_of(frame)? != ETHERTYPE_IPV4 {
        return None;
    }
    let mut src_mac = [0u8; 6];
    src_mac.copy_from_slice(&frame[6..12]);
    let ip = &frame[ETH_HDR_LEN..];
    let ver = ip[0] >> 4;
    let ihl = ((ip[0] & 0x0f) as usize) * 4;
    if ver != 4 || ihl < IPV4_HDR_LEN || ip.len() < ihl {
        return None;
    }
    let total_len = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    if total_len < ihl || total_len > ip.len() {
        return None;
    }
    let flags_frag = u16::from_be_bytes([ip[6], ip[7]]);
    // 拒绝分片报文（MF=0x2000 或 FragOffset!=0）
    if (flags_frag & 0x3fff) != 0 {
        return None;
    }
    if internet_checksum(&[&ip[..ihl]]) != 0 {
        return None;
    }
    let ttl = ip[8];
    let proto = ip[9];
    let mut src_ip = [0u8; 4];
    let mut dst_ip = [0u8; 4];
    src_ip.copy_from_slice(&ip[12..16]);
    dst_ip.copy_from_slice(&ip[16..20]);
    Some(Ipv4View {
        src_mac,
        src_ip,
        dst_ip,
        proto,
        ttl,
        payload: &ip[ihl..total_len],
    })
}

#[allow(clippy::too_many_arguments)]
pub fn encode_ipv4_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    proto: u8,
    ident: u16,
    ttl: u8,
    l4_payload: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let ip_total = IPV4_HDR_LEN.checked_add(l4_payload.len())?;
    if ip_total > u16::MAX as usize {
        return None;
    }
    let raw_len = ETH_HDR_LEN.checked_add(ip_total)?;
    let frame_len = raw_len.max(60);
    if out.len() < frame_len {
        return None;
    }
    out[0..6].copy_from_slice(&dst_mac);
    out[6..12].copy_from_slice(&src_mac);
    out[12..14].copy_from_slice(&ETHERTYPE_IPV4.to_be_bytes());
    let ip = &mut out[ETH_HDR_LEN..ETH_HDR_LEN + IPV4_HDR_LEN];
    ip.fill(0);
    ip[0] = 0x45;
    ip[2..4].copy_from_slice(&(ip_total as u16).to_be_bytes());
    ip[4..6].copy_from_slice(&ident.to_be_bytes());
    ip[6..8].copy_from_slice(&0x4000u16.to_be_bytes()); // DF
    ip[8] = ttl;
    ip[9] = proto;
    ip[12..16].copy_from_slice(&src_ip);
    ip[16..20].copy_from_slice(&dst_ip);
    let csum = internet_checksum(&[ip]);
    ip[10..12].copy_from_slice(&csum.to_be_bytes());
    out[ETH_HDR_LEN + IPV4_HDR_LEN..raw_len].copy_from_slice(l4_payload);
    if frame_len > raw_len {
        out[raw_len..frame_len].fill(0);
    }
    Some(frame_len)
}

#[allow(clippy::too_many_arguments)]
pub fn encode_icmp_echo_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    icmp_type: u8,
    ident: u16,
    seq: u16,
    data: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let icmp_len = 8usize.checked_add(data.len())?;
    if icmp_len > 1400 {
        return None;
    }
    let mut icmp = [0u8; 1408];
    icmp[0] = icmp_type;
    icmp[1] = 0;
    icmp[4..6].copy_from_slice(&ident.to_be_bytes());
    icmp[6..8].copy_from_slice(&seq.to_be_bytes());
    icmp[8..icmp_len].copy_from_slice(data);
    let csum = internet_checksum(&[&icmp[..icmp_len]]);
    icmp[2..4].copy_from_slice(&csum.to_be_bytes());
    encode_ipv4_frame(
        dst_mac,
        src_mac,
        src_ip,
        dst_ip,
        IPV4_PROTO_ICMP,
        seq.wrapping_add(1),
        64,
        &icmp[..icmp_len],
        out,
    )
}

pub fn decode_icmp_echo(payload: &[u8]) -> Option<(u8, u16, u16, &[u8])> {
    if payload.len() < 8 || internet_checksum(&[payload]) != 0 {
        return None;
    }
    let icmp_type = payload[0];
    let code = payload[1];
    if code != 0 || (icmp_type != ICMP_ECHO_REQUEST && icmp_type != ICMP_ECHO_REPLY) {
        return None;
    }
    let ident = u16::from_be_bytes([payload[4], payload[5]]);
    let seq = u16::from_be_bytes([payload[6], payload[7]]);
    Some((icmp_type, ident, seq, &payload[8..]))
}

#[allow(clippy::too_many_arguments)]
pub fn encode_udp_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    data: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let udp_len = UDP_HDR_LEN.checked_add(data.len())?;
    if udp_len > 1460 {
        return None;
    }
    let mut udp = [0u8; 1468];
    udp[0..2].copy_from_slice(&src_port.to_be_bytes());
    udp[2..4].copy_from_slice(&dst_port.to_be_bytes());
    udp[4..6].copy_from_slice(&(udp_len as u16).to_be_bytes());
    udp[6..8].fill(0);
    udp[8..udp_len].copy_from_slice(data);
    let csum = ipv4_pseudo_checksum(src_ip, dst_ip, IPV4_PROTO_UDP, &udp[..udp_len]);
    udp[6..8].copy_from_slice(&csum.to_be_bytes());
    encode_ipv4_frame(
        dst_mac,
        src_mac,
        src_ip,
        dst_ip,
        IPV4_PROTO_UDP,
        src_port ^ dst_port,
        64,
        &udp[..udp_len],
        out,
    )
}

pub fn decode_udp<'a>(src_ip: [u8; 4], dst_ip: [u8; 4], payload: &'a [u8]) -> Option<(u16, u16, &'a [u8])> {
    if payload.len() < UDP_HDR_LEN {
        return None;
    }
    let udp_len = u16::from_be_bytes([payload[4], payload[5]]) as usize;
    if udp_len < UDP_HDR_LEN || udp_len > payload.len() {
        return None;
    }
    let csum = u16::from_be_bytes([payload[6], payload[7]]);
    if csum != 0 {
        let mut pseudo = [0u8; 12];
        pseudo[0..4].copy_from_slice(&src_ip);
        pseudo[4..8].copy_from_slice(&dst_ip);
        pseudo[9] = IPV4_PROTO_UDP;
        pseudo[10..12].copy_from_slice(&(udp_len as u16).to_be_bytes());
        if internet_checksum(&[&pseudo, &payload[..udp_len]]) != 0 {
            return None;
        }
    }
    let src_port = u16::from_be_bytes([payload[0], payload[1]]);
    let dst_port = u16::from_be_bytes([payload[2], payload[3]]);
    Some((src_port, dst_port, &payload[UDP_HDR_LEN..udp_len]))
}

// ---- RFC 1035 DNS A 查询编解码 ----

pub fn normalize_dns_host<'a>(host: &'a [u8], out: &mut [u8; DNS_NAME_MAX]) -> Option<usize> {
    let trimmed = host.strip_suffix(b".").unwrap_or(host);
    if trimmed.is_empty() || trimmed.len() > DNS_NAME_MAX {
        return None;
    }
    let mut label_len = 0usize;
    for (i, &b) in trimmed.iter().enumerate() {
        if b == b'.' {
            if label_len == 0 || label_len > 63 {
                return None;
            }
            out[i] = b'.';
            label_len = 0;
        } else if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out[i] = b.to_ascii_lowercase();
            label_len += 1;
        } else {
            return None;
        }
    }
    if label_len == 0 || label_len > 63 {
        return None;
    }
    Some(trimmed.len())
}

pub fn encode_dns_query_a(txid: u16, host: &[u8], out: &mut [u8]) -> Option<usize> {
    let trimmed = host.strip_suffix(b".").unwrap_or(host);
    if trimmed.is_empty() || trimmed.len() > 253 || out.len() < 12 + trimmed.len() + 6 {
        return None;
    }
    out[0..2].copy_from_slice(&txid.to_be_bytes());
    out[2..4].copy_from_slice(&0x0100u16.to_be_bytes()); // standard query, RD=1
    out[4..6].copy_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    out[6..12].fill(0);
    let mut pos = 12usize;
    for label in trimmed.split(|&b| b == b'.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        if !label
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        {
            return None;
        }
        out[pos] = label.len() as u8;
        pos += 1;
        for (i, &b) in label.iter().enumerate() {
            out[pos + i] = b.to_ascii_lowercase();
        }
        pos += label.len();
    }
    out[pos] = 0;
    pos += 1;
    out[pos..pos + 2].copy_from_slice(&1u16.to_be_bytes()); // QTYPE = A
    out[pos + 2..pos + 4].copy_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    Some(pos + 4)
}

/// 跳过并校验 RFC 1035 域名（限制最多 16 次压缩指针跳转防止环路攻击），返回当前位置之后的偏移。
pub fn skip_dns_name(pkt: &[u8], start: usize) -> Option<usize> {
    let mut cur = start;
    let mut end_after_first_ptr: Option<usize> = None;
    let mut jumps = 0usize;
    let mut total_wire = 0usize;
    loop {
        let len = *pkt.get(cur)?;
        if len == 0 {
            return Some(end_after_first_ptr.unwrap_or(cur + 1));
        }
        if (len & 0xc0) == 0xc0 {
            let b2 = *pkt.get(cur + 1)?;
            let ptr = (((len & 0x3f) as usize) << 8) | (b2 as usize);
            if ptr >= pkt.len() || jumps >= 16 {
                return None;
            }
            if end_after_first_ptr.is_none() {
                end_after_first_ptr = Some(cur + 2);
            }
            cur = ptr;
            jumps += 1;
        } else if (len & 0xc0) == 0 {
            let step = 1 + (len as usize);
            total_wire += step;
            if total_wire > 255 || cur + step >= pkt.len() {
                return None;
            }
            cur += step;
        } else {
            return None;
        }
    }
}

/// 解码 DNS 查询报文中的首个 Question 域名（小写点分格式），返回 `(qname_len, qtype, next_offset)`。
pub fn decode_dns_question(
    pkt: &[u8],
    qname_out: &mut [u8; DNS_NAME_MAX],
) -> Option<(u16, usize, u16, usize)> {
    if pkt.len() < 12 {
        return None;
    }
    let txid = u16::from_be_bytes([pkt[0], pkt[1]]);
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]);
    if (flags & 0x8000) != 0 || qdcount == 0 {
        return None;
    }
    let mut pos = 12usize;
    let mut out_len = 0usize;
    loop {
        let l = *pkt.get(pos)? as usize;
        pos += 1;
        if l == 0 {
            break;
        }
        if l > 63 || pos + l > pkt.len() {
            return None;
        }
        if out_len > 0 {
            if out_len >= qname_out.len() {
                return None;
            }
            qname_out[out_len] = b'.';
            out_len += 1;
        }
        if out_len + l > qname_out.len() {
            return None;
        }
        for i in 0..l {
            qname_out[out_len + i] = pkt[pos + i].to_ascii_lowercase();
        }
        out_len += l;
        pos += l;
    }
    if pos + 4 > pkt.len() {
        return None;
    }
    let qtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
    let qclass = u16::from_be_bytes([pkt[pos + 2], pkt[pos + 3]]);
    if qclass != 1 {
        return None;
    }
    Some((txid, out_len, qtype, pos + 4))
}

pub fn decode_dns_response_a(txid: u16, pkt: &[u8]) -> Result<([u8; 4], u32), StackError> {
    if pkt.len() < 12 {
        return Err(StackError::Protocol);
    }
    let got_id = u16::from_be_bytes([pkt[0], pkt[1]]);
    if got_id != txid {
        return Err(StackError::Protocol);
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) == 0 {
        return Err(StackError::Protocol);
    }
    let rcode = flags & 0x000f;
    if rcode == 3 {
        return Err(StackError::DnsNxDomain);
    }
    if rcode != 0 {
        return Err(StackError::Protocol);
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let mut pos = 12usize;
    for _ in 0..qdcount {
        pos = skip_dns_name(pkt, pos).ok_or(StackError::Protocol)?;
        if pos + 4 > pkt.len() {
            return Err(StackError::Protocol);
        }
        pos += 4;
    }
    for _ in 0..ancount {
        pos = skip_dns_name(pkt, pos).ok_or(StackError::Protocol)?;
        if pos + 10 > pkt.len() {
            return Err(StackError::Protocol);
        }
        let rtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
        let rclass = u16::from_be_bytes([pkt[pos + 2], pkt[pos + 3]]);
        let ttl = u32::from_be_bytes([pkt[pos + 4], pkt[pos + 5], pkt[pos + 6], pkt[pos + 7]]);
        let rdlen = u16::from_be_bytes([pkt[pos + 8], pkt[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > pkt.len() {
            return Err(StackError::Protocol);
        }
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            let ip = [pkt[pos], pkt[pos + 1], pkt[pos + 2], pkt[pos + 3]];
            return Ok((ip, ttl));
        }
        if rtype == 5 {
            // 校验 CNAME target 名称合法性后继续扫描后续 A 记录
            let _ = skip_dns_name(pkt, pos).ok_or(StackError::Protocol)?;
        }
        pos += rdlen;
    }
    Err(StackError::DnsNxDomain)
}

// ---- TCP 报文编解码 ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcpSegment<'a> {
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub window: u16,
    pub payload: &'a [u8],
}

#[allow(clippy::too_many_arguments)]
pub fn encode_tcp_frame(
    dst_mac: [u8; 6],
    src_mac: [u8; 6],
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    window: u16,
    with_mss_opt: bool,
    payload: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let hdr_len: usize = if with_mss_opt { 24 } else { 20 };
    let tcp_len = hdr_len.checked_add(payload.len())?;
    if tcp_len > 1480 {
        return None;
    }
    let mut tcp = [0u8; 1484];
    tcp[0..2].copy_from_slice(&src_port.to_be_bytes());
    tcp[2..4].copy_from_slice(&dst_port.to_be_bytes());
    tcp[4..8].copy_from_slice(&seq.to_be_bytes());
    tcp[8..12].copy_from_slice(&ack.to_be_bytes());
    tcp[12] = ((hdr_len / 4) as u8) << 4;
    tcp[13] = flags;
    tcp[14..16].copy_from_slice(&window.to_be_bytes());
    tcp[16..20].fill(0);
    if with_mss_opt {
        tcp[20] = 2; // MSS kind
        tcp[21] = 4; // MSS len
        tcp[22..24].copy_from_slice(&1400u16.to_be_bytes());
    }
    tcp[hdr_len..tcp_len].copy_from_slice(payload);
    let csum = ipv4_pseudo_checksum(src_ip, dst_ip, IPV4_PROTO_TCP, &tcp[..tcp_len]);
    tcp[16..18].copy_from_slice(&csum.to_be_bytes());
    encode_ipv4_frame(
        dst_mac,
        src_mac,
        src_ip,
        dst_ip,
        IPV4_PROTO_TCP,
        (seq as u16) ^ src_port,
        64,
        &tcp[..tcp_len],
        out,
    )
}

pub fn decode_tcp<'a>(
    src_ip: [u8; 4],
    dst_ip: [u8; 4],
    payload: &'a [u8],
) -> Option<TcpSegment<'a>> {
    if payload.len() < TCP_HDR_MIN_LEN {
        return None;
    }
    let data_off = ((payload[12] >> 4) as usize) * 4;
    if data_off < TCP_HDR_MIN_LEN || data_off > payload.len() {
        return None;
    }
    let mut pseudo = [0u8; 12];
    pseudo[0..4].copy_from_slice(&src_ip);
    pseudo[4..8].copy_from_slice(&dst_ip);
    pseudo[9] = IPV4_PROTO_TCP;
    pseudo[10..12].copy_from_slice(&(payload.len() as u16).to_be_bytes());
    if internet_checksum(&[&pseudo, payload]) != 0 {
        return None;
    }
    Some(TcpSegment {
        src_port: u16::from_be_bytes([payload[0], payload[1]]),
        dst_port: u16::from_be_bytes([payload[2], payload[3]]),
        seq: u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]),
        ack: u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]]),
        flags: payload[13],
        window: u16::from_be_bytes([payload[14], payload[15]]),
        payload: &payload[data_off..],
    })
}

// ---- HTTP/1.x URL 解析与响应解码（Content-Length + chunked + close） ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedHttpUrl<'a> {
    pub host: &'a [u8],
    pub port: u16,
    pub path: &'a [u8],
}

/// 解析 `http://host[:port][/path]`（若省略 `http://` 前缀亦自动兼容，显式拒绝 `https://` 等非 HTTP scheme）。
pub fn parse_http_url(url: &[u8]) -> Option<ParsedHttpUrl<'_>> {
    let rest = if let Some(r) = url.strip_prefix(b"http://") {
        r
    } else if url.windows(3).any(|w| w == b"://") {
        return None;
    } else {
        url
    };
    if rest.is_empty() {
        return None;
    }
    let (authority, path) = match rest.iter().position(|&b| b == b'/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, &b"/"[..]),
    };
    if authority.is_empty() || path.iter().any(|&b| b < 0x21 || b > 0x7e) {
        return None;
    }
    let (host, port) = if let Some(colon) = authority.iter().position(|&b| b == b':') {
        let h = &authority[..colon];
        let p_bytes = &authority[colon + 1..];
        if h.is_empty() || p_bytes.is_empty() || p_bytes.len() > 5 {
            return None;
        }
        let mut p = 0u32;
        for &b in p_bytes {
            if !b.is_ascii_digit() {
                return None;
            }
            p = p * 10 + u32::from(b - b'0');
        }
        if p == 0 || p > 65535 {
            return None;
        }
        (h, p as u16)
    } else {
        (authority, 80u16)
    };
    if host.is_empty() || host.len() > DNS_NAME_MAX {
        return None;
    }
    Some(ParsedHttpUrl { host, port, path })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedHttpHeaders {
    pub status_code: u16,
    pub header_len: usize,
    pub content_length: Option<usize>,
    pub chunked: bool,
}

fn ascii_eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn ascii_contains_token_ignore_case(hay: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || hay.len() < needle.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|w| ascii_eq_ignore_case(w, needle))
}

/// 尝试从累积的字节流中解析 HTTP/1.x 响应首部。若首部尚未收全返回 `Ok(None)`。
pub fn try_parse_http_headers(raw: &[u8]) -> Result<Option<ParsedHttpHeaders>, StackError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, i + 4))
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|i| (i, i + 2)));
    let Some((hdr_end, body_start)) = split else {
        if raw.len() > 8192 {
            return Err(StackError::Protocol);
        }
        return Ok(None);
    };
    let hdr_bytes = &raw[..hdr_end];
    let first_line_end = hdr_bytes
        .iter()
        .position(|&b| b == b'\n')
        .unwrap_or(hdr_bytes.len());
    let mut status_line = &hdr_bytes[..first_line_end];
    if let Some(stripped) = status_line.strip_suffix(b"\r") {
        status_line = stripped;
    }
    if !(status_line.starts_with(b"HTTP/1.0 ") || status_line.starts_with(b"HTTP/1.1 "))
        || status_line.len() < 12
    {
        return Err(StackError::Protocol);
    }
    let code_bytes = &status_line[9..12];
    if !code_bytes.iter().all(u8::is_ascii_digit) {
        return Err(StackError::Protocol);
    }
    let status_code = u16::from(code_bytes[0] - b'0') * 100
        + u16::from(code_bytes[1] - b'0') * 10
        + u16::from(code_bytes[2] - b'0');

    let mut content_length: Option<usize> = None;
    let mut chunked = false;

    if first_line_end < hdr_bytes.len() {
        for raw_line in hdr_bytes[first_line_end + 1..].split(|&b| b == b'\n') {
            let line = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
            if line.is_empty() {
                continue;
            }
            if let Some(colon) = line.iter().position(|&b| b == b':') {
                let name = trim_ascii(&line[..colon]);
                let val = trim_ascii(&line[colon + 1..]);
                if ascii_eq_ignore_case(name, b"Content-Length") {
                    let mut n = 0usize;
                    if val.is_empty() {
                        return Err(StackError::Protocol);
                    }
                    for &b in val {
                        if !b.is_ascii_digit() {
                            return Err(StackError::Protocol);
                        }
                        n = n
                            .checked_mul(10)
                            .and_then(|v| v.checked_add((b - b'0') as usize))
                            .ok_or(StackError::Protocol)?;
                    }
                    content_length = Some(n);
                } else if ascii_eq_ignore_case(name, b"Transfer-Encoding")
                    && ascii_contains_token_ignore_case(val, b"chunked")
                {
                    chunked = true;
                }
            }
        }
    }

    Ok(Some(ParsedHttpHeaders {
        status_code,
        header_len: body_start,
        content_length,
        chunked,
    }))
}

fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let Some((&b, rest)) = s.split_first() {
        if b == b' ' || b == b'\t' {
            s = rest;
        } else {
            break;
        }
    }
    while let Some((&b, rest)) = s.split_last() {
        if b == b' ' || b == b'\t' {
            s = rest;
        } else {
            break;
        }
    }
    s
}

/// 非破坏性探测 `Transfer-Encoding: chunked` 正文是否已完整收到终止块 `0\r\n...\r\n`。
pub fn probe_chunked_complete(raw: &[u8]) -> Result<bool, StackError> {
    let mut pos = 0usize;
    while pos < raw.len() {
        let Some(nl_rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(false);
        };
        let line = &raw[pos..pos + nl_rel];
        let hex_part = match line.iter().position(|&b| b == b';') {
            Some(semi) => trim_ascii(&line[..semi]),
            None => trim_ascii(line),
        };
        if hex_part.is_empty() || hex_part.len() > 8 {
            return Err(StackError::Protocol);
        }
        let mut chunk_sz = 0usize;
        for &b in hex_part {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as usize,
                b'a'..=b'f' => (b - b'a' + 10) as usize,
                b'A'..=b'F' => (b - b'A' + 10) as usize,
                _ => return Err(StackError::Protocol),
            };
            chunk_sz = chunk_sz
                .checked_mul(16)
                .and_then(|v| v.checked_add(d))
                .ok_or(StackError::Protocol)?;
        }
        pos += nl_rel + 2;
        if chunk_sz == 0 {
            if raw[pos..].starts_with(b"\r\n") || raw[pos..].windows(4).any(|w| w == b"\r\n\r\n") {
                return Ok(true);
            }
            return Ok(false);
        }
        let Some(after_data) = pos.checked_add(chunk_sz) else {
            return Err(StackError::Protocol);
        };
        if after_data + 2 > raw.len() {
            return Ok(false);
        }
        if &raw[after_data..after_data + 2] != b"\r\n" {
            return Err(StackError::Protocol);
        }
        pos = after_data + 2;
    }
    Ok(false)
}

/// 原地解码 `Transfer-Encoding: chunked` 正文：
/// - 若收到终止块 `0\r\n...\r\n`，返回 `Ok(Some(decoded_len))`（正文已在 `buf[..decoded_len]` 原地紧凑）；
/// - 若块尚未收全（等待后续 TCP 段），返回 `Ok(None)`。
pub fn decode_chunked_in_place(buf: &mut [u8], raw_len: usize) -> Result<Option<usize>, StackError> {
    let raw = &buf[..raw_len];
    let mut pos = 0usize;
    let mut saw_end = false;
    while pos < raw.len() {
        let Some(nl_rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Ok(None);
        };
        let line = &raw[pos..pos + nl_rel];
        let hex_part = match line.iter().position(|&b| b == b';') {
            Some(semi) => trim_ascii(&line[..semi]),
            None => trim_ascii(line),
        };
        if hex_part.is_empty() || hex_part.len() > 8 {
            return Err(StackError::Protocol);
        }
        let mut chunk_sz = 0usize;
        for &b in hex_part {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as usize,
                b'a'..=b'f' => (b - b'a' + 10) as usize,
                b'A'..=b'F' => (b - b'A' + 10) as usize,
                _ => return Err(StackError::Protocol),
            };
            chunk_sz = chunk_sz
                .checked_mul(16)
                .and_then(|v| v.checked_add(d))
                .ok_or(StackError::Protocol)?;
        }
        pos += nl_rel + 2;
        if chunk_sz == 0 {
            if raw[pos..].starts_with(b"\r\n") {
                saw_end = true;
                break;
            }
            if raw[pos..].windows(4).any(|w| w == b"\r\n\r\n") {
                saw_end = true;
                break;
            }
            return Ok(None);
        }
        let Some(after_data) = pos.checked_add(chunk_sz) else {
            return Err(StackError::Protocol);
        };
        if after_data + 2 > raw.len() {
            return Ok(None);
        }
        if &raw[after_data..after_data + 2] != b"\r\n" {
            return Err(StackError::Protocol);
        }
        pos = after_data + 2;
    }
    if !saw_end {
        return Ok(None);
    }

    // 第二遍：已确认完整无误，原地紧凑拷贝块载荷
    let mut rpos = 0usize;
    let mut wpos = 0usize;
    loop {
        let nl_rel = buf[rpos..raw_len]
            .windows(2)
            .position(|w| w == b"\r\n")
            .unwrap();
        let line = &buf[rpos..rpos + nl_rel];
        let hex_part = match line.iter().position(|&b| b == b';') {
            Some(semi) => trim_ascii(&line[..semi]),
            None => trim_ascii(line),
        };
        let mut chunk_sz = 0usize;
        for &b in hex_part {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as usize,
                b'a'..=b'f' => (b - b'a' + 10) as usize,
                _ => (b - b'A' + 10) as usize,
            };
            chunk_sz = chunk_sz * 16 + d;
        }
        rpos += nl_rel + 2;
        if chunk_sz == 0 {
            break;
        }
        buf.copy_within(rpos..rpos + chunk_sz, wpos);
        wpos += chunk_sz;
        rpos += chunk_sz + 2;
    }
    Ok(Some(wpos))
}

// ---- ARP / DNS 缓存与微协议栈状态机 (`NetEngine`) ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpCacheEntry {
    pub ip: [u8; 4],
    pub mac: [u8; 6],
    pub updated_ticks: u64,
    pub valid: bool,
}

impl ArpCacheEntry {
    pub const EMPTY: Self = Self {
        ip: [0; 4],
        mac: [0; 6],
        updated_ticks: 0,
        valid: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DnsCacheEntry {
    pub name: [u8; DNS_NAME_MAX],
    pub name_len: u8,
    pub ip: [u8; 4],
    pub ttl_secs: u32,
    pub expires_ticks: u64,
    pub valid: bool,
}

impl DnsCacheEntry {
    pub const EMPTY: Self = Self {
        name: [0; DNS_NAME_MAX],
        name_len: 0,
        ip: [0; 4],
        ttl_secs: 0,
        expires_ticks: 0,
        valid: false,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StackCounters {
    pub drops: u32,
    pub arp_hits: u32,
    pub arp_misses: u32,
    pub icmp_rx: u32,
    pub icmp_tx: u32,
    pub dns_queries: u32,
    pub tcp_conns: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PingReply {
    pub rtt_us: u32,
    pub ttl: u8,
    pub reply_bytes: u16,
    pub src_ip: [u8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DnsReply {
    pub ip: [u8; 4],
    pub ttl_secs: u32,
    pub rtt_us: u32,
    /// `0 = literal`, `1 = static/cache`, `2 = wire`
    pub source: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpReply {
    pub status_code: u16,
    pub header_len: usize,
    pub body_len: usize,
    pub rtt_us: u32,
    pub resolved_ip: [u8; 4],
    pub truncated: bool,
}

/// 零堆分配微协议栈实例（由 `service-net` 置于其私有可写块中持久持有）。
pub struct NetEngine {
    pub cfg: NetConfig,
    pub arp: [ArpCacheEntry; ARP_CACHE_CAP],
    pub dns: [DnsCacheEntry; DNS_CACHE_CAP],
    pub counters: StackCounters,
    next_ephemeral_port: u16,
    next_dns_txid: u16,
    next_iss: u32,
}

impl NetEngine {
    pub const fn new() -> Self {
        Self {
            cfg: NetConfig::DEFAULT,
            arp: [ArpCacheEntry::EMPTY; ARP_CACHE_CAP],
            dns: [DnsCacheEntry::EMPTY; DNS_CACHE_CAP],
            counters: StackCounters {
                drops: 0,
                arp_hits: 0,
                arp_misses: 0,
                icmp_rx: 0,
                icmp_tx: 0,
                dns_queries: 0,
                tcp_conns: 0,
            },
            next_ephemeral_port: 49152,
            next_dns_txid: 0x5301,
            next_iss: 0x1020_3040,
        }
    }

    pub fn init(&mut self, mac: [u8; 6]) {
        *self = Self::new();
        if mac != [0; 6] {
            self.cfg.mac = mac;
        }
    }

    pub fn flush_arp(&mut self) {
        self.arp = [ArpCacheEntry::EMPTY; ARP_CACHE_CAP];
    }

    pub fn flush_dns(&mut self) {
        self.dns = [DnsCacheEntry::EMPTY; DNS_CACHE_CAP];
    }

    fn alloc_ephemeral_port(&mut self) -> u16 {
        let p = self.next_ephemeral_port;
        self.next_ephemeral_port = if p >= 65000 { 49152 } else { p + 1 };
        p
    }

    fn alloc_dns_txid(&mut self) -> u16 {
        let id = self.next_dns_txid;
        self.next_dns_txid = self.next_dns_txid.wrapping_add(0x0137);
        if id == 0 {
            1
        } else {
            id
        }
    }

    fn alloc_iss(&mut self, now_ticks: u64) -> u32 {
        self.next_iss = self
            .next_iss
            .wrapping_add(64_000)
            .wrapping_add((now_ticks & 0xffff) as u32);
        self.next_iss
    }

    pub fn arp_lookup(&mut self, ip: [u8; 4], now_ticks: u64) -> Option<[u8; 6]> {
        if ip == [255, 255, 255, 255] {
            return Some(ETH_BROADCAST);
        }
        for e in &self.arp {
            if e.valid && e.ip == ip && now_ticks.saturating_sub(e.updated_ticks) <= 120 * TICKS_PER_SEC {
                self.counters.arp_hits = self.counters.arp_hits.saturating_add(1);
                return Some(e.mac);
            }
        }
        self.counters.arp_misses = self.counters.arp_misses.saturating_add(1);
        None
    }

    pub fn arp_learn(&mut self, ip: [u8; 4], mac: [u8; 6], now_ticks: u64) {
        if ip == [0, 0, 0, 0] || ip == [255, 255, 255, 255] || mac == ETH_BROADCAST || mac == [0; 6] {
            return;
        }
        for e in &mut self.arp {
            if e.valid && e.ip == ip {
                e.mac = mac;
                e.updated_ticks = now_ticks;
                return;
            }
        }
        if let Some(slot) = self.arp.iter_mut().find(|e| !e.valid) {
            *slot = ArpCacheEntry {
                ip,
                mac,
                updated_ticks: now_ticks,
                valid: true,
            };
            return;
        }
        if let Some(oldest) = self.arp.iter_mut().min_by_key(|e| e.updated_ticks) {
            *oldest = ArpCacheEntry {
                ip,
                mac,
                updated_ticks: now_ticks,
                valid: true,
            };
        }
    }

    pub fn dns_cache_lookup(&self, norm_name: &[u8], now_ticks: u64) -> Option<([u8; 4], u32)> {
        if ascii_eq_ignore_case(norm_name, b"localhost") {
            return Some(([127, 0, 0, 1], 3600));
        }
        if ascii_eq_ignore_case(norm_name, b"sos.local") {
            return Some((self.cfg.ipv4, 3600));
        }
        if ascii_eq_ignore_case(norm_name, b"gateway.sos") && self.cfg.gateway != [0; 4] {
            return Some((self.cfg.gateway, 3600));
        }
        if ascii_eq_ignore_case(norm_name, b"dns.sos") && self.cfg.dns_server != [0; 4] {
            return Some((self.cfg.dns_server, 3600));
        }
        for e in &self.dns {
            if e.valid
                && (e.name_len as usize) == norm_name.len()
                && now_ticks < e.expires_ticks
                && ascii_eq_ignore_case(&e.name[..e.name_len as usize], norm_name)
            {
                let rem_secs = ((e.expires_ticks - now_ticks) / TICKS_PER_SEC) as u32;
                return Some((e.ip, rem_secs.max(1)));
            }
        }
        None
    }

    pub fn dns_cache_insert(&mut self, norm_name: &[u8], ip: [u8; 4], ttl_secs: u32, now_ticks: u64) {
        if norm_name.is_empty() || norm_name.len() > DNS_NAME_MAX {
            return;
        }
        let clamped_ttl = ttl_secs.clamp(5, 3600);
        let expires = now_ticks.saturating_add(u64::from(clamped_ttl) * TICKS_PER_SEC);
        let mut name_buf = [0u8; DNS_NAME_MAX];
        name_buf[..norm_name.len()].copy_from_slice(norm_name);

        for e in &mut self.dns {
            if e.valid
                && (e.name_len as usize) == norm_name.len()
                && ascii_eq_ignore_case(&e.name[..e.name_len as usize], norm_name)
            {
                e.ip = ip;
                e.ttl_secs = clamped_ttl;
                e.expires_ticks = expires;
                return;
            }
        }
        if let Some(slot) = self.dns.iter_mut().find(|e| !e.valid || now_ticks >= e.expires_ticks) {
            *slot = DnsCacheEntry {
                name: name_buf,
                name_len: norm_name.len() as u8,
                ip,
                ttl_secs: clamped_ttl,
                expires_ticks: expires,
                valid: true,
            };
            return;
        }
        if let Some(oldest) = self.dns.iter_mut().min_by_key(|e| e.expires_ticks) {
            *oldest = DnsCacheEntry {
                name: name_buf,
                name_len: norm_name.len() as u8,
                ip,
                ttl_secs: clamped_ttl,
                expires_ticks: expires,
                valid: true,
            };
        }
    }

    /// 处理一帧到达本机的 L2 帧：自动学习 ARP 表项，并在命中本机 ARP Who-Has 或 ICMP Echo Request
    /// 时直接生成应答帧写入 `auto_reply`（返回应答帧字节长度）。
    pub fn ingest_background_frame(
        &mut self,
        frame: &[u8],
        now_ticks: u64,
        auto_reply: &mut [u8],
    ) -> Option<usize> {
        if !self.cfg.link_up {
            return None;
        }
        match ethertype_of(frame)? {
            ETHERTYPE_ARP => {
                let arp = decode_arp_frame(frame)?;
                if self.cfg.same_subnet(self.cfg.ipv4, arp.spa) {
                    self.arp_learn(arp.spa, arp.sha, now_ticks);
                }
                if arp.op == ARP_OP_REQUEST && arp.tpa == self.cfg.ipv4 {
                    let rep = ArpPacket {
                        op: ARP_OP_REPLY,
                        sha: self.cfg.mac,
                        spa: self.cfg.ipv4,
                        tha: arp.sha,
                        tpa: arp.spa,
                    };
                    return encode_arp_frame(arp.sha, self.cfg.mac, &rep, auto_reply);
                }
                None
            }
            ETHERTYPE_IPV4 => {
                let ip = decode_ipv4_frame(frame)?;
                if self.cfg.same_subnet(self.cfg.ipv4, ip.src_ip) {
                    self.arp_learn(ip.src_ip, ip.src_mac, now_ticks);
                }
                if ip.dst_ip == self.cfg.ipv4 && ip.proto == IPV4_PROTO_ICMP {
                    if let Some((ICMP_ECHO_REQUEST, ident, seq, data)) = decode_icmp_echo(ip.payload)
                    {
                        self.counters.icmp_rx = self.counters.icmp_rx.saturating_add(1);
                        self.counters.icmp_tx = self.counters.icmp_tx.saturating_add(1);
                        return encode_icmp_echo_frame(
                            ip.src_mac,
                            self.cfg.mac,
                            self.cfg.ipv4,
                            ip.src_ip,
                            ICMP_ECHO_REPLY,
                            ident,
                            seq,
                            data,
                            auto_reply,
                        );
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// 解析发往 `dst_ip` 的下一跳二层 MAC 地址（优先查 ARP 缓存，未命中则发起有界 ARP Who-Has 轮询）。
    pub fn resolve_next_hop_mac<I: FrameIo>(
        &mut self,
        dst_ip: [u8; 4],
        timeout_ticks: u64,
        clock: fn() -> u64,
        io: &mut I,
    ) -> Result<[u8; 6], StackError> {
        if !self.cfg.link_up {
            return Err(StackError::NetDown);
        }
        let target_ip = self.cfg.next_hop(dst_ip).ok_or(StackError::Unreachable)?;
        let start = clock();
        if let Some(mac) = self.arp_lookup(target_ip, start) {
            return Ok(mac);
        }

        let deadline = start.saturating_add(timeout_ticks.max(TICKS_PER_SEC / 5));
        let retry_interval = (timeout_ticks / 3).clamp(TICKS_PER_SEC / 10, TICKS_PER_SEC / 2);
        let mut next_tx = start;
        let mut tx_buf = [0u8; 64];
        let mut rx_buf = [0u8; MAX_FRAME_BYTES];
        let mut auto_tx = [0u8; MAX_FRAME_BYTES];

        loop {
            let now = clock();
            if now >= deadline {
                return Err(StackError::Unreachable);
            }
            if now >= next_tx {
                let req = ArpPacket {
                    op: ARP_OP_REQUEST,
                    sha: self.cfg.mac,
                    spa: self.cfg.ipv4,
                    tha: [0; 6],
                    tpa: target_ip,
                };
                let n = encode_arp_frame(ETH_BROADCAST, self.cfg.mac, &req, &mut tx_buf)
                    .ok_or(StackError::InvalidArg)?;
                io.send_frame(&tx_buf[..n])?;
                next_tx = now.saturating_add(retry_interval);
            }

            match io.recv_frame(&mut rx_buf)? {
                Some(n) => {
                    let now_rx = clock();
                    if let Some(rep_n) =
                        self.ingest_background_frame(&rx_buf[..n], now_rx, &mut auto_tx)
                    {
                        let _ = io.send_frame(&auto_tx[..rep_n]);
                    }
                    for e in &self.arp {
                        if e.valid && e.ip == target_ip {
                            return Ok(e.mac);
                        }
                    }
                }
                None => io.wait_step(),
            }
        }
    }

    /// 执行单次 ICMP Echo Request 并等待匹配的 Echo Reply。
    #[allow(clippy::too_many_arguments)]
    pub fn ping<I: FrameIo>(
        &mut self,
        dst_ip: [u8; 4],
        ident: u16,
        seq: u16,
        payload_len: usize,
        timeout_ticks: u64,
        clock: fn() -> u64,
        io: &mut I,
    ) -> Result<PingReply, StackError> {
        if !self.cfg.link_up {
            return Err(StackError::NetDown);
        }
        let plen = if payload_len == 0 { 32 } else { payload_len };
        if plen > 512 {
            return Err(StackError::InvalidArg);
        }
        if self.cfg.is_loopback_or_self(dst_ip) {
            self.counters.icmp_tx = self.counters.icmp_tx.saturating_add(1);
            self.counters.icmp_rx = self.counters.icmp_rx.saturating_add(1);
            return Ok(PingReply {
                rtt_us: 15,
                ttl: 64,
                reply_bytes: (plen + 8) as u16,
                src_ip: dst_ip,
            });
        }

        let start = clock();
        let deadline = start.saturating_add(timeout_ticks.max(TICKS_PER_SEC / 10));
        let dst_mac =
            self.resolve_next_hop_mac(dst_ip, timeout_ticks.min(TICKS_PER_SEC), clock, io)?;

        let mut echo_data = [0u8; 512];
        for (i, b) in echo_data[..plen].iter_mut().enumerate() {
            *b = b'0' + ((i % 40) as u8);
        }
        let mut tx_buf = [0u8; MAX_FRAME_BYTES];
        let n = encode_icmp_echo_frame(
            dst_mac,
            self.cfg.mac,
            self.cfg.ipv4,
            dst_ip,
            ICMP_ECHO_REQUEST,
            ident,
            seq,
            &echo_data[..plen],
            &mut tx_buf,
        )
        .ok_or(StackError::InvalidArg)?;

        let tx_at = clock();
        io.send_frame(&tx_buf[..n])?;
        self.counters.icmp_tx = self.counters.icmp_tx.saturating_add(1);

        let mut rx_buf = [0u8; MAX_FRAME_BYTES];
        let mut auto_tx = [0u8; MAX_FRAME_BYTES];
        loop {
            let now = clock();
            if now >= deadline {
                return Err(StackError::Timeout);
            }
            match io.recv_frame(&mut rx_buf)? {
                Some(rx_n) => {
                    let rx_at = clock();
                    if let Some(ip) = decode_ipv4_frame(&rx_buf[..rx_n]) {
                        if ip.dst_ip == self.cfg.ipv4 && ip.proto == IPV4_PROTO_ICMP {
                            if let Some((ICMP_ECHO_REPLY, r_id, r_seq, r_data)) =
                                decode_icmp_echo(ip.payload)
                            {
                                if r_id == ident && r_seq == seq {
                                    self.counters.icmp_rx = self.counters.icmp_rx.saturating_add(1);
                                    let rtt_us = ticks_to_us(rx_at.saturating_sub(tx_at));
                                    return Ok(PingReply {
                                        rtt_us,
                                        ttl: ip.ttl,
                                        reply_bytes: (r_data.len() + 8) as u16,
                                        src_ip: ip.src_ip,
                                    });
                                }
                            }
                        }
                    }
                    if let Some(rep_n) =
                        self.ingest_background_frame(&rx_buf[..rx_n], rx_at, &mut auto_tx)
                    {
                        let _ = io.send_frame(&auto_tx[..rep_n]);
                    }
                }
                None => io.wait_step(),
            }
        }
    }

    /// 解析主机名为 IPv4 地址（顺序：IPv4 字面量 -> 静态表/缓存 -> UDP:53 RFC 1035 A 查询并写入缓存）。
    pub fn resolve_dns<I: FrameIo>(
        &mut self,
        host: &[u8],
        override_server: [u8; 4],
        timeout_ticks: u64,
        clock: fn() -> u64,
        io: &mut I,
    ) -> Result<DnsReply, StackError> {
        if let Some(ip) = parse_ipv4_literal(host) {
            return Ok(DnsReply {
                ip,
                ttl_secs: 0,
                rtt_us: 0,
                source: 0,
            });
        }
        let mut norm = [0u8; DNS_NAME_MAX];
        let norm_len = normalize_dns_host(host, &mut norm).ok_or(StackError::InvalidArg)?;
        let norm_slice = &norm[..norm_len];
        let start = clock();

        if override_server == [0; 4] {
            if let Some((ip, ttl_secs)) = self.dns_cache_lookup(norm_slice, start) {
                return Ok(DnsReply {
                    ip,
                    ttl_secs,
                    rtt_us: 0,
                    source: 1,
                });
            }
        }

        if !self.cfg.link_up {
            return Err(StackError::NetDown);
        }
        let server_ip = if override_server != [0; 4] {
            override_server
        } else {
            self.cfg.dns_server
        };
        if server_ip == [0; 4] {
            return Err(StackError::Unreachable);
        }

        let dst_mac =
            self.resolve_next_hop_mac(server_ip, timeout_ticks.min(TICKS_PER_SEC), clock, io)?;

        let txid = self.alloc_dns_txid();
        let local_port = self.alloc_ephemeral_port();
        let mut dns_q = [0u8; 300];
        let qlen = encode_dns_query_a(txid, norm_slice, &mut dns_q).ok_or(StackError::InvalidArg)?;
        let mut tx_buf = [0u8; MAX_FRAME_BYTES];
        let frame_len = encode_udp_frame(
            dst_mac,
            self.cfg.mac,
            self.cfg.ipv4,
            server_ip,
            local_port,
            DNS_PORT,
            &dns_q[..qlen],
            &mut tx_buf,
        )
        .ok_or(StackError::InvalidArg)?;

        self.counters.dns_queries = self.counters.dns_queries.saturating_add(1);
        let deadline = clock().saturating_add(timeout_ticks.max(TICKS_PER_SEC / 4));
        let retry_interval = (timeout_ticks / 2).clamp(TICKS_PER_SEC / 5, TICKS_PER_SEC);
        let mut tx_at = clock();
        let mut next_tx = tx_at;
        let mut rx_buf = [0u8; MAX_FRAME_BYTES];
        let mut auto_tx = [0u8; MAX_FRAME_BYTES];

        loop {
            let now = clock();
            if now >= deadline {
                return Err(StackError::Timeout);
            }
            if now >= next_tx {
                tx_at = now;
                io.send_frame(&tx_buf[..frame_len])?;
                next_tx = now.saturating_add(retry_interval);
            }
            match io.recv_frame(&mut rx_buf)? {
                Some(rx_n) => {
                    let rx_at = clock();
                    if let Some(ip) = decode_ipv4_frame(&rx_buf[..rx_n]) {
                        if ip.dst_ip == self.cfg.ipv4
                            && ip.src_ip == server_ip
                            && ip.proto == IPV4_PROTO_UDP
                        {
                            if let Some((DNS_PORT, dport, udp_data)) =
                                decode_udp(ip.src_ip, ip.dst_ip, ip.payload)
                            {
                                if dport == local_port {
                                    let (ans_ip, ttl) = decode_dns_response_a(txid, udp_data)?;
                                    self.dns_cache_insert(norm_slice, ans_ip, ttl, rx_at);
                                    return Ok(DnsReply {
                                        ip: ans_ip,
                                        ttl_secs: ttl,
                                        rtt_us: ticks_to_us(rx_at.saturating_sub(tx_at)),
                                        source: 2,
                                    });
                                }
                            }
                        }
                    }
                    if let Some(rep_n) =
                        self.ingest_background_frame(&rx_buf[..rx_n], rx_at, &mut auto_tx)
                    {
                        let _ = io.send_frame(&auto_tx[..rep_n]);
                    }
                }
                None => io.wait_step(),
            }
        }
    }

    /// 发起单流 TCP + HTTP/1.x `GET` 或 `HEAD` 请求，将原始响应首部与解码后的正文写入 `out_buf`：
    /// `out_buf[0..reply.header_len]` 为原始状态行+响应头，`out_buf[reply.header_len .. header_len + body_len]` 为解码后正文。
    #[allow(clippy::too_many_arguments)]
    pub fn http_request<I: FrameIo>(
        &mut self,
        is_head: bool,
        host: &[u8],
        port: u16,
        path: &[u8],
        out_buf: &mut [u8],
        timeout_ticks: u64,
        clock: fn() -> u64,
        io: &mut I,
    ) -> Result<HttpReply, StackError> {
        if !self.cfg.link_up {
            return Err(StackError::NetDown);
        }
        if host.is_empty() || path.is_empty() || port == 0 || out_buf.len() < 256 {
            return Err(StackError::InvalidArg);
        }

        let t0 = clock();
        let dns =
            self.resolve_dns(host, [0; 4], timeout_ticks.min(2 * TICKS_PER_SEC), clock, io)?;
        let remote_ip = dns.ip;
        if self.cfg.is_loopback_or_self(remote_ip) {
            return Err(StackError::ConnRefused);
        }
        let dst_mac =
            self.resolve_next_hop_mac(remote_ip, timeout_ticks.min(TICKS_PER_SEC), clock, io)?;

        // 构造紧凑 HTTP/1.1 请求报文
        let mut req_bytes = [0u8; 768];
        let req_len = build_http_request(is_head, host, port, path, &mut req_bytes)
            .ok_or(StackError::InvalidArg)?;

        let local_port = self.alloc_ephemeral_port();
        let iss = self.alloc_iss(clock());
        self.counters.tcp_conns = self.counters.tcp_conns.saturating_add(1);

        let deadline = clock().saturating_add(timeout_ticks.max(TICKS_PER_SEC));
        let rto = (timeout_ticks / 5).clamp(TICKS_PER_SEC / 5, TICKS_PER_SEC);
        let mut tx_buf = [0u8; MAX_FRAME_BYTES];
        let mut rx_buf = [0u8; MAX_FRAME_BYTES];
        let mut auto_tx = [0u8; MAX_FRAME_BYTES];

        // 1. 三次握手：SYN -> SYN|ACK -> ACK
        let mut next_syn_at = clock();
        let rcv_nxt_init: u32;
        loop {
            let now = clock();
            if now >= deadline {
                return Err(StackError::Timeout);
            }
            if now >= next_syn_at {
                let n = encode_tcp_frame(
                    dst_mac,
                    self.cfg.mac,
                    self.cfg.ipv4,
                    remote_ip,
                    local_port,
                    port,
                    iss,
                    0,
                    TCP_SYN,
                    16384,
                    true,
                    &[],
                    &mut tx_buf,
                )
                .ok_or(StackError::InvalidArg)?;
                io.send_frame(&tx_buf[..n])?;
                next_syn_at = now.saturating_add(rto);
            }
            match io.recv_frame(&mut rx_buf)? {
                Some(rx_n) => {
                    let rx_at = clock();
                    if let Some(ip) = decode_ipv4_frame(&rx_buf[..rx_n]) {
                        if ip.dst_ip == self.cfg.ipv4
                            && ip.src_ip == remote_ip
                            && ip.proto == IPV4_PROTO_TCP
                        {
                            if let Some(seg) = decode_tcp(ip.src_ip, ip.dst_ip, ip.payload) {
                                if seg.src_port == port && seg.dst_port == local_port {
                                    if (seg.flags & TCP_RST) != 0 {
                                        return Err(StackError::ConnRefused);
                                    }
                                    if (seg.flags & (TCP_SYN | TCP_ACK)) == (TCP_SYN | TCP_ACK)
                                        && seg.ack == iss.wrapping_add(1)
                                    {
                                        rcv_nxt_init = seg.seq.wrapping_add(1);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if let Some(rep_n) =
                        self.ingest_background_frame(&rx_buf[..rx_n], rx_at, &mut auto_tx)
                    {
                        let _ = io.send_frame(&auto_tx[..rep_n]);
                    }
                }
                None => io.wait_step(),
            }
        }

        let snd_una_base = iss.wrapping_add(1);
        let snd_nxt = snd_una_base.wrapping_add(req_len as u32);
        let mut req_acked = false;
        let mut rcv_nxt = rcv_nxt_init;

        {
            let ack_n = encode_tcp_frame(
                dst_mac,
                self.cfg.mac,
                self.cfg.ipv4,
                remote_ip,
                local_port,
                port,
                snd_una_base,
                rcv_nxt,
                TCP_ACK,
                16384,
                false,
                &[],
                &mut tx_buf,
            )
            .ok_or(StackError::InvalidArg)?;
            io.send_frame(&tx_buf[..ack_n])?;
        }

        let mut next_req_tx = clock();
        let mut raw_written = 0usize;
        let mut truncated = false;
        let mut parsed_hdrs: Option<ParsedHttpHeaders> = None;
        let mut peer_fin = false;
        let mut body_complete = false;

        while !peer_fin && !body_complete {
            let now = clock();
            if now >= deadline {
                return Err(StackError::Timeout);
            }
            if !req_acked && now >= next_req_tx {
                let n = encode_tcp_frame(
                    dst_mac,
                    self.cfg.mac,
                    self.cfg.ipv4,
                    remote_ip,
                    local_port,
                    port,
                    snd_una_base,
                    rcv_nxt,
                    TCP_PSH | TCP_ACK,
                    16384,
                    false,
                    &req_bytes[..req_len],
                    &mut tx_buf,
                )
                .ok_or(StackError::InvalidArg)?;
                io.send_frame(&tx_buf[..n])?;
                next_req_tx = now.saturating_add(rto);
            }

            match io.recv_frame(&mut rx_buf)? {
                Some(rx_n) => {
                    let rx_at = clock();
                    let mut handled_tcp = false;
                    if let Some(ip) = decode_ipv4_frame(&rx_buf[..rx_n]) {
                        if ip.dst_ip == self.cfg.ipv4
                            && ip.src_ip == remote_ip
                            && ip.proto == IPV4_PROTO_TCP
                        {
                            if let Some(seg) = decode_tcp(ip.src_ip, ip.dst_ip, ip.payload) {
                                if seg.src_port == port && seg.dst_port == local_port {
                                    handled_tcp = true;
                                    if (seg.flags & TCP_RST) != 0 {
                                        if raw_written > 0 && parsed_hdrs.is_some() {
                                            break;
                                        }
                                        return Err(StackError::ConnRefused);
                                    }
                                    if (seg.flags & TCP_ACK) != 0
                                        && seq_ge(seg.ack, snd_nxt)
                                    {
                                        req_acked = true;
                                    }

                                    let mut send_ack = false;
                                    if !seg.payload.is_empty() {
                                        let diff = rcv_nxt.wrapping_sub(seg.seq);
                                        if seg.seq == rcv_nxt {
                                            rcv_nxt = rcv_nxt.wrapping_add(seg.payload.len() as u32);
                                            let avail = out_buf.len().saturating_sub(raw_written);
                                            let ncopy = seg.payload.len().min(avail);
                                            out_buf[raw_written..raw_written + ncopy]
                                                .copy_from_slice(&seg.payload[..ncopy]);
                                            raw_written += ncopy;
                                            if ncopy < seg.payload.len() {
                                                truncated = true;
                                            }
                                            send_ack = true;
                                        } else if (diff as usize) < seg.payload.len()
                                            && diff < 0x8000_0000
                                        {
                                            let new_slice = &seg.payload[diff as usize..];
                                            rcv_nxt = rcv_nxt.wrapping_add(new_slice.len() as u32);
                                            let avail = out_buf.len().saturating_sub(raw_written);
                                            let ncopy = new_slice.len().min(avail);
                                            out_buf[raw_written..raw_written + ncopy]
                                                .copy_from_slice(&new_slice[..ncopy]);
                                            raw_written += ncopy;
                                            if ncopy < new_slice.len() {
                                                truncated = true;
                                            }
                                            send_ack = true;
                                        } else {
                                            send_ack = true;
                                        }
                                    }

                                    if (seg.flags & TCP_FIN) != 0
                                        && seg.seq.wrapping_add(seg.payload.len() as u32) == rcv_nxt
                                    {
                                        rcv_nxt = rcv_nxt.wrapping_add(1);
                                        peer_fin = true;
                                        send_ack = true;
                                    }

                                    if parsed_hdrs.is_none() {
                                        parsed_hdrs = try_parse_http_headers(&out_buf[..raw_written])?;
                                    }
                                    if let Some(hdr) = parsed_hdrs {
                                        if is_head {
                                            body_complete = true;
                                        } else if hdr.chunked && !truncated {
                                            if probe_chunked_complete(
                                                &out_buf[hdr.header_len..raw_written],
                                            )? {
                                                body_complete = true;
                                            }
                                        } else if let Some(clen) = hdr.content_length {
                                            if raw_written.saturating_sub(hdr.header_len) >= clen
                                                || truncated
                                            {
                                                body_complete = true;
                                            }
                                        }
                                    }

                                    if send_ack {
                                        let close_flags = if peer_fin || body_complete {
                                            TCP_FIN | TCP_ACK
                                        } else {
                                            TCP_ACK
                                        };
                                        let cur_seq = if req_acked { snd_nxt } else { snd_una_base };
                                        if let Some(ack_n) = encode_tcp_frame(
                                            dst_mac,
                                            self.cfg.mac,
                                            self.cfg.ipv4,
                                            remote_ip,
                                            local_port,
                                            port,
                                            cur_seq,
                                            rcv_nxt,
                                            close_flags,
                                            16384,
                                            false,
                                            &[],
                                            &mut tx_buf,
                                        ) {
                                            let _ = io.send_frame(&tx_buf[..ack_n]);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !handled_tcp {
                        if let Some(rep_n) =
                            self.ingest_background_frame(&rx_buf[..rx_n], rx_at, &mut auto_tx)
                        {
                            let _ = io.send_frame(&auto_tx[..rep_n]);
                        }
                    }
                }
                None => io.wait_step(),
            }
        }

        if !peer_fin {
            if let Some(fin_n) = encode_tcp_frame(
                dst_mac,
                self.cfg.mac,
                self.cfg.ipv4,
                remote_ip,
                local_port,
                port,
                snd_nxt,
                rcv_nxt,
                TCP_FIN | TCP_ACK,
                16384,
                false,
                &[],
                &mut tx_buf,
            ) {
                let _ = io.send_frame(&tx_buf[..fin_n]);
            }
        }

        let hdr = match parsed_hdrs {
            Some(h) => h,
            None => try_parse_http_headers(&out_buf[..raw_written])?.ok_or(StackError::Protocol)?,
        };

        let body_len = if is_head {
            0
        } else if hdr.chunked {
            if !truncated {
                let raw_body_len = raw_written.saturating_sub(hdr.header_len);
                decode_chunked_in_place(&mut out_buf[hdr.header_len..raw_written], raw_body_len)?
                    .ok_or(StackError::Protocol)?
            } else {
                raw_written.saturating_sub(hdr.header_len)
            }
        } else if let Some(clen) = hdr.content_length {
            let got = raw_written.saturating_sub(hdr.header_len);
            if got < clen && !truncated {
                return Err(StackError::Protocol);
            }
            got.min(clen)
        } else {
            raw_written.saturating_sub(hdr.header_len)
        };

        Ok(HttpReply {
            status_code: hdr.status_code,
            header_len: hdr.header_len,
            body_len,
            rtt_us: ticks_to_us(clock().saturating_sub(t0)),
            resolved_ip: remote_ip,
            truncated,
        })
    }
}

/// 二层帧传输抽象（供 `service-net` 活动渠道与主机单元测试实现）。
pub trait FrameIo {
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), StackError>;
    fn recv_frame(&mut self, buf: &mut [u8]) -> Result<Option<usize>, StackError>;
    fn wait_step(&mut self);
}

#[inline]
fn seq_ge(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) < 0x8000_0000
}

#[inline]
pub fn ticks_to_us(ticks: u64) -> u32 {
    let us = ticks.saturating_mul(1_000_000) / TICKS_PER_SEC;
    if us > u64::from(u32::MAX) {
        u32::MAX
    } else {
        us as u32
    }
}

fn append_bytes(dst: &mut [u8], pos: &mut usize, src: &[u8]) -> Option<()> {
    let end = pos.checked_add(src.len())?;
    if end > dst.len() {
        return None;
    }
    dst[*pos..end].copy_from_slice(src);
    *pos = end;
    Some(())
}

pub fn build_http_request(
    is_head: bool,
    host: &[u8],
    port: u16,
    path: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let mut pos = 0usize;
    append_bytes(out, &mut pos, if is_head { b"HEAD " } else { b"GET " })?;
    if !path.starts_with(b"/") {
        append_bytes(out, &mut pos, b"/")?;
    }
    append_bytes(out, &mut pos, path)?;
    append_bytes(out, &mut pos, b" HTTP/1.1\r\nHost: ")?;
    append_bytes(out, &mut pos, host)?;
    if port != 80 {
        append_bytes(out, &mut pos, b":")?;
        let mut pbuf = [0u8; 8];
        let plen = write_u32_dec(u32::from(port), &mut pbuf);
        append_bytes(out, &mut pos, &pbuf[..plen])?;
    }
    append_bytes(
        out,
        &mut pos,
        b"\r\nUser-Agent: ScriptOS-curl/0.1\r\nAccept: */*\r\nConnection: close\r\n\r\n",
    )?;
    Some(pos)
}

// ---- 内置零堆分配虚拟 L2 网关 / DNS / HTTP 对端（供 `SimulatedChannel` 与离线自检使用） ----

pub const VPEER_GW_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x02];
pub const VPEER_DNS_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x03];
pub const VPEER_WEB_MAC: [u8; 6] = [0x52, 0x55, 0x0a, 0x00, 0x02, 0x64];

/// 紧凑零缓冲虚拟对端状态（`< 64 B`，安全放入 `SimulatedChannel` 4 KiB 状态窗）。
#[derive(Clone, Copy, Debug)]
pub struct VirtualPeer {
    server_seq: u32,
}

impl Default for VirtualPeer {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualPeer {
    pub const fn new() -> Self {
        Self {
            server_seq: 0x7000_1000,
        }
    }

    fn mac_for_ip(ip: [u8; 4]) -> Option<[u8; 6]> {
        if ip == DEFAULT_GATEWAY_IPV4 {
            Some(VPEER_GW_MAC)
        } else if ip == DEFAULT_DNS_IPV4 {
            Some(VPEER_DNS_MAC)
        } else if ip == DEFAULT_EXAMPLE_IPV4 {
            Some(VPEER_WEB_MAC)
        } else {
            None
        }
    }

    /// 判断一帧是否为应由虚拟 L2 对端接管的合法 ARP / IPv4 帧。
    pub fn handles_frame(frame: &[u8]) -> bool {
        match ethertype_of(frame) {
            Some(ETHERTYPE_ARP) => decode_arp_frame(frame).is_some_and(|a| {
                (a.op == ARP_OP_REQUEST || a.op == ARP_OP_REPLY) && Self::mac_for_ip(a.tpa).is_some()
            }),
            Some(ETHERTYPE_IPV4) => {
                decode_ipv4_frame(frame).is_some_and(|ip| Self::mac_for_ip(ip.dst_ip).is_some())
            }
            _ => false,
        }
    }

    /// 处理一帧发往虚拟对端（`10.0.2.2` / `10.0.2.3` / `10.0.2.100`）的 L2 帧，
    /// 通过回调 `emit` 输出 `0..=2` 帧标准以太网应答帧。
    pub fn process_frame<F>(&mut self, frame: &[u8], mut emit: F)
    where
        F: FnMut(&[u8]),
    {
        let mut out = [0u8; MAX_FRAME_BYTES];
        match ethertype_of(frame) {
            Some(ETHERTYPE_ARP) => {
                let Some(arp) = decode_arp_frame(frame) else {
                    return;
                };
                if arp.op == ARP_OP_REQUEST {
                    if let Some(my_mac) = Self::mac_for_ip(arp.tpa) {
                        let rep = ArpPacket {
                            op: ARP_OP_REPLY,
                            sha: my_mac,
                            spa: arp.tpa,
                            tha: arp.sha,
                            tpa: arp.spa,
                        };
                        if let Some(n) = encode_arp_frame(arp.sha, my_mac, &rep, &mut out) {
                            emit(&out[..n]);
                        }
                    }
                }
            }
            Some(ETHERTYPE_IPV4) => {
                let Some(ip) = decode_ipv4_frame(frame) else {
                    return;
                };
                let Some(my_mac) = Self::mac_for_ip(ip.dst_ip) else {
                    return;
                };
                match ip.proto {
                    IPV4_PROTO_ICMP => {
                        if let Some((ICMP_ECHO_REQUEST, ident, seq, data)) =
                            decode_icmp_echo(ip.payload)
                        {
                            if let Some(n) = encode_icmp_echo_frame(
                                ip.src_mac,
                                my_mac,
                                ip.dst_ip,
                                ip.src_ip,
                                ICMP_ECHO_REPLY,
                                ident,
                                seq,
                                data,
                                &mut out,
                            ) {
                                emit(&out[..n]);
                            }
                        }
                    }
                    IPV4_PROTO_UDP => {
                        if let Some((sport, DNS_PORT, udp_payload)) =
                            decode_udp(ip.src_ip, ip.dst_ip, ip.payload)
                        {
                            let mut dns_ans = [0u8; 384];
                            if let Some(ans_len) = build_vpeer_dns_reply(udp_payload, &mut dns_ans)
                            {
                                if let Some(n) = encode_udp_frame(
                                    ip.src_mac,
                                    my_mac,
                                    ip.dst_ip,
                                    ip.src_ip,
                                    DNS_PORT,
                                    sport,
                                    &dns_ans[..ans_len],
                                    &mut out,
                                ) {
                                    emit(&out[..n]);
                                }
                            }
                        }
                    }
                    IPV4_PROTO_TCP => {
                        let Some(seg) = decode_tcp(ip.src_ip, ip.dst_ip, ip.payload) else {
                            return;
                        };
                        if (seg.flags & TCP_RST) != 0 {
                            return;
                        }
                        if seg.dst_port != 80 && seg.dst_port != 8080 {
                            let ack_val = seg
                                .seq
                                .wrapping_add(seg.payload.len() as u32)
                                .wrapping_add(u32::from((seg.flags & TCP_SYN) != 0));
                            if let Some(n) = encode_tcp_frame(
                                ip.src_mac,
                                my_mac,
                                ip.dst_ip,
                                ip.src_ip,
                                seg.dst_port,
                                seg.src_port,
                                0,
                                ack_val,
                                TCP_RST | TCP_ACK,
                                0,
                                false,
                                &[],
                                &mut out,
                            ) {
                                emit(&out[..n]);
                            }
                            return;
                        }
                        if (seg.flags & TCP_SYN) != 0 && (seg.flags & TCP_ACK) == 0 {
                            let iss = self.server_seq;
                            self.server_seq = self.server_seq.wrapping_add(32_768);
                            if let Some(n) = encode_tcp_frame(
                                ip.src_mac,
                                my_mac,
                                ip.dst_ip,
                                ip.src_ip,
                                seg.dst_port,
                                seg.src_port,
                                iss,
                                seg.seq.wrapping_add(1),
                                TCP_SYN | TCP_ACK,
                                16384,
                                true,
                                &[],
                                &mut out,
                            ) {
                                emit(&out[..n]);
                            }
                            return;
                        }
                        if !seg.payload.is_empty() {
                            let mut http_resp = [0u8; 1024];
                            let resp_len = build_vpeer_http_response(seg.payload, &mut http_resp);
                            let cli_nxt = seg.seq.wrapping_add(seg.payload.len() as u32);
                            let srv_seq = seg.ack;
                            if let Some(n) = encode_tcp_frame(
                                ip.src_mac,
                                my_mac,
                                ip.dst_ip,
                                ip.src_ip,
                                seg.dst_port,
                                seg.src_port,
                                srv_seq,
                                cli_nxt,
                                TCP_PSH | TCP_FIN | TCP_ACK,
                                16384,
                                false,
                                &http_resp[..resp_len],
                                &mut out,
                            ) {
                                emit(&out[..n]);
                            }
                            return;
                        }
                        if (seg.flags & TCP_FIN) != 0 {
                            if let Some(n) = encode_tcp_frame(
                                ip.src_mac,
                                my_mac,
                                ip.dst_ip,
                                ip.src_ip,
                                seg.dst_port,
                                seg.src_port,
                                seg.ack,
                                seg.seq.wrapping_add(1),
                                TCP_ACK,
                                16384,
                                false,
                                &[],
                                &mut out,
                            ) {
                                emit(&out[..n]);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn build_vpeer_dns_reply(query: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut qname = [0u8; DNS_NAME_MAX];
    let (txid, qlen, qtype, q_end) = decode_dns_question(query, &mut qname)?;
    if q_end > query.len() || out.len() < q_end + 64 {
        return None;
    }
    let name = &qname[..qlen];
    let resolved = if name == b"example.sos" {
        Some((DEFAULT_EXAMPLE_IPV4, 300u32, false))
    } else if name == b"gateway.sos" {
        Some((DEFAULT_GATEWAY_IPV4, 300u32, false))
    } else if name == b"dns.sos" {
        Some((DEFAULT_DNS_IPV4, 300u32, false))
    } else if name == b"sos.local" {
        Some((DEFAULT_GUEST_IPV4, 300u32, false))
    } else if name == b"api.sos" {
        Some((DEFAULT_EXAMPLE_IPV4, 120u32, true))
    } else {
        None
    };

    out[..q_end].copy_from_slice(&query[..q_end]);
    out[0..2].copy_from_slice(&txid.to_be_bytes());

    if qtype != 1 {
        // 非 A 查询：返回 NOERROR + ANCOUNT=0
        out[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
        out[6..12].fill(0);
        return Some(q_end);
    }

    let Some((ip, ttl, with_cname)) = resolved else {
        // NXDOMAIN (RCODE = 3)
        out[2..4].copy_from_slice(&0x8183u16.to_be_bytes());
        out[6..12].fill(0);
        return Some(q_end);
    };

    out[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
    out[6..8].copy_from_slice(&(if with_cname { 2u16 } else { 1u16 }).to_be_bytes());
    out[8..12].fill(0);
    let mut pos = q_end;
    if with_cname {
        // Answer 1: api.sos (ptr 0xc00c) -> CNAME example.sos
        out[pos..pos + 2].copy_from_slice(&0xc00cu16.to_be_bytes());
        out[pos + 2..pos + 4].copy_from_slice(&5u16.to_be_bytes()); // CNAME
        out[pos + 4..pos + 6].copy_from_slice(&1u16.to_be_bytes()); // IN
        out[pos + 6..pos + 10].copy_from_slice(&ttl.to_be_bytes());
        let target = b"\x07example\x03sos\x00";
        out[pos + 10..pos + 12].copy_from_slice(&(target.len() as u16).to_be_bytes());
        pos += 12;
        let cname_target_off = pos;
        out[pos..pos + target.len()].copy_from_slice(target);
        pos += target.len();

        // Answer 2: compressed ptr to CNAME target -> A ip
        let ptr = 0xc000u16 | (cname_target_off as u16);
        out[pos..pos + 2].copy_from_slice(&ptr.to_be_bytes());
    } else {
        out[pos..pos + 2].copy_from_slice(&0xc00cu16.to_be_bytes());
    }
    out[pos + 2..pos + 4].copy_from_slice(&1u16.to_be_bytes()); // A
    out[pos + 4..pos + 6].copy_from_slice(&1u16.to_be_bytes()); // IN
    out[pos + 6..pos + 10].copy_from_slice(&ttl.to_be_bytes());
    out[pos + 10..pos + 12].copy_from_slice(&4u16.to_be_bytes());
    out[pos + 12..pos + 16].copy_from_slice(&ip);
    Some(pos + 16)
}

fn build_vpeer_http_response(req: &[u8], out: &mut [u8]) -> usize {
    let line_end = req.iter().position(|&b| b == b'\r' || b == b'\n').unwrap_or(req.len());
    let first = &req[..line_end];
    let (is_head, rest) = if let Some(r) = first.strip_prefix(b"HEAD ") {
        (true, r)
    } else if let Some(r) = first.strip_prefix(b"GET ") {
        (false, r)
    } else {
        (false, &b"/"[..])
    };
    let path_end = rest.iter().position(|&b| b == b' ').unwrap_or(rest.len());
    let path = &rest[..path_end];

    if path == b"/chunked" {
        let hdr = b"HTTP/1.1 200 OK\r\nServer: ScriptOS-vpeer/0.1\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        let body = b"9\r\nScriptOS-\r\n7\r\nchunked\r\n3\r\n-ok\r\n0\r\n\r\n";
        let mut pos = 0usize;
        let _ = append_bytes(out, &mut pos, hdr);
        if !is_head {
            let _ = append_bytes(out, &mut pos, body);
        }
        return pos;
    }

    let (status_line, content_type, body): (&[u8], &[u8], &[u8]) = if path == b"/" || path == b"/index.html" {
        (
            b"HTTP/1.1 200 OK\r\n",
            b"text/plain",
            b"ScriptOS network stack ok\nchannel: l2-http1.1\n",
        )
    } else if path == b"/status" {
        (
            b"HTTP/1.1 200 OK\r\n",
            b"application/json",
            b"{\"os\":\"ScriptOS\",\"net\":\"up\",\"proto\":\"tcp/http1.1\"}\n",
        )
    } else {
        (
            b"HTTP/1.1 404 Not Found\r\n",
            b"text/plain",
            b"404 not found\n",
        )
    };

    let mut pos = 0usize;
    let _ = append_bytes(out, &mut pos, status_line);
    let _ = append_bytes(out, &mut pos, b"Server: ScriptOS-vpeer/0.1\r\nContent-Type: ");
    let _ = append_bytes(out, &mut pos, content_type);
    let _ = append_bytes(out, &mut pos, b"\r\nContent-Length: ");
    let mut clen_buf = [0u8; 12];
    let clen_n = write_u32_dec(body.len() as u32, &mut clen_buf);
    let _ = append_bytes(out, &mut pos, &clen_buf[..clen_n]);
    let _ = append_bytes(out, &mut pos, b"\r\nConnection: close\r\n\r\n");
    if !is_head {
        let _ = append_bytes(out, &mut pos, body);
    }
    pos
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use core::cell::Cell;
    use std::vec::Vec;

    std::thread_local! {
        static FAKE_TICKS: Cell<u64> = const { Cell::new(10_000_000) };
    }

    fn clock() -> u64 {
        FAKE_TICKS.with(|c| c.get())
    }

    fn advance_us(us: u64) {
        FAKE_TICKS.with(|c| c.set(c.get() + (us * TICKS_PER_SEC) / 1_000_000));
    }

    #[test]
    fn ipv4_cidr_mac_and_url_parsers_enforce_strict_syntax() {
        assert_eq!(parse_ipv4_literal(b"10.0.2.15"), Some([10, 0, 2, 15]));
        assert_eq!(parse_ipv4_literal(b"255.255.255.0"), Some([255, 255, 255, 0]));
        assert_eq!(parse_ipv4_literal(b"10.0.2.256"), None);
        assert_eq!(parse_ipv4_literal(b"10.01.2.3"), None);
        assert_eq!(parse_ipv4_literal(b"10.0.2"), None);

        assert_eq!(parse_cidr_v4(b"192.168.1.10/24"), Some(([192, 168, 1, 10], 24)));
        assert_eq!(parse_cidr_v4(b"10.0.0.1/33"), None);

        let mut ip_txt = [0u8; 16];
        let n = format_ipv4([10, 0, 2, 100], &mut ip_txt);
        assert_eq!(&ip_txt[..n], b"10.0.2.100");

        let mut mac_txt = [0u8; 18];
        let mn = format_mac([0x52, 0x55, 0x0a, 0x00, 0x02, 0x0f], &mut mac_txt);
        assert_eq!(&mac_txt[..mn], b"52:55:0a:00:02:0f");

        assert_eq!(
            parse_http_url(b"http://example.sos:8080/status?v=1"),
            Some(ParsedHttpUrl {
                host: b"example.sos",
                port: 8080,
                path: b"/status?v=1",
            })
        );
        assert_eq!(
            parse_http_url(b"example.sos"),
            Some(ParsedHttpUrl {
                host: b"example.sos",
                port: 80,
                path: b"/",
            })
        );
        assert_eq!(parse_http_url(b"https://example.sos/"), None);
    }

    #[test]
    fn dns_pointer_loop_is_bounded_and_rejected() {
        // 构造自指压缩指针环路（offset 12 -> 0xc00c）
        let mut pkt = [0u8; 24];
        pkt[0..2].copy_from_slice(&0x1234u16.to_be_bytes());
        pkt[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
        pkt[4..6].copy_from_slice(&1u16.to_be_bytes());
        pkt[6..8].copy_from_slice(&1u16.to_be_bytes());
        pkt[12..14].copy_from_slice(&0xc00cu16.to_be_bytes());
        assert_eq!(decode_dns_response_a(0x1234, &pkt), Err(StackError::Protocol));
    }

    struct SimIo {
        _backing: Vec<u8>,
        ch: crate::simulated::SimulatedChannel,
    }

    impl SimIo {
        fn new() -> Self {
            let backing = std::vec![0u8; crate::simulated::SIM_QUEUE_CAP * crate::simulated::SIM_FRAME_MAX];
            let va = backing.as_ptr() as usize;
            let ch = crate::simulated::SimulatedChannel::new(va, clock);
            Self { _backing: backing, ch }
        }
    }

    impl FrameIo for SimIo {
        fn send_frame(&mut self, frame: &[u8]) -> Result<(), StackError> {
            self.ch.send(frame).map_err(|_| StackError::DeviceError)
        }
        fn recv_frame(&mut self, buf: &mut [u8]) -> Result<Option<usize>, StackError> {
            match self.ch.recv(buf) {
                Ok(n) => Ok(Some(n)),
                Err(crate::channel::ChannelError::NotReady) => Ok(None),
                Err(crate::channel::ChannelError::BufferTooSmall) => Err(StackError::BufferTooSmall),
                Err(crate::channel::ChannelError::DeviceError) => Err(StackError::DeviceError),
            }
        }
        fn wait_step(&mut self) {
            advance_us(1000);
        }
    }

    #[test]
    fn net_engine_end_to_end_ping_dns_cname_http_chunked_and_rst_over_simulated_channel() {
        assert!(core::mem::size_of::<crate::simulated::SimulatedChannel>() < 4096);
        FAKE_TICKS.with(|c| c.set(10_000_000));
        let mut engine = NetEngine::new();
        let mut io = SimIo::new();

        // 1. Loopback & remote gateway ICMP Echo
        let lo = engine
            .ping([127, 0, 0, 1], 0x42, 1, 32, TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(lo.ttl, 64);
        let gw = engine
            .ping(DEFAULT_GATEWAY_IPV4, 0x42, 2, 32, TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(gw.src_ip, DEFAULT_GATEWAY_IPV4);
        assert_eq!(gw.reply_bytes, 40);
        assert!(gw.rtt_us >= 1500);

        // 2. DNS wire query (with CNAME + compressed pointer for api.sos), cache hit, and NXDOMAIN
        let r1 = engine
            .resolve_dns(b"api.sos", [0; 4], TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(r1.ip, DEFAULT_EXAMPLE_IPV4);
        assert_eq!(r1.source, 2); // wire

        let r2 = engine
            .resolve_dns(b"API.SOS.", [0; 4], TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(r2.ip, DEFAULT_EXAMPLE_IPV4);
        assert_eq!(r2.source, 1); // cache hit

        let nx = engine.resolve_dns(b"missing.sos", [0; 4], TICKS_PER_SEC, clock, &mut io);
        assert_eq!(nx, Err(StackError::DnsNxDomain));

        // 3. HTTP/1.1 GET /, GET /chunked, HEAD /status, and closed port 9999 -> ConnRefused
        let mut out = [0u8; 4096];
        let ok = engine
            .http_request(false, b"example.sos", 80, b"/", &mut out, 2 * TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(ok.status_code, 200);
        assert_eq!(
            &out[ok.header_len..ok.header_len + ok.body_len],
            b"ScriptOS network stack ok\nchannel: l2-http1.1\n"
        );

        let ch = engine
            .http_request(false, b"example.sos", 80, b"/chunked", &mut out, 2 * TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(ch.status_code, 200);
        assert_eq!(
            &out[ch.header_len..ch.header_len + ch.body_len],
            b"ScriptOS-chunked-ok"
        );

        let hd = engine
            .http_request(true, b"example.sos", 80, b"/status", &mut out, 2 * TICKS_PER_SEC, clock, &mut io)
            .unwrap();
        assert_eq!(hd.status_code, 200);
        assert_eq!(hd.body_len, 0);

        let rst = engine.http_request(false, b"example.sos", 9999, b"/", &mut out, 2 * TICKS_PER_SEC, clock, &mut io);
        assert_eq!(rst, Err(StackError::ConnRefused));
    }
}

