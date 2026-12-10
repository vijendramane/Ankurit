//! Vercel function: every /api/* address is rewritten here (see vercel.json). The static app in public/ is served by Vercel's CDN.

use tower::ServiceBuilder;
use vercel_runtime::axum::VercelLayer;

#[tokio::main]
async fn main() -> Result<(), vercel_runtime::Error> {
    let root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    ankurit::init(&root);
    let app = ServiceBuilder::new().layer(VercelLayer::new()).service(ankurit::router());
    vercel_runtime::run(app).await
}
