use super::utils::*;
use super::Resp;
use crate::repo;
use crate::settings::settings_json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::{json, Value};
use std::collections::HashMap;

pub async fn settings_get(State(app): State<std::sync::Arc<App>>) -> Resp {
    let s = app.settings.lock().unwrap();
    ok(settings_json(&s))
}

pub async fn settings_put(State(app): State<std::sync::Arc<App>>, body: Option<Json<Value>>) -> Resp {
    let body = body.map(|b| b.0).unwrap_or(json!({}));
    if body.as_object().map(|o| o.is_empty()).unwrap_or(true) { return settings_get(State(app)).await; }
    let mut s = app.settings.lock().unwrap();
    if let Err(e) = s.update(&body) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    ok(settings_json(&s))
}

pub async fn settings_reset(State(app): State<std::sync::Arc<App>>) -> Resp {
    let mut s = app.settings.lock().unwrap();
    if let Err(e) = s.reset() { return err(StatusCode::INTERNAL_SERVER_ERROR, "WRITE_FAILED", e); }
    ok(settings_json(&s))
}

pub async fn workspaces(Query(q): Query<HashMap<String, String>>, State(app): State<std::sync::Arc<App>>) -> Resp {
    let limit = match q.get("limit") {
        None => 10,
        Some(l) => match l.parse::<i64>() { Ok(n) if n >= 1 => n, _ => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("limit 非法: {}", l)) },
    };
    let kw = q.get("keyword").cloned();
    let items: Vec<Value> = db(&app, |c| repo::workspaces(c, limit, kw.as_deref())).into_iter().map(Value::String).collect();
    ok(json!({ "items": items }))
}

#[cfg(test)]
#[path = "../tests/api/settings_api.rs"]
mod tests;
