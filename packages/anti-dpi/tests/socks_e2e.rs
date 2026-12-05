//! End-to-end check: a real SOCKS5 client talks through the server to a mock
//! upstream, and we observe the ClientHello arriving in more than one read
//! (i.e. fragmented into separate writes) when desync is on.

use std::sync::Arc;
use std::time::Duration;

use mglaroute_anti_dpi::socks::{Config, Server};
use mglaroute_anti_dpi::Strategy;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

/// Minimal TLS 1.2 ClientHello with a host_name extension.
fn client_hello(host: &str) -> Vec<u8> {
    let mut sni = Vec::new();
    sni.extend_from_slice(&((host.len() + 3) as u16).to_be_bytes());
    sni.push(0);
    sni.extend_from_slice(&(host.len() as u16).to_be_bytes());
    sni.extend_from_slice(host.as_bytes());
    let mut exts = Vec::new();
    exts.extend_from_slice(&0u16.to_be_bytes());
    exts.extend_from_slice(&(sni.len() as u16).to_be_bytes());
    exts.extend_from_slice(&sni);

    let mut body = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&[0x22; 32]);
    body.push(0);
    body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01]);
    body.extend_from_slice(&[0x01, 0x00]);
    body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    body.extend_from_slice(&exts);

    let mut hs = vec![0x01];
    hs.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    hs.extend_from_slice(&body);

    let mut rec = vec![0x16, 0x03, 0x01];
    rec.extend_from_slice(&(hs.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hs);
    rec
}

/// Start a SOCKS client connection through the server to `target`.
async fn socks_connect(proxy: std::net::SocketAddr, target: &str, port: u16) -> TcpStream {
    let mut s = TcpStream::connect(proxy).await.unwrap();
    s.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut resp = [0u8; 2];
    s.read_exact(&mut resp).await.unwrap();
    assert_eq!(resp, [0x05, 0x00]);

    let mut req = vec![0x05, 0x01, 0x00, 0x03, target.len() as u8];
    req.extend_from_slice(target.as_bytes());
    req.extend_from_slice(&port.to_be_bytes());
    s.write_all(&req).await.unwrap();
    let mut rep = [0u8; 10];
    s.read_exact(&mut rep).await.unwrap();
    assert_eq!(rep[1], 0x00, "CONNECT reply code");
    s
}

#[tokio::test]
async fn fragmutes_client_hello_into_multiple_segments() {
    // Mock upstream that records how many reads it took to get the hello.
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = upstream.local_addr().unwrap();
    let reads = Arc::new(Mutex::new(Vec::<usize>::new()));
    let reads2 = reads.clone();
    tokio::spawn(async move {
        let (mut conn, _) = upstream.accept().await.unwrap();
        let mut buf = vec![0u8; 512];
        loop {
            match conn.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    reads2.lock().await.push(n);
                    // Echo nothing; just drain.
                }
                Err(_) => break,
            }
        }
    });

    let config = Config {
        strategy: Strategy::Split { at: 2 },
        delay: Duration::from_millis(5),
        ..Config::default()
    };
    let server = Server::bind("127.0.0.1:0".parse().unwrap(), config)
        .await
        .unwrap();
    let proxy = server.local_addr().unwrap();
    tokio::spawn(server.run());

    let hello = client_hello("blocked.example.com");
    let total = hello.len();
    let mut socks = socks_connect(proxy, "127.0.0.1", up_addr.port()).await;
    socks.write_all(&hello).await.unwrap();
    // Give the fragments time to arrive.
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(socks);

    let reads = reads.lock().await;
    let sum: usize = reads.iter().sum();
    assert_eq!(sum, total, "upstream must receive the whole payload");
    assert!(
        reads.len() >= 2,
        "expected the ClientHello in >=2 reads, got {:?}",
        *reads
    );
}

#[tokio::test]
async fn non_tls_payload_is_sent_whole() {
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = upstream.local_addr().unwrap();
    let reads = Arc::new(Mutex::new(Vec::<usize>::new()));
    let reads2 = reads.clone();
    tokio::spawn(async move {
        let (mut conn, _) = upstream.accept().await.unwrap();
        let mut buf = vec![0u8; 512];
        while let Ok(n) = conn.read(&mut buf).await {
            if n == 0 {
                break;
            }
            reads2.lock().await.push(n);
        }
    });

    let config = Config {
        strategy: Strategy::Split { at: 2 },
        delay: Duration::from_millis(5),
        ..Config::default()
    };
    let server = Server::bind("127.0.0.1:0".parse().unwrap(), config)
        .await
        .unwrap();
    let proxy = server.local_addr().unwrap();
    tokio::spawn(server.run());

    let payload = b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
    let mut socks = socks_connect(proxy, "127.0.0.1", up_addr.port()).await;
    socks.write_all(payload).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    drop(socks);

    let reads = reads.lock().await;
    assert_eq!(reads.iter().sum::<usize>(), payload.len());
}
