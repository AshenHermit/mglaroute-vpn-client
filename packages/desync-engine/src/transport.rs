//! Packet transports. The engine only sees raw IPv4 packets through this
//! trait, so the same logic can later run over a VpnService TUN fd on Android.
//!
//! `RawIpTransport` (Linux, needs `CAP_NET_RAW`) sends with `IP_HDRINCL` and
//! receives copies of all TCP via a second raw socket, filtered to our 4-tuple.
//! `FakeTransport` is an in-memory pipe for tests.

use std::io;
use std::time::{Duration, Instant};

use crate::packet::parse_ipv4_tcp;

/// A source/sink of fully-built IPv4 packets.
pub trait Transport {
    /// Send a complete IPv4 packet (checksums already computed).
    fn send(&self, packet: &[u8]) -> io::Result<()>;

    /// Block up to `timeout` for the next packet matching our 4-tuple.
    /// `None` on timeout.
    fn recv(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>>;

    fn local_ip(&self) -> [u8; 4];
    fn local_port(&self) -> u16;
    fn peer(&self) -> ([u8; 4], u16);
}

/// In-memory transport for tests and the pipe-backed fake. Clonable so a test
/// can hold one handle to drive the engine and another to script replies.
#[derive(Clone)]
pub struct FakeTransport {
    state: std::sync::Arc<std::sync::Mutex<FakeState>>,
    local_ip: [u8; 4],
    local_port: u16,
    peer: ([u8; 4], u16),
}

struct FakeState {
    inbox: std::collections::VecDeque<Vec<u8>>,
    outbox: Vec<Vec<u8>>,
}

impl FakeTransport {
    pub fn pair() -> Self {
        FakeTransport {
            state: std::sync::Arc::new(std::sync::Mutex::new(FakeState {
                inbox: std::collections::VecDeque::new(),
                outbox: Vec::new(),
            })),
            local_ip: [127, 0, 0, 1],
            local_port: 40000,
            peer: ([127, 0, 0, 1], 443),
        }
    }

    /// Test hook: read everything sent so far and clear the outbox.
    pub fn take_outbox(&self) -> Vec<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        std::mem::take(&mut s.outbox)
    }

    /// Test hook: make a packet available to `recv`.
    pub fn inject(&self, packet: Vec<u8>) {
        self.state.lock().unwrap().inbox.push_back(packet);
    }
}

impl Transport for FakeTransport {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        self.state.lock().unwrap().outbox.push(packet.to_vec());
        Ok(())
    }

    fn recv(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(p) = self.state.lock().unwrap().inbox.pop_front() {
                return Ok(Some(p));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn local_ip(&self) -> [u8; 4] {
        self.local_ip
    }
    fn local_port(&self) -> u16 {
        self.local_port
    }
    fn peer(&self) -> ([u8; 4], u16) {
        self.peer
    }
}

/// Raw-socket transport (Linux only). Not available on Android (no CAP_NET_RAW
/// for the app); Android uses a TUN-backed transport instead.
#[cfg(target_os = "linux")]
pub struct RawIpTransport {
    send_fd: i32,
    recv_fd: i32,
    local_ip: [u8; 4],
    local_port: u16,
    peer_ip: [u8; 4],
    peer_port: u16,
}

#[cfg(target_os = "linux")]
impl RawIpTransport {
    /// Open raw sockets toward `peer_ip:peer_port`, using `local_port` as our
    /// source port. Opens a send socket (`IPPROTO_RAW` + `IP_HDRINCL`) and a
    /// receive socket (`IPPROTO_TCP`) filtered to our 4-tuple in `recv`.
    pub fn connect(peer_ip: [u8; 4], peer_port: u16, local_port: u16) -> io::Result<Self> {
        // Cheap local-IP discovery: UDP "connect" to the peer and getsockname.
        let local_ip = discover_local_ip(peer_ip)?;

        unsafe {
            let send_fd = libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_RAW);
            if send_fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let one: libc::c_int = 1;
            let rc = libc::setsockopt(
                send_fd,
                libc::IPPROTO_IP,
                libc::IP_HDRINCL,
                &one as *const _ as *const libc::c_void,
                4,
            );
            if rc < 0 {
                libc::close(send_fd);
                return Err(io::Error::last_os_error());
            }
            let recv_fd = libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_TCP);
            if recv_fd < 0 {
                libc::close(send_fd);
                return Err(io::Error::last_os_error());
            }
            Ok(RawIpTransport {
                send_fd,
                recv_fd,
                local_ip,
                local_port,
                peer_ip,
                peer_port,
            })
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for RawIpTransport {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.send_fd);
            libc::close(self.recv_fd);
        }
    }
}

#[cfg(target_os = "linux")]
impl Transport for RawIpTransport {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        // With IP_HDRINCL the kernel needs a sockaddr for the destination.
        unsafe {
            let mut addr: libc::sockaddr_in = std::mem::zeroed();
            addr.sin_family = libc::AF_INET as libc::sa_family_t;
            addr.sin_port = self.peer_port.to_be();
            addr.sin_addr.s_addr = u32::from_be_bytes(self.peer_ip).to_be();
            let rc = libc::sendto(
                self.send_fd,
                packet.as_ptr() as *const libc::c_void,
                packet.len(),
                0,
                &addr as *const _ as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            );
            if rc < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    fn recv(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + timeout;
        let mut buf = vec![0u8; 65535];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            let mut pfd = libc::pollfd {
                fd: self.recv_fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let timeout_ms = remaining.as_millis().min(i32::MAX as u128) as libc::c_int;
            let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Ok(None); // timeout
            }
            let got = unsafe {
                libc::recv(
                    self.recv_fd,
                    buf.as_mut_ptr() as *mut libc::c_void,
                    buf.len(),
                    0,
                )
            };
            if got < 0 {
                return Err(io::Error::last_os_error());
            }
            let raw = &buf[..got as usize];
            if let Some(p) = parse_ipv4_tcp(raw) {
                if p.src == self.peer_ip
                    && p.src_port == self.peer_port
                    && p.dst == self.local_ip
                    && p.dst_port == self.local_port
                {
                    return Ok(Some(raw.to_vec()));
                }
            }
            // Not ours -> keep waiting within the deadline.
        }
    }

    fn local_ip(&self) -> [u8; 4] {
        self.local_ip
    }
    fn local_port(&self) -> u16 {
        self.local_port
    }
    fn peer(&self) -> ([u8; 4], u16) {
        (self.peer_ip, self.peer_port)
    }
}

/// TUN-backed transport for Android VpnService. Wraps a file descriptor
/// obtained from `VpnService.Builder.establish()`. The fd delivers raw IPv4
/// packets via `read()` and accepts them via `write()` — no `IP_HDRINCL` or
/// `CAP_NET_RAW` needed.
///
/// Works on any Unix target with a TUN fd (Linux, Android).
#[cfg(any(target_os = "linux", target_os = "android"))]
pub struct TunTransport {
    fd: i32,
    local_ip: [u8; 4],
    local_port: u16,
    peer_ip: [u8; 4],
    peer_port: u16,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl TunTransport {
    /// Wrap an already-opened TUN file descriptor. The caller (Kotlin
    /// VpnService) is responsible for keeping the fd alive and closing it
    /// after this transport is dropped.
    ///
    /// `local_ip` is the address assigned to the TUN interface via
    /// `Builder.addAddress()`. `local_port` is chosen by the engine.
    pub fn new(fd: i32, local_ip: [u8; 4], local_port: u16, peer_ip: [u8; 4], peer_port: u16) -> Self {
        Self { fd, local_ip, local_port, peer_ip, peer_port }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl Transport for TunTransport {
    fn send(&self, packet: &[u8]) -> io::Result<()> {
        // TUN fd expects raw IP packets (no length prefix, no PI header when
        // IFF_NO_PI is set). write() sends one packet.
        let n = unsafe { libc::write(self.fd, packet.as_ptr() as *const libc::c_void, packet.len()) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        if (n as usize) != packet.len() {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "short write to TUN fd"));
        }
        Ok(())
    }

    fn recv(&self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let deadline = Instant::now() + timeout;
        let mut buf = vec![0u8; 65536];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            let ms = remaining.as_millis().min(i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: self.fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let pr = unsafe { libc::poll(&mut pfd, 1, ms) };
            if pr < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if pr == 0 {
                return Ok(None);
            }
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if n == 0 {
                return Ok(None);
            }
            let pkt = &buf[..n as usize];
            // Filter: only accept IPv4 TCP packets matching our 4-tuple.
            if let Some(tcp) = parse_ipv4_tcp(pkt) {
                if tcp.src == self.peer_ip
                    && tcp.dst == self.local_ip
                    && tcp.src_port == self.peer_port
                    && tcp.dst_port == self.local_port
                {
                    return Ok(Some(pkt.to_vec()));
                }
            }
            // Not our packet — drop and retry until timeout.
        }
    }

    fn local_ip(&self) -> [u8; 4] {
        self.local_ip
    }
    fn local_port(&self) -> u16 {
        self.local_port
    }
    fn peer(&self) -> ([u8; 4], u16) {
        (self.peer_ip, self.peer_port)
    }
}

#[cfg(target_os = "linux")]
fn discover_local_ip(peer_ip: [u8; 4]) -> io::Result<[u8; 4]> {
    use std::net::{SocketAddr, UdpSocket};
    let s = UdpSocket::bind("0.0.0.0:0")?;
    // UDP connect does not send packets; it just selects a route/source.
    let _ = s.connect(SocketAddr::from((peer_ip, 9)));
    let local = s.local_addr()?;
    match local.ip() {
        std::net::IpAddr::V4(v4) => Ok(v4.octets()),
        _ => Ok([127, 0, 0, 1]),
    }
}
