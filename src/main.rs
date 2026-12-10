//! Run Ankurit on your own computer or server:  cargo run --release   (then open http://localhost:3000)

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// The project folder (the one with public/index.html): ANKURIT_ROOT, the current folder, or a folder above the program.
fn find_root() -> PathBuf {
    if let Ok(r) = std::env::var("ANKURIT_ROOT") {
        if !r.trim().is_empty() {
            return PathBuf::from(r);
        }
    }
    let ok = |p: &Path| p.join("public").join("index.html").is_file();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if ok(&cwd) {
        return cwd;
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut d = exe.parent().map(|p| p.to_path_buf());
        while let Some(p) = d {
            if ok(&p) {
                return p;
            }
            d = p.parent().map(|x| x.to_path_buf());
        }
    }
    cwd
}

fn main() {
    /* a few helper threads are enough for disk and DNS work (each extra thread keeps its own memory) */
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().max_blocking_threads(16).build().expect("runtime");
    rt.block_on(serve());
}

async fn serve() {
    let root = find_root();
    let app = ankurit::init(&root);
    let port = app.cfg.port;
    let router = ankurit::router();
    /* listen on IPv6 and IPv4 (on Linux one dual-stack socket does both; Windows needs two) */
    let mut listeners = Vec::new();
    if let Ok(l) = tokio::net::TcpListener::bind(SocketAddr::from(([0u16; 8], port))).await {
        listeners.push(l);
    }
    match tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await {
        Ok(l) => listeners.push(l),
        Err(e) => {
            if listeners.is_empty() {
                eprintln!("\n  Port {} is busy or not allowed ({}). Close the other program or set PORT in .env.\n", port, e);
                std::process::exit(1);
            }
        }
    }
    ankurit::warm_up(port);
    let mut tasks = Vec::new();
    for l in listeners {
        let svc = router.clone().into_make_service_with_connect_info::<SocketAddr>();
        tasks.push(tokio::spawn(async move {
            if let Err(e) = axum::serve(l, svc).await {
                eprintln!("[ankurit] server stopped: {}", e);
            }
        }));
    }
    for t in tasks {
        let _ = t.await;
    }
}
