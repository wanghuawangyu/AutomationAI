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

pub async fn workflows_list(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_page_query(&q, 10) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = match repo::WorkflowFilter::from_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let sort = match repo::parse_workflow_sort(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_workflows_page(c, &filter, &sort, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("workflows_list 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Workflow 列表查询失败")
        }
    }
}

pub async fn workflows_options(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_options_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let filter = match repo::WorkflowFilter::from_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    match db(&app, |c| repo::list_workflows_options(c, &filter, pq.page_size, offset)) {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("workflows_options 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Workflow options 查询失败")
        }
    }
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

fn nodes_limit_error(app: &App, count: usize) -> Option<Resp> {
    let limit = app.settings_snapshot().workflow_max_nodes().max(0) as usize;
    if count > limit {
        Some(err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", format!("Workflow 节点数 {} 超过上限 {}", count, limit)))
    } else {
        None
    }
}

pub async fn workflows_create(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    if let Some(e) = name_errs(b["name"].as_str()).first() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e.clone()); }
    let nodes = b["nodes"].as_array().cloned().unwrap_or_default();
    if let Some(r) = nodes_limit_error(&app, nodes.len()) { return r; }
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
    let auto_layout = app.settings_snapshot().workflow_auto_layout();
    let created = db(&app, |c| {
        let dup: bool = c.query_row("SELECT 1 FROM workflows WHERE name=?1", params![b["name"].as_str().unwrap_or("")], |_| Ok(())).is_ok();
        if dup { return Err("WORKFLOW_NAME_EXISTS".to_string()); }
        repo::insert_workflow(c, &b, &id, 1, &now, auto_layout);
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
    let node_count = inner["nodes"].as_array().map(|a| a.len()).unwrap_or(0);
    if let Some(r) = nodes_limit_error(&app, node_count) { return r; }
    let auto_layout = app.settings_snapshot().workflow_auto_layout();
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
            repo::insert_node(c, &id, n, i, &now_str(), auto_layout);
        }
        Ok(())
    });
    match upd {
        Err(code) => err(StatusCode::CONFLICT, &code, format!("Workflow 名称已存在: {}", inner["name"].as_str().unwrap_or(""))),
        Ok(()) => match db(&app, |c| repo::wf_by_id(c, &id)) { Some(v) => ok(v), None => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "更新失败") },
    }
}

pub async fn workflow_delete(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::delete_workflow(c, &id)) {
        Err(repo::DeleteError::NotFound) => err(StatusCode::NOT_FOUND, "WORKFLOW_NOT_FOUND", "Workflow 不存在"),
        Err(repo::DeleteError::Referenced(refs)) => err(StatusCode::CONFLICT, "WORKFLOW_REFERENCED", format!("Workflow 正被 {} 引用，不能删除；请先解除引用，或仅修改 Workflow 定义", refs)),
        Err(repo::DeleteError::Db(e)) => err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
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
        None => return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"),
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
    if let Some(r) = nodes_limit_error(&app, wf_y["nodes"].as_array().map(|a| a.len()).unwrap_or(0)) { return r; }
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
    let auto_layout = app.settings_snapshot().workflow_auto_layout();
    db(&app, |c| repo::insert_workflow(c, &wf, &id, version, &now, auto_layout));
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

#[cfg(test)]
#[path = "../tests/api/workflow.rs"]
mod tests;
