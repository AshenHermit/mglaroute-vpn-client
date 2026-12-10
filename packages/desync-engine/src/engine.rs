//! Engine glue: connect, apply a strategy to the first ClientHello, and decide
//! pass/fail by whether a TLS ServerHello comes back.

use std::io;
use std::time::Duration;

use crate::strategy::{plan, PlanInput, Strategy};
use crate::tcp::TcpClient;
use crate::tls::{build_client_hello, find_sni, is_server_hello};
use crate::transport::Transport;

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub ip: [u8; 4],
    pub port: u16,
    pub sni: String,
}

/// Why a handshake ended, kept separate from `passed` so soak output can tell
/// an invalid hello (`HttpError`) from a harness/RST problem (`Timeout`,
/// `Reset`) or a genuine server refusal (`TlsAlert`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeReason {
    ServerHello,
    HttpError,
    TlsAlert,
    Timeout,
    Reset,
    Io,
    NoServerHello,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub passed: bool,
    pub received_len: usize,
    pub reason: HandshakeReason,
}

/// Classify raw bytes returned by `read_some`. Empty means the read timed out
/// with no data; otherwise ServerHello wins over HTTP/alert detection.
pub fn classify_response(data: &[u8]) -> HandshakeReason {
    if data.is_empty() {
        return HandshakeReason::Timeout;
    }
    if is_server_hello(data) {
        return HandshakeReason::ServerHello;
    }
    if data.starts_with(b"HTTP/") {
        return HandshakeReason::HttpError;
    }
    if data[0] == 0x15 {
        return HandshakeReason::TlsAlert;
    }
    HandshakeReason::NoServerHello
}

fn io_reason(e: &io::Error) -> HandshakeReason {
    match e.kind() {
        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe => HandshakeReason::Reset,
        _ => HandshakeReason::Io,
    }
}

fn io_outcome(e: &io::Error) -> Outcome {
    Outcome {
        passed: false,
        received_len: 0,
        reason: io_reason(e),
    }
}

/// Pick a source port for the engine (fixed default; the engine owns the whole
/// 4-tuple, so any unused local port works).
const LOCAL_PORT: u16 = 40000;

fn local_port_for(ep: &Endpoint) -> u16 {
    // Vary a little to reduce collisions across concurrent runs.
    let h = ep.ip.iter().fold(0u16, |a, b| a.wrapping_mul(31).wrapping_add(*b as u16));
    LOCAL_PORT.wrapping_add(h % 4000)
}

/// Run the handshake over an already-constructed transport.
pub fn handshake<T: Transport>(
    t: &T,
    ep: &Endpoint,
    strategy: &Strategy,
    timeout: Duration,
) -> io::Result<Outcome> {
    let hello = build_client_hello(&ep.sni, pseudo_random_seed(&ep.sni));
    let sni = find_sni(&hello)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no SNI in hello"))?;

    // ISN and TSval from a coarse clock; exact values don't matter to the server.
    let now = now_ts();
    let isn = now;
    let mut client = TcpClient::new(t, isn, now);
    client.connect(timeout)?;

    let input = PlanInput {
        hello: &hello,
        sni_start: sni.start,
        sni_len: sni.len,
        isn,
        now_ts: now,
        real_ttl: 64,
        fake_ttl: 3,
    };
    let segs = plan(strategy, &input);
    client.send_plan(&segs)?;

    let received = client.read_some(8192, timeout)?;
    let reason = classify_response(&received);
    Ok(Outcome {
        passed: reason == HandshakeReason::ServerHello,
        received_len: received.len(),
        reason,
    })
}

/// Convenience: open a raw transport to the endpoint and run the handshake.
#[cfg(target_os = "linux")]
pub fn run_raw(ep: &Endpoint, strategy: &Strategy, timeout: Duration) -> io::Result<Outcome> {
    use crate::transport::RawIpTransport;
    let t = match RawIpTransport::connect(ep.ip, ep.port, local_port_for(ep)) {
        Ok(t) => t,
        Err(e) => return Ok(io_outcome(&e)),
    };
    match handshake(&t, ep, strategy, timeout) {
        Ok(out) => Ok(out),
        Err(e) => Ok(io_outcome(&e)),
    }
}

/// Not available on non-Linux targets (Android uses a TUN transport instead).
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn run_raw(_ep: &Endpoint, _strategy: &Strategy, _timeout: Duration) -> io::Result<Outcome> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "raw transport is Linux-only; use a TUN transport on Android",
    ))
}

/// Convenience: open a TUN transport from an fd and run the handshake.
/// Used by the soak_tun binary on Android/Linux.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn run_tun(
    tun_fd: i32,
    local_ip: [u8; 4],
    ep: &Endpoint,
    strategy: &Strategy,
    timeout: Duration,
) -> io::Result<Outcome> {
    use crate::transport::TunTransport;
    let t = TunTransport::new(tun_fd, local_ip, local_port_for(ep), ep.ip, ep.port);
    handshake(&t, ep, strategy, timeout)
}

fn now_ts() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    d.as_millis() as u32
}

fn pseudo_random_seed(sni: &str) -> [u8; 32] {
    // Cheap deterministic fill from SNI + time; not cryptographic.
    let t = now_ts();
    let mut out = [0u8; 32];
    let mut x = t ^ (sni.len() as u32).wrapping_mul(2654435761);
    for b in out.iter_mut() {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *b = (x & 0xff) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_reason_maps_reset_and_generic_io() {
        let reset = io::Error::new(io::ErrorKind::ConnectionReset, "reset");
        assert_eq!(io_reason(&reset), HandshakeReason::Reset);
        let broken = io::Error::new(io::ErrorKind::BrokenPipe, "broken");
        assert_eq!(io_reason(&broken), HandshakeReason::Reset);

        let generic = io::Error::new(io::ErrorKind::Other, "boom");
        assert_eq!(io_reason(&generic), HandshakeReason::Io);
        let out = io_outcome(&generic);
        assert!(!out.passed);
        assert_eq!(out.received_len, 0);
        assert_eq!(out.reason, HandshakeReason::Io);

        let timeout = io::Error::new(io::ErrorKind::TimedOut, "timeout");
        assert_eq!(io_reason(&timeout), HandshakeReason::Io);
    }
}
