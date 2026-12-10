use desync_engine::tls::{build_client_hello, find_sni, is_server_hello};

fn extension<'a>(hello: &'a [u8], needle_type: u16) -> &'a [u8] {
    // Skip TLS record header (5), handshake header (4), then version(2),
    // random(32), session_len(1), cipher list(2 + 2), compression(1 + 1),
    // extensions length(2).
    let mut off = 5 + 4 + 2 + 32 + 1 + 2 + 2 + 1 + 1 + 2;
    assert_eq!(hello[0], 0x16, "TLS handshake record");
    assert_eq!(hello[5], 0x01, "ClientHello handshake");
    while off + 4 <= hello.len() {
        let typ = u16::from_be_bytes([hello[off], hello[off + 1]]);
        let len = u16::from_be_bytes([hello[off + 2], hello[off + 3]]) as usize;
        let body = &hello[off + 4..off + 4 + len];
        if typ == needle_type {
            return body;
        }
        off += 4 + len;
    }
    panic!("extension {needle_type:#06x} not found");
}

#[test]
fn client_hello_has_tls13_supported_versions() {
    let hello = build_client_hello("example.com", [0x44; 32]);
    let body = extension(&hello, 0x002b);
    assert_eq!(body.len(), 5);
    assert_eq!(body, &[0x02, 0x03, 0x04, 0x03, 0x03]);
}

#[test]
fn client_hello_has_key_share() {
    let hello = build_client_hello("example.com", [0x44; 32]);
    let body = extension(&hello, 0x0033);
    assert_eq!(body.len(), 38, "key_share extension body length");

    let client_shares_len = u16::from_be_bytes([body[0], body[1]]) as usize;
    assert_eq!(client_shares_len, 36, "RFC 8446 client_shares vector length");
    assert_eq!(client_shares_len + 2, body.len(), "vector consumes extension");

    let entry = &body[2..];
    assert_eq!(entry.len(), 36, "single KeyShareEntry length");
    let group = u16::from_be_bytes([entry[0], entry[1]]);
    let key_len = u16::from_be_bytes([entry[2], entry[3]]) as usize;
    assert_eq!(group, 0x001d, "x25519 group");
    assert_eq!(key_len, 32, "x25519 key_exchange length");
    assert_eq!(4 + key_len, entry.len(), "entry consumes all remaining bytes");

    let expected_key = [&[0x4a, 0x6a, 0x1c, 0x01][..], &[0x2f; 28][..]].concat();
    assert_eq!(&entry[4..], expected_key.as_slice(), "synthetic u-coordinate");
}

#[test]
fn tls13_hello_keeps_sni_and_server_hello_detection() {
    let hello = build_client_hello("example.com", [0x44; 32]);
    let sni = find_sni(&hello).expect("sni");
    assert_eq!(&hello[sni.start..sni.start + sni.len], b"example.com");
    assert!(is_server_hello(&[0x16, 0x03, 0x03, 0x00, 0x04, 0x02, 0, 0, 0, 0]));
}
use mglaroute_anti_dpi::tls::is_tls_client_hello;

#[test]
fn builds_valid_client_hello_with_sni() {
    let hello = build_client_hello("example.com", [0x11; 32]);
    assert!(is_tls_client_hello(&hello), "must be a TLS ClientHello");
    let sni = find_sni(&hello).expect("sni located");
    assert_eq!(sni.host(&hello), Some(&b"example.com"[..]));
}

#[test]
fn sni_offsets_point_at_host_bytes() {
    let hello = build_client_hello("reality.example.net", [0x22; 32]);
    let sni = find_sni(&hello).expect("sni");
    assert_eq!(&hello[sni.start..sni.start + sni.len], b"reality.example.net");
}

#[test]
fn detects_server_hello() {
    let sh = [0x16, 0x03, 0x03, 0x00, 0x04, 0x02, 0x00, 0x00, 0x00];
    assert!(is_server_hello(&sh));
}

#[test]
fn does_not_mistake_client_hello_for_server_hello() {
    let hello = build_client_hello("example.com", [0x33; 32]);
    assert!(!is_server_hello(&hello));
    assert!(!is_server_hello(&[0x16, 0x03]));
    assert!(!is_server_hello(&[]));
}
