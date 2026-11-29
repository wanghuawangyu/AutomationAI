// API 层：全部 HTTP 处理器（列表统一 {items,total,page,page_size}；错误统一 {"error":{code,message}}）
use crate::engine::{self, App};
use crate::io;
use crate::repo;
use crate::settings::settings_json;
use crate::util::*;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;

type Resp = (StatusCode, Json<Value>);

fn ok(v: Value) -> Resp { (StatusCode::OK, Json(v)) }
fn err(status: StatusCode, code: &str, msg: impl Into<String>) -> Resp { (status, Json(err_json(code, msg))) }

fn db<F, T>(app: &App, f: F) -> T
where F: FnOnce(&rusqlite::Connection) -> T {
    let conn = app.db.lock().unwrap();
    f(&conn)
}

fn now_str() -> String { now_ms().to_string() }

fn name_errs(name: Option<&str>) -> Vec<String> {
    let mut errs = Vec::new();
    match name {
        None | Some("") => errs.push("name 不可为空".to_string()),
        Some(n) if n.chars().count() > 512 => errs.push("name 长度不能超过 512 字符".to_string()),
        _ => {}
    }
    errs
}

fn valid_type(t: &str) -> bool { matches!(t, "prompt" | "bash" | "python" | "powershell") }

fn waiting_full(app: &App) -> bool {
    let s = app.settings_snapshot();
    db(app, |c| repo::count_runs_status(c, &["waiting"])) >= s.waiting_max()
}

fn write_out_file(app: &App, dir: &str, name: &str, content: &[u8]) -> Result<String, String> {
    if bad_file_name(name) { return Err("文件名不能包含路径分隔符或 ..".into()); }
    let dir_p = PathBuf::from(dir);
    if !dir_p.exists() { std::fs::create_dir_all(&dir_p).map_err(|e| format!("目录创建失败: {}", e))?; }
    let full = dir_p.join(name);
    std::fs::write(&full, content).map_err(|e| format!("文件写入失败: {}", e))?;
    let _ = &app;
    Ok(full.to_string_lossy().replace('/', "\\"))
}

// ==================== 系统 / 配置 ====================
pub async fn system_status(State(app): State<std::sync::Arc<App>>) -> Resp {
    let active = db(&app, |c| repo::count_runs_status(c, &["running", "terminating"]));
    ok(json!({"status": "running", "uptimeMs": (now_ms() - app.started_at).to_string(), "activeRuns": active}))
}

pub async fn system_version() -> Resp { ok(json!({"version": "0.1.0"})) }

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

// ==================== Client ====================
pub async fn clients_list(State(app): State<std::sync::Arc<App>>) -> Resp {
    ok(list_json(db(&app, |c| repo::list_clients(c))))
}

fn validate_client_body(b: &Value) -> Result<(), String> {
    let t = b["type"].as_str().unwrap_or("");
    if !valid_type(t) { return Err(format!("type 非法: {}", t)); }
    if t == "prompt" && b["command"].as_str().unwrap_or("").is_empty() { return Err("type=prompt 时必须提供 command".into()); }
    if t != "prompt" && b["binaryPath"].as_str().unwrap_or("").is_empty() { return Err("type=bash/python/powershell 时必须提供 binaryPath".into()); }
    Ok(())
}

pub async fn clients_create(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    if let Some(e) = name_errs(b["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if let Err(e) = validate_client_body(&b) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        if repo::client_exists_name(c, b["name"].as_str().unwrap_or("")) { return Err("CLIENT_NAME_EXISTS".to_string()); }
        repo::insert_client(c, &b, &id, &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Client 名称已存在: {}", b["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建失败") },
    }
}

pub async fn client_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在") }
}

pub async fn client_put(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    let exists = db(&app, |c| repo::client_by_id(c, &id)).is_some();
    if !exists { return err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在"); }
    if let Some(e) = name_errs(b["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if let Err(e) = validate_client_body(&b) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    let upd = db(&app, |c| {
        let name = b["name"].as_str().unwrap_or("");
        let dup: bool = c.query_row("SELECT 1 FROM clients WHERE name=?1 AND client_id<>?2", params![name, id], |_| Ok(())).is_ok();
        if dup { return Err("CLIENT_NAME_EXISTS".to_string()); }
        let exit_codes = if b["exitCodeSuccess"].is_array() { serde_json::to_string(&b["exitCodeSuccess"]).unwrap() } else { "[0]".to_string() };
        c.execute("UPDATE clients SET name=?2, description=?3, type=?4, command=?5, args_template=?6, input_mode=?7, output_mode=?8, output_json_path=?9, exit_code_success=?10, binary_path=?11, updated_at_ms=?12 WHERE client_id=?1",
            rusqlite::params![id, repo::stx(&b["name"]), repo::txt(&b["description"]), repo::stx(&b["type"]), repo::txt(&b["command"]), repo::txt(&b["argsTemplate"]), repo::txt(&b["inputMode"]), repo::txt(&b["outputMode"]), repo::txt(&b["outputJsonPath"]),
                exit_codes, repo::txt(&b["binaryPath"]), now_str()]).unwrap();
        Ok(())
    });
    match upd {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Client 名称已存在: {}", b["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "更新失败") },
    }
}

pub async fn client_delete(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let res = db(&app, |c| {
        if repo::client_by_id(c, &id).is_none() { return Err("CLIENT_NOT_FOUND".to_string()); }
        // 被引用检查：Job.target.clientId / workflow_nodes.client_id
        let jobs = repo::list_jobs(c);
        let job_ref = jobs.iter().any(|j| j["target"]["clientId"].as_str() == Some(id.as_str()));
        let wf_ref: bool = c.query_row("SELECT 1 FROM workflow_nodes WHERE client_id=?1 LIMIT 1", params![id], |_| Ok(())).is_ok();
        if job_ref || wf_ref { return Err("CLIENT_REFERENCED".to_string()); }
        c.execute("DELETE FROM clients WHERE client_id=?1", params![id]).unwrap();
        Ok(())
    });
    match res {
        Err(e) if e == "CLIENT_NOT_FOUND" => err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在"),
        Err(e) if e == "CLIENT_REFERENCED" => err(StatusCode::CONFLICT, "CLIENT_REFERENCED", "Client 正被 Workflow 节点或 Job 引用，删除被拒绝"),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        Ok(()) => ok(json!({"ok": true})),
    }
}

pub async fn client_test(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let client = match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在") };
    let content = match client["type"].as_str() {
        Some("bash") => "echo executor-test-ok".to_string(),
        Some("python") => "print(\"executor-test-ok\")".to_string(),
        Some("powershell") => "Write-Output \"executor-test-ok\"".to_string(),
        _ => "仅返回固定文本，不执行外部操作".to_string(),
    };
    let op = json!({"opId":"test","name":"client-test","content":content,"timeoutSeconds":15});
    let ws = app.run_dir.join("tmp-client-test");
    let started = now_ms();
    let out = crate::executor::execute(&client, &op, &json!({}), &ws, 15000).await;
    ok(json!({
        "success": out.status == "success",
        "exitCode": out.exit_code,
        "rawOutput": out.raw_output.trim(),
        "error": out.error,
        "durationMs": now_ms() - started
    }))
}

pub async fn client_import(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let yaml = b["yaml"].as_str().unwrap_or("").to_string();
    let max = app.settings_snapshot().client_import_max() as usize;
    if yaml.len() > max { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("导入文件超过 client_import_max_bytes 上限（{} 字节）", max)); }
    let v = match io::yaml_to_json(&yaml) { Ok(v) => v, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    if let Some(e) = name_errs(v["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    if let Err(e) = validate_client_body(&v) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e); }
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        if repo::client_exists_name(c, v["name"].as_str().unwrap_or("")) { return Err("CLIENT_NAME_EXISTS".to_string()); }
        repo::insert_client(c, &v, &id, &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("同名 Client 已存在（导入冲突）: {}", v["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::client_by_id(c, &id)) { Some(vv) => ok(vv), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "导入失败") },
    }
}

pub async fn client_export(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, body: Option<Json<Value>>) -> Resp {
    let c = match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在") };
    let mut m = Map::new();
    m.insert("name".into(), c["name"].clone());
    m.insert("type".into(), c["type"].clone());
    if c["description"].is_string() { m.insert("description".into(), c["description"].clone()); }
    if c["type"].as_str() == Some("prompt") {
        if c["command"].is_string() { m.insert("command".into(), c["command"].clone()); }
        if c["argsTemplate"].is_string() { m.insert("argsTemplate".into(), c["argsTemplate"].clone()); }
        if c["inputMode"].is_string() { m.insert("inputMode".into(), c["inputMode"].clone()); }
        if c["outputMode"].is_string() { m.insert("outputMode".into(), c["outputMode"].clone()); }
        if c["outputJsonPath"].is_string() { m.insert("outputJsonPath".into(), c["outputJsonPath"].clone()); }
        m.insert("exitCodeSuccess".into(), c["exitCodeSuccess"].clone());
    } else {
        m.insert("binaryPath".into(), c["binaryPath"].clone());
        m.insert("exitCodeSuccess".into(), c["exitCodeSuccess"].clone());
    }
    let yaml = io::json_to_yaml(&Value::Object(m));
    let b = body.map(|x| x.0).unwrap_or(Value::Null);
    if let Some(dir) = b["filePath"].as_str() {
        let default_name = format!("client-{}.yaml", c["name"].as_str().unwrap_or("client"));
        let name = b["fileName"].as_str().unwrap_or(&default_name);
        return match write_out_file(&app, dir, name, yaml.as_bytes()) {
            Ok(p) => ok(json!({"filePath": p})),
            Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        };
    }
    ok(json!({ "yaml": yaml }))
}

// ==================== OP ====================
pub async fn ops_list(State(app): State<std::sync::Arc<App>>) -> Resp {
    ok(list_json(db(&app, |c| repo::list_ops(c))))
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
    let res = db(&app, |c| {
        let op = match repo::op_by_id(c, &id) { Some(o) => o, None => return Err("OP_NOT_FOUND".to_string()) };
        let wf_ref: bool = c.query_row("SELECT 1 FROM workflow_nodes WHERE op_id=?1 LIMIT 1", params![id], |_| Ok(())).is_ok();
        let jobs = repo::list_jobs(c);
        let job_ref = jobs.iter().any(|j| j["target"]["kind"].as_str() == Some("op") && j["target"]["opId"].as_str() == Some(id.as_str()));
        if wf_ref || job_ref { return Err("OP_REFERENCED".to_string()); }
        let _ = &op;
        c.execute("DELETE FROM ops WHERE op_id=?1", params![id]).unwrap();
        Ok(())
    });
    match res {
        Err(e) if e == "OP_NOT_FOUND" => err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", "OP 不存在"),
        Err(e) if e == "OP_REFERENCED" => err(StatusCode::CONFLICT, "OP_REFERENCED", "OP 正被 Workflow 节点或 Job 引用，删除被拒绝"),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        Ok(()) => ok(json!({"ok": true})),
    }
}

fn missing_required(def_inputs: &Value, inputs: &Value) -> Vec<String> {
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
fn resolve_workspace(body_ws: Option<&str>, def_ws: &str) -> Option<String> {
    if let Some(w) = body_ws {
        let t = w.trim();
        if !t.is_empty() { return Some(t.to_string()); }
    }
    let d = def_ws.trim();
    if d.is_empty() { None } else { Some(d.to_string()) }
}

/// 执行前校验 workflow 各 op 节点已绑定且存在的 Client（crud-03 3.3.7：op 节点缺 clientId → 400）。
/// 返回错误文案列表（空 = 通过）；缺失与「绑定了不存在的 Client」分别提示，节点以 label 标识。
fn client_binding_errors(nodes: &Value, client_exists: &dyn Fn(&str) -> bool) -> Vec<String> {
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
        None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建运行失败"),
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

// ==================== Workflow ====================
pub async fn workflows_list(State(app): State<std::sync::Arc<App>>) -> Resp {
    let mut items = db(&app, |c| repo::list_workflows(c));
    for it in items.iter_mut() {
        it["nodeCount"] = json!(db(&app, |c| repo::node_count(c, it["workflowId"].as_str().unwrap_or(""))));
    }
    ok(list_json(items))
}

pub async fn workflow_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") }
}


/// 复制/导入场景：workflowNodeId 全局唯一 —— 与现有节点冲突（或缺失）时重映射，
/// 并同步改写 edges.from/to、bindings.node_output.workflowNodeId、outputs.from.workflowNodeId。
fn remap_node_ids(conn: &rusqlite::Connection, wf: &Value) -> Value {
    let mut out = wf.clone();
    let existing: std::collections::HashSet<String> = {
        let mut st = conn.prepare("SELECT workflow_node_id FROM workflow_nodes").unwrap();
        st.query_map([], |r| r.get::<_, String>(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(nodes) = out.get_mut("nodes").and_then(|x| x.as_array_mut()) {
        for n in nodes.iter_mut() {
            let old = n.get("workflowNodeId").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let clash = old.is_empty() || existing.contains(&old);
            let new_id = if clash { crate::util::uuid32() } else { old.clone() };
            if clash && !old.is_empty() { map.insert(old.clone(), new_id.clone()); }
            if old.is_empty() { map.insert(new_id.clone(), new_id.clone()); }
            n["workflowNodeId"] = json!(new_id);
        }
    }
    let remap_ref = |s: &str| map.get(s).cloned().unwrap_or_else(|| s.to_string());
    if let Some(edges) = out.get_mut("edges").and_then(|x| x.as_array_mut()) {
        for e in edges.iter_mut() {
            if let Some(f) = e.get("from").and_then(|x| x.as_str()) { e["from"] = json!(remap_ref(f)); }
            if let Some(t) = e.get("to").and_then(|x| x.as_str()) { e["to"] = json!(remap_ref(t)); }
        }
    }
    if let Some(nodes) = out.get_mut("nodes").and_then(|x| x.as_array_mut()) {
        for n in nodes.iter_mut() {
            if let Some(bs) = n.get_mut("bindings").and_then(|x| x.as_object_mut()) {
                for (_k, b) in bs.iter_mut() {
                    if b["kind"].as_str() == Some("node_output") {
                        if let Some(nid) = b.get("workflowNodeId").and_then(|x| x.as_str()) {
                            b["workflowNodeId"] = json!(remap_ref(nid));
                        }
                    }
                }
            }
        }
    }
    if let Some(outputs) = out.get_mut("outputs").and_then(|x| x.as_array_mut()) {
        for o in outputs.iter_mut() {
            if let Some(f) = o.get_mut("from").and_then(|x| x.as_object_mut()) {
                if let Some(nid) = f.get("workflowNodeId").or_else(|| f.get("nodeId")).and_then(|x| x.as_str()) {
                    let nn = remap_ref(nid);
                    f.insert("workflowNodeId".into(), json!(nn));
                }
            }
        }
    }
    out
}

pub async fn workflows_create(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    if let Some(e) = name_errs(b["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    let nodes = b["nodes"].as_array().cloned().unwrap_or_default();
    let starts = nodes.iter().filter(|n| n["kind"].as_str() == Some("start")).count();
    let ends = nodes.iter().filter(|n| n["kind"].as_str() == Some("end")).count();
    if starts != 1 || ends != 1 { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "必须有且仅有一个 Start 与一个 End 节点"); }
    for n in &nodes {
        if n["kind"].as_str() == Some("op") && (n["opId"].as_str().unwrap_or("").is_empty() || n["opVersion"].is_null()) {
            return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "op 节点必须绑定 opId 与 opVersion");
        }
    }
    let b = {
        let remapped = db(&app, |c| remap_node_ids(c, &b));
        remapped
    };
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        let dup: bool = c.query_row("SELECT 1 FROM workflows WHERE name=?1", params![b["name"].as_str().unwrap_or("")], |_| Ok(())).is_ok();
        if dup { return Err("WORKFLOW_NAME_EXISTS".to_string()); }
        repo::insert_workflow(c, &b, &id, 1, &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Workflow 名称已存在: {}", b["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建失败") },
    }
}

pub async fn workflow_put(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    let has_wf = b.get("workflow").map(|v| v.is_object()).unwrap_or(false);
    let inner = if has_wf { b["workflow"].clone() } else { b.clone() };
    let bump = if has_wf { b["bumpVersion"].as_bool().unwrap_or(false) } else { b["versionBump"].as_bool().unwrap_or(false) };
    let exists = db(&app, |c| repo::wf_by_id(c, &id)).is_some();
    if !exists { return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在"); }
    if let Some(e) = name_errs(inner["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    let upd = db(&app, |c| {
        let name = inner["name"].as_str().unwrap_or("");
        let dup: bool = c.query_row("SELECT 1 FROM workflows WHERE name=?1 AND workflow_id<>?2", params![name, id], |_| Ok(())).is_ok();
        if dup { return Err("WORKFLOW_NAME_EXISTS".to_string()); }
        // 全量替换：nodes 重建
        c.execute("DELETE FROM workflow_nodes WHERE workflow_id=?1", params![id]).unwrap();
        c.execute("UPDATE workflows SET name=?2, description=?3, workspace=?4, inputs=?5, outputs=?6, edges=?7, updated_at_ms=?8 WHERE workflow_id=?1",
            rusqlite::params![id, repo::stx(&inner["name"]), repo::txt(&inner["description"]), repo::stx(&inner["workspace"]),
                serde_json::to_string(&inner["inputs"]).unwrap(), serde_json::to_string(&inner["outputs"]).unwrap(),
                serde_json::to_string(&inner["edges"]).unwrap(), now_str()]).unwrap();
        if bump { c.execute("UPDATE workflows SET version=version+1 WHERE workflow_id=?1", params![id]).unwrap(); }
        for (i, n) in inner["nodes"].as_array().cloned().unwrap_or_default().iter().enumerate() {
            repo::insert_node(c, &id, n, i, &now_str());
        }
        Ok(())
    });
    match upd {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Workflow 名称已存在: {}", inner["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "更新失败") },
    }
}

pub async fn workflow_delete(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let res = db(&app, |c| {
        if repo::wf_by_id(c, &id).is_none() { return Err("WORKFLOW_NOT_FOUND".to_string()); }
        let jobs = repo::list_jobs(c);
        if jobs.iter().any(|j| j["target"]["kind"].as_str() == Some("workflow") && j["target"]["workflowId"].as_str() == Some(id.as_str())) {
            return Err("WORKFLOW_REFERENCED".to_string());
        }
        c.execute("DELETE FROM workflows WHERE workflow_id=?1", params![id]).unwrap();
        Ok(())
    });
    match res {
        Err(e) if e == "WORKFLOW_NOT_FOUND" => err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在"),
        Err(e) if e == "WORKFLOW_REFERENCED" => err(StatusCode::CONFLICT, "WORKFLOW_REFERENCED", "Workflow 正被 Job 引用，删除被拒绝"),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        Ok(()) => ok(json!({"ok": true})),
    }
}

/// DAG 校验（crud-03 3.3.6 / proposal-01 §10.14 规则子集：Start/End 存在与度约束 + 连通性 + 无环(忽略 on_failure 回跳)）
pub async fn workflow_validate(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let wf = match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") };
    let mut errors: Vec<String> = Vec::new();
    let nodes = wf["nodes"].as_array().cloned().unwrap_or_default();
    let edges = wf["edges"].as_array().cloned().unwrap_or_default();
    let starts: Vec<&Value> = nodes.iter().filter(|n| n["kind"].as_str() == Some("start")).collect();
    let ends: Vec<&Value> = nodes.iter().filter(|n| n["kind"].as_str() == Some("end")).collect();
    if starts.len() != 1 { errors.push("Workflow 缺少 Start 节点".into()); }
    if ends.len() != 1 { errors.push("Workflow 缺少 End 节点".into()); }
    let sid = starts.first().and_then(|n| n["workflowNodeId"].as_str()).unwrap_or("").to_string();
    let eid = ends.first().and_then(|n| n["workflowNodeId"].as_str()).unwrap_or("").to_string();
    let mut in_deg: HashMap<String, i64> = HashMap::new();
    let mut out_deg: HashMap<String, i64> = HashMap::new();
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    let mut rev: HashMap<String, Vec<String>> = HashMap::new();
    for n in &nodes {
        let id = n["workflowNodeId"].as_str().unwrap_or("").to_string();
        in_deg.insert(id.clone(), 0); out_deg.insert(id.clone(), 0);
        adj.insert(id.clone(), Vec::new()); rev.insert(id.clone(), Vec::new());
    }
    for e in &edges {
        let f = e["from"].as_str().unwrap_or("").to_string();
        let t = e["to"].as_str().unwrap_or("").to_string();
        if !adj.contains_key(&f) || !rev.contains_key(&t) { continue; }
        *out_deg.get_mut(&f).unwrap() += 1;
        *in_deg.get_mut(&t).unwrap() += 1;
        adj.get_mut(&f).unwrap().push(t.clone());
        rev.get_mut(&t).unwrap().push(f.clone());
    }
    if !sid.is_empty() {
        if in_deg[&sid] > 0 { errors.push("Start 节点不能有入边".into()); }
        if out_deg[&sid] == 0 { errors.push("Start 节点至少需要一条出边".into()); }
    }
    if !eid.is_empty() {
        if out_deg[&eid] > 0 { errors.push("End 节点不能有出边".into()); }
        if in_deg[&eid] == 0 { errors.push("End 节点至少需要一条入边".into()); }
    }
    let reach = reachable(&sid, &adj);
    let to_end = reachable(&eid, &rev);
    for n in &nodes {
        if n["kind"].as_str() != Some("op") { continue; }
        let id = n["workflowNodeId"].as_str().unwrap_or("");
        let lbl = n["label"].as_str().unwrap_or(id);
        if !reach.contains(id) { errors.push(format!("节点 {} 从 Start 不可达", lbl)); }
        if !to_end.contains(id) { errors.push(format!("节点 {} 无法到达 End", lbl)); }
    }
    ok(json!({ "valid": errors.is_empty(), "errors": errors }))
}

fn reachable(root: &str, adj: &HashMap<String, Vec<String>>) -> std::collections::HashSet<String> {
    let mut seen = std::collections::HashSet::new();
    if root.is_empty() { return seen; }
    let mut stack = vec![root.to_string()];
    while let Some(cur) = stack.pop() {
        if !seen.insert(cur.clone()) { continue; }
        if let Some(list) = adj.get(&cur) { for t in list { stack.push(t.clone()); } }
    }
    seen
}

pub async fn workflow_execute(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    let wf = match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") };
    if wf["needsUpdate"].as_bool().unwrap_or(false) { return err(StatusCode::CONFLICT, "WORKFLOW_NEEDS_UPDATE", "Workflow 需要更新后才能执行"); }
    // op 节点必须已绑定 Client（否则引擎无法派发执行方式）
    let bind_errs = db(&app, |c| client_binding_errors(&wf["nodes"], &|cid| repo::client_by_id(c, cid).is_some()));
    if !bind_errs.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", bind_errs.join("；")); }
    let missing = missing_required(&wf["inputs"], &b["inputs"]);
    if !missing.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("缺少必填入参: {}", missing.join(", "))); }
    let ws = match resolve_workspace(b["workspace"].as_str(), wf["workspace"].as_str().unwrap_or("")) {
        Some(w) => w,
        None => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "workspace 缺失/空（请求与 Workflow 定义均未指定）"),
    };
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let run_id = match engine::create_virtual_run(&app, "workflow", &wf, &b["inputs"], &ws, None, "single_workflow") {
        Some(r) => r,
        None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建运行失败"),
    };
    engine::spawn_run(app.clone(), run_id.clone());
    ok(json!({ "runId": run_id }))
}

pub async fn workflow_needs_update(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let wf = match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") };
    let outs = db(&app, |c| repo::outdated_nodes(c, &wf));
    ok(json!({ "needsUpdate": !outs.is_empty(), "outdatedNodes": outs }))
}

pub async fn workflow_outdated_nodes(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let wf = match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") };
    let outs = db(&app, |c| repo::outdated_nodes(c, &wf));
    ok(json!(outs))
}

pub async fn workflow_import(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let zip_b64 = b["zip"].as_str().unwrap_or("");
    if zip_b64.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "导入请求体缺少 zip 字段"); }
    let files = match io::unzip_b64(zip_b64) { Ok(f) => f, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    let text = |k: &str| files.get(k).map(|v| String::from_utf8_lossy(v).to_string()).unwrap_or_default();
    let wf_y = match io::yaml_to_json(&text("workflow.yaml")) { Ok(v) => v, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    let name = wf_y["name"].as_str().unwrap_or("").to_string();
    if name.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "包内 workflow.yaml 缺少 name"); }
    // ops 目录 → map by name
    let mut op_files: HashMap<String, String> = HashMap::new();
    for (k, v) in &files {
        if k.starts_with("ops/") && k.ends_with(".yaml") {
            let on = k[4..k.len() - 5].to_string();
            op_files.insert(on, String::from_utf8_lossy(v).to_string());
        }
    }
    let mut client_files: HashMap<String, String> = HashMap::new();
    for (k, v) in &files {
        if k.starts_with("clients/") && k.ends_with(".yaml") {
            let cn = k[8..k.len() - 5].to_string();
            client_files.insert(cn, String::from_utf8_lossy(v).to_string());
        }
    }
    // name 冲突
    if db(&app, |c| repo::wf_by_name(c, &name).is_some()) {
        return err(StatusCode::CONFLICT, "WORKFLOW_NAME_EXISTS", format!("同名 Workflow 已存在（导入冲突）: {}", name));
    }
    // 节点重映射：opName → opId（缺失按包内创建）；clientName → clientId（缺失按包内 clients/ 创建）
    let mut nodes_out: Vec<Value> = Vec::new();
    for n in wf_y["nodes"].as_array().cloned().unwrap_or_default() {
        let mut nn = n.clone();
        if nn.get("workflowNodeId").is_none() {
            if let Some(id) = nn.get("nodeId").and_then(|x| x.as_str()) { nn["workflowNodeId"] = json!(id); }
        }
        if nn["kind"].as_str() != Some("op") { nodes_out.push(nn); continue; }
        let op_name = nn["opName"].as_str().unwrap_or("").to_string();
        let op = match db(&app, |c| repo::op_by_name(c, &op_name)) {
            Some(o) => o,
            None => {
                let ytext = match op_files.get(&op_name) {
                    Some(t) => t.clone(),
                    None => return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", format!("包内缺少 ops/{}.yaml", op_name)),
                };
                let parsed = match io::yaml_to_json(&ytext) {
                    Ok(p) => p,
                    Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
                };
                let oid = uuid32();
                let now = now_str();
                db(&app, |c| repo::insert_op(c, &parsed, &oid, parsed["version"].as_i64().unwrap_or(1), &now));
                match db(&app, |c| repo::op_by_id(c, &oid)) {
                    Some(v) => v,
                    None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "OP 导入失败"),
                }
            }
        };
        nn["opId"] = op["opId"].clone();
        if nn["opVersion"].is_null() { nn["opVersion"] = op["version"].clone(); }
        let cl_name = nn["clientName"].as_str().unwrap_or("").to_string();
        if !cl_name.is_empty() {
            let cl = match db(&app, |c| repo::client_by_name(c, &cl_name)) {
                Some(c0) => Some(c0),
                None => match client_files.get(&cl_name) {
                    Some(y) => {
                        let parsed = match io::yaml_to_json(y) {
                            Ok(p) => p,
                            Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
                        };
                        let cid = uuid32();
                        let now = now_str();
                        db(&app, |c| repo::insert_client(c, &parsed, &cid, &now));
                        db(&app, |c| repo::client_by_id(c, &cid))
                    }
                    None => return err(StatusCode::CONFLICT, "CLIENT_NOT_FOUND", format!("Client 不存在: {}", cl_name)),
                },
            };
            match cl {
                Some(c0) => nn["clientId"] = c0["clientId"].clone(),
                None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Client 导入失败"),
            }
        }
        nodes_out.push(nn);
    }
    // outputs 的 from.nodeId / from.workflowNodeId 统一为 workflowNodeId
    let mut outputs = wf_y["outputs"].clone();
    if let Some(arr) = outputs.as_array_mut() {
        for o in arr {
            if let Some(nid) = o["from"]["nodeId"].as_str() { o["from"]["workflowNodeId"] = json!(nid); }
        }
    }
    let mut wf = wf_y.clone();
    wf["nodes"] = json!(nodes_out);
    wf["outputs"] = outputs;
    let (id, now) = (uuid32(), now_str());
    let version = wf["version"].as_i64().unwrap_or(1);
    db(&app, |c| repo::insert_workflow(c, &wf, &id, version, &now));
    match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "导入失败") }
}

pub async fn workflow_export(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, body: Option<Json<Value>>) -> Resp {
    let wf = match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在") };
    let mut files: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let mut op_yamls: HashMap<String, String> = HashMap::new();
    let mut client_names: Vec<String> = Vec::new();
    let mut nodes_out: Vec<Value> = Vec::new();
    for n in wf["nodes"].as_array().cloned().unwrap_or_default() {
        let mut nn = n.clone();
        if nn["kind"].as_str() == Some("op") {
            let op = db(&app, |c| repo::op_by_id(c, nn["opId"].as_str().unwrap_or("")));
            if let Some(op) = op {
                nn["opName"] = op["name"].clone();
                if !op_yamls.contains_key(op["name"].as_str().unwrap_or("")) {
                    op_yamls.insert(op["name"].as_str().unwrap_or("").to_string(), io::json_to_yaml(&json!({
                        "name": op["name"], "version": op["version"], "type": op["type"], "description": op["description"],
                        "workspace": op["workspace"], "timeoutSeconds": op["timeoutSeconds"], "inputs": op["inputs"], "outputs": op["outputs"], "content": op["content"]
                    })));
                }
            }
            if let Some(cid) = nn["clientId"].as_str() {
                if let Some(cl) = db(&app, |c| repo::client_by_id(c, cid)) {
                    nn["clientName"] = cl["name"].clone();
                    if !client_names.contains(&cl["name"].as_str().unwrap_or("").to_string()) {
                        client_names.push(cl["name"].as_str().unwrap_or("").to_string());
                    }
                }
            }
        }
        nodes_out.push(nn);
    }
    let mut wf_out = wf.clone();
    wf_out["nodes"] = json!(nodes_out);
    files.insert("workflow.yaml".into(), io::json_to_yaml(&wf_out).into_bytes());
    for (on, y) in &op_yamls { files.insert(format!("ops/{}.yaml", on), y.clone().into_bytes()); }
    let mut manifest_clients = Vec::new();
    for cn in &client_names {
        if let Some(cl) = db(&app, |c| repo::client_by_name(c, cn)) {
            files.insert(format!("clients/{}.yaml", cn), io::json_to_yaml(&cl).into_bytes());
            manifest_clients.push(json!({"name": cn, "file": format!("clients/{}.yaml", cn)}));
        }
    }
    let manifest = json!({
        "kind": "workflow", "schemaVersion": 1, "appVersion": "0.1.0", "exportedAtMs": now_str(),
        "workflow": {"name": wf["name"], "version": wf["version"]},
        "clients": manifest_clients,
        "ops": op_yamls.keys().map(|k| json!({"name": k, "file": format!("ops/{}.yaml", k)})).collect::<Vec<_>>()
    });
    files.insert("manifest.json".into(), serde_json::to_vec_pretty(&manifest).unwrap());
    let bytes = io::zip_bytes(&files).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e)).unwrap();
    let b = body.map(|x| x.0).unwrap_or(Value::Null);
    if let Some(dir) = b["filePath"].as_str() {
        let default_name = format!("workflow-{}-v{}.zip", wf["name"].as_str().unwrap_or("workflow"), wf["version"].as_i64().unwrap_or(1));
        let name = b["fileName"].as_str().unwrap_or(&default_name);
        return match write_out_file(&app, dir, name, &bytes) {
            Ok(p) => ok(json!({"filePath": p})),
            Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        };
    }
    ok(json!({ "zip": b64_encode(&bytes) }))
}

// ==================== Job ====================
pub async fn jobs_list(State(app): State<std::sync::Arc<App>>) -> Resp {
    let mut items = db(&app, |c| repo::list_jobs(c));
    for it in items.iter_mut() {
        it["lastRun"] = db(&app, |c| last_run_summary(c, it["jobId"].as_str().unwrap_or("")));
    }
    ok(list_json(items))
}

fn last_run_summary(c: &rusqlite::Connection, job_id: &str) -> Value {
    let run_id: Option<String> = c.query_row(
        "SELECT run_id FROM job_runs WHERE job_id=?1 ORDER BY CAST(created_at_ms AS INTEGER) DESC LIMIT 1",
        params![job_id], |r| r.get(0)).ok();
    match run_id {
        None => Value::Null,
        Some(rid) => {
            let _ = c;
            let conn_unsafe: Option<&rusqlite::Connection> = None;
            let _ = conn_unsafe;
            // 直接内联查询 5 字段摘要
            let row = c.query_row("SELECT run_id,status,started_at_ms,finished_at_ms,duration_ms FROM job_runs WHERE run_id=?1",
                params![rid], |r| Ok(json!({
                    "runId": r.get::<_, String>(0).unwrap_or_default(),
                    "status": r.get::<_, String>(1).unwrap_or_default(),
                    "startedAtMs": r.get::<_, Option<String>>(2).unwrap_or(None),
                    "finishedAtMs": r.get::<_, Option<String>>(3).unwrap_or(None),
                    "durationMs": r.get::<_, Option<i64>>(4).unwrap_or(None),
                })));
            row.unwrap_or(Value::Null)
        }
    }
}

pub async fn job_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") }
}

fn validate_job_body(app: &App, b: &Value) -> Result<(), (StatusCode, String, String)> {
    if let Some(e) = name_errs(b["name"].as_str()).first() { return Err((StatusCode::BAD_REQUEST, "VALIDATION_ERROR".into(), e.clone())); }
    let t = &b["target"];
    if t["kind"].as_str() != Some("op") && t["kind"].as_str() != Some("workflow") {
        return Err((StatusCode::BAD_REQUEST, "VALIDATION_ERROR".into(), "target 非法".into()));
    }
    if t["kind"].as_str() == Some("op") && t["clientId"].as_str().unwrap_or("").is_empty() {
        return Err((StatusCode::BAD_REQUEST, "VALIDATION_ERROR".into(), "target=op 时必须提供 target.clientId".into()));
    }
    let trig = &b["trigger"];
    if trig["kind"].as_str() != Some("manual") && trig["kind"].as_str() != Some("schedule") {
        return Err((StatusCode::BAD_REQUEST, "VALIDATION_ERROR".into(), "trigger 缺失/非法".into()));
    }
    if b["workspace"].as_str().unwrap_or("").is_empty() {
        return Err((StatusCode::BAD_REQUEST, "VALIDATION_ERROR".into(), "workspace 缺失/空".into()));
    }
    if trig["kind"].as_str() == Some("schedule") {
        let cron = trig["cron"].as_str().unwrap_or("");
        if cron.split_whitespace().count() != 5 { return Err((StatusCode::BAD_REQUEST, "CRON_INVALID".into(), format!("cron 表达式非法: {}", cron))); }
    }
    // 引用存在性
    let (op_missing, wf_missing, cl_missing) = db(app, |c| {
        let op_missing = t["kind"].as_str() == Some("op") && repo::op_by_id(c, t["opId"].as_str().unwrap_or("")).is_none();
        let wf_missing = t["kind"].as_str() == Some("workflow") && repo::wf_by_id(c, t["workflowId"].as_str().unwrap_or("")).is_none();
        let cl_missing = t["kind"].as_str() == Some("op") && repo::client_by_id(c, t["clientId"].as_str().unwrap_or("")).is_none();
        (op_missing, wf_missing, cl_missing)
    });
    if op_missing { return Err((StatusCode::NOT_FOUND, "OP_NOT_FOUND".into(), "target 引用的 OP 不存在".into())); }
    if wf_missing { return Err((StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND".into(), "target 引用的 Workflow 不存在".into())); }
    if cl_missing { return Err((StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND".into(), "target.clientId 引用的 Client 不存在".into())); }
    Ok(())
}

pub async fn jobs_create(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    if let Err((st, code, msg)) = validate_job_body(&app, &b) { return err(st, &code, msg); }
    let (id, now) = (uuid32(), now_str());
    let created = db(&app, |c| {
        if repo::job_by_name(c, b["name"].as_str().unwrap_or("")).is_some() { return Err("JOB_NAME_EXISTS".to_string()); }
        repo::insert_job(c, &b, &id, 1, &now);
        Ok(())
    });
    match created {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Job 名称已存在: {}", b["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "创建失败") },
    }
}

pub async fn job_put(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, Json(b): Json<Value>) -> Resp {
    let has_job = b.get("job").map(|v| v.is_object()).unwrap_or(false);
    let inner = if has_job { b["job"].clone() } else { b.clone() };
    let bump = if has_job { b["bumpVersion"].as_bool().unwrap_or(false) } else { b["versionBump"].as_bool().unwrap_or(false) };
    let exists = db(&app, |c| repo::job_by_id(c, &id)).is_some();
    if !exists { return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"); }
    if let Err((st, code, msg)) = validate_job_body(&app, &inner) { return err(st, &code, msg); }
    let upd = db(&app, |c| {
        let name = inner["name"].as_str().unwrap_or("");
        let dup: bool = c.query_row("SELECT 1 FROM jobs WHERE name=?1 AND job_id<>?2", params![name, id], |_| Ok(())).is_ok();
        if dup { return Err("JOB_NAME_EXISTS".to_string()); }
        c.execute("UPDATE jobs SET name=?2, description=?3, version=CASE WHEN ?4 THEN version+1 ELSE version END, target=?5, workspace=?6, inputs=?7, trigger=?8, concurrency=?9, enabled=?10, updated_at_ms=?11 WHERE job_id=?1",
            rusqlite::params![id, repo::stx(&inner["name"]), repo::txt(&inner["description"]), bump,
                serde_json::to_string(&inner["target"]).unwrap(), repo::stx(&inner["workspace"]),
                serde_json::to_string(&inner["inputs"]).unwrap(), serde_json::to_string(&inner["trigger"]).unwrap(),
                inner["concurrency"].as_str().unwrap_or("skip"), inner["enabled"].as_bool().unwrap_or(true) as i64, now_str()]).unwrap();
        Ok(())
    });
    match upd {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Job 名称已存在: {}", inner["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "更新失败") },
    }
}

pub async fn job_delete(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let res = db(&app, |c| {
        if repo::job_by_id(c, &id).is_none() { return Err("JOB_NOT_FOUND".to_string()); }
        if repo::job_has_active(c, &id) { return Err("JOB_HAS_ACTIVE_RUNS".to_string()); }
        c.execute("DELETE FROM jobs WHERE job_id=?1", params![id]).unwrap();
        Ok(())
    });
    match res {
        Err(e) if e == "JOB_NOT_FOUND" => err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"),
        Err(e) if e == "JOB_HAS_ACTIVE_RUNS" => err(StatusCode::CONFLICT, "JOB_HAS_ACTIVE_RUNS", "该 Job 存在在途运行实例（waiting/running/terminating），请到运行历史终止或等待完成后再删除"),
        Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        Ok(()) => ok(json!({"ok": true})),
    }
}

pub async fn job_run(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let job = match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") };
    // 校验顺序：needsUpdate → 节点 Client 绑定 → concurrency（crud-04 3.4.6）
    if job["needsUpdate"].as_bool().unwrap_or(false) { return err(StatusCode::CONFLICT, "JOB_NEEDS_UPDATE", "Job 需要更新后才能运行"); }
    if job["target"]["kind"].as_str() == Some("workflow") {
        let bind_errs = db(&app, |c| {
            match repo::wf_by_id(c, job["target"]["workflowId"].as_str().unwrap_or("")) {
                Some(wf) => client_binding_errors(&wf["nodes"], &|cid| repo::client_by_id(c, cid).is_some()),
                None => Vec::new(),   // workflow 不存在走后续 create_run_for_job 的失败路径
            }
        });
        if !bind_errs.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", bind_errs.join("；")); }
    }
    if job["concurrency"].as_str() == Some("skip") && db(&app, |c| repo::job_has_active(c, &id)) {
        return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "并发策略为 skip 且已有在途实例");
    }
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let run_id = engine::create_run_for_job(&app, &job, "manual");
    match run_id {
        Some(rid) => { engine::spawn_run(app.clone(), rid.clone()); ok(json!({ "runId": rid })) }
        None => err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"),
    }
}

pub async fn job_enable(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let n = db(&app, |c| c.execute("UPDATE jobs SET enabled=1, updated_at_ms=?2 WHERE job_id=?1", params![id, now_str()]).unwrap_or(0));
    if n == 0 { return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"); }
    match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") }
}

pub async fn job_disable(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let n = db(&app, |c| c.execute("UPDATE jobs SET enabled=0, updated_at_ms=?2 WHERE job_id=?1", params![id, now_str()]).unwrap_or(0));
    if n == 0 { return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"); }
    match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") }
}

pub async fn job_last_run(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let exists = db(&app, |c| repo::job_by_id(c, &id)).is_some();
    if !exists { return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在"); }
    let run_id: Option<String> = db(&app, |c| {
        c.query_row("SELECT run_id FROM job_runs WHERE job_id=?1 ORDER BY CAST(created_at_ms AS INTEGER) DESC LIMIT 1", params![id], |r| r.get(0)).ok()
    });
    match run_id {
        None => ok(Value::Null),
        Some(rid) => match db(&app, |c| repo::run_by_id(c, &rid)) { Some(v) => ok(v), None => ok(Value::Null) },
    }
}

pub async fn job_needs_update(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let job = match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") };
    ok(json!({ "needsUpdate": job["needsUpdate"].as_bool().unwrap_or(false) }))
}

pub async fn job_import(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let zip_b64 = b["zip"].as_str().unwrap_or("");
    if zip_b64.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "导入请求体缺少 zip 字段"); }
    let files = match io::unzip_b64(zip_b64) { Ok(f) => f, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    let text = |k: &str| files.get(k).map(|v| String::from_utf8_lossy(v).to_string()).unwrap_or_default();
    let job_y = match io::yaml_to_json(&text("job.yaml")) { Ok(v) => v, Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e) };
    let name = job_y["name"].as_str().unwrap_or("").to_string();
    if name.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "包内 job.yaml 缺少 name"); }
    if db(&app, |c| repo::job_by_name(c, &name).is_some()) {
        return err(StatusCode::CONFLICT, "JOB_NAME_EXISTS", format!("同名 Job 已存在（导入冲突）: {}", name));
    }
    let mut op_files: HashMap<String, String> = HashMap::new();
    for (k, v) in &files {
        if k.starts_with("ops/") && k.ends_with(".yaml") { op_files.insert(k[4..k.len() - 5].to_string(), String::from_utf8_lossy(v).to_string()); }
    }
    let mut wf_files: HashMap<String, String> = HashMap::new();
    for (k, v) in &files {
        if k.starts_with("workflows/") && k.ends_with(".yaml") { wf_files.insert(k[10..k.len() - 5].to_string(), String::from_utf8_lossy(v).to_string()); }
    }
    let mut client_files: HashMap<String, String> = HashMap::new();
    for (k, v) in &files {
        if k.starts_with("clients/") && k.ends_with(".yaml") { client_files.insert(k[8..k.len() - 5].to_string(), String::from_utf8_lossy(v).to_string()); }
    }
    // 解析 target
    let t = &job_y["target"];
    let mut target = Value::Null;
    if t["kind"].as_str() == Some("op") {
        let op_name = t["opName"].as_str().unwrap_or("").to_string();
        let op = match db(&app, |c| repo::op_by_name(c, &op_name)) {
            Some(o) => o,
            None => {
                let ytext = match op_files.get(&op_name) {
                    Some(x) => x.clone(),
                    None => return err(StatusCode::NOT_FOUND, "OP_NOT_FOUND", format!("OP 不存在: {}", op_name)),
                };
                let parsed = match io::yaml_to_json(&ytext) {
                    Ok(p) => p,
                    Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
                };
                let oid = uuid32();
                let now = now_str();
                db(&app, |c| repo::insert_op(c, &parsed, &oid, parsed["version"].as_i64().unwrap_or(1), &now));
                match db(&app, |c| repo::op_by_id(c, &oid)) {
                    Some(v) => v,
                    None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "OP 导入失败"),
                }
            }
        };
        let cl_name = t["clientName"].as_str().unwrap_or("").to_string();
        let cl_id = if cl_name.is_empty() { Value::Null } else {
            match db(&app, |c| repo::client_by_name(c, &cl_name)) {
                Some(c0) => c0["clientId"].clone(),
                None => {
                    let ytext = match client_files.get(&cl_name) {
                        Some(x) => x.clone(),
                        None => return err(StatusCode::CONFLICT, "CLIENT_NOT_FOUND", format!("Client 不存在: {}", cl_name)),
                    };
                    let parsed = match io::yaml_to_json(&ytext) {
                        Ok(p) => p,
                        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
                    };
                    let cid = uuid32();
                    let now = now_str();
                    db(&app, |c| repo::insert_client(c, &parsed, &cid, &now));
                    json!(cid)
                }
            }
        };
        target = json!({"kind":"op","opId":op["opId"],"opVersion":t["opVersion"].as_i64().unwrap_or(op["version"].as_i64().unwrap_or(1)),"clientId":cl_id});
    } else if t["kind"].as_str() == Some("workflow") {
        let wf_name = t["workflowName"].as_str().unwrap_or("").to_string();
        let wf = match db(&app, |c| repo::wf_by_name(c, &wf_name)) {
            Some(w) => w,
            None => {
                let ytext = match wf_files.get(&wf_name) {
                    Some(x) => x.clone(),
                    None => return err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", format!("Workflow 不存在: {}", wf_name)),
                };
                // 以子 payload 走 workflow 导入逻辑（补齐 workflow.yaml 键）
                let mut sub_files: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
                sub_files.insert("workflow.yaml".into(), ytext.clone().into_bytes());
                for (k, v) in &op_files { sub_files.insert(format!("ops/{}.yaml", k), v.clone().into_bytes()); }
                for (k, v) in &client_files { sub_files.insert(format!("clients/{}.yaml", k), v.clone().into_bytes()); }
                let sub_b64 = b64_encode(&io::zip_bytes(&sub_files).unwrap_or_default());
                match workflow_import(State(app.clone()), Json(json!({"zip": sub_b64}))).await {
                    (_, Json(v)) if v.get("workflowId").is_some() => v,
                    (_, Json(v)) => return (StatusCode::BAD_REQUEST, Json(v)),
                }
            }
        };
        target = json!({"kind":"workflow","workflowId":wf["workflowId"],"workflowVersion":t["workflowVersion"].as_i64().unwrap_or(wf["version"].as_i64().unwrap_or(1))});
    } else {
        return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("target.kind 非法: {}", t["kind"].as_str().unwrap_or("")));
    }
    let job = json!({
        "name": job_y["name"], "description": job_y["description"], "target": target,
        "workspace": job_y["workspace"].as_str().unwrap_or(""),
        "inputs": if job_y["inputs"].is_object() { job_y["inputs"].clone() } else { json!({}) },
        "trigger": if job_y["trigger"].is_object() { job_y["trigger"].clone() } else { json!({"kind":"manual"}) },
        "concurrency": job_y["concurrency"].as_str().unwrap_or("skip"),
        "enabled": job_y["enabled"].as_bool().unwrap_or(true)
    });
    if let Err((st, code, msg)) = validate_job_body(&app, &job) { return err(st, &code, msg); }
    let (id, now) = (uuid32(), now_str());
    db(&app, |c| repo::insert_job(c, &job, &id, 1, &now));   // Job.version 重置为 1
    match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "导入失败") }
}

pub async fn job_export(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, body: Option<Json<Value>>) -> Resp {
    let job = match db(&app, |c| repo::job_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") };
    let mut files: std::collections::BTreeMap<String, Vec<u8>> = Default::default();
    let t = job["target"].clone();
    let mut op_yamls: HashMap<String, String> = HashMap::new();
    let mut wf_yamls: HashMap<String, String> = HashMap::new();
    let mut client_names: Vec<String> = Vec::new();
    // job.yaml（target 以名称表达）
    let mut target_out = t.clone();
    if t["kind"].as_str() == Some("op") {
        let op = db(&app, |c| repo::op_by_id(c, t["opId"].as_str().unwrap_or("")));
        if let Some(op) = op {
            target_out["opName"] = op["name"].clone();
            if !op_yamls.contains_key(op["name"].as_str().unwrap_or("")) {
                op_yamls.insert(op["name"].as_str().unwrap_or("").to_string(), op_yaml_text(&app, &op));
            }
        }
        if let Some(cid) = t["clientId"].as_str() {
            if let Some(cl) = db(&app, |c| repo::client_by_id(c, cid)) {
                target_out["clientName"] = cl["name"].clone();
                client_names.push(cl["name"].as_str().unwrap_or("").to_string());
            }
        }
    } else if let Some(wf) = db(&app, |c| repo::wf_by_id(c, t["workflowId"].as_str().unwrap_or(""))) {
        target_out["workflowName"] = wf["name"].clone();
        wf_yamls.insert(wf["name"].as_str().unwrap_or("").to_string(), wf_yaml_text(&app, &wf, &mut op_yamls, &mut client_names));
    }
    let job_out = json!({
        "name": job["name"], "version": job["version"], "description": job["description"],
        "target": target_out, "workspace": job["workspace"], "inputs": job["inputs"],
        "trigger": job["trigger"], "concurrency": job["concurrency"], "enabled": job["enabled"]
    });
    files.insert("job.yaml".into(), io::json_to_yaml(&job_out).into_bytes());
    for (on, y) in &op_yamls { files.insert(format!("ops/{}.yaml", on), y.clone().into_bytes()); }
    for (wn, y) in &wf_yamls { files.insert(format!("workflows/{}.yaml", wn), y.clone().into_bytes()); }
    let mut manifest_clients = Vec::new();
    for cn in &client_names {
        if let Some(cl) = db(&app, |c| repo::client_by_name(c, cn)) {
            files.insert(format!("clients/{}.yaml", cn), io::json_to_yaml(&cl).into_bytes());
            manifest_clients.push(json!({"name": cn, "file": format!("clients/{}.yaml", cn)}));
        }
    }
    let target_manifest = if t["kind"].as_str() == Some("op") {
        let on = target_out["opName"].as_str().unwrap_or("");
        json!({"kind":"op","name":on,"version":t["opVersion"],"file":format!("ops/{}.yaml", on)})
    } else {
        let wn = target_out["workflowName"].as_str().unwrap_or("");
        json!({"kind":"workflow","name":wn,"version":t["workflowVersion"],"file":format!("workflows/{}.yaml", wn)})
    };
    let manifest = json!({
        "kind": "job", "schemaVersion": 1, "appVersion": "0.1.0", "exportedAtMs": now_str(),
        "job": {"name": job["name"], "version": job["version"]},
        "target": target_manifest,
        "clients": manifest_clients,
        "workflows": wf_yamls.keys().map(|k| json!({"name": k, "file": format!("workflows/{}.yaml", k)})).collect::<Vec<_>>(),
        "ops": op_yamls.keys().map(|k| json!({"name": k, "file": format!("ops/{}.yaml", k)})).collect::<Vec<_>>()
    });
    files.insert("manifest.json".into(), serde_json::to_vec_pretty(&manifest).unwrap());
    let bytes = io::zip_bytes(&files).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e)).unwrap();
    let b = body.map(|x| x.0).unwrap_or(Value::Null);
    if let Some(dir) = b["filePath"].as_str() {
        let default_name = format!("job-{}-v{}.zip", job["name"].as_str().unwrap_or("job"), job["version"].as_i64().unwrap_or(1));
        let name = b["fileName"].as_str().unwrap_or(&default_name);
        return match write_out_file(&app, dir, name, &bytes) {
            Ok(p) => ok(json!({"filePath": p})),
            Err(e) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
        };
    }
    ok(json!({ "zip": b64_encode(&bytes) }))
}

fn op_yaml_text(app: &App, op: &Value) -> String {
    io::json_to_yaml(&json!({
        "name": op["name"], "version": op["version"], "type": op["type"], "description": op["description"],
        "workspace": op["workspace"], "timeoutSeconds": op["timeoutSeconds"], "inputs": op["inputs"], "outputs": op["outputs"], "content": op["content"]
    }))
}

fn wf_yaml_text(app: &App, wf: &Value, op_yamls: &mut HashMap<String, String>, client_names: &mut Vec<String>) -> String {
    let mut nodes_out: Vec<Value> = Vec::new();
    for n in wf["nodes"].as_array().cloned().unwrap_or_default() {
        let mut nn = n.clone();
        if nn["kind"].as_str() == Some("op") {
            if let Some(op) = db(app, |c| repo::op_by_id(c, nn["opId"].as_str().unwrap_or(""))) {
                nn["opName"] = op["name"].clone();
                let nm = op["name"].as_str().unwrap_or("").to_string();
                if !op_yamls.contains_key(&nm) { op_yamls.insert(nm.clone(), op_yaml_text(app, &op)); }
                let _ = nm;
            }
            if let Some(cid) = nn["clientId"].as_str() {
                if let Some(cl) = db(app, |c| repo::client_by_id(c, cid)) {
                    nn["clientName"] = cl["name"].clone();
                    let nm = cl["name"].as_str().unwrap_or("").to_string();
                    if !client_names.contains(&nm) { client_names.push(nm); }
                }
            }
        }
        nodes_out.push(nn);
    }
    let mut wf_out = wf.clone();
    wf_out["nodes"] = json!(nodes_out);
    io::json_to_yaml(&wf_out)
}

// ==================== Runs ====================
pub async fn runs_list(State(app): State<std::sync::Arc<App>>) -> Resp {
    ok(list_json(db(&app, |c| repo::list_runs(c))))
}

pub async fn run_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") }
}

pub async fn run_status(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => ok(json!({"status": v["status"], "updatedAtMs": v["updatedAtMs"]})),
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

pub async fn run_steps(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => ok(v["steps"].clone()),
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

pub async fn run_step_records(State(app): State<std::sync::Arc<App>>, Path((id, step)): Path<(String, String)>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => {
            let mut recs: Vec<Value> = v["steps"].as_array().cloned().unwrap_or_default()
                .into_iter().filter(|s| s["stepId"].as_str() == Some(step.as_str())).collect();
            recs.sort_by(|a, b| {
                let ka = (a["activationSeq"].as_i64().unwrap_or(0), a["retrySeq"].as_i64().unwrap_or(0));
                let kb = (b["activationSeq"].as_i64().unwrap_or(0), b["retrySeq"].as_i64().unwrap_or(0));
                kb.cmp(&ka)
            });
            ok(json!(recs))
        }
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

/// 终止分支判定：workflow run 一律走 terminating 收敛（首个 step 可能尚未派发，
/// 交给引擎 cancel 标记在下一调度点收敛为 cancelled，中间态对用户可见）；
/// op run 仅在有 running step 时走 terminating（否则瞬时 cancelled——引擎侧驱动函数
/// 无 cancel 检查点，瞬时终态不得与之竞争）。
fn terminate_via_terminating(target_kind: &str, has_running_step: bool) -> bool {
    has_running_step || target_kind == "workflow"
}

pub async fn run_terminate(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let status = run["status"].as_str().unwrap_or("");
    if matches!(status, "success" | "failed" | "timeout" | "cancelled") {
        return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "Run 已处于终态，不可终止");
    }
    if status == "terminating" {
        return ok(json!({"ok": true}));   // 幂等：已有终止意图
    }
    // target=OP 且该 OP 步骤已 running → 409（判定依据 = step_records.status=running）
    let op_running = run["target"]["kind"].as_str() == Some("op")
        && run["steps"].as_array().cloned().unwrap_or_default().iter().any(|s| s["status"].as_str() == Some("running"));
    if op_running {
        return err(StatusCode::CONFLICT, "RUN_NOT_TERMINABLE", "终止失败：OP 正在运行，不可终止");
    }
    if status == "waiting" {
        db(&app, |c| repo::finalize_run(c, &id, "cancelled", Some("cancelled"), None, None));
        return ok(json!({"ok": true}));
    }
    // running：Workflow → 停派发 + 取消 waiting + 等在跑 OP 收敛（terminating 中间态）
    // workflow run 一律走 terminating：首个 step 可能尚未派发（run 先于 step 可见），此时交给引擎 cancel 标记在下一调度点收敛
    let has_running = run["steps"].as_array().cloned().unwrap_or_default().iter().any(|s| s["status"].as_str() == Some("running"));
    app.cancel(&id, "user");
    if terminate_via_terminating(run["target"]["kind"].as_str().unwrap_or(""), has_running) {
        db(&app, |c| {
            c.execute("UPDATE job_runs SET status='terminating', updated_at_ms=?2 WHERE run_id=?1", params![id, now_str()]).unwrap();
            c.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![id]).unwrap();
        });
    } else {
        db(&app, |c| repo::finalize_run(c, &id, "cancelled", Some("cancelled"), None, None));
    }
    ok(json!({"ok": true}))
}

pub async fn run_rerun(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let status = run["status"].as_str().unwrap_or("");
    if !matches!(status, "success" | "failed" | "timeout" | "cancelled") {
        return err(StatusCode::CONFLICT, "RERUN_NOT_ALLOWED", "Run 未结束，不可重跑（waiting / running / terminating）");
    }
    // target 仍存在？
    let (kind, tid) = (run["target"]["kind"].as_str().unwrap_or("op").to_string(), run["target"].clone());
    let target_id = tid["opId"].as_str().or(tid["workflowId"].as_str()).unwrap_or("").to_string();
    let def = db(&app, |c| if kind == "op" { repo::op_by_id(c, &target_id) } else { repo::wf_by_id(c, &target_id) });
    let def = match def { Some(d) => d, None => return err(StatusCode::NOT_FOUND, "TARGET_NOT_FOUND", "目标（op / workflow）已删除") };
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let job = run["jobId"].as_str().and_then(|jid| db(&app, |c| repo::job_by_id(c, jid)));
    let run_id = match job {
        Some(j) if j["target"]["kind"].as_str() == Some(kind.as_str()) => {
            // 持久 Job：按最新定义重跑（triggeredBy=manual）
            engine::create_run_for_job(&app, &j, "manual")
        }
        _ => {
            let client_id = if kind == "op" {
                run["steps"].as_array().and_then(|a| a.first()).and_then(|s| s["clientId"].as_str()).map(|s| s.to_string())
            } else { None };
            engine::create_virtual_run(&app, &kind, &def, &run["inputs"], run["workspace"].as_str().unwrap_or(""), client_id.as_deref(), "manual")
        }
    };
    match run_id {
        Some(rid) => { engine::spawn_run(app.clone(), rid.clone()); ok(json!({ "runId": rid })) }
        None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "重跑创建失败"),
    }
}

/// can-retry 五条件（crud-05 3.5.9 / 4.8）
fn can_retry_check(app: &App, run: &Value) -> (bool, Option<String>) {
    let status = run["status"].as_str().unwrap_or("");
    if !matches!(status, "success" | "failed" | "timeout" | "cancelled") {
        return (false, Some("Run 未结束，无法重试。".into()));
    }
    if run["target"]["kind"].as_str() != Some("workflow") { return (false, Some("仅 Workflow 支持重试。".into())); }
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = match db(app, |c| repo::wf_by_id(c, &wid)) { Some(w) => w, None => return (false, Some("版本已更新，无法重试。请使用 [重跑]。".into())) };
    if wf["needsUpdate"].as_bool().unwrap_or(false) { return (false, Some("Workflow 或 Job 需要更新，无法重试。".into())); }
    if let Some(jid) = run["jobId"].as_str() {
        if let Some(job) = db(app, |c| repo::job_by_id(c, jid)) {
            if job["needsUpdate"].as_bool().unwrap_or(false) { return (false, Some("Workflow 或 Job 需要更新，无法重试。".into())); }
        }
    }
    if wf["version"].as_i64().unwrap_or(-1) != run["target"]["workflowVersion"].as_i64().unwrap_or(-2) {
        return (false, Some("版本已更新，无法重试。请使用 [重跑]。".into()));
    }
    let has_fail = run["steps"].as_array().cloned().unwrap_or_default().iter()
        .any(|s| s["status"].as_str() == Some("failed") || s["status"].as_str() == Some("timeout"));
    if !has_fail { return (false, Some("不存在失败或超时的 step。".into())); }
    (true, None)
}

pub async fn run_can_retry(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let (can, reason) = can_retry_check(&app, &run);
    ok(json!({ "canRetry": can, "reason": reason }))
}

fn copy_success_steps(conn: &rusqlite::Connection, src_run: &str, dst_run: &str, exclude_step: Option<&str>) {
    let recs: Vec<Value> = repo::run_steps(conn, src_run);
    for s in recs {
        if s["status"].as_str() != Some("success") { continue; }
        let step_id = s["stepId"].as_str().unwrap_or("");
        if Some(step_id) == exclude_step { continue; }
        conn.execute(
            "INSERT OR IGNORE INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'success',?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)",
            rusqlite::params![uuid32(), dst_run, step_id, s["activationSeq"].as_i64().unwrap_or(1), s["retrySeq"].as_i64().unwrap_or(1),
                repo::stx(&s["opId"]), s["opVersion"].as_i64().unwrap_or(1), repo::stx(&s["opName"]), repo::txt(&s["clientId"]), repo::stx(&s["source"]),
                serde_json::to_string(&s["inputs"]).unwrap(), repo::txt(&s["bodySnapshot"]), repo::stx(&s["workspace"]),
                serde_json::to_string(&s["outputs"]).unwrap(), repo::txt(&s["rawOutput"]), s["exitCode"].as_i64(), repo::txt(&s["error"]), s["timeoutMs"].as_i64(), s["timedOut"].as_bool().unwrap_or(false) as i64,
                s["createdAtMs"].as_str().unwrap_or(""), repo::txt(&s["startedAtMs"]), repo::txt(&s["finishedAtMs"]), s["durationMs"].as_i64()]).unwrap();
    }
}

pub async fn run_retry(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let (can, reason) = can_retry_check(&app, &run);
    if !can { return err(StatusCode::CONFLICT, "RETRY_NOT_ALLOWED", reason.unwrap_or_default()); }
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let fail_step = run["steps"].as_array().cloned().unwrap_or_default().iter()
        .filter(|s| s["status"].as_str() == Some("failed") || s["status"].as_str() == Some("timeout"))
        .last().map(|s| s["stepId"].as_str().unwrap_or("").to_string());
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = db(&app, |c| repo::wf_by_id(c, &wid));
    let wf = match wf { Some(w) => w, None => return err(StatusCode::CONFLICT, "RETRY_NOT_ALLOWED", "Workflow 不存在") };
    let job = run["jobId"].as_str().and_then(|jid| db(&app, |c| repo::job_by_id(c, jid)));
    let new_id = match &job {
        Some(j) if j["target"]["kind"].as_str() == Some("workflow") => engine::create_run_for_job(&app, j, "retry"),
        _ => engine::create_virtual_run(&app, "workflow", &wf, &run["inputs"], run["workspace"].as_str().unwrap_or(""), None, "retry"),
    };
    let new_id = match new_id { Some(r) => r, None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "重试创建失败") };
    let fs = fail_step.clone();
    db(&app, |c| {
        c.execute("UPDATE job_runs SET retry_from_run_id=?2, retry_from_step_id=?3 WHERE run_id=?1",
            rusqlite::params![new_id, id, fs.clone().unwrap_or_default()]).unwrap();
        copy_success_steps(c, &id, &new_id, fs.as_deref());
    });
    engine::spawn_run(app.clone(), new_id.clone());
    ok(json!({ "runId": new_id }))
}

pub async fn runs_export(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let f = if b["filters"].is_null() { json!({}) } else { b["filters"].clone() };
    let enums: Vec<(&str, Vec<&str>)> = vec![
        ("status", vec!["waiting", "running", "terminating", "success", "failed", "cancelled", "timeout"]),
        ("triggeredBy", vec!["manual", "schedule", "single_op", "single_workflow", "retry"]),
        ("targetKind", vec!["op", "workflow"]),
        ("jobKind", vec!["persistent", "virtual"]),
        ("timeRange", vec!["last_1h", "last_24h", "last_2d", "last_3d", "last_5d", "last_30d"]),
    ];
    for (k, allowed) in &enums {
        if let Some(v) = f[*k].as_str() {
            if !allowed.contains(&v) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("filters.{} 取值非法: {}", k, v)); }
        }
    }
    if let Some(v) = f["version"].as_str() {
        if !v.chars().all(|ch| ch.is_ascii_digit()) { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("filters.version 须为数字: {}", v)); }
    }
    let dir = b["filePath"].as_str().unwrap_or("");
    if dir.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "filePath 缺失"); }
    let runs = db(&app, |c| repo::list_runs(c));
    let now = now_ms();
    let ranges: HashMap<&str, i64> = HashMap::from([
        ("last_1h", 3600000i64), ("last_24h", 86400000), ("last_2d", 172800000), ("last_3d", 259200000), ("last_5d", 432000000), ("last_30d", 2592000000),
    ]);
    let matched: Vec<&Value> = runs.iter().filter(|r| {
        if let Some(v) = f["status"].as_str() { if r["status"].as_str() != Some(v) { return false; } }
        if let Some(v) = f["targetKind"].as_str() { if r["target"]["kind"].as_str() != Some(v) { return false; } }
        if let Some(v) = f["jobKind"].as_str() { if r["jobKind"].as_str() != Some(v) { return false; } }
        if let Some(v) = f["triggeredBy"].as_str() { if r["triggeredBy"].as_str() != Some(v) { return false; } }
        if let Some(v) = f["workspace"].as_str() { if r["workspace"].as_str() != Some(v) { return false; } }
        if let Some(v) = f["version"].as_str() {
            let jv = r["jobVersion"].as_i64();
            if jv.is_none() || jv.unwrap().to_string() != v { return false; }   // virtual（null）不匹配任何版本
        }
        if let Some(v) = f["timeRange"].as_str() {
            let t = r["startedAtMs"].as_str().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            if t == 0 { return false; }   // waiting 不匹配任何档
            if now - t > *ranges.get(v).unwrap_or(&0) { return false; }
        }
        if let Some(kw) = f["keyword"].as_str() {
            let hay = [r["name"].as_str().unwrap_or(""), r["target"]["name"].as_str().unwrap_or("")].join(" ").to_lowercase();
            if !hay.contains(&kw.to_lowercase()) { return false; }
        }
        true
    }).collect();
    let count = matched.len();
    let mut sheet1: Vec<Vec<String>> = vec![vec!["runId","name","jobId","jobKind","jobVersion","triggeredBy","workspace","status","terminatedBy","startedAtMs","finishedAtMs","durationMs"].iter().map(|s| s.to_string()).collect()];
    let mut sheet2: Vec<Vec<String>> = vec![vec!["recordId","jobId","stepId","activationSeq","retrySeq","opId","opVersion","opName","clientId","status","exitCode","inputs","bodySnapshot","outputs","rawOutput","timedOut","startedAtMs","finishedAtMs","durationMs"].iter().map(|s| s.to_string()).collect()];
    let js = |v: &Value| match v { Value::Null => String::new(), other => other.to_string() };
    for r in &matched {
        sheet1.push(vec![
            js(&r["runId"]), js(&r["name"]), js(&r["jobId"]), js(&r["jobKind"]), js(&r["jobVersion"]), js(&r["triggeredBy"]),
            js(&r["workspace"]), js(&r["status"]), js(&r["terminatedBy"]), js(&r["startedAtMs"]), js(&r["finishedAtMs"]), js(&r["durationMs"]),
        ]);
        for s in r["steps"].as_array().cloned().unwrap_or_default() {
            sheet2.push(vec![
                js(&s["recordId"]), js(&r["jobId"]), js(&s["stepId"]), js(&s["activationSeq"]), js(&s["retrySeq"]),
                js(&s["opId"]), js(&s["opVersion"]), js(&s["opName"]), js(&s["clientId"]), js(&s["status"]), js(&s["exitCode"]),
                serde_json::to_string(&s["inputs"]).unwrap_or_default(), js(&s["bodySnapshot"]),
                serde_json::to_string(&s["outputs"]).unwrap_or_default(), js(&s["rawOutput"]),
                if s["timedOut"].as_bool().unwrap_or(false) { "true".into() } else { "false".into() },
                js(&s["startedAtMs"]), js(&s["finishedAtMs"]), js(&s["durationMs"]),
            ]);
        }
    }
    let detail_count = sheet2.len() - 1;
    let bytes = io::build_xlsx(&sheet1, &sheet2).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e)).unwrap();
    let default_name = format!("job_result-{}-{}.xlsx", now, count);
    let file_name = b["fileName"].as_str().unwrap_or(&default_name).to_string();
    let full = match write_out_file(&app, dir, &file_name, &bytes) {
        Ok(p) => p,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
    };
    ok(json!({ "filePath": full, "count": count, "detailCount": detail_count }))
}

// ==================== 静态文件 ====================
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
#[path = "tests/handlers.rs"]
mod tests;
