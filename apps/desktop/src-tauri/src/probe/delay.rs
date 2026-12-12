use std::time::{Duration, Instant};

/// Return the median of `samples`, or `None` when empty.
/// Zero values are ordinary samples; callers decide which values to include.
pub fn median_latency(samples: &[u64]) -> Option<u64> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let len = sorted.len();
    if len % 2 == 1 {
        return Some(sorted[len / 2]);
    }
    let left = sorted[len / 2 - 1];
    let right = sorted[len / 2];
    Some((left / 2) + (right / 2) + ((left % 2 + right % 2) / 2))
}

/// Collect positive elapsed millisecond counts from two GETs through
/// `proxy_url`, 100 ms apart. Timeout/error attempts are excluded. No URLs are
/// logged.
pub async fn measure_delay_samples(
    proxy_url: &str,
    ping_url: &str,
    timeout: Duration,
) -> Vec<u64> {
    // Ignore process environment proxy variables. `.no_proxy()` disables
    // reqwest's automatic environment/system proxy detection; the only proxy
    // allowed here is the one supplied by the active probe core.
    let proxy = match reqwest::Proxy::all(proxy_url) {
        Ok(proxy) => proxy.no_proxy(None),
        Err(_) => return Vec::new(),
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .timeout(timeout)
        .build()
    {
        Ok(client) => client,
        Err(_) => return Vec::new(),
    };

    let mut samples: Vec<u64> = Vec::new();
    for attempt in 0..2 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let started = Instant::now();
        match client.get(ping_url).send().await {
            Ok(_) => {
                let elapsed_ms = started.elapsed().as_millis();
                if elapsed_ms > 0 {
                    samples.push(elapsed_ms as u64);
                }
            }
            Err(error) => {
                let mut chain = error.to_string();
                let mut src = std::error::Error::source(&error);
                while let Some(cause) = src {
                    chain.push_str(" | ");
                    chain.push_str(&cause.to_string());
                    src = cause.source();
                }
                crate::logging::debug_error("measure_delay_reqwest", &chain);
            }
        }
    }

    samples
}

/// Measure real delay by issuing two GETs through `proxy_url`, 100 ms apart.
/// Returns the median positive elapsed millisecond count, or `None` if every
/// attempt times out or errors. No URLs are logged.
pub async fn measure_delay(proxy_url: &str, ping_url: &str, timeout: Duration) -> Option<u64> {
    median_latency(&measure_delay_samples(proxy_url, ping_url, timeout).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::test_support::spawn_mock_proxy;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn spawn_first_success_then_reset_proxy() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            for (attempt, stream) in listener.incoming().take(2).enumerate() {
                let mut stream = stream.unwrap();
                if attempt == 0 {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut request_line = String::new();
                    let _ = reader.read_line(&mut request_line);
                    thread::sleep(Duration::from_millis(5));
                    let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n");
                }
                // Second connection drops without a response: reqwest reports an error.
            }
        });
        format!("http://{}", addr)
    }

    #[test]
    fn median_latency_edge_cases() {
        assert_eq!(median_latency(&[]), None);
        assert_eq!(median_latency(&[34]), Some(34));
        assert_eq!(median_latency(&[1600, 34, 33]), Some(34));
        assert_eq!(median_latency(&[34, 1600]), Some(817));
        assert_eq!(median_latency(&[50, 50, 50]), Some(50));
        assert_eq!(median_latency(&[0, 34]), Some(17));
        assert_eq!(median_latency(&[u64::MAX - 1, u64::MAX]), Some(u64::MAX - 1));
    }

    #[tokio::test]
    async fn measure_delay_samples_collects_two_positive_samples() {
        let proxy = spawn_mock_proxy(&[], false);
        let samples = measure_delay_samples(
            &proxy,
            "http://probe.example/generate_204",
            Duration::from_millis(2000),
        )
        .await;
        assert_eq!(samples.len(), 2);
        assert!(samples.iter().all(|sample| *sample > 0));
    }

    #[tokio::test]
    async fn measure_delay_samples_keeps_single_positive_sample() {
        let proxy = spawn_first_success_then_reset_proxy();
        let samples = measure_delay_samples(
            &proxy,
            "http://probe.example/generate_204",
            Duration::from_millis(2000),
        )
        .await;
        assert_eq!(samples.len(), 1);
        assert!(samples[0] > 0);
    }

    #[tokio::test]
    async fn delay_uses_median_positive_ms() {
        let proxy = spawn_mock_proxy(&[], false);
        let result = measure_delay(
            &proxy,
            "http://probe.example/generate_204",
            Duration::from_millis(2000),
        )
        .await;
        assert!(result.is_some(), "expected a positive delay sample");
        assert!(result.unwrap() > 0, "expected a positive delay sample");
    }

    #[tokio::test]
    async fn delay_ignores_environment_proxy() {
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
        let result = measure_delay(
            &proxy,
            "http://probe.example/generate_204",
            Duration::from_millis(2000),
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
        assert!(result.is_some(), "environment proxy must not override explicit probe proxy");
    }

    #[tokio::test]
    async fn delay_timeout_returns_none() {
        let proxy = spawn_mock_proxy(&[], true);
        let result = measure_delay(
            &proxy,
            "http://probe.example/generate_204",
            Duration::from_millis(200),
        )
        .await;
        assert_eq!(result, None);
    }
}
