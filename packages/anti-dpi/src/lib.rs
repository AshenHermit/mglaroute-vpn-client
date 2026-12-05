//! `mglaroute-anti-dpi` — a userspace DPI-bypass layer.
//!
//! Runs a local SOCKS5 proxy that fragments the first TLS ClientHello of each
//! connection so a stateful DPI box (TSPU/RKN) cannot read the SNI from a single
//! TCP segment. Works without root: the upstream client (xray) simply uses this
//! proxy, and the fragmentation happens in application writes.
//!
//! ```no_run
//! use mglaroute_anti_dpi::{socks, Strategy};
//! use std::time::Duration;
//!
//! # async fn demo() -> std::io::Result<()> {
//! let config = socks::Config {
//!     strategy: Strategy::Split { at: 2 },
//!     delay: Duration::from_millis(2),
//!     ..socks::Config::default()
//! };
//! let server = socks::Server::bind("127.0.0.1:0".parse().unwrap(), config).await?;
//! println!("socks on {}", server.local_addr()?);
//! server.run().await;
//! # Ok(()) }
//! ```

pub mod desync;
pub mod rules;
pub mod socks;
pub mod tls;

pub use desync::{Plan, Strategy};
pub use rules::{Decision, Rule, Rules};
pub use socks::{Config, Server};
pub use tls::{find_sni, is_tls_client_hello, Sni};
