//! Soak batch runner over a TUN fd (Android VpnService).
//!
//! Usage:
//!   soak_tun --fd <tun_fd> --local-ip 10.0.0.2 --input endpoints.txt \
//!            --strategy none|429 [--timeout 3] [--concurrency 8]
//!
//! The TUN fd must already be opened by the caller (Kotlin VpnService) and
//! inherited by this process. Endpoints format is the same as `soak`:
//! one `ip:port sni` per line.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use desync_engine::engine::{run_tun, Endpoint};
use desync_engine::strategy::Strategy;

struct Args {
    tun_fd: Option<i32>,
    fd_socket: Option<String>,
    local_ip: [u8; 4],
    input: String,
    strategy: Strategy,
    timeout: Duration,
    concurrency: usize,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut it = args.skip(1);
    let mut tun_fd: Option<i32> = None;
    let mut fd_socket: Option<String> = None;
    let mut local_ip: Option<[u8; 4]> = None;
    let mut input = String::new();
    let mut strategy = Strategy::None;
    let mut timeout = Duration::from_secs(3);
    let mut concurrency = 8usize;

    while let Some(a) = it.next() {
        match a.as_str() {
            "--fd" => {
                let v = it.next().ok_or("--fd needs a value")?;
                tun_fd = Some(v.parse().map_err(|_| format!("bad fd: {v}"))?);
            }
            "--fd-socket" => {
                fd_socket = Some(it.next().ok_or("--fd-socket needs a value")?);
            }
            "--local-ip" => {
                let v = it.next().ok_or("--local-ip needs a value")?;
                local_ip = Some(parse_ip(&v)?);
            }
            "--input" => input = it.next().ok_or("--input needs a path")?,
            "--strategy" => {
                let v = it.next().ok_or("--strategy needs a value")?;
                strategy = match v.as_str() {
                    "none" => Strategy::None,
                    "429" => Strategy::HostFakeSplit429 {
                        fake_host: "bing.com".to_string(),
                        ts_offset: -1000,
                    },
                    _ => return Err(format!("unknown strategy: {v}")),
                };
            }
            "--timeout" => {
                let v = it.next().ok_or("--timeout needs a value")?;
                let secs: u64 = v.parse().map_err(|_| format!("bad timeout: {v}"))?;
                timeout = Duration::from_secs(secs);
            }
            "--concurrency" => {
                let v = it.next().ok_or("--concurrency needs a value")?;
                concurrency = v.parse().map_err(|_| format!("bad concurrency: {v}"))?;
            }
            _ => return Err(format!("unexpected arg: {a}")),
        }
    }

    Ok(Args {
        tun_fd,
        fd_socket,
        local_ip: local_ip.ok_or("--local-ip is required")?,
        input: if input.is_empty() { return Err("--input is required".into()); } else { input },
        strategy,
        timeout,
        concurrency,
    })
}

fn parse_ip(s: &str) -> Result<[u8; 4], String> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4 {
        return Err(format!("bad IP: {s}"));
    }
    let mut ip = [0u8; 4];
    for (i, p) in parts.iter().enumerate() {
        ip[i] = p.parse().map_err(|_| format!("bad IP octet: {p}"))?;
    }
    Ok(ip)
}

fn parse_endpoint(line: &str) -> Option<Endpoint> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut parts = line.splitn(2, ' ');
    let addr = parts.next()?.trim();
    let sni = parts.next()?.trim().to_string();
    let (ip_str, port_str) = addr.rsplit_once(':')?;
    let port: u16 = port_str.parse().ok()?;
    let ip = parse_ip(ip_str).ok()?;
    Some(Endpoint { ip, port, sni })
}

fn main() {
    let args = match parse_args(std::env::args()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    // Resolve the TUN fd: either inherited (--fd) or received over a Unix
    // socket (--fd-socket), the latter being required on Android because
    // ProcessBuilder does not inherit fds.
    let tun_fd: i32 = match (&args.fd_socket, args.tun_fd) {
        (Some(name), _) => match recv_fd_from_socket(name) {
            Ok(fd) => {
                eprintln!("received TUN fd={fd} from socket @{name}");
                fd
            }
            Err(e) => {
                eprintln!("fd socket receive failed: {e}");
                std::process::exit(1);
            }
        },
        (None, Some(fd)) => fd,
        (None, None) => {
            eprintln!("either --fd or --fd-socket is required");
            std::process::exit(1);
        }
    };

    let text = match std::fs::read_to_string(&args.input) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Cannot read {}: {e}", args.input);
            std::process::exit(1);
        }
    };

    let endpoints: Vec<Endpoint> = text.lines().filter_map(parse_endpoint).collect();
    if endpoints.is_empty() {
        eprintln!("No endpoints parsed from {}", args.input);
        std::process::exit(1);
    }

    eprintln!(
        "soak_tun: {} endpoints, fd={}, local_ip={:?}, strategy={:?}, timeout={}s",
        endpoints.len(),
        tun_fd,
        args.local_ip,
        args.strategy,
        args.timeout.as_secs(),
    );

    // A single TUN fd delivers packets in order; reading it from several
    // threads would misroute replies. Run endpoints sequentially.
    let passed = Arc::new(AtomicUsize::new(0));
    let total = endpoints.len();
    let local_ip = args.local_ip;
    let strategy = args.strategy;
    let timeout = args.timeout;

    for ep in &endpoints {
        let ip_str = ep.ip.map(|b| b.to_string()).join(".");
        match run_tun(tun_fd, local_ip, ep, &strategy, timeout) {
            Ok(outcome) => {
                if outcome.passed {
                    passed.fetch_add(1, Ordering::Relaxed);
                    println!("PASS {}:{} {}", ip_str, ep.port, ep.sni);
                } else {
                    println!("FAIL {}:{} {} (recv {}B)", ip_str, ep.port, ep.sni, outcome.received_len);
                }
            }
            Err(e) => {
                println!("FAIL {}:{} {} ({e})", ip_str, ep.port, ep.sni);
            }
        }
    }

    let p = passed.load(Ordering::Relaxed);
    eprintln!("Result: {p}/{total} passed");
}

/// Connect to an abstract Unix socket `name` and receive one fd via
/// SCM_RIGHTS. Abstract sockets use a leading NUL byte in sun_path.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn recv_fd_from_socket(name: &str) -> std::io::Result<i32> {
    use std::io;

    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }

    // Build sockaddr_un with abstract namespace (sun_path[0] = 0).
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    let bytes = name.as_bytes();
    if bytes.len() + 1 > addr.sun_path.len() {
        unsafe { libc::close(fd) };
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "socket name too long"));
    }
    // sun_path[0] stays 0 for the abstract namespace; copy name after it.
    for (i, b) in bytes.iter().enumerate() {
        addr.sun_path[i + 1] = *b as libc::c_char;
    }
    let addr_len = (std::mem::size_of::<libc::sa_family_t>() + 1 + bytes.len()) as libc::socklen_t;

    let rc = unsafe { libc::connect(fd, &addr as *const _ as *const libc::sockaddr, addr_len) };
    if rc < 0 {
        let e = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(e);
    }

    // recvmsg with a single byte + SCM_RIGHTS ancillary.
    let mut data = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr() as *mut libc::c_void,
        iov_len: 1,
    };
    let mut cmsg_buf = [0u8; 64];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = cmsg_buf.len() as _;

    let n = unsafe { libc::recvmsg(fd, &mut msg, 0) };
    if n < 0 {
        let e = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(e);
    }

    let mut received_fd: i32 = -1;
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            let c = &*cmsg;
            if c.cmsg_level == libc::SOL_SOCKET && c.cmsg_type == libc::SCM_RIGHTS {
                let data_ptr = libc::CMSG_DATA(cmsg) as *const i32;
                received_fd = *data_ptr;
                break;
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    unsafe { libc::close(fd) };

    if received_fd < 0 {
        return Err(io::Error::new(io::ErrorKind::Other, "no fd received via SCM_RIGHTS"));
    }
    Ok(received_fd)
}