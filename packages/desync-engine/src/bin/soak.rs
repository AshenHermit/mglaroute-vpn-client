//! Soak batch runner: measure bare TLS handshake pass/fail over a list of
//! `ip:port sni` endpoints for `none`, #429 and #480 strategies.
//!
//! Usage:
//!   soak --input endpoints.txt --strategy none|429|480 [--timeout 3] [--concurrency 8]
//!
//! Each line: `ip:port sni` (blank lines and `#` comments skipped). Prints
//! `PASS|FAIL ip:port sni reason=<HandshakeReason>` per endpoint and a final
//! `passed/total` summary.
//!
//! NOTE: the raw transport needs a host with packet control (CAP_NET_RAW and,
//! on a host with an active stack, RST suppression). It will not work in a
//! plain container (the kernel RSTs the server's SYN-ACK). See the crate
//! LEDGER.md.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use desync_engine::engine::{run_raw, Endpoint};
use desync_engine::strategy::Strategy;

struct Args {
    input: String,
    strategy: Strategy,
    timeout: Duration,
    concurrency: usize,
}

fn parse_strategy(s: &str) -> Option<Strategy> {
    match s {
        "none" => Some(Strategy::None),
        "429" => Some(Strategy::HostFake429 { ts_offset: -1000 }),
        "480" => Some(Strategy::TcpSeg480),
        _ => None,
    }
}

fn parse_args<I: Iterator<Item = String>>(mut it: I) -> Result<Args, String> {
    let mut input = None;
    let mut strategy = None;
    let mut timeout = Duration::from_secs(3);
    let mut concurrency = 8usize;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--input" => input = it.next(),
            "--strategy" => {
                let v = it.next().ok_or("--strategy needs a value")?;
                strategy = Some(parse_strategy(&v).ok_or_else(|| format!("bad strategy: {v}"))?);
            }
            "--timeout" => {
                let v = it.next().ok_or("--timeout needs a value")?;
                let secs: u64 = v.parse().map_err(|_| format!("bad timeout: {v}"))?;
                timeout = Duration::from_secs(secs);
            }
            "--concurrency" => {
                let v = it.next().ok_or("--concurrency needs a value")?;
                concurrency = v.parse().map_err(|_| format!("bad concurrency: {v}"))?;
                if concurrency == 0 {
                    return Err("concurrency must be >= 1".into());
                }
            }
            other => return Err(format!("unknown arg: {other}")),
        }
    }
    Ok(Args {
        input: input.ok_or("missing --input")?,
        strategy: strategy.ok_or("missing --strategy")?,
        timeout,
        concurrency,
    })
}

/// Parse an `ip:port sni` line into an Endpoint. Returns None for blank/comment.
fn parse_endpoint(line: &str) -> Option<Endpoint> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut parts = line.split_whitespace();
    let addr = parts.next()?;
    let sni = parts.next()?.to_string();
    let (ip_s, port_s) = addr.rsplit_once(':')?;
    let ip: std::net::Ipv4Addr = ip_s.parse().ok()?;
    let port: u16 = port_s.parse().ok()?;
    Some(Endpoint { ip: ip.octets(), port, sni })
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("soak: {e}");
            eprintln!("usage: soak --input FILE --strategy none|429|480 [--timeout SECS] [--concurrency N]");
            std::process::exit(2);
        }
    };

    let text = match std::fs::read_to_string(&args.input) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("soak: cannot read {}: {e}", args.input);
            std::process::exit(1);
        }
    };
    let endpoints: Vec<Endpoint> = text.lines().filter_map(parse_endpoint).collect();
    if endpoints.is_empty() {
        eprintln!("soak: no endpoints in {}", args.input);
        std::process::exit(1);
    }

    let total = endpoints.len();
    let passed = Arc::new(AtomicUsize::new(0));
    let next = Arc::new(AtomicUsize::new(0));
    let strat = Arc::new(args.strategy.clone());
    let timeout = args.timeout;

    let mut handles = Vec::new();
    for _ in 0..args.concurrency.min(total) {
        let endpoints = endpoints.clone();
        let passed = passed.clone();
        let next = next.clone();
        let strat = strat.clone();
        handles.push(std::thread::spawn(move || {
            loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= endpoints.len() {
                    break;
                }
                let ep = &endpoints[i];
                let label = format!(
                    "{}.{}.{}.{}:{} {}",
                    ep.ip[0], ep.ip[1], ep.ip[2], ep.ip[3], ep.port, ep.sni
                );
                match run_raw(ep, &strat, timeout) {
                    Ok(o) => {
                        if o.passed {
                            passed.fetch_add(1, Ordering::SeqCst);
                        }
                        let state = if o.passed { "PASS" } else { "FAIL" };
                        println!("{state} {label} reason={:?}", o.reason);
                    }
                    Err(e) => println!("FAIL {label} reason=Io ({e})"),
                }
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    let p = passed.load(Ordering::SeqCst);
    println!("\nSUMMARY {p}/{total} passed");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_endpoint_line() {
        let ep = parse_endpoint("1.2.3.4:443 example.com").unwrap();
        assert_eq!(ep.ip, [1, 2, 3, 4]);
        assert_eq!(ep.port, 443);
        assert_eq!(ep.sni, "example.com");
    }

    #[test]
    fn skips_blank_and_comment() {
        assert!(parse_endpoint("").is_none());
        assert!(parse_endpoint("   ").is_none());
        assert!(parse_endpoint("# comment").is_none());
    }

    #[test]
    fn parses_args() {
        let a = parse_args(
            ["--input", "f.txt", "--strategy", "429", "--timeout", "5", "--concurrency", "4"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(a.input, "f.txt");
        assert_eq!(a.timeout, Duration::from_secs(5));
        assert_eq!(a.concurrency, 4);
        assert!(matches!(a.strategy, Strategy::HostFake429 { .. }));
    }

    #[test]
    fn parses_480_strategy() {
        let a = parse_args(
            ["--input", "f.txt", "--strategy", "480"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(a.strategy, Strategy::TcpSeg480);
    }

    #[test]
    fn rejects_bad_strategy() {
        let r = parse_args(["--input", "f", "--strategy", "x"].into_iter().map(String::from));
        assert!(r.is_err());
    }
}
