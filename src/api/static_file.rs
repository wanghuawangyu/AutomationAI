use crate::assets::Assets;
use crate::engine::App;
use axum::extract::State;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};

pub async fn static_file(State(app): State<std::sync::Arc<App>>, req: axum::http::Request<axum::body::Body>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = req.uri().path().trim_start_matches('/');
    let rel = if path.is_empty() { "index.html" } else { path };

    // 1) 磁盘静态目录：保留开发态热更新与 --static 覆盖能力
    let full = app.static_dir.join(rel);
    let safe = full.canonicalize().ok().filter(|p| p.starts_with(app.static_dir.canonicalize().unwrap_or_default()));
    let disk = safe.and_then(|p| std::fs::read(p).ok());

    // 2) 磁盘缺失时回退到 rust-embed 内嵌 resource/ui（部署无需再拷贝 UI）
    let embedded = if disk.is_none() {
        Assets::get(&format!("ui/{}", rel)).map(|f| f.data.into_owned())
    } else {
        None
    };

    match disk.or(embedded) {
        Some(bytes) => {
            let ct = content_type(rel);
            let mut resp = ([(CONTENT_TYPE, ct)], bytes).into_response();
            // 本地 UI 频繁随版本更新；禁止浏览器复用旧 HTML/JS/CSS，避免页面与 api.js 版本错配
            resp.headers_mut().insert(
                CACHE_CONTROL,
                HeaderValue::from_static("no-store, no-cache, must-revalidate"),
            );
            resp
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
#[path = "../tests/api/static_file.rs"]
mod tests;
