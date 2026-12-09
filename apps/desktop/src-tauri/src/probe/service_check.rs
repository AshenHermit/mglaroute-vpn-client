use std::time::Duration;
use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Check every URL in a service profile through the same explicit proxy.
/// `true` only when the list is non-empty and every URL returns 2xx and, when
/// `body_bytes` is positive, delivers at least that many body bytes. Empty
/// list, timeout, error, short body, or any non-2xx yields `false`. No URLs
/// or body content are logged.
pub async fn check_service_profile(
    urls: &[String],
    proxy_url: &str,
    timeout: Duration,
    body_bytes: usize,
) -> bool {
    if urls.is_empty() {
        return false;
    }

    // `.proxy()` disables reqwest's automatic environment/system proxy detection,
    // so every request goes only through the explicit proxy. No direct fallback.
    let proxy = match reqwest::Proxy::all(proxy_url) {
        Ok(proxy) => proxy.no_proxy(None),
        Err(_) => return false,
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .build()
    {
        Ok(client) => client,
        Err(_) => return false,
    };

    let checks = urls.iter().map(|url| {
        let client = client.clone();
        async move {
            let check = async {
                let response = client.get(url).send().await.ok()?;
                if !response.status().is_success() {
                    return None;
                }
                if body_bytes == 0 {
                    return Some(());
                }
                let mut stream = response.bytes_stream();
                let mut received = 0usize;
                while received < body_bytes {
                    let chunk = stream.next().await?;
                    match chunk {
                        Ok(chunk) => received += chunk.len(),
                        Err(_) => return None,
                    }
                }
                Some(())
            };
            tokio::time::timeout(timeout, check).await.ok().flatten().is_some()
        }
    });

    futures::future::join_all(checks)
        .await
        .into_iter()
        .all(|ok| ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::test_support::spawn_mock_proxy;

    fn urls(paths: &[&str]) -> Vec<String> {
        paths
            .iter()
            .map(|p| format!("http://service.example{}", p))
            .collect()
    }

    async fn spawn_body_proxy(body: &'static str, stall: bool) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut reader = BufReader::new(socket);
                    let mut line = String::new();
                    if reader.read_line(&mut line).await.is_err() {
                        return;
                    }
                    let mut socket = reader.into_inner();
                    let headers = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    if socket.write_all(headers.as_bytes()).await.is_err() {
                        return;
                    }
                    if socket.write_all(body.as_bytes()).await.is_err() {
                        return;
                    }
                    if stall {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                });
            }
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn body_check_passes_with_exact_byte_count() {
        let proxy = spawn_body_proxy("0123456789abcdef", false).await;
        let urls = urls(&["/ok"]);
        assert!(
            check_service_profile(&urls, &proxy, Duration::from_millis(1000), 16).await
        );
    }

    #[tokio::test]
    async fn body_check_fails_on_short_body() {
        let proxy = spawn_body_proxy("short", false).await;
        let urls = urls(&["/ok"]);
        assert!(
            !check_service_profile(&urls, &proxy, Duration::from_millis(1000), 16).await
        );
    }

    #[tokio::test]
    async fn body_check_fails_on_stalled_body() {
        let proxy = spawn_body_proxy("short", true).await;
        let urls = urls(&["/ok"]);
        assert!(
            !check_service_profile(&urls, &proxy, Duration::from_millis(100), 16).await
        );
    }

    #[tokio::test]
    async fn zero_body_bytes_keeps_status_only_check() {
        let proxy = spawn_body_proxy("short", false).await;
        let urls = urls(&["/ok"]);
        assert!(check_service_profile(&urls, &proxy, Duration::from_millis(1000), 0).await);
    }

    #[tokio::test]
    async fn profile_fails_when_any_url_non_2xx() {
        let proxy = spawn_mock_proxy(&["/bad"], false);
        let urls = urls(&["/ok", "/bad"]);
        assert!(!check_service_profile(&urls, &proxy, Duration::from_millis(2000), 0).await);
    }

    #[tokio::test]
    async fn service_check_uses_explicit_proxy() {
        let proxy = spawn_mock_proxy(&[], false);
        let urls = urls(&["/ok"]);
        assert!(check_service_profile(&urls, &proxy, Duration::from_millis(2000), 0).await);
    }

    #[tokio::test]
    async fn service_check_ignores_environment_proxy() {
        let proxy = spawn_mock_proxy(&[], false);
        let original = [
            std::env::var_os("HTTP_PROXY"),
            std::env::var_os("HTTPS_PROXY"),
            std::env::var_os("ALL_PROXY"),
            std::env::var_os("http_proxy"),
            std::env::var_os("https_proxy"),
            std::env::var_os("all_proxy"),
        ];
        let blocked = std::ffi::OsString::from("http://127.0.0.1:9");
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"] {
            std::env::set_var(key, &blocked);
        }
        let result = check_service_profile(
            &urls(&["/ok"]),
            &proxy,
            Duration::from_millis(2000),
            0,
        )
        .await;
        for (key, value) in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"]
            .into_iter()
            .zip(original)
        {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
        assert!(result, "environment proxy must not override explicit probe proxy");
    }

    #[tokio::test]
    async fn empty_urls_never_pass() {
        let proxy = spawn_mock_proxy(&[], false);
        let urls: Vec<String> = Vec::new();
        assert!(!check_service_profile(&urls, &proxy, Duration::from_millis(2000), 0).await);
    }
}
