//! IPv4 + TCP packet construction and parsing.
//!
//! Everything here is scope-limited to what the engine needs: build a TCP
//! segment carrying a payload with an optional TCP Timestamp option and a
//! chosen IP TTL, and parse a received segment enough to drive the state
//! machine (4-tuple, seq/ack, flags, Timestamp, payload offset, TTL).

pub const TCP_FIN: u8 = 0x01;
pub const TCP_SYN: u8 = 0x02;
pub const TCP_RST: u8 = 0x04;
pub const TCP_PSH: u8 = 0x08;
pub const TCP_ACK: u8 = 0x10;

/// TCP Timestamp option values (RFC 1323).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TcpOptions {
    pub ts_val: Option<u32>,
    pub ts_ecr: Option<u32>,
}

impl TcpOptions {
    pub const fn none() -> Self {
        TcpOptions { ts_val: None, ts_ecr: None }
    }
    pub const fn ts(val: u32, ecr: u32) -> Self {
        TcpOptions { ts_val: Some(val), ts_ecr: Some(ecr) }
    }
}

/// Marker newtype over a fully-built IPv4 packet. Unused as data here; defined
/// for a clear return type from builders if needed later.
pub type IpPacket = Vec<u8>;

/// Parsed view of a received IPv4+TCP packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTcp {
    /// IPv4 identification field from bytes `[4..6]` of the IP header.
    pub ip_id: u16,
    pub src: [u8; 4],
    pub dst: [u8; 4],
    pub src_port: u16,
    pub dst_port: u16,
    pub seq: u32,
    pub ack: u32,
    pub flags: u8,
    pub ttl: u8,
    pub ts_val: Option<u32>,
    pub ts_ecr: Option<u32>,
    /// Offset of the TCP payload within the raw buffer.
    pub payload_off: usize,
}

fn be16(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}
fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

fn rd16(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}
fn rd32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// One's-complement checksum over `data`.
fn checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        i += 2;
    }
    if i < data.len() {
        sum += (data[i] as u32) << 8;
    }
    while (sum >> 16) != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// Encode TCP options: `NOP,NOP` then `TS` (kind 8, len 10), padded to a
/// multiple of 4 bytes with NOPs. Returns an empty vec when no TS is set.
fn encode_options(opts: &TcpOptions) -> Vec<u8> {
    match opts.ts_val {
        None => Vec::new(),
        Some(val) => {
            let ecr = opts.ts_ecr.unwrap_or(0);
            let mut o = Vec::with_capacity(12);
            o.push(1); // NOP
            o.push(1); // NOP
            o.push(8); // TS kind
            o.push(10); // length
            o.extend_from_slice(&be32(val));
            o.extend_from_slice(&be32(ecr));
            while o.len() % 4 != 0 {
                o.push(1); // NOP padding
            }
            o
        }
    }
}

/// Build an IPv4 + TCP segment. IP header has no options (IHL 5).
///
/// Argument order: `src, dst, ttl, df, ip_id, src_port, dst_port, seq, ack,
/// flags, window, options, payload`. `ip_id` is written verbatim into IPv4
/// bytes `[4..6]`; callers that do not care pass `0`.
#[allow(clippy::too_many_arguments)]
pub fn build_ipv4_tcp(
    src: [u8; 4],
    dst: [u8; 4],
    ttl: u8,
    df: bool,
    ip_id: u16,
    src_port: u16,
    dst_port: u16,
    seq: u32,
    ack: u32,
    flags: u8,
    window: u16,
    options: &TcpOptions,
    payload: &[u8],
) -> IpPacket {
    let tcp_opts = encode_options(options);
    let tcp_hdr_len = 20 + tcp_opts.len();
    let data_offset_words = (tcp_hdr_len / 4) as u8;
    let total_len = 20 + tcp_hdr_len + payload.len();

    // TCP segment (header without checksum field, then payload).
    let mut tcp = Vec::with_capacity(tcp_hdr_len + payload.len());
    tcp.extend_from_slice(&be16(src_port));
    tcp.extend_from_slice(&be16(dst_port));
    tcp.extend_from_slice(&be32(seq));
    tcp.extend_from_slice(&be32(ack));
    tcp.push(data_offset_words << 4); // data offset | reserved
    tcp.push(flags);
    tcp.extend_from_slice(&be16(window));
    tcp.extend_from_slice(&be16(0)); // checksum placeholder
    tcp.extend_from_slice(&be16(0)); // urgent pointer
    tcp.extend_from_slice(&tcp_opts);
    tcp.extend_from_slice(payload);

    // Pseudo-header for the TCP checksum.
    let mut pseudo = Vec::with_capacity(12 + tcp.len());
    pseudo.extend_from_slice(&src);
    pseudo.extend_from_slice(&dst);
    pseudo.push(0);
    pseudo.push(6); // protocol TCP
    pseudo.extend_from_slice(&be16(tcp.len() as u16));
    pseudo.extend_from_slice(&tcp);
    let tcp_cksum = checksum(&pseudo);
    tcp[16..18].copy_from_slice(&be16(tcp_cksum));

    // IPv4 header.
    let mut ip = Vec::with_capacity(20 + tcp.len());
    ip.push(0x45); // version 4, IHL 5
    ip.push(0);
    ip.extend_from_slice(&be16(total_len as u16));
    ip.extend_from_slice(&be16(ip_id)); // id
    let flags_off = if df { 0x4000u16 } else { 0u16 };
    ip.extend_from_slice(&be16(flags_off));
    ip.push(ttl);
    ip.push(6); // protocol TCP
    ip.extend_from_slice(&be16(0)); // header checksum placeholder
    ip.extend_from_slice(&src);
    ip.extend_from_slice(&dst);
    let ip_cksum = checksum(&ip);
    ip[10..12].copy_from_slice(&be16(ip_cksum));

    ip.extend_from_slice(&tcp);
    ip
}

/// Parse an IPv4+TCP packet. Returns `None` for anything malformed or non-TCP.
pub fn parse_ipv4_tcp(raw: &[u8]) -> Option<ParsedTcp> {
    if raw.len() < 20 {
        return None;
    }
    if raw[0] >> 4 != 4 {
        return None;
    }
    let ihl = (raw[0] & 0x0f) as usize * 4;
    if ihl < 20 || raw.len() < ihl {
        return None;
    }
    let total_len = rd16(raw, 2) as usize;
    let end = total_len.min(raw.len());
    if end < ihl || end < ihl + 20 {
        return None;
    }
    if raw[9] != 6 {
        return None; // not TCP
    }
    let ttl = raw[8];
    let src = [raw[12], raw[13], raw[14], raw[15]];
    let dst = [raw[16], raw[17], raw[18], raw[19]];

    let t = ihl; // tcp header start
    if end < t + 20 {
        return None;
    }
    let src_port = rd16(raw, t);
    let dst_port = rd16(raw, t + 2);
    let seq = rd32(raw, t + 4);
    let ack = rd32(raw, t + 8);
    let data_off = (raw[t + 12] >> 4) as usize * 4;
    if data_off < 20 || t + data_off > end {
        return None;
    }
    let flags = raw[t + 13];

    // Parse options for TS.
    let mut ts_val = None;
    let mut ts_ecr = None;
    let mut o = t + 20;
    let opt_end = t + data_off;
    while o < opt_end {
        let kind = raw[o];
        if kind == 0 {
            break;
        }
        if kind == 1 {
            o += 1;
            continue;
        }
        if o + 1 >= opt_end {
            break;
        }
        let len = raw[o + 1] as usize;
        if len < 2 || o + len > opt_end {
            break;
        }
        if kind == 8 && len == 10 {
            ts_val = Some(rd32(raw, o + 2));
            ts_ecr = Some(rd32(raw, o + 6));
        }
        o += len;
    }

    Some(ParsedTcp {
        ip_id: rd16(raw, 4),
        src,
        dst,
        src_port,
        dst_port,
        seq,
        ack,
        flags,
        ttl,
        ts_val,
        ts_ecr,
        payload_off: t + data_off,
    })
}

/// Verify the IP header checksum and the TCP checksum of a parsed packet.
pub fn ipv4_tcp_checksum_ok(raw: &[u8]) -> bool {
    let p = match parse_ipv4_tcp(raw) {
        Some(p) => p,
        None => return false,
    };
    let ihl = (raw[0] & 0x0f) as usize * 4;
    // IP header checksum.
    if checksum(&raw[..ihl]) != 0 {
        return false;
    }
    // TCP checksum needs the pseudo-header + the full TCP segment.
    let tcp = &raw[ihl..p.payload_off.max(ihl)];
    let _ = tcp;
    let tcp_seg = &raw[ihl..];
    let mut pseudo = Vec::with_capacity(12 + tcp_seg.len());
    pseudo.extend_from_slice(&p.src);
    pseudo.extend_from_slice(&p.dst);
    pseudo.push(0);
    pseudo.push(6);
    pseudo.extend_from_slice(&(tcp_seg.len() as u16).to_be_bytes());
    pseudo.extend_from_slice(tcp_seg);
    checksum(&pseudo) == 0
}
