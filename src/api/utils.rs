// API 层公共工具：响应构造、DB 访问、通用校验与共享业务辅助
use super::Resp;
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;
use std::path::PathBuf;

// 转导出：业务模块 `use super::utils::*;` 即可拿到 App 与通用工具（glob 不传递 import，必须 pub use）
pub use crate::engine::App;
pub use crate::util::*;

pub fn ok(v: Value) -> Resp { (StatusCode::OK, Json(v)) }
pub fn err(status: StatusCode, code: &str, msg: impl Into<String>) -> Resp {
    (status, Json(err_json(code, msg)))
}

pub fn db<F, T>(app: &App, f: F) -> T
where
    F: FnOnce(&rusqlite::Connection) -> T,
{
    let conn = app.db.get().expect("获取数据库连接失败");
    f(&conn)
}

pub fn now_str() -> String {
    now_ms().to_string()
}

pub fn name_errs(name: Option<&str>) -> Vec<String> {
    let mut errs = Vec::new();
    match name {
        None | Some("") => errs.push("name 不可为空".to_string()),
        Some(n) if n.chars().count() > 512 => errs.push("name 长度不能超过 512 字符".to_string()),
        _ => {}
    }
    errs
}

pub fn valid_type(t: &str) -> bool {
    matches!(t, "prompt" | "bash" | "python" | "powershell")
}

pub fn waiting_full(app: &App) -> bool {
    let s = app.settings_snapshot();
    db(app, |c| crate::repo::count_runs_status(c, &["waiting"])) >= s.waiting_max()
}

pub fn write_out_file(app: &App, dir: &str, name: &str, content: &[u8]) -> Result<String, String> {
    if bad_file_name(name) {
        return Err("文件名不能包含路径分隔符或 ..".into());
    }
    let dir_p = PathBuf::from(dir);
    if !dir_p.exists() {
        std::fs::create_dir_all(&dir_p).map_err(|e| format!("目录创建失败: {}", e))?;
    }
    let full = dir_p.join(name);
    std::fs::write(&full, content).map_err(|e| format!("文件写入失败: {}", e))?;
    let _ = &app;
    Ok(full.to_string_lossy().replace('/', "\\"))
}

pub(crate) fn missing_required(def_inputs: &Value, inputs: &Value) -> Vec<String> {
    let mut missing = Vec::new();
    if let Some(arr) = def_inputs.as_array() {
        for p in arr {
            let req = p["required"].as_bool().unwrap_or(false);
            let name = p["name"].as_str().unwrap_or("");
            let has_default = !p["default"].is_null();
            let val = inputs.get(name).and_then(|v| v.as_str()).unwrap_or("");
            if req && val.is_empty() && !has_default { missing.push(name.to_string()); }
        }
    }
    missing
}

/// workspace 生效值解析（运行时继承级联）：请求传入值优先（trim 后非空），否则回退定义值；皆空 → None
pub(crate) fn resolve_workspace(body_ws: Option<&str>, def_ws: &str) -> Option<String> {
    if let Some(w) = body_ws {
        let t = w.trim();
        if !t.is_empty() { return Some(t.to_string()); }
    }
    let d = def_ws.trim();
    if d.is_empty() { None } else { Some(d.to_string()) }
}

/// 执行前校验 workflow 各 op 节点已绑定且存在的 Client（crud-03 3.3.7：op 节点缺 clientId → 400）。
/// 返回错误文案列表（空 = 通过）；缺失与「绑定了不存在的 Client」分别提示，节点以 label 标识。
pub(crate) fn client_binding_errors(nodes: &Value, client_exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    if let Some(arr) = nodes.as_array() {
        for n in arr {
            if n["kind"].as_str() != Some("op") { continue; }
            let label = n["label"].as_str()
                .unwrap_or_else(|| n["workflowNodeId"].as_str().unwrap_or("（未命名节点）")).to_string();
            let cid = n["clientId"].as_str().unwrap_or("");
            if cid.is_empty() { missing.push(label); }
            else if !client_exists(cid) { unknown.push(label); }
        }
    }
    let mut errs = Vec::new();
    if !missing.is_empty() { errs.push(format!("op 节点未绑定 Client: {}", missing.join("、"))); }
    if !unknown.is_empty() { errs.push(format!("op 节点绑定的 Client 不存在: {}", unknown.join("、"))); }
    errs
}

#[cfg(test)]
#[path = "../tests/api/utils.rs"]
mod tests;
