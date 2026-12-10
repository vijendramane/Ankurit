//! Outgoing HTTP. One shared client (connection reuse makes repeat calls fast), no proxies, gzip/brotli handled.

use std::time::Duration;

pub struct Net {
    pub client: reqwest::Client,
    pub safe: reqwest::Client,
}

impl Default for Net {
    fn default() -> Self {
        Self::new()
    }
}

impl Net {
    pub fn new() -> Net {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(8))
            .pool_idle_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .expect("http client");
        Net { client, safe: crate::prices::safe_client() }
    }
}

/// A short reason without the address (addresses can carry keys, e.g. data.gov.in).
pub fn err_short(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "fetch failed (could not connect)".into()
    } else if e.is_body() || e.is_decode() {
        "fetch failed (bad reply)".into()
    } else {
        "fetch failed".into()
    }
}

pub fn err_text(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "The operation was aborted due to timeout".into()
    } else {
        "fetch failed".into()
    }
}

/// GET a page as text: fails on a non-2xx status ("HTTP 404"); with `max_bytes` only the start of the page is read.
pub async fn get_text(url: &str, headers: &[(&str, &str)], timeout_ms: u64, max_bytes: Option<usize>) -> Result<String, String> {
    let c = &crate::app().net.client;
    let mut rq = c.get(url).timeout(Duration::from_millis(timeout_ms));
    for (k, v) in headers {
        rq = rq.header(*k, *v);
    }
    let mut r = rq.send().await.map_err(|e| err_text(&e))?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    let mut buf: Vec<u8> = Vec::new();
    loop {
        if let Some(m) = max_bytes {
            if buf.len() >= m {
                break;
            }
        }
        match r.chunk().await {
            Ok(Some(c)) => buf.extend_from_slice(&c),
            Ok(None) => break,
            Err(e) => {
                if max_bytes.is_some() && !buf.is_empty() {
                    break;
                }
                return Err(err_text(&e));
            }
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// GET JSON (any status: the caller looks at the content), like `fetch(u).then(r => r.json())`.
pub async fn get_json(url: &str, headers: &[(&str, &str)], timeout_ms: u64) -> Result<serde_json::Value, String> {
    let c = &crate::app().net.client;
    let mut rq = c.get(url).timeout(Duration::from_millis(timeout_ms));
    for (k, v) in headers {
        rq = rq.header(*k, *v);
    }
    let r = rq.send().await.map_err(|e| err_text(&e))?;
    let b = r.bytes().await.map_err(|e| err_text(&e))?;
    serde_json::from_slice(&b).map_err(|_| "Unexpected token in JSON".to_string())
}

/// GET JSON but fail on a non-2xx status (`if(!r.ok) throw …`).
pub async fn get_json_ok(url: &str, headers: &[(&str, &str)], timeout_ms: u64) -> Result<serde_json::Value, String> {
    let c = &crate::app().net.client;
    let mut rq = c.get(url).timeout(Duration::from_millis(timeout_ms));
    for (k, v) in headers {
        rq = rq.header(*k, *v);
    }
    let r = rq.send().await.map_err(|e| err_text(&e))?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status().as_u16()));
    }
    let b = r.bytes().await.map_err(|e| err_text(&e))?;
    serde_json::from_slice(&b).map_err(|_| "Unexpected token in JSON".to_string())
}
