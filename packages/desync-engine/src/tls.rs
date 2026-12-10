//! TLS ClientHello construction and ServerHello detection.
//!
//! We build a valid-enough ClientHello that real servers (including
//! reality-style fronts) will answer with a ServerHello, and detect the
//! ServerHello on the way back. SNI offsets come from `mglaroute-anti-dpi`'s
//! parser so the strategy can split around the host name.

pub use mglaroute_anti_dpi::tls::{find_sni, Sni};

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

/// Build a TLS ClientHello record whose only extension carrying the host is a
/// `server_name` (SNI) plus a couple of benign extensions. `random` is the
/// 32-byte client random.
pub fn build_client_hello(host: &str, random: [u8; 32]) -> Vec<u8> {
    let host_bytes = host.as_bytes();

    // server_name extension body: list len, name type, name len, name.
    let mut sni = Vec::new();
    push_u16(&mut sni, (host_bytes.len() + 3) as u16); // server name list length
    sni.push(0); // name type host_name
    push_u16(&mut sni, host_bytes.len() as u16);
    sni.extend_from_slice(host_bytes);

    let mut exts = Vec::new();
    // SNI (0x0000)
    push_u16(&mut exts, 0x0000);
    push_u16(&mut exts, sni.len() as u16);
    exts.extend_from_slice(&sni);
    // supported_groups (0x000a): x25519
    push_u16(&mut exts, 0x000a);
    push_u16(&mut exts, 4);
    push_u16(&mut exts, 2);
    push_u16(&mut exts, 0x001d);
    // signature_algorithms (0x000d): ecdsa_secp256r1_sha256
    push_u16(&mut exts, 0x000d);
    push_u16(&mut exts, 4);
    push_u16(&mut exts, 2);
    push_u16(&mut exts, 0x0403);
    // supported_versions (0x002b): list_len=2, TLS 1.3 (0x0304), TLS 1.2
    // (0x0303). Body is exactly [0x02, 0x03, 0x04, 0x03, 0x03].
    push_u16(&mut exts, 0x002b);
    push_u16(&mut exts, 5);
    exts.extend_from_slice(&[0x02, 0x03, 0x04, 0x03, 0x03]);
    // key_share (0x0033): fixed synthetic 32-byte X25519 u-coordinate. Only a
    // ServerHello is needed for validation; no key agreement is performed,
    // so a documented all-nonzero key_exchange value is sufficient.
    // Never log these bytes. RFC 8446 §4.2.8 client_shares length is 36:
    // group (2) + key_len (2) + key_exchange (32); extension body is 38.
    push_u16(&mut exts, 0x0033);
    push_u16(&mut exts, 38);
    push_u16(&mut exts, 36);
    push_u16(&mut exts, 0x001d);
    push_u16(&mut exts, 32);
    exts.extend_from_slice(&[0x4a, 0x6a, 0x1c, 0x01]);
    exts.extend_from_slice(&[0x2f; 28]);

    // Handshake body.
    let mut body = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]); // client_version TLS1.2
    body.extend_from_slice(&random);
    body.push(0); // session_id length 0
    push_u16(&mut body, 2); // cipher_suites length
    push_u16(&mut body, 0x1301); // TLS_AES_128_GCM_SHA256
    body.push(1); // compression methods length
    body.push(0); // null compression
    push_u16(&mut body, exts.len() as u16);
    body.extend_from_slice(&exts);

    // Handshake header: type 0x01 (client_hello) + 3-byte length.
    let mut hs = Vec::with_capacity(4 + body.len());
    hs.push(0x01);
    let blen = body.len();
    hs.push((blen >> 16) as u8);
    hs.push((blen >> 8) as u8);
    hs.push(blen as u8);
    hs.extend_from_slice(&body);

    // Record header: content type 0x16, version 0x0301, 2-byte length.
    let mut rec = Vec::with_capacity(5 + hs.len());
    rec.push(0x16);
    rec.extend_from_slice(&[0x03, 0x01]);
    push_u16(&mut rec, hs.len() as u16);
    rec.extend_from_slice(&hs);
    rec
}

/// True if `data` begins with a TLS handshake record carrying a ServerHello
/// (handshake type 0x02).
pub fn is_server_hello(data: &[u8]) -> bool {
    data.len() >= 6 && data[0] == 0x16 && data[5] == 0x02
}
