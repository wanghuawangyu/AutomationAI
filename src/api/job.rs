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

pub async fn jobs_list(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_page_query(&q, 10) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = match repo::JobFilter::from_query(&q, false) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let sort = match repo::parse_job_sort(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_jobs_page(c, &filter, &sort, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("jobs_list 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Job 列表查询失败")
        }
    }
}

pub async fn jobs_options(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_options_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = match repo::JobFilter::from_query(&q, true) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_jobs_options(c, &filter, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("jobs_options 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Job options 查询失败")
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
        if engine::validate_cron(cron).is_err() {
            return Err((StatusCode::BAD_REQUEST, "CRON_INVALID".into(), format!("cron 表达式非法: {}", cron)));
        }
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
        None => {
            if waiting_full(&app) { err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限") }
            else { err(StatusCode::NOT_FOUND, "JOB_NOT_FOUND", "Job 不存在") }
        }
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
    let target;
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
                match crate::api::workflow::workflow_import(State(app.clone()), Json(json!({"zip": sub_b64}))).await {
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
                op_yamls.insert(op["name"].as_str().unwrap_or("").to_string(), op_yaml_text(&op));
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

fn op_yaml_text(op: &Value) -> String {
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
                if !op_yamls.contains_key(&nm) { op_yamls.insert(nm.clone(), op_yaml_text(&op)); }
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

#[cfg(test)]
#[path = "../tests/api/job.rs"]
mod tests;
