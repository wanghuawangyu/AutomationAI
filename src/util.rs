// 通用工具：UUID / 时间 / base64 / 错误响应
use base64::Engine as _;
use rand::Rng;

pub fn uuid32() -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut rng = rand::thread_rng();
    (0..32).map(|_| HEX[rng.gen_range(0..16)] as char).collect()
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn b64_encode(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s.trim()).ok()
}

/// 统一错误响应体 {"error":{"code","message"}}
pub fn err_json(code: &str, message: impl Into<String>) -> serde_json::Value {
    serde_json::json!({ "error": { "code": code, "message": message.into() } })
}

/// HTTP 状态码 → (status, body)
pub fn err_resp(status: axum::http::StatusCode, code: &str, message: impl Into<String>) -> (axum::http::StatusCode, serde_json::Value) {
    (status, err_json(code, message))
}

pub fn ok_json(v: serde_json::Value) -> (axum::http::StatusCode, serde_json::Value) {
    (axum::http::StatusCode::OK, v)
}

/// 页面列表统一响应 {items,total,page,page_size}
pub fn list_json(items: Vec<serde_json::Value>) -> serde_json::Value {
    let total = items.len() as i64;
    serde_json::json!({ "items": items, "total": total, "page": 1, "page_size": 10 })
}

/// 文件名安全校验（D5 定稿：拒绝路径分隔符与 ..）
pub fn bad_file_name(name: &str) -> bool {
    name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..")
}

#[cfg(test)]
#[path = "tests/util.rs"]
mod tests;
