//! Userspace TCP desync engine — bare TLS handshake MVP.
//!
//! The engine owns a TCP connection at the packet level (SYN/ACK, seq/ack,
//! options, checksum) so it can apply DPI-evasion transforms that a normal
//! socket or SOCKS proxy cannot: shift the TCP Timestamp option and inject
//! fake low-TTL segments (zapret2 strategy #429 / hostfakesplit).
//!
//! Success of the MVP is measured by receiving a valid TLS ServerHello from a
//! real server through a TSPU. See `docs/superpowers/specs/` and the plan.

pub mod engine;
pub mod packet;
pub mod tls;
pub mod strategy;
pub mod tcp;
pub mod transport;

pub use packet::{
    build_ipv4_tcp, parse_ipv4_tcp, IpPacket, ParsedTcp, TcpOptions, TCP_ACK, TCP_FIN, TCP_PSH,
    TCP_RST, TCP_SYN,
};
