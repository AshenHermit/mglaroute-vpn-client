use desync_engine::transport::{FakeTransport, Transport};
use std::time::Duration;

#[test]
fn fake_transport_roundtrips_sent_bytes_into_outbox() {
    let t = FakeTransport::pair();
    let pkt = vec![1u8, 2, 3, 4, 5];
    t.send(&pkt).unwrap();
    let seen = t.take_outbox();
    assert_eq!(seen, vec![pkt]);
}

#[test]
fn fake_transport_recv_returns_injected_or_times_out() {
    let t = FakeTransport::pair();
    // Nothing injected yet -> timeout returns None.
    assert_eq!(t.recv(Duration::from_millis(10)).unwrap(), None);
    // Inject a packet -> recv returns it.
    t.inject(vec![9, 9, 9]);
    assert_eq!(t.recv(Duration::from_millis(50)).unwrap(), Some(vec![9, 9, 9]));
}

#[test]
fn fake_transport_reports_endpoints() {
    let t = FakeTransport::pair();
    assert_eq!(t.local_ip(), [127, 0, 0, 1]);
}
