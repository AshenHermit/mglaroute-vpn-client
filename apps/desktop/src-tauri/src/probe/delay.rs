use std::time::{Duration, Instant};

/// Measure real delay by issuing two GETs through `proxy_url`, 100 ms apart.
/// Returns the smallest positive elapsed millisecond count, or `None` if every
/// attempt times out or errors. No URLs are logged.
pub async fn measure_delay(proxy_url: &str, ping_url: &str, timeout: Duration) -> Option<u64> {
    // Ignore process environment proxy variables. `.no_proxy()` disables
    // reqwest's automatic environment/system proxy detection; the only proxy
    // allowed here is the one supplied by the active probe core.
    let proxy = match reqwest::Proxy::all(proxy_url) {
        Ok(proxy) => proxy.no_proxy(None),
        Err(_) => return None,
    };
    let client = reqwest::Client::builder()
        .no_proxy()
        .proxy(proxy)
        .timeout(timeout)
        .build()
        .ok()?;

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

    samples.into_iter().min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::test_support::spawn_mock_proxy;

    #[tokio::test]
    async fn delay_uses_min_positive_ms() {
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
