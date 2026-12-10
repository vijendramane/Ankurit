//! Static files from public/ (only used when the Rust server runs on its own — on Vercel the CDN serves public/).

use crate::app;
use crate::util;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Response, StatusCode};
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

/// Compressed copies (z) and the files themselves (files: path → size, modified time, bytes) are kept in memory,
/// so a busy server reads each file from disk once per change instead of once per request.
pub struct StaticState {
    z: Mutex<(HashMap<String, bytes::Bytes>, VecDeque<String>)>,
    files: Mutex<HashMap<PathBuf, (u64, u64, bytes::Bytes)>>,
}
impl Default for StaticState {
    fn default() -> Self {
        StaticState { z: Mutex::new((HashMap::new(), VecDeque::new())), files: Mutex::new(HashMap::new()) }
    }
}

/// The file's bytes (from memory when the file has not changed since it was read).
fn read_cached(file: &PathBuf, len: u64, mtime: u64) -> Option<bytes::Bytes> {
    let st = &app().statics;
    if let Some((l, m, b)) = st.files.lock().unwrap().get(file) {
        if *l == len && *m == mtime {
            return Some(b.clone());
        }
    }
    let data = bytes::Bytes::from(std::fs::read(file).ok()?);
    if len <= 4 * 1024 * 1024 {
        let mut c = st.files.lock().unwrap();
        if c.len() >= 300 {
            c.clear();
        }
        c.insert(file.clone(), (len, mtime, data.clone()));
    }
    Some(data)
}

fn mime(ext: &str) -> &'static str {
    match ext {
        ".html" => "text/html; charset=utf-8",
        ".js" => "text/javascript; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".svg" => "image/svg+xml",
        ".png" => "image/png",
        ".jpg" => "image/jpeg",
        ".webp" => "image/webp",
        ".ico" => "image/x-icon",
        ".json" => "application/json",
        ".webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}
fn text_resp(code: u16, body: &'static str, sec: bool) -> Response<Body> {
    let mut r = Response::new(Body::from(body));
    *r.status_mut() = StatusCode::from_u16(code).unwrap();
    if sec {
        r.headers_mut().insert("content-type", HeaderValue::from_static("text/plain; charset=utf-8"));
        util::add_sec_headers(r.headers_mut());
    }
    r
}

/// The file for a URL path, or the error status (400 bad encoding, 403 outside public/).
fn resolve(raw_path: &str) -> Result<(PathBuf, String), u16> {
    let p = percent_encoding::percent_decode_str(raw_path).decode_utf8().map_err(|_| 400u16)?.into_owned();
    let p = if p == "/" { "/index.html".to_string() } else { p };
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(403);
                }
            }
            s => {
                if s.contains(':') || s.contains('\0') {
                    return Err(403);
                }
                parts.push(s);
            }
        }
    }
    let mut file = app().cfg.public_dir.clone();
    for s in &parts {
        file.push(s);
    }
    let name = parts.last().copied().unwrap_or("");
    let ext = match name.rfind('.') {
        Some(i) if i > 0 => name[i..].to_string(),
        _ => String::new(),
    };
    Ok((file, ext))
}

static ZLOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Compressed copy of a text file: made once per file version (one at a time, off the request threads — brotli needs
/// tens of MB while it works), then kept.
async fn compressed(key: &str, enc: &'static str, data: bytes::Bytes) -> Option<bytes::Bytes> {
    if let Some(z) = app().statics.z.lock().unwrap().0.get(key).cloned() {
        return Some(z);
    }
    let _one = ZLOCK.lock().await;
    if let Some(z) = app().statics.z.lock().unwrap().0.get(key).cloned() {
        return Some(z);
    }
    let z = tokio::task::spawn_blocking(move || {
        let out: Vec<u8> = if enc == "br" {
            let mut out = Vec::new();
            /* window just big enough for this file: same result as the default 4 MB window, less memory */
            let lgwin = (usize::BITS - data.len().leading_zeros()).clamp(16, 24);
            {
                let mut w = brotli::CompressorWriter::new(&mut out, 4096, 9, lgwin);
                let _ = w.write_all(&data);
            }
            out
        } else {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(9));
            let _ = e.write_all(&data);
            e.finish().unwrap_or_default()
        };
        bytes::Bytes::from(out)
    })
    .await
    .ok()?;
    let mut c = app().statics.z.lock().unwrap();
    if !c.0.contains_key(key) {
        c.1.push_back(key.to_string());
    }
    c.0.insert(key.to_string(), z.clone());
    while c.0.len() > 60 {
        if let Some(o) = c.1.pop_front() {
            c.0.remove(&o);
        } else {
            break;
        }
    }
    Some(z)
}

pub async fn serve(h: &HeaderMap, raw_path: &str, raw_query: Option<&str>, head: bool) -> Response<Body> {
    let (file, ext) = match resolve(raw_path) {
        Ok(x) => x,
        Err(400) => return text_resp(400, "Bad request", false),
        Err(_) => return text_resp(403, "Forbidden", false),
    };
    let decoded_path = percent_encoding::percent_decode_str(raw_path).decode_utf8_lossy().into_owned();
    let meta = std::fs::metadata(&file).ok().filter(|m| m.is_file());
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let etag = meta.as_ref().map(|m| format!("W/\"{}-{}\"", crate::photos::radix36(m.len()), crate::photos::radix36(mtime))).unwrap_or_default();
    let versioned = raw_query.map(|q| q.split('&').any(|kv| kv.starts_with("v="))).unwrap_or(false);
    if !etag.is_empty() && util::header(h, "if-none-match").split(',').map(|x| x.trim()).any(|x| x == etag) {
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        let hh = r.headers_mut();
        hh.insert("etag", HeaderValue::from_str(&etag).unwrap());
        hh.insert("cache-control", HeaderValue::from_static(if versioned { "public, max-age=31536000, immutable" } else { "no-cache" }));
        util::add_sec_headers(hh);
        return r;
    }
    let data = match meta.as_ref().and_then(|m| read_cached(&file, m.len(), mtime)) {
        Some(d) => d,
        None => return text_resp(404, "Not found", true),
    };
    let no_cache = matches!(ext.as_str(), ".html" | ".js" | ".css" | ".webmanifest") || decoded_path == "/sw.js";
    let cache = if no_cache { "no-cache" } else { "public, max-age=86400" };
    let ae = util::header(h, "accept-encoding");
    let has = |w: &str| ae.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w);
    let compressible = matches!(ext.as_str(), ".html" | ".js" | ".css" | ".json" | ".svg" | ".webmanifest" | ".txt");
    let mut r;
    if compressible && data.len() > 1024 && (has("br") || has("gzip")) {
        /* compress text files once and keep them in memory */
        let enc = if has("br") { "br" } else { "gzip" };
        let key = format!("{}|{}|{}|{}", file.display(), enc, data.len(), mtime);
        let z = match compressed(&key, enc, data.clone()).await {
            Some(z) => z,
            None => return text_resp(404, "Not found", true),
        };
        r = Response::new(if head { Body::empty() } else { Body::from(z) });
        let hh = r.headers_mut();
        hh.insert("content-encoding", HeaderValue::from_static(if enc == "br" { "br" } else { "gzip" }));
        hh.insert("vary", HeaderValue::from_static("Accept-Encoding"));
    } else {
        r = Response::new(if head { Body::empty() } else { Body::from(data) });
    }
    let hh = r.headers_mut();
    if !etag.is_empty() {
        hh.insert("etag", HeaderValue::from_str(&etag).unwrap());
    }
    hh.insert("content-type", HeaderValue::from_static(mime(&ext)));
    hh.insert("cache-control", HeaderValue::from_static(cache));
    util::add_sec_headers(hh);
    r
}
