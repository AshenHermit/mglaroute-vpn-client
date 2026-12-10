use desync_engine::packet::{build_ipv4_tcp, parse_ipv4_tcp, TcpOptions, TCP_ACK, TCP_SYN};
use desync_engine::strategy::OutSegment;
use desync_engine::tcp::TcpClient;
use desync_engine::transport::FakeTransport;
use std::time::Duration;

fn synack(peer_isn: u32, ack: u32) -> Vec<u8> {
    build_ipv4_tcp(
        [127, 0, 0, 1],
        [127, 0, 0, 1],
        64,
        true,
        0,
        443,
        40000,
        peer_isn,
        ack,
        TCP_SYN | TCP_ACK,
        65535,
        &TcpOptions::ts(9999, 5000),
        &[],
    )
}

fn hello_ack() -> Vec<u8> {
    // Server -> client ACK with no payload, after handshake.
    build_ipv4_tcp(
        [127, 0, 0, 1],
        [127, 0, 0, 1],
        64,
        true,
        0,
        443,
        40000,
        8001,
        1001,
        TCP_ACK,
        65535,
        &TcpOptions::ts(10000, 5000),
        &[],
    )
}

#[test]
fn connect_sends_syn() {
    let t = FakeTransport::pair();
    t.inject(synack(8000, 1001));
    let mut c = TcpClient::new(&t, 1000, 500);
    c.connect(Duration::from_millis(500)).expect("connect");

    let out = t.take_outbox();
    // First packet is our SYN.
    let syn = parse_ipv4_tcp(&out[0]).expect("syn parse");
    assert_eq!(syn.flags & TCP_SYN, TCP_SYN);
    assert_eq!(syn.seq, 1000);
    assert_eq!(syn.src_port, 40000);
    assert_eq!(syn.dst_port, 443);
    // A final ACK is also sent.
    assert!(out.iter().any(|p| parse_ipv4_tcp(p).map(|x| x.flags & TCP_ACK != 0).unwrap_or(false)));
}

#[test]
fn send_plan_emits_one_packet_per_segment_in_order() {
    let t = FakeTransport::pair();
    t.inject(synack(8000, 1001));
    let mut c = TcpClient::new(&t, 1000, 500);
    c.connect(Duration::from_millis(500)).expect("connect");
    let _ = t.take_outbox(); // drop SYN/ACK

    let segs = vec![
        OutSegment { seq: 1001, ttl: 64, ts_val: 400, data: b"aa".to_vec(), fake: false, ip_id: 0 },
        OutSegment { seq: 1003, ttl: 3, ts_val: 500, data: b"ff".to_vec(), fake: true, ip_id: 0 },
    ];
    c.send_plan(&segs).expect("send");
    let out = t.take_outbox();

    assert_eq!(out.len(), 2, "one packet per segment");
    let p0 = parse_ipv4_tcp(&out[0]).unwrap();
    assert_eq!(p0.seq, 1001);
    assert_eq!(p0.ttl, 64);
    assert_eq!(p0.ts_val, Some(400));
    assert_eq!(&out[0][p0.payload_off..], b"aa");

    let p1 = parse_ipv4_tcp(&out[1]).unwrap();
    assert_eq!(p1.seq, 1003);
    assert_eq!(p1.ttl, 3);
    assert_eq!(p1.ts_val, Some(500));
    assert_eq!(&out[1][p1.payload_off..], b"ff");
}

#[test]
fn read_returns_server_payload_after_plan() {
    let t = FakeTransport::pair();
    t.inject(synack(8000, 1001));
    let mut c = TcpClient::new(&t, 1000, 500);
    c.connect(Duration::from_millis(500)).expect("connect");
    let _ = t.take_outbox();

    let segs = vec![OutSegment { seq: 1001, ttl: 64, ts_val: 400, data: b"hi".to_vec(), fake: false, ip_id: 0 }];
    c.send_plan(&segs).expect("send");

    // Server replies with payload "SH" (a fake ServerHello prefix).
    let reply = build_ipv4_tcp(
        [127, 0, 0, 1], [127, 0, 0, 1], 64, true, 0, 443, 40000,
        8001, 1003, TCP_ACK | 0x08, 65535, &TcpOptions::ts(10001, 400), b"SH",
    );
    t.inject(hello_ack()); // bare ack first
    t.inject(reply);
    let got = c.read_some(64, Duration::from_millis(300)).expect("read");
    assert_eq!(got, b"SH");
}
