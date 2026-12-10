//! Ankurit server (Rust). Same addresses, answers, status codes, cache headers and settings as the old Node server.js.
//! Runs as a normal server (src/main.rs, also serves public/) or as one Vercel function (api/rs.rs) for every /api/* address.

pub mod agri;
pub mod ai;
pub mod aiconf;
pub mod config;
pub mod geo;
pub mod input;
pub mod jsre;
pub mod mandi;
pub mod net;
pub mod news;
pub mod photos;
pub mod prices;
pub mod schemes;
pub mod statics;
pub mod util;
pub mod weather;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, Response, StatusCode};
use serde_json::json;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

pub struct App {
    pub cfg: config::Config,
    pub net: net::Net,
    pub rl: util::RateLimiter,
    pub ai: ai::AiGlobals,
    pub news: news::NewsState,
    pub article: news::ArticleState,
    pub weather: weather::WeatherState,
    pub geo: geo::GeoState,
    pub photos: photos::PhotoState,
    pub mandi: mandi::MandiState,
    pub schemes: schemes::SchemeState,
    pub input: input::InputState,
    pub prices: prices::PriceState,
    pub statics: statics::StaticState,
}

static APP: OnceLock<App> = OnceLock::new();
pub fn app() -> &'static App {
    APP.get().expect("ankurit::init() was not called")
}

/// Read settings (.env in `root`, then the environment) and set up shared state. Call once at start.
pub fn init(root: &Path) -> &'static App {
    config::load_env_file(&root.join(".env"));
    APP.get_or_init(|| {
        let cfg = config::Config::from_env(root);
        App {
            net: net::Net::new(),
            rl: util::RateLimiter::default(),
            ai: ai::AiGlobals::new(&cfg),
            news: news::NewsState::new(news::feeds_from_env(&cfg.news_feeds)),
            article: Default::default(),
            weather: Default::default(),
            geo: Default::default(),
            photos: photos::PhotoState::new(&cfg),
            mandi: Default::default(),
            schemes: Default::default(),
            input: Default::default(),
            prices: Default::default(),
            statics: Default::default(),
            cfg,
        }
    })
}

/// Every request goes through `handle` (one router, like the old server's handler()).
pub fn router() -> axum::Router {
    axum::Router::new().fallback(handle_safe)
}

/// A mistake in one handler answers that request with 500 instead of dropping the connection.
async fn handle_safe(req: Request<Body>) -> Response<Body> {
    use futures_util::FutureExt;
    match std::panic::AssertUnwindSafe(handle(req)).catch_unwind().await {
        Ok(r) => r,
        Err(_) => util::json(500, &json!({"error": "server_error", "code": "server_error"}), None),
    }
}

async fn body_bytes(body: Body, limit: usize) -> Result<bytes::Bytes, ()> {
    axum::body::to_bytes(body, limit).await.map_err(|_| ())
}

pub async fn handle(req: Request<Body>) -> Response<Body> {
    let a = app();
    let remote = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
    let (parts, body) = req.into_parts();
    let h = parts.headers;
    let method = parts.method;
    let mut path = parts.uri.path().to_string();
    let raw_query = parts.uri.query().map(|s| s.to_string());
    let mut qm = util::query_map(raw_query.as_deref());
    // On Vercel every /api/ address is rewritten to this one function (vercel.json: /api/rs?__path=…).
    // If the platform hands over the function's own path, the original address comes back from __path.
    if let Some(p) = qm.remove("__path") {
        if path == "/api/rs" || path == "/api/rs.rs" {
            path = format!("/api/{}", p.trim_start_matches('/'));
        }
    }
    let raw_url = match &raw_query {
        Some(q) => format!("{}?{}", path, q),
        None => path.clone(),
    };
    let get = method == Method::GET;
    static FN_INPUT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[?&]__fn=input(?-u:\b)"));
    static LIB: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[?&]lib=1"));

    match path.as_str() {
        "/api/status" if get => util::json(200, &ai::status(), None),
        "/api/ai" if method == Method::POST => ai::handle_ai(&h, remote, body_bytes(body, 12 * 1024 * 1024).await).await,
        p if get && (p == "/api/input" || (p == "/api/schemes" && FN_INPUT.is_match(&raw_url))) => {
            if let Some(r) = input::precheck(&h, remote, &qm) {
                return r;
            }
            input::handle(qm).await
        }
        "/api/schemes" if method == Method::POST => {
            if !util::origin_ok(&h, &a.cfg.allowed_origins) {
                return util::json(403, &json!({"code": "forbidden"}), None);
            }
            let (lp, li) = a.cfg.limit("schemes");
            if !a.rl.limit_ok(&h, remote, "schemes", lp, li) {
                return util::json(429, &json!({"error": "rate_limited", "code": "rate_limited"}), None);
            }
            schemes::handle(body_bytes(body, 20000).await).await
        }
        "/api/mandi" if get => {
            let (lp, li) = a.cfg.limit("mandi");
            if !a.rl.limit_ok(&h, remote, "mandi", lp, li) {
                return util::json(429, &json!({"error": "rate_limited"}), None);
            }
            mandi::handle(&qm).await
        }
        "/api/weather" if get => {
            let (lp, li) = a.cfg.limit("weather");
            if !a.rl.limit_ok(&h, remote, "wx", lp, li) {
                return util::json(429, &json!({"error": "rate_limited"}), None);
            }
            weather::handle(&qm).await
        }
        "/api/revgeo" if get => {
            let (lp, li) = a.cfg.limit("geo");
            if !a.rl.limit_ok(&h, remote, "geo", lp, li) {
                return util::json(429, &json!({"error": "rate_limited"}), None);
            }
            geo::handle_rev(&qm).await
        }
        "/api/geosearch" if get => {
            let (lp, li) = a.cfg.limit("geo");
            if !a.rl.limit_ok(&h, remote, "geo", lp, li) {
                return util::json(429, &json!({"error": "rate_limited"}), None);
            }
            geo::handle_search(&qm).await
        }
        "/api/article" if get => {
            let (lp, li) = a.cfg.limit("article");
            if !a.rl.limit_ok(&h, remote, "art", lp, li) {
                return util::json(429, &json!({"text": ""}), None);
            }
            news::handle_article(&qm).await
        }
        "/api/cropimgs" if get && LIB.is_match(&raw_url) => util::json(200, &photos::photo_library(), Some("public, max-age=300, s-maxage=3600")),
        "/api/cropimgs" if get => {
            let c = photos::get_crop_imgs().await;
            let has = !c.is_empty();
            let mut m = c;
            m.extend(photos::chosen_photos());
            m.extend(photos::own_photos());
            util::json(
                200,
                &serde_json::Value::Object(m),
                Some(if has { "public, max-age=0, must-revalidate, s-maxage=300, stale-while-revalidate=86400" } else { "no-store" }),
            )
        }
        "/api/photocands" if get => {
            let id: String = util::q(&qm, "id").chars().filter(|c| c.is_ascii_lowercase()).collect();
            if photos::crop_title(&id).is_none() {
                return util::json(400, &json!({"error": "unknown crop"}), None);
            }
            let l = photos::photo_candidates(&id).await;
            util::json(200, &json!({"id": id, "photos": l}), Some(if a.cfg.on_vercel { "public, s-maxage=86400" } else { "no-store" }))
        }
        "/api/ai-check" if get => {
            let ip = util::client_ip(&h, remote);
            let tok = util::q(&qm, "token").to_string();
            ai::handle_ai_check(ip, remote, tok).await
        }
        "/api/news" if get => {
            let ip = util::client_ip(&h, remote);
            news::handle(&raw_url, &ip).await
        }
        p if p.starts_with("/api/") => util::json(404, &json!({"error": "not_found"}), None),
        _ if get || method == Method::HEAD => statics::serve(&h, &path, raw_query.as_deref(), method == Method::HEAD).await,
        _ => {
            let mut r = Response::new(Body::empty());
            *r.status_mut() = StatusCode::METHOD_NOT_ALLOWED;
            util::add_sec_headers(r.headers_mut());
            r
        }
    }
}

/// Things worth doing once at start on a long-running server (news, crop photos, list of Gemini models).
pub fn warm_up(port: u16) {
    let a = app();
    let ai_line = if a.cfg.any_ai() {
        let mut parts: Vec<String> = Vec::new();
        if !a.cfg.gemini_keys.is_empty() {
            parts.push(format!("Gemini ({} key{})", a.cfg.gemini_keys.len(), if a.cfg.gemini_keys.len() > 1 { "s" } else { "" }));
        }
        parts.extend(a.cfg.backups.iter().map(|b| b.name.clone()));
        format!("{}{}", parts.join(" → "), if a.cfg.web_search && !a.cfg.gemini_keys.is_empty() { " · web search ON for chat" } else { "" })
    } else {
        "NOT CONFIGURED — add GEMINI_API_KEY to .env".to_string()
    };
    println!("\n  Ankurit is running →  http://localhost:{}   (Rust server)", port);
    println!("  AI: {}", ai_line);
    println!("  News: {} sources (Agrowon first), refresh every {} min\n", a.news.feeds.len(), a.cfg.news_ttl_ms / 60000);
    if !a.cfg.public_dir.join("index.html").is_file() {
        println!("  Note: no public/index.html in {} — start it from the project folder (or set ANKURIT_ROOT).\n", a.cfg.root_dir.display());
    }
    tokio::spawn(async {
        let _ = news::get_news(false).await;
    });
    tokio::spawn(async {
        let _ = photos::get_crop_imgs().await;
    });
    if !a.cfg.gemini_keys.is_empty() {
        tokio::spawn(async move {
            let l = ai::list_gemini_models().await;
            println!("  Gemini models (in order): {}\n  Test AI: http://localhost:{}/api/ai-check\n", l.join(", "), port);
        });
    }
}

/// Compile-time check that every handler can run on any server thread (keeps the router building).
#[allow(dead_code)]
fn _send_checks(h: axum::http::HeaderMap, qm: std::collections::HashMap<String, String>) {
    fn s<T: Send>(_: T) {}
    s(statics::serve(&h, "/", None, false));
    s(ai::handle_ai(&h, None, Ok(bytes::Bytes::new())));
    s(news::handle("", ""));
    s(news::handle_article(&qm));
    s(weather::handle(&qm));
    s(geo::handle_rev(&qm));
    s(geo::handle_search(&qm));
    s(mandi::handle(&qm));
    s(schemes::handle(Ok(bytes::Bytes::new())));
    s(input::handle(qm.clone()));
    s(photos::get_crop_imgs());
    s(photos::photo_candidates("rice"));
    s(ai::handle_ai_check(String::new(), None, String::new()));
}
