use desync_engine::packet::*;

fn quad() -> ([u8; 4], [u8; 4], u16, u16) {
    ([10, 0, 0, 1], [10, 0, 0, 2], 40000, 443)
}

#[test]
fn builds_and_parses_syn_with_timestamp() {
    let (src, dst, sp, dp) = quad();
    let opts = TcpOptions { ts_val: Some(0x11223344), ts_ecr: Some(0x55667788) };
    let pkt = build_ipv4_tcp(src, dst, 64, true, 0, sp, dp, 1234, 0, TCP_SYN, 65535, &opts, &[]);

    let p = parse_ipv4_tcp(&pkt).expect("parse");
    assert_eq!(p.src, src);
    assert_eq!(p.dst, dst);
    assert_eq!(p.src_port, sp);
    assert_eq!(p.dst_port, dp);
    assert_eq!(p.seq, 1234);
    assert_eq!(p.ack, 0);
    assert_eq!(p.flags, TCP_SYN);
    assert_eq!(p.ts_val, Some(0x11223344));
    assert!(ipv4_tcp_checksum_ok(&pkt));
}

#[test]
fn ttl_is_encoded_and_parsed() {
    let (src, dst, sp, dp) = quad();
    let pkt = build_ipv4_tcp(src, dst, 3, false, 0, sp, dp, 1, 0, TCP_ACK, 65535, &TcpOptions::none(), b"hi");
    let p = parse_ipv4_tcp(&pkt).expect("parse");
    assert_eq!(p.ttl, 3);
    assert_eq!(&pkt[p.payload_off..], b"hi");
}

#[test]
fn checksum_breaks_when_payload_flipped() {
    let (src, dst, sp, dp) = quad();
    let mut pkt = build_ipv4_tcp(src, dst, 64, true, 0, sp, dp, 1, 0, TCP_ACK, 65535, &TcpOptions::none(), b"hello");
    assert!(ipv4_tcp_checksum_ok(&pkt));
    let last = pkt.len() - 1;
    pkt[last] ^= 0xff;
    assert!(!ipv4_tcp_checksum_ok(&pkt));
}

#[test]
fn explicit_ipv4_id_roundtrips_with_valid_checksums() {
    let (src, dst, sp, dp) = quad();
    let pkt = build_ipv4_tcp(
        src, dst, 64, true, 0x1234, sp, dp, 1, 0, TCP_ACK, 65535,
        &TcpOptions::none(), b"id",
    );
    let p = parse_ipv4_tcp(&pkt).expect("parse");
    assert_eq!(p.ip_id, 0x1234);
    assert_eq!(&pkt[p.payload_off..], b"id");
    assert!(ipv4_tcp_checksum_ok(&pkt));
}

#[test]
fn rejects_non_ipv4_and_short() {
    assert!(parse_ipv4_tcp(&[]).is_none());
    let mut bad = vec![0u8; 40];
    bad[0] = 0x60; // IPv6 version nibble
    assert!(parse_ipv4_tcp(&bad).is_none());
}
