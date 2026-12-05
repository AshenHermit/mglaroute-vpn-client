use desync_engine::tls::{build_client_hello, find_sni, is_server_hello};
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
