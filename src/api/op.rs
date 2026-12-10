use super::paging::{page_json, parse_options_query, parse_page_query};
use super::utils::*;
use super::Resp;
use crate::engine;
use crate::io;
use crate::repo;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::HashMap;

pub async fn ops_list(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_page_query(&q, 10) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = repo::OpFilter::from_query(&q);
    let sort = match repo::parse_op_sort(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_ops_page(c, &filter, &sort, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("ops_list 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "OP 列表查询失败")
        }
    }
}

pub async fn ops_options(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_options_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = repo::OpFilter::from_query(&q);
    match db(&app, |c| repo::list_ops_options(c, &filter, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("ops_options 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "OP options 查询失败")
        }
    }
}

fn validate_op_body(b: &Value) -> Result<(), String> {
    if !valid_type(b["type"].as_str().unwrap_or("")) { return Err(format!("type 非法: {}", b["type"].as_str().unwrap_or(""))); }
    if b["content"].as_str().unwrap_or("").is_empty() { return Err("content 不可为空".into()); }
    Ok(())
}

pub async fn ops_create(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    if let Some(e) = name_errs(b["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if let Err(e) = validate_op_body(&b) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        if repo::op_by_name(c, b["name"].as_str().unwrap_or("")).is_some() { return Err("OP_NAME_EXISTS".to_string()); }
        repo::insert_op(c, &b, &id, 1, &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("OP 名称已存在: {}", b["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::op_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建失败") },
    }
}

pub async fn op_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::op_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在") }
}

pub async fn op_put(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    // 请求体 {op, bumpVersion}（兼容旧 {…, versionBump}）
    let has_op = b.get("op").map(|v| v.is_object()).unwrap_or(false);
    let inner = if has_op { b["op"].clone() } else { b.clone() };
    let bump = if has_op { b["bumpVersion"].as_bool().unwrap_or(false) } else { b["versionBump"].as_bool().unwrap_or(false) };
    let exists = db(&app, |c| repo::op_by_id(c, &id)).is_some();
    if !exists { return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在"); }
    if let Some(e) = name_errs(inner["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if let Err(e) = validate_op_body(&inner) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    let upd = db(&app, |c| {
        let name = inner["name"].as_str().unwrap_or("");
        let dup: bool = c.query_row("SELECT 1 FROM ops WHERE name=?1 AND op_id<>?2", params![name, id], |_| Ok(())).is_ok();
        if dup { return Err("OP_NAME_EXISTS".to_string()); }
        let old_name: String = c.query_row("SELECT name FROM ops WHERE op_id=?1", params![id], |r| r.get(0)).unwrap_or_default();
        c.execute("UPDATE ops SET name=?2, type=?3, description=?4, content=?5, workspace=?6, timeout_seconds=?7, inputs=?8, outputs=?9, updated_at_ms=?10 WHERE op_id=?1",
            rusqlite::params![id, repo::stx(&inner["name"]), repo::stx(&inner["type"]), repo::txt(&inner["description"]), repo::stx(&inner["content"]), repo::stx(&inner["workspace"]),
                inner["timeoutSeconds"].as_i64().unwrap_or(60),
                serde_json::to_string(&inner["inputs"]).unwrap(), serde_json::to_string(&inner["outputs"]).unwrap(), now_str()]).unwrap();
        if bump { c.execute("UPDATE ops SET version=version+1 WHERE op_id=?1", params![id]).unwrap(); }
        let _ = old_name;
        Ok(())
    });
    match upd {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("OP 名称已存在: {}", inner["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::op_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "更新失败") },
    }
}

pub async fn op_delete(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::delete_op(c, &id)) {
        Err(repo::DeleteError::NotFound) => err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在"),
        Err(repo::DeleteError::Referenced(refs)) => err(StatusCode::CONFLICT, "OP_REFERENCED", format!("OP 正被 {} 引用，不能删除；请先解除引用，或仅修改 OP 定义", refs)),
        Err(repo::DeleteError::Db(e)) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        Ok(()) => ok(json!({"ok": true})),
    }
}

pub async fn op_execute(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    let op = match db(&app, |c| repo::op_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在") };
    let cid = b["clientId"].as_str().unwrap_or("").to_string();
    let client = match db(&app, |c| repo::client_by_id(c, &cid)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在") };
    if client["type"].as_str() != op["type"].as_str() {
        return err(StatusCode::BAD_REQUEST, "CLIENT_TYPE_MISMATCH", format!("Client 类型与 OP 类型不匹配（OP={}，Client={}）", op["type"].as_str().unwrap_or(""), client["type"].as_str().unwrap_or("")));
    }
    let inputs = if b["inputs"].is_null() { json!({}) } else { b["inputs"].clone() };
    let missing = missing_required(&op["inputs"], &inputs);
    if !missing.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("缺少必填入参: {}", missing.join(", "))); }
    let ws = match resolve_workspace(b["workspace"].as_str(), op["workspace"].as_str().unwrap_or("")) {
        Some(w) => w,
        None => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "workspace 缺失/空（请求与 OP 定义均未指定）"),
    };
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let run_id = match engine::create_virtual_run(&app, "op", &op, &inputs, &ws, Some(&cid), "single_op") {
        Some(r) => r,
        None => return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"),
    };
    engine::spawn_run(app.clone(), run_id.clone());
    ok(json!({ "runId": run_id }))
}

pub async fn op_import(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let yaml = b["yaml"].as_str().unwrap_or("").to_string();
    let max = app.settings_snapshot().op_import_max() as usize;
    if yaml.len() > max { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("导入文件超过 op_import_max_bytes 上限（{} 字节）", max)); }
    let v = match io::yaml_to_json(&yaml) { Ok(v) => v, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    if let Some(e) = name_errs(v["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if !valid_type(v["type"].as_str().unwrap_or("")) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("导入的 YAML type 非法: {}", v["type"].as_str().unwrap_or(""))); }
    // timeoutSeconds / timeoutMs 兼容
    let mut op = v.clone();
    if op["timeoutSeconds"].is_null() {
        if let Some(ms) = op["timeoutMs"].as_i64() { op["timeoutSeconds"] = json!((ms / 1000).max(1)); }
        else { op["timeoutSeconds"] = json!(60); }
    }
    if op["content"].is_null() { op["content"] = json!(""); }
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        if repo::op_by_name(c, op["name"].as_str().unwrap_or("")).is_some() { return Err("OP_NAME_EXISTS".to_string()); }
        repo::insert_op(c, &op, &id, op["version"].as_i64().unwrap_or(1), &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("同名 OP 已存在（导入冲突）: {}", op["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::op_by_id(c, &id)) { Some(vv) => ok(vv), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "导入失败") },
    }
}

pub async fn op_export(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, body: Option<Json<Value>>) -> Resp {
    let op = match db(&app, |c| repo::op_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在") };
    let yaml = io::json_to_yaml(&json!({
        "name": op["name"], "version": op["version"], "type": op["type"], "description": op["description"],
        "workspace": op["workspace"], "timeoutSeconds": op["timeoutSeconds"],
        "inputs": op["inputs"], "outputs": op["outputs"], "content": op["content"]
    }));
    let b = body.map(|x| x.0).unwrap_or(Value::Null);
    if let Some(dir) = b["filePath"].as_str() {
        let default_name = format!("op-{}-v{}.yaml", op["name"].as_str().unwrap_or("op"), op["version"].as_i64().unwrap_or(1));
        let name = b["fileName"].as_str().unwrap_or(&default_name);
        return match write_out_file(&app, dir, name, yaml.as_bytes()) {
            Ok(p) => ok(json!({"filePath": p})),
            Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        };
    }
    ok(json!({ "yaml": yaml }))
}

#[cfg(test)]
#[path = "../tests/api/op.rs"]
mod tests;
