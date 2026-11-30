use crate::engine::App;
use axum::extract::State;
use axum::http::StatusCode;

pub async fn static_file(State(app): State<std::sync::Arc<App>>, req: axum::http::Request<axum::body::Body>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = req.uri().path().trim_start_matches('/');
    let rel = if path.is_empty() { "index.html" } else { path };
    let full = app.static_dir.join(rel);
    let safe = full.canonicalize().ok().filter(|p| p.starts_with(app.static_dir.canonicalize().unwrap_or_default()));
    match safe.and_then(|p| std::fs::read(p).ok()) {
        Some(bytes) => {
            let ct = match full.extension().and_then(|e| e.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("js") => "application/javascript; charset=utf-8",
                Some("json") => "application/json",
                Some("png") => "image/png",
                Some("svg") => "image/svg+xml",
                _ => "application/octet-stream",
            };
            ([(axum::http::header::CONTENT_TYPE, ct)], bytes).into_response()
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

#[cfg(test)]
#[path = "../tests/api/static_file.rs"]
mod tests;
