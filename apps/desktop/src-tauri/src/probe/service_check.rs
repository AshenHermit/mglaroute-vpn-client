use std::time::{Duration, Instant};
use futures::StreamExt;
#[cfg(test)]
use tokio::io::AsyncBufReadExt;
use tokio::io::AsyncWriteExt;
#[cfg(test)]
use tokio::io::BufReader;

/// Fully resolved per-URL service probe rule. `accepted_codes` empty means any
/// 2xx; `body_bytes` zero keeps a status-only check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedServiceUrl {
    pub url: String,
    pub body_bytes: usize,
    pub accepted_codes: Vec<u16>,
}

/// Parse a comma-separated list of HTTP status codes. Tokens are trimmed and
/// parsed as `u16`; only `100..=599` is kept. Invalid, out-of-range and
/// duplicate codes are dropped. Empty or whitespace-only input yields an empty
/// list, which means "any 2xx" at check time. No ranges: `2xx` and `200-299`
/// are invalid tokens.
pub fn parse_status_codes(input: &str) -> Vec<u16> {
    let mut codes: Vec<u16> = Vec::new();
    for token in input.split(',') {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(code) = trimmed.parse::<u16>() else {
            continue;
        };
        if (100..=599).contains(&code) && !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes
}

/// Safe, display-ready result of one service profile check. No URL, body or
/// native error text is ever carried in `message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCheckOutcome {
    pub reachable: bool,
    pub latency_ms: Option<u64>,
    pub failure_code: Option<&'static str>,
    pub message: Option<&'static str>,
}

impl ServiceCheckOutcome {
    fn failed(code: &'static str, message: &'static str, latency_ms: u64) -> Self {
        Self {
            reachable: false,
            latency_ms: Some(latency_ms),
            failure_code: Some(code),
            message: Some(message),
        }
    }
}

enum UrlCheckFailure {
    RequestFailed,
    HttpStatus,
    BodyTooShort,
    Timeout,
}

/// Check every URL in a service profile through the same explicit proxy.
/// `reachable` is true only when the list is non-empty and every URL returns
/// an accepted status code (2xx when its accepted list is empty) and, when its
/// `body_bytes` is positive, delivers at least that many body bytes. Failures
/// map to stable codes and fixed safe messages.
pub async fn check_service_profile(
    urls: &[ResolvedServiceUrl],
    proxy_url: &str,
    timeout: Duration,
) -> ServiceCheckOutcome {
    let started = Instant::now();
    let latency = || started.elapsed().as_millis() as u64;

    if urls.is_empty() {
        return ServiceCheckOutcome::failed("empty_urls", "No test URLs configured", latency());
    }

    // `.proxy()` disables reqwest's automatic environment/system proxy detection,
    // so every request goes only through the explicit proxy. No direct fallback.
    let proxy = match reqwest::Proxy::all(proxy_url) {
        Ok(proxy) => proxy.no_proxy(None),
        Err(_) => {
            return ServiceCheckOutcome::failed(
                "proxy_config",
                "Probe proxy configuration is invalid",
                latency(),
            )
        }
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            return ServiceCheckOutcome::failed(
                "client_config",
                "Probe HTTP client could not be built",
                latency(),
            )
        }
    };

    let checks = urls.iter().map(|entry| {
        let client = client.clone();
        async move {
            let check = async {
                let response = client
                    .get(&entry.url)
                    .send()
                    .await
                    .map_err(|_| UrlCheckFailure::RequestFailed)?;
                let status_ok = if entry.accepted_codes.is_empty() {
                    response.status().is_success()
                } else {
                    entry.accepted_codes.contains(&response.status().as_u16())
                };
                if !status_ok {
                    return Err(UrlCheckFailure::HttpStatus);
                }
                if entry.body_bytes == 0 {
                    return Ok(());
                }
                let mut stream = response.bytes_stream();
                let mut received = 0usize;
                while received < entry.body_bytes {
                    let chunk = stream
                        .next()
                        .await
                        .ok_or(UrlCheckFailure::BodyTooShort)?;
                    let chunk = chunk.map_err(|_| UrlCheckFailure::RequestFailed)?;
                    received += chunk.len();
                }
                Ok(())
            };
            match tokio::time::timeout(timeout, check).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(failure)) => Err(failure),
                Err(_) => Err(UrlCheckFailure::Timeout),
            }
        }
    });

    let results = futures::future::join_all(checks).await;
    let failure = results.into_iter().find_map(Result::err);
    match failure {
        Some(UrlCheckFailure::RequestFailed) => {
            ServiceCheckOutcome::failed("request_failed", "Service request failed", latency())
        }
        Some(UrlCheckFailure::HttpStatus) => {
            ServiceCheckOutcome::failed("http_status", "HTTP status not accepted", latency())
        }
        Some(UrlCheckFailure::BodyTooShort) => {
            ServiceCheckOutcome::failed("body_too_short", "Response body was too short", latency())
        }
        Some(UrlCheckFailure::Timeout) => {
            ServiceCheckOutcome::failed("timeout", "Service check timed out", latency())
        }
        None => ServiceCheckOutcome {
            reachable: true,
            latency_ms: Some(latency()),
            failure_code: None,
            message: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::test_support::{spawn_mock_proxy, spawn_status_proxy};

    #[test]
    fn parse_status_codes_accepts_valid_codes() {
        assert_eq!(parse_status_codes("200,204,301"), vec![200, 204, 301]);
    }

    #[test]
    fn parse_status_codes_trims_whitespace() {
        assert_eq!(parse_status_codes(" 200 , 204 ,301 "), vec![200, 204, 301]);
    }

    #[test]
    fn parse_status_codes_drops_invalid_tokens() {
        assert_eq!(parse_status_codes("abc,2xx,200-299,200,,204"), vec![200, 204]);
    }

    #[test]
    fn parse_status_codes_drops_out_of_range_and_deduplicates() {
        assert_eq!(parse_status_codes("0,99,200,200,600,999"), vec![200]);
    }

    #[test]
    fn parse_status_codes_empty_is_empty_vec() {
        assert!(parse_status_codes("").is_empty());
        assert!(parse_status_codes("   ,  , ").is_empty());
    }

    fn urls(paths: &[&str]) -> Vec<ResolvedServiceUrl> {
        paths
            .iter()
            .map(|p| ResolvedServiceUrl {
                url: format!("http://service.example{}", p),
                body_bytes: 0,
                accepted_codes: Vec::new(),
            })
            .collect()
    }

    fn resolved(url: String, body_bytes: usize, accepted_codes: &[u16]) -> ResolvedServiceUrl {
        ResolvedServiceUrl {
            url,
            body_bytes,
            accepted_codes: accepted_codes.to_vec(),
        }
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
                    let declared_len = if stall { body.len() + 16 } else { body.len() };
                    let headers = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        declared_len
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
            check_service_profile(
                &urls
                    .iter()
                    .map(|entry| resolved(entry.url.clone(), 16, &[]))
                    .collect::<Vec<_>>(),
                &proxy,
                Duration::from_millis(1000),
            )
                .await
                .reachable
        );
    }

    #[tokio::test]
    async fn body_check_fails_on_short_body() {
        let proxy = spawn_body_proxy("short", false).await;
        let urls = urls(&["/ok"]);
        assert!(
            !check_service_profile(
                &urls
                    .iter()
                    .map(|entry| resolved(entry.url.clone(), 16, &[]))
                    .collect::<Vec<_>>(),
                &proxy,
                Duration::from_millis(1000),
            )
                .await
                .reachable
        );
    }

    #[tokio::test]
    async fn body_check_fails_on_stalled_body() {
        let proxy = spawn_body_proxy("short", true).await;
        let urls = urls(&["/ok"]);
        assert!(
            !check_service_profile(
                &urls
                    .iter()
                    .map(|entry| resolved(entry.url.clone(), 16, &[]))
                    .collect::<Vec<_>>(),
                &proxy,
                Duration::from_millis(100),
            )
            .await
            .reachable
        );
    }

    #[tokio::test]
    async fn zero_body_bytes_keeps_status_only_check() {
        let proxy = spawn_body_proxy("short", false).await;
        let urls = urls(&["/ok"]);
        assert!(check_service_profile(&urls, &proxy, Duration::from_millis(1000))
            .await
            .reachable);
    }

    #[tokio::test]
    async fn profile_fails_when_any_url_non_2xx() {
        let proxy = spawn_mock_proxy(&["/bad"], false);
        let urls = urls(&["/ok", "/bad"]);
        assert!(
            !check_service_profile(&urls, &proxy, Duration::from_millis(2000))
                .await
                .reachable
        );
    }

    #[tokio::test]
    async fn accepted_codes_pass_listed_status_and_fail_unlisted() {
        let accepted = [200, 204];
        let ok_proxy = spawn_status_proxy("204 No Content");
        let ok_entries = urls(&["/ok"])
            .into_iter()
            .map(|entry| resolved(entry.url, 0, &accepted))
            .collect::<Vec<_>>();
        let ok = check_service_profile(&ok_entries, &ok_proxy, Duration::from_millis(2000)).await;
        assert!(ok.reachable, "204 is in the accepted list");

        let bad_proxy = spawn_status_proxy("201 Created");
        let bad_entries = urls(&["/ok"])
            .into_iter()
            .map(|entry| resolved(entry.url, 0, &accepted))
            .collect::<Vec<_>>();
        let bad = check_service_profile(&bad_entries, &bad_proxy, Duration::from_millis(2000)).await;
        assert!(!bad.reachable, "201 is not in the accepted list");
        assert_eq!(bad.failure_code, Some("http_status"));
        assert_eq!(bad.message, Some("HTTP status not accepted"));
    }

    #[tokio::test]
    async fn empty_accepted_codes_keeps_default_2xx_rule() {
        let ok_proxy = spawn_status_proxy("204 No Content");
        assert!(check_service_profile(&urls(&["/ok"]), &ok_proxy, Duration::from_millis(2000))
            .await
            .reachable);

        let bad_proxy = spawn_status_proxy("302 Found");
        let bad = check_service_profile(&urls(&["/ok"]), &bad_proxy, Duration::from_millis(2000)).await;
        assert!(!bad.reachable, "non-2xx must fail with the default rule");
        assert_eq!(bad.failure_code, Some("http_status"));
    }

    #[tokio::test]
    async fn service_check_uses_explicit_proxy() {
        let proxy = spawn_mock_proxy(&[], false);
        let urls = urls(&["/ok"]);
        assert!(check_service_profile(&urls, &proxy, Duration::from_millis(2000))
            .await
            .reachable);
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
        let result =
            check_service_profile(&urls(&["/ok"]), &proxy, Duration::from_millis(2000)).await;
        for (key, value) in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"]
            .into_iter()
            .zip(original)
        {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
        assert!(result.reachable, "environment proxy must not override explicit probe proxy");
    }

    #[tokio::test]
    async fn empty_urls_never_pass() {
        let proxy = spawn_mock_proxy(&[], false);
        let urls: Vec<ResolvedServiceUrl> = Vec::new();
        let outcome = check_service_profile(&urls, &proxy, Duration::from_millis(2000)).await;
        assert!(!outcome.reachable);
        assert_eq!(outcome.failure_code, Some("empty_urls"));
    }

    #[tokio::test]
    async fn profile_applies_each_url_rule_independently() {
        // The fixture returns one complete 5-byte body (`Content-Length: 5`).
        // URL A uses a status-only rule (0 bytes); URL B passes when its own
        // rule asks for 5 bytes and fails with `body_too_short` when it asks
        // for 16, so the assertion proves per-URL resolution without relying
        // on a stalled stream or timeout.
        let proxy = spawn_body_proxy("short", false).await;
        let passing_entries = vec![
            resolved("http://service.example/a".to_string(), 0, &[]),
            resolved("http://service.example/b".to_string(), 5, &[]),
        ];
        let passing =
            check_service_profile(&passing_entries, &proxy, Duration::from_millis(1000)).await;
        assert!(passing.reachable, "5-byte rule matches the 5-byte fixture body");

        let entries = vec![
            resolved("http://service.example/a".to_string(), 0, &[]),
            resolved("http://service.example/b".to_string(), 16, &[]),
        ];
        let outcome = check_service_profile(&entries, &proxy, Duration::from_millis(1000)).await;
        assert!(!outcome.reachable);
        assert_eq!(outcome.failure_code, Some("body_too_short"));
    }

    #[tokio::test]
    async fn failure_codes_are_safe_and_specific() {
        let short_proxy = spawn_body_proxy("short", false).await;
        let short_entries = urls(&["/ok"])
            .into_iter()
            .map(|entry| resolved(entry.url, 16, &[]))
            .collect::<Vec<_>>();
        let short =
            check_service_profile(&short_entries, &short_proxy, Duration::from_millis(1000)).await;
        assert_eq!(short.failure_code, Some("body_too_short"));
        assert!(short.latency_ms.is_some());
        assert!(!short.message.unwrap_or_default().contains("http://"));

        let stalled_proxy = spawn_body_proxy("short", true).await;
        let stalled_entries = urls(&["/ok"])
            .into_iter()
            .map(|entry| resolved(entry.url, 16, &[]))
            .collect::<Vec<_>>();
        let stalled =
            check_service_profile(&stalled_entries, &stalled_proxy, Duration::from_millis(100)).await;
        assert_eq!(stalled.failure_code, Some("timeout"));

        let status_proxy = spawn_mock_proxy(&["/bad"], false);
        let status =
            check_service_profile(&urls(&["/bad"]), &status_proxy, Duration::from_millis(2000)).await;
        assert_eq!(status.failure_code, Some("http_status"));

        let ok_proxy = spawn_body_proxy("short", false).await;
        let ok = check_service_profile(&urls(&["/ok"]), &ok_proxy, Duration::from_millis(1000)).await;
        assert!(ok.reachable);
        assert_eq!(ok.failure_code, None);
        assert_eq!(ok.message, None);
        assert!(ok.latency_ms.is_some());
    }
}
