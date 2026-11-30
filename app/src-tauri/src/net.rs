//! One HTTP client for every request, so connections (TCP + TLS) are reused between dictations, and a warm-up
//! that opens them while the user is still speaking.
//!
//! Measured from the server on 2026-11-30: a request to OpenRouter through a local proxy took 574 ms on a fresh
//! connection and 364 ms on a reused one; to DashScope direct, 30 ms and 12 ms. The app used to build a new client
//! per request, paying the handshake every time.

use crate::settings::Settings;
use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

static CLIENT: OnceLock<Mutex<Option<(String, reqwest::Client)>>> = OnceLock::new();

/// `proxy_url` value that turns every proxy off, the system one included (both default backends, DashScope and
/// DeepSeek, are in mainland China and are fastest reached directly).
pub const DIRECT: &str = "direct";

fn is_direct(proxy: &str) -> bool {
    proxy.trim().eq_ignore_ascii_case(DIRECT)
}

/// Check an explicit proxy setting. The message never repeats the address (it may carry credentials).
pub fn validate_proxy(proxy: &str) -> Result<()> {
    let proxy = proxy.trim();
    if !proxy.is_empty() && !is_direct(proxy) {
        reqwest::Proxy::all(proxy).map_err(|_| anyhow!("代理地址无效，请检查协议、主机和端口（例如 http://127.0.0.1:7890）"))?;
    }
    Ok(())
}

/// A client for this proxy setting. An explicit proxy that does not parse is an error, never a silent direct
/// connection; without one, reqwest reads the environment and, on macOS, the system proxy settings, once, here.
fn build(proxy: &str) -> Result<reqwest::Client> {
    validate_proxy(proxy)?;
    let mut b = reqwest::Client::builder()
        .pool_idle_timeout(Duration::from_secs(300))
        .pool_max_idle_per_host(4)
        .tcp_keepalive(Duration::from_secs(60))
        .connect_timeout(Duration::from_secs(10));
    let proxy = proxy.trim();
    if is_direct(proxy) {
        b = b.no_proxy();
    } else if !proxy.is_empty() {
        b = b.proxy(reqwest::Proxy::all(proxy)?);
    }
    b.build().map_err(|e| anyhow!("cannot build the HTTP client: {}", e))
}

/// The shared client for `settings.proxy_url`, built on first use and rebuilt when the setting changes. Clones
/// share the connection pool.
pub fn client(settings: &Settings) -> Result<reqwest::Client> {
    let cell = CLIENT.get_or_init(|| Mutex::new(None));
    let mut g = cell.lock();
    match g.as_ref() {
        Some((key, c)) if *key == settings.proxy_url => Ok(c.clone()),
        _ => {
            let c = build(&settings.proxy_url)?;
            *g = Some((settings.proxy_url.clone(), c.clone()));
            Ok(c)
        }
    }
}

/// Rebuild the shared client now. Without an explicit proxy this re-reads the system proxy, which reqwest only
/// reads when a client is built (turning Clash on after the app started would otherwise never take effect).
fn rebuild(settings: &Settings) -> Result<reqwest::Client> {
    let c = build(&settings.proxy_url)?;
    *CLIENT.get_or_init(|| Mutex::new(None)).lock() = Some((settings.proxy_url.clone(), c.clone()));
    Ok(c)
}

/// Open the connections this dictation will use, while the user is speaking: a HEAD to the transcription endpoint
/// and, with refine on, to the refine endpoint (no credentials, no body; the answers do not matter, the pooled
/// connections do). In system-proxy mode the client is rebuilt first, so a proxy change is picked up at the start
/// of a dictation, when the new connections cost nothing.
pub async fn warm(settings: Settings) {
    let c = match if settings.proxy_url.trim().is_empty() { rebuild(&settings) } else { client(&settings) } {
        Ok(c) => c,
        Err(e) => {
            log::warn!("no warm-up: {}", e);
            return;
        }
    };
    let mut urls = vec![crate::transcribe::endpoint(&settings)];
    if settings.refine_enabled && crate::refine::has_credential(&settings) {
        urls.push(crate::refine::endpoint(&settings));
    }
    urls.sort();
    urls.dedup();
    for url in urls {
        let c = c.clone();
        tauri::async_runtime::spawn(async move {
            match c.head(&url).timeout(Duration::from_secs(5)).send().await {
                Ok(r) => log::debug!("warmed {} ({})", url, r.status()),
                Err(e) => log::debug!("warm-up of {} failed: {}", url, e),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_settings_validate() {
        assert!(validate_proxy("").is_ok());
        assert!(validate_proxy("direct").is_ok());
        assert!(validate_proxy(" Direct ").is_ok());
        assert!(validate_proxy("http://127.0.0.1:7890").is_ok());
        let err = validate_proxy("http://user:secret@[bad").unwrap_err().to_string();
        assert!(!err.contains("secret"));
        assert!(build("direct").is_ok());
    }
}
