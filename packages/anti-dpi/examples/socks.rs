//! Run the anti-dpi SOCKS5 server for manual testing.
//!
//! ```text
//! cargo run --example socks -- 127.0.0.1:1081 split 2 2
//! ```
//! Args: `<bind> <strategy> [position|count] [delay_ms]`.
//! Strategies: none | split | split-reverse | disorder | disorder-reverse.

use std::time::Duration;

use mglaroute_anti_dpi::socks::{Config, Server};
use mglaroute_anti_dpi::Strategy;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let bind: std::net::SocketAddr = args
        .next()
        .unwrap_or_else(|| "127.0.0.1:1081".into())
        .parse()
        .expect("bind addr");
    let strategy_name = args.next().unwrap_or_else(|| "split".into());
    let param: usize = args
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let delay_ms: u64 = args
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);

    let strategy = match strategy_name.as_str() {
        "none" => Strategy::None,
        "split" => Strategy::Split { at: param },
        "split-reverse" => Strategy::SplitReverse { at: param },
        "disorder" => Strategy::Disorder { count: param },
        "disorder-reverse" => Strategy::DisorderReverse { count: param },
        other => panic!("unknown strategy: {other}"),
    };

    let config = Config {
        strategy: strategy.clone(),
        delay: Duration::from_millis(delay_ms),
        ..Config::default()
    };
    let server = Server::bind(bind, config).await?;
    eprintln!(
        "anti-dpi socks on {} strategy={:?} delay={}ms",
        server.local_addr()?,
        strategy,
        delay_ms
    );
    server.run().await;
    Ok(())
}
