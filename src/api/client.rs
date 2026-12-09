use super::paging::{page_json, parse_options_query, parse_page_query};
use super::utils::*;
use super::Resp;
use crate::io;
use crate::repo;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

pub async fn clients_list(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_page_query(&q, 10) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = repo::ClientFilter::from_query(&q);
    let sort = match repo::parse_client_sort(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_clients_page(c, &filter, &sort, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("clients_list 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Client 列表查询失败")
        }
    }
}

pub async fn clients_options(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_options_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = repo::ClientFilter::from_query(&q);
    match db(&app, |c| repo::list_clients_options(c, &filter, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("clients_options 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Client options 查询失败")
        }
    }
}

fn validate_client_body(b: &Value) -> Result<(), String> {
    let t = b["type"].as_str().unwrap_or("");
    if !valid_type(t) { return Err(format!("type 非法: {}", t)); }
    if t == "prompt" && b["command"].as_str().unwrap_or("").is_empty() { return Err("type=prompt 时必须提供 command".into()); }
    if t != "prompt" && b["binaryPath"].as_str().unwrap_or("").is_empty() { return Err("type=bash/python/powershell 时必须提供 binaryPath".into()); }
    // clientEnv：省略/null 视为不配置；给出时必须是数组，元素 `{"name":"KEY","value":"VALUE","description":"说明（可空）"}`
    if !b["clientEnv"].is_null() {
        let arr = match b["clientEnv"].as_array() {
            Some(a) => a,
            None => return Err("clientEnv 必须是数组（元素 {name, value, description}）".into()),
        };
        let mut seen = std::collections::HashSet::new();
        for (i, e) in arr.iter().enumerate() {
            let name = match e.get("name").and_then(|v| v.as_str()) {
                Some(s) => s.trim(),
                None => return Err(format!("clientEnv[{}] 缺少字符串字段 name", i)),
            };
            if name.is_empty() { return Err(format!("clientEnv[{}] 的环境变量名不能为空", i)); }
            if name.contains('=') { return Err(format!("clientEnv[{}] 的环境变量名不能包含 '=': {}", i, name)); }
            match e.get("value") {
                Some(v) if v.is_string() => {}
                Some(_) => return Err(format!("clientEnv[{}] 的 value 必须是字符串: {}", i, name)),
                None => return Err(format!("clientEnv[{}] 缺少字段 value: {}", i, name)),
            }
            // description（变量说明）可省略 / null / 字符串，其他类型拒绝
            match e.get("description") {
                None => {}
                Some(v) if v.is_string() || v.is_null() => {}
                Some(_) => return Err(format!("clientEnv[{}] 的 description 必须是字符串: {}", i, name)),
            }
            if !seen.insert(name.to_string()) {
                return Err(format!("clientEnv 中环境变量名重复: {}", name));
            }
        }
    }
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
        c.execute("UPDATE clients SET name=?2, description=?3, type=?4, command=?5, args_template=?6, input_mode=?7, output_mode=?8, output_json_path=?9, exit_code_success=?10, binary_path=?11, client_env=?12, updated_at_ms=?13 WHERE client_id=?1",
            rusqlite::params![id, repo::stx(&b["name"]), repo::txt(&b["description"]), repo::stx(&b["type"]), repo::txt(&b["command"]), repo::txt(&b["argsTemplate"]), repo::txt(&b["inputMode"]), repo::txt(&b["outputMode"]), repo::txt(&b["outputJsonPath"]),
                exit_codes, repo::txt(&b["binaryPath"]), repo::env_text(&b["clientEnv"]), now_str()]).unwrap();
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

/// 测试命令：以界面上的实时配置为准。请求体可选，给了就用其中的字段覆盖库中快照
/// （name 不参与覆盖），因此「新增但尚未保存」的环境变量也能被测试感知。
pub async fn client_test(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>, body: Option<Json<Value>>) -> Resp {
    let stored = match db(&app, |c| repo::client_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "CLIENT_NOT_FOUND", "Client 不存在") };
    let mut client = stored;
    if let Some(Json(b)) = body {
        if let Some(o) = client.as_object_mut() {
            for k in ["type", "command", "argsTemplate", "inputMode", "outputMode", "outputJsonPath", "exitCodeSuccess", "binaryPath", "clientEnv"] {
                if let Some(v) = b.get(k) {
                    if !v.is_null() { o.insert(k.to_string(), v.clone()); }
                }
            }
        }
        if let Err(e) = validate_client_body(&client) {
            return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e);
        }
    }
    let content = match client["type"].as_str() {
        Some("bash") => "echo executor-test-ok".to_string(),
        Some("python") => "print(\"executor-test-ok\")".to_string(),
        Some("powershell") => "Write-Output \"executor-test-ok\"".to_string(),
        _ => "仅返回固定文本，不执行外部操作".to_string(),
    };
    let op = json!({"opId":"test","name":"client-test","content":content,"timeoutSeconds":15});
    let ws = app.run_dir.join("tmp-client-test");
    let started = now_ms();
    let ids = crate::executor::ExecIds { run_id: "client-test", step_id: "test", activation: 1, retry: 1 };
    let out = crate::executor::execute(&client, &op, &json!({}), &ws, 15000, &ids).await;
    // Client 测试不再落库，使用完立即清理本次结果目录
    crate::executor::cleanup_result_dir(&ids);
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
    // Client 级环境变量：非空数组才导出（空数组等同于未配置，保持 YAML 简洁）
    if c["clientEnv"].as_array().map(|a| !a.is_empty()).unwrap_or(false) {
        m.insert("clientEnv".into(), c["clientEnv"].clone());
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

#[cfg(test)]
#[path = "../tests/api/client.rs"]
mod tests;
