//! End-to-end engine test using the in-memory `FakeTransport` as a simulated
//! server. This exercises the full glue (connect → plan → send → read →
//! ServerHello detection) deterministically.
//!
//! A real raw-socket handshake against a live kernel/server is NOT runnable in
//! this container: the container kernel RSTs the server's SYN-ACK (no listener
//! on our ephemeral port) and there is no CAP_NET_ADMIN / netfilter / writable
//! `tcp_rfc1337` to suppress it. See LEDGER.md. The `#[ignore]` test below is
//! for a host with packet control (operator PC / admin Linux VM).

use desync_engine::engine::{
    classify_response, handshake, Endpoint, HandshakeReason, Outcome,
};
use desync_engine::packet::{build_ipv4_tcp, TcpOptions, TCP_ACK, TCP_PSH, TCP_SYN};
use desync_engine::strategy::Strategy;
use desync_engine::transport::FakeTransport;
use std::time::Duration;

fn server_hello_pkt(seq: u32, ack: u32) -> Vec<u8> {
    build_ipv4_tcp(
        [127, 0, 0, 1],
        [127, 0, 0, 1],
        64,
        true,
        0,
        443,
        40000,
        seq,
        ack,
        TCP_ACK | TCP_PSH,
        65535,
        &TcpOptions::ts(1234, 5678),
        &[0x16, 0x03, 0x03, 0x00, 0x04, 0x02, 0x00, 0x00, 0x00],
    )
}

fn synack_pkt(peer_isn: u32, ack: u32) -> Vec<u8> {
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
        &TcpOptions::ts(9999, 0),
        &[],
    )
}

/// Run the engine handshake against a scripted server: we pre-inject the
/// SYN-ACK, then after a short delay inject the ServerHello. The client's read
/// window picks it up.
fn run_simulated(strategy: &Strategy) -> Outcome {
    let t = FakeTransport::pair();
    // SYN-ACK first (client connect blocks until it arrives).
    t.inject(synack_pkt(8000, 1001));
    // ServerHello after the client has had time to send its hello. We inject it
    // on a thread so the client's read_some blocks and then receives it.
    let t2 = t.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        t2.inject(server_hello_pkt(8001, 1001));
    });
    let ep = Endpoint { ip: [127, 0, 0, 1], port: 443, sni: "example.com".into() };
    handshake(&t, &ep, strategy, Duration::from_millis(1000)).expect("handshake")
}

#[test]
fn engine_none_detects_server_hello() {
    let out = run_simulated(&Strategy::None);
    assert!(out.passed, "ServerHello detected; got {} bytes", out.received_len);
}

#[test]
fn engine_429_detects_server_hello() {
    let strat = Strategy::HostFakeSplit429 { fake_host: "fake.example".into(), ts_offset: -1000 };
    let out = run_simulated(&strat);
    assert!(out.passed, "ServerHello detected with 429; got {} bytes", out.received_len);
}

#[test]
fn classifies_http_error_response() {
    assert_eq!(
        classify_response(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n"),
        HandshakeReason::HttpError
    );
}

#[test]
fn classifies_tls_alert_record() {
    assert_eq!(
        classify_response(&[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28]),
        HandshakeReason::TlsAlert
    );
}

#[test]
fn classifies_server_hello_bytes() {
    assert_eq!(
        classify_response(&[0x16, 0x03, 0x03, 0x00, 0x04, 0x02, 0x00, 0x00, 0x00]),
        HandshakeReason::ServerHello
    );
}

#[test]
fn classifies_empty_response_as_timeout() {
    assert_eq!(classify_response(&[]), HandshakeReason::Timeout);
}

#[test]
fn classifies_unrecognized_response() {
    assert_eq!(classify_response(b"garbage"), HandshakeReason::NoServerHello);
}

/// Real raw handshake — requires a host with packet control (RST suppression).
/// Not runnable in the dev container; run on the operator PC / admin VM.
#[test]
#[ignore]
fn raw_handshake_against_live_server() {
    let ep = Endpoint { ip: [1, 1, 1, 1], port: 443, sni: "one.one.one.one".into() };
    let out = desync_engine::engine::run_raw(&ep, &Strategy::None, Duration::from_millis(2000))
        .expect("run_raw");
    assert!(out.passed, "expected ServerHello from 1.1.1.1; got {}", out.received_len);
    assert_eq!(out.reason, HandshakeReason::ServerHello);
}
