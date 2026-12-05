//! A minimal SOCKS5 server with a DPI-bypass hook on the first payload.
//!
//! Flow: the upstream client (xray) treats this as a plain SOCKS5 proxy. On
//! `CONNECT`, we open the real TCP connection and then relay bytes. The first
//! client→server chunk is split according to the configured [`Strategy`] so a
//! stateful DPI box (TSPU) sees the TLS ClientHello spread across several TCP
//! segments and cannot read the SNI from the first one.
//!
//! Only `CONNECT` (TCP) is supported; `UDP ASSOCIATE` and `BIND` are refused.
//! The server is bound to loopback by the caller.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::desync::{Plan, Strategy};
use crate::rules::{Decision, Rules};
use crate::tls::{find_sni, is_tls_client_hello};

const VER: u8 = 0x05;
const CMD_CONNECT: u8 = 0x01;
const ATYP_IPV4: u8 = 0x01;
const ATYP_DOMAIN: u8 = 0x03;
const ATYP_IPV6: u8 = 0x04;

const REP_SUCCESS: u8 = 0x00;
const REP_HOST_UNREACHABLE: u8 = 0x04;
const REP_CMD_UNSUPPORTED: u8 = 0x07;
const REP_ATYP_UNSUPPORTED: u8 = 0x08;

/// Everything the SOCKS server needs to run.
#[derive(Debug, Clone)]
pub struct Config {
    /// Strategy used for the first TLS ClientHello payload.
    pub strategy: Strategy,
    /// Pause between fragments.
    pub delay: Duration,
    /// Apply desync to every TLS ClientHello (true) or only when a rule list
    /// is not consulted / has no matching rule. See [`Rules`].
    pub desync_all_tls: bool,
    /// Per-endpoint decision overrides, keyed by SNI host.
    pub rules: Arc<Rules>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            strategy: Strategy::Split { at: 2 },
            delay: Duration::from_millis(2),
            desync_all_tls: true,
            rules: Arc::new(Rules::default()),
        }
    }
}

/// A running SOCKS server handle.
pub struct Server {
    listener: TcpListener,
    config: Arc<Config>,
}

impl Server {
    /// Bind the SOCKS server to `addr` (usually `127.0.0.1:0`).
    pub async fn bind(addr: SocketAddr, config: Config) -> io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        Ok(Self {
            listener,
            config: Arc::new(config),
        })
    }

    /// The actual bound address (useful when port 0 was requested).
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Accept connections forever, serving each on its own task.
    pub async fn run(self) {
        loop {
            match self.listener.accept().await {
                Ok((stream, peer)) => {
                    let config = self.config.clone();
                    tokio::spawn(async move {
                        if let Err(err) = serve(stream, config).await {
                            tracing::debug!(?peer, %err, "socks connection ended");
                        }
                    });
                }
                Err(err) => {
                    tracing::warn!(%err, "socks accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    }
}

/// Read a SOCKS5 CONNECT request. Returns the target `Host` and port.
async fn read_request(stream: &mut TcpStream) -> io::Result<(String, u16)> {
    // Greeting: VER NMETHODS METHODS...
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).await?;
    if hdr[0] != VER {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad socks version"));
    }
    let nmethods = hdr[1] as usize;
    let mut methods = vec![0u8; nmethods];
    stream.read_exact(&mut methods).await?;
    // We require "no auth" (0x00).
    if !methods.contains(&0x00) {
        stream.write_all(&[VER, 0xFF]).await?;
        return Err(io::Error::new(io::ErrorKind::InvalidData, "no-auth required"));
    }
    stream.write_all(&[VER, 0x00]).await?;

    // Request: VER CMD RSV ATYP DST.ADDR DST.PORT
    let mut req = [0u8; 4];
    stream.read_exact(&mut req).await?;
    if req[0] != VER {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request version"));
    }
    if req[1] != CMD_CONNECT {
        reply(stream, REP_CMD_UNSUPPORTED).await?;
        return Err(io::Error::new(io::ErrorKind::Unsupported, "only CONNECT"));
    }
    let host = match req[3] {
        ATYP_IPV4 => {
            let mut b = [0u8; 4];
            stream.read_exact(&mut b).await?;
            std::net::Ipv4Addr::from(b).to_string()
        }
        ATYP_IPV6 => {
            let mut b = [0u8; 16];
            stream.read_exact(&mut b).await?;
            std::net::Ipv6Addr::from(b).to_string()
        }
        ATYP_DOMAIN => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut b = vec![0u8; len[0] as usize];
            stream.read_exact(&mut b).await?;
            String::from_utf8(b)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad domain"))?
        }
        _ => {
            reply(stream, REP_ATYP_UNSUPPORTED).await?;
            return Err(io::Error::new(io::ErrorKind::InvalidData, "bad atyp"));
        }
    };
    let mut port = [0u8; 2];
    stream.read_exact(&mut port).await?;
    let port = u16::from_be_bytes(port);
    Ok((host, port))
}

async fn reply(stream: &mut TcpStream, rep: u8) -> io::Result<()> {
    // BND.ADDR 0.0.0.0, BND.PORT 0 — clients ignore these for CONNECT.
    stream
        .write_all(&[VER, rep, 0x00, ATYP_IPV4, 0, 0, 0, 0, 0, 0])
        .await
}

/// Handle a single SOCKS connection start to finish.
async fn serve(mut client: TcpStream, config: Arc<Config>) -> io::Result<()> {
    let (host, port) = read_request(&mut client).await?;

    let mut upstream = match TcpStream::connect((host.as_str(), port)).await {
        Ok(s) => s,
        Err(err) => {
            eprintln!("anti-dpi: upstream connect {host}:{port} failed: {err}");
            reply(&mut client, REP_HOST_UNREACHABLE).await?;
            return Ok(());
        }
    };
    if let Err(err) = upstream.set_nodelay(true) {
        tracing::debug!(%err, "set_nodelay on upstream failed");
    }
    if client.set_nodelay(true).is_err() {
        tracing::debug!("set_nodelay on client failed");
    }
    reply(&mut client, REP_SUCCESS).await?;

    relay(client, upstream, &config).await
}

/// Relay client→upstream and upstream→client until either side closes.
async fn relay(
    mut client: TcpStream,
    mut upstream: TcpStream,
    config: &Config,
) -> io::Result<()> {
    let mut first = true;
    let mut cbuf = vec![0u8; 16 * 1024];
    let mut ubuf = vec![0u8; 16 * 1024];

    loop {
        tokio::select! {
            r = client.read(&mut cbuf) => {
                let n = r?;
                if n == 0 {
                    let _ = upstream.shutdown().await;
                    return Ok(());
                }
                if first {
                    first = false;
                    send_first_payload(&mut upstream, &cbuf[..n], config).await?;
                } else {
                    upstream.write_all(&cbuf[..n]).await?;
                }
            }
            r = upstream.read(&mut ubuf) => {
                let n = r?;
                if n == 0 {
                    let _ = client.shutdown().await;
                    return Ok(());
                }
                client.write_all(&ubuf[..n]).await?;
            }
        }
    }
}

/// Emit the first client→server payload, fragmenting a TLS ClientHello when a
/// strategy is active for its SNI.
async fn send_first_payload(
    upstream: &mut TcpStream,
    payload: &[u8],
    config: &Config,
) -> io::Result<()> {
    let plan = decide_plan(payload, config);
    match plan {
        Some(plan) if plan.chunks.len() > 1 => {
            let last = plan.chunks.len() - 1;
            for (i, (off, len)) in plan.chunks.iter().enumerate() {
                upstream.write_all(&payload[*off..*off + *len]).await?;
                upstream.flush().await?;
                if i != last && !plan.delay.is_zero() {
                    tokio::time::sleep(plan.delay).await;
                }
            }
            Ok(())
        }
        _ => upstream.write_all(payload).await,
    }
}

/// Choose a desync plan for this payload: `None` means send as-is.
fn decide_plan(payload: &[u8], config: &Config) -> Option<Plan> {
    if !is_tls_client_hello(payload) {
        return None;
    }
    let sni_host = find_sni(payload)
        .and_then(|s| s.host(payload).map(<[u8]>::to_vec))
        .and_then(|b| String::from_utf8(b).ok());

    let run = match (&*config.rules, &sni_host) {
        (_, None) => config.desync_all_tls,
        (rules, Some(host)) => match rules.decide(host) {
            Decision::Skip => false,
            Decision::Force => true,
            Decision::Default => config.desync_all_tls,
        },
    };
    if !run {
        return None;
    }
    if config.strategy == Strategy::None {
        return None;
    }
    Some(Plan::new(config.strategy.clone(), payload.len(), config.delay))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tls::tests_support::client_hello;

    #[test]
    fn non_tls_payload_is_not_fragmented() {
        let cfg = Config::default();
        assert!(decide_plan(b"GET / HTTP/1.1\r\nHost: x\r\n", &cfg).is_none());
    }

    #[test]
    fn tls_payload_gets_plan() {
        let cfg = Config { desync_all_tls: true, ..Config::default() };
        let hello = client_hello("blocked.example", 0);
        let plan = decide_plan(&hello, &cfg).expect("plan");
        assert!(plan.chunks.len() >= 2);
        let total: usize = plan.chunks.iter().map(|(_, l)| *l).sum();
        assert_eq!(total, hello.len());
    }

    #[test]
    fn skip_rule_disables_desync() {
        use crate::rules::Rule;
        let mut cfg = Config::default();
        let mut rules = Rules::default();
        rules.add(Rule::skip("allowed.example"));
        cfg.rules = Arc::new(rules);
        let hello = client_hello("allowed.example", 0);
        assert!(decide_plan(&hello, &cfg).is_none());
    }
}
