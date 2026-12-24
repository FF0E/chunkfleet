//! What the core ships inside itself: the panel's pages, the agent for each processor, and the
//! bridge. The core is a single file with nothing to install.

use axum::Json;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use include_dir::{Dir, include_dir};

static WEB: Dir<'_> = include_dir!("$OUT_DIR/web");
pub static AGENT_X86_64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent-x86_64"));
pub static AGENT_AARCH64: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/agent-aarch64"));
pub static BRIDGE_JAR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bridge.jar"));

/// An error answer: `{"error": "..."}`.
pub fn bad(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({"error": message}))).into_response()
}

pub fn unauthorized(message: &str) -> Response {
    bad(StatusCode::UNAUTHORIZED, message)
}

/// The panel's pages: a file when one matches, otherwise `index.html`, since the pages route in
/// the browser. Unknown API addresses answer 404 instead.
pub async fn pages(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return bad(StatusCode::NOT_FOUND, "no such address");
    }
    let (file, fallback) = match WEB.get_file(path).filter(|_| !path.is_empty()) {
        Some(f) => (f, false),
        None => match WEB.get_file("index.html") {
            Some(f) => (f, true),
            None => return bad(StatusCode::NOT_FOUND, "the panel's pages are not built"),
        },
    };
    let name = if fallback { "index.html" } else { path };
    let mime = match name.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "json" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    // Built assets carry a fingerprint in their names, so they may be kept for good; the page
    // itself is checked every time.
    let cache = if name.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache)],
        file.contents(),
    )
        .into_response()
}
