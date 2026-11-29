// DB 操作层（Repository）：所有 SQL 集中于此；JSON 输出与 API 字段对齐（camelCase）
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Map, Value};

pub fn q_map(row: &Row, cols: &[&str]) -> Map<String, Value> {
    let mut m = Map::new();
    for c in cols {
        let v: Value = match row.get_ref(*c) {
            Ok(rusqlite::types::ValueRef::Null) => Value::Null,
            Ok(rusqlite::types::ValueRef::Integer(i)) => json!(i),
            Ok(rusqlite::types::ValueRef::Real(f)) => json!(f),
            Ok(rusqlite::types::ValueRef::Text(t)) => json!(String::from_utf8_lossy(t).to_string()),
            Ok(rusqlite::types::ValueRef::Blob(b)) => json!(String::from_utf8_lossy(b).to_string()),
            Err(_) => Value::Null,
        };
        m.insert(c.to_string(), v);
    }
    m
}

/// JSON 标量 → TEXT 参数（null → None）
pub fn txt(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}
/// JSON 字符串 → String（null → ""）
pub fn stx(v: &Value) -> String {
    txt(v).unwrap_or_default()
}

// ==================== Client ====================
pub fn client_json(row: &Row) -> Value {
    let m = q_map(row, &["client_id", "name", "description", "type", "command", "args_template", "input_mode", "output_mode", "output_json_path", "exit_code_success", "binary_path", "created_at_ms", "updated_at_ms"]);
    json!({
        "clientId": m["client_id"], "name": m["name"], "description": m["description"],
        "type": m["type"], "command": m["command"], "argsTemplate": m["args_template"],
        "inputMode": m["input_mode"], "outputMode": m["output_mode"], "outputJsonPath": m["output_json_path"],
        "exitCodeSuccess": m["exit_code_success"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "binaryPath": m["binary_path"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}

pub fn client_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM clients WHERE client_id=?1", params![id], |r| Ok(client_json(r))).ok()
}
pub fn client_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM clients WHERE name=?1", params![name], |r| Ok(client_json(r))).ok()
}
pub fn client_exists_name(conn: &Connection, name: &str) -> bool {
    conn.query_row("SELECT 1 FROM clients WHERE name=?1", params![name], |_| Ok(())).is_ok()
}
pub fn list_clients(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM clients ORDER BY created_at_ms DESC").unwrap();
    let rows: Vec<Value> = st.query_map([], |r| Ok(client_json(r))).unwrap().filter_map(|x| x.ok()).collect();
    rows
}

pub fn insert_client(conn: &Connection, c: &Value, id: &str, now: &str) {
    let exit_codes = if c["exitCodeSuccess"].is_array() { serde_json::to_string(&c["exitCodeSuccess"]).unwrap() } else { "[0]".to_string() };
    conn.execute(
        "INSERT INTO clients(client_id,name,description,type,command,args_template,input_mode,output_mode,output_json_path,exit_code_success,binary_path,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![id, stx(&c["name"]), txt(&c["description"]), stx(&c["type"]), txt(&c["command"]), txt(&c["argsTemplate"]),
                txt(&c["inputMode"]), txt(&c["outputMode"]), txt(&c["outputJsonPath"]),
                exit_codes, txt(&c["binaryPath"]), now, now],
    ).unwrap();
}

// ==================== OP ====================
pub fn op_json(row: &Row) -> Value {
    let m = q_map(row, &["op_id", "name", "type", "description", "content", "workspace", "timeout_seconds", "interactive", "version", "inputs", "outputs", "created_at_ms", "updated_at_ms"]);
    json!({
        "opId": m["op_id"], "name": m["name"], "type": m["type"], "description": m["description"],
        "content": m["content"], "workspace": m["workspace"], "timeoutSeconds": m["timeout_seconds"], "interactive": m["interactive"],
        "version": m["version"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}
pub fn op_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE op_id=?1", params![id], |r| Ok(op_json(r))).ok()
}
pub fn op_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE name=?1", params![name], |r| Ok(op_json(r))).ok()
}
pub fn list_ops(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM ops ORDER BY created_at_ms DESC").unwrap();
    st.query_map([], |r| Ok(op_json(r))).unwrap().filter_map(|x| x.ok()).collect()
}
pub fn insert_op(conn: &Connection, o: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO ops(op_id,name,type,description,content,workspace,timeout_seconds,interactive,version,inputs,outputs,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![id, stx(&o["name"]), stx(&o["type"]), txt(&o["description"]), stx(&o["content"]), stx(&o["workspace"]),
                o["timeoutSeconds"].as_i64().unwrap_or(60), o["interactive"].as_i64().unwrap_or(0), version,
                serde_json::to_string(&o["inputs"]).unwrap(), serde_json::to_string(&o["outputs"]).unwrap(), now, now],
    ).unwrap();
}

// ==================== Workflow / nodes ====================
pub fn node_json(row: &Row) -> Value {
    let m = q_map(row, &["workflow_node_id", "label", "kind", "op_id", "op_version", "client_id", "bindings", "retry", "position_x", "position_y"]);
    let mut v = json!({
        "workflowNodeId": m["workflow_node_id"], "label": m["label"], "kind": m["kind"],
    });
    if let Some(x) = m["position_x"].as_f64() {
        v["position"] = json!({"x": x, "y": m["position_y"].as_f64().unwrap_or(0.0)});
    }
    let op_id = m["op_id"].as_str().map(|s| s.to_string());
    if let Some(oid) = op_id {
        if !oid.is_empty() {
            v["opId"] = json!(oid);
            v["opVersion"] = m["op_version"].clone();
            v["clientId"] = m["client_id"].clone();
            v["bindings"] = m["bindings"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({}));
            v["retry"] = m["retry"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
        }
    }
    v
}

pub fn workflow_json(conn: &Connection, row: &Row, with_nodes: bool) -> Value {
    let m = q_map(row, &["workflow_id", "name", "description", "workspace", "version", "inputs", "outputs", "edges", "created_at_ms", "updated_at_ms"]);
    let wid = m["workflow_id"].as_str().unwrap_or("").to_string();
    let nodes: Vec<Value> = if with_nodes {
        let mut st = conn.prepare("SELECT * FROM workflow_nodes WHERE workflow_id=?1 ORDER BY rowid").unwrap();
        st.query_map(params![wid], |r| Ok(node_json(r))).unwrap().filter_map(|x| x.ok()).collect()
    } else { vec![] };
    let wf = json!({
        "workflowId": m["workflow_id"], "name": m["name"], "description": m["description"], "workspace": m["workspace"], "version": m["version"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "nodes": nodes,
        "edges": m["edges"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    wf
}

pub fn wf_by_id(conn: &Connection, id: &str) -> Option<Value> {
    let wf = conn.query_row("SELECT * FROM workflows WHERE workflow_id=?1", params![id], |r| Ok(workflow_json(conn, r, false))).ok()?;
    let full = conn.query_row("SELECT * FROM workflows WHERE workflow_id=?1", params![id], |r| Ok(workflow_json(conn, r, true))).ok()?;
    let mut v = wf;
    v["nodes"] = full["nodes"].clone();
    v["needsUpdate"] = json!(wf_needs_update(conn, &v));
    Some(v)
}
pub fn wf_by_name(conn: &Connection, name: &str) -> Option<Value> {
    let id: String = conn.query_row("SELECT workflow_id FROM workflows WHERE name=?1", params![name], |r| r.get(0)).ok()?;
    wf_by_id(conn, &id)
}
pub fn list_workflows(conn: &Connection) -> Vec<Value> {
    let ids: Vec<String> = {
        let mut st = conn.prepare("SELECT workflow_id FROM workflows ORDER BY created_at_ms DESC").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    ids.iter().filter_map(|id| wf_by_id(conn, id)).collect()
}
pub fn node_count(conn: &Connection, wid: &str) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM workflow_nodes WHERE workflow_id=?1 AND kind='op'", params![wid], |r| r.get(0)).unwrap_or(0)
}

/// crud-03 3.3.10：动态计算 needsUpdate（落后/超前/悬挂引用）
pub fn wf_needs_update(conn: &Connection, wf: &Value) -> bool {
    !outdated_nodes(conn, wf).is_empty()
}
pub fn outdated_nodes(conn: &Connection, wf: &Value) -> Vec<String> {
    let mut outs = Vec::new();
    if let Some(nodes) = wf["nodes"].as_array() {
        for n in nodes {
            if n["kind"].as_str() != Some("op") { continue; }
            let op_id = n["opId"].as_str().unwrap_or("");
            let node_ver = n["opVersion"].as_i64().unwrap_or(-1);
            match op_by_id(conn, op_id) {
                Some(op) => { if op["version"].as_i64().unwrap_or(-2) != node_ver { outs.push(n["workflowNodeId"].as_str().unwrap_or("").to_string()); } }
                None => outs.push(n["workflowNodeId"].as_str().unwrap_or("").to_string()),
            }
        }
    }
    outs
}

pub fn insert_workflow(conn: &Connection, wf: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO workflows(workflow_id,name,description,workspace,version,inputs,outputs,edges,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![id, stx(&wf["name"]), txt(&wf["description"]), stx(&wf["workspace"]), version,
                serde_json::to_string(&wf["inputs"]).unwrap(), serde_json::to_string(&wf["outputs"]).unwrap(),
                serde_json::to_string(&wf["edges"]).unwrap(), now, now],
    ).unwrap();
    for (i, n) in wf["nodes"].as_array().unwrap_or(&vec![]).iter().enumerate() {
        insert_node(conn, id, n, i, now);
    }
}
pub fn insert_node(conn: &Connection, wid: &str, n: &Value, idx: usize, now: &str) {
    let (px, py) = match (n["position"]["x"].as_f64(), n["position"]["y"].as_f64()) {
        (Some(x), Some(y)) => (Some(x), Some(y)),
        _ => (Some(40.0 + (idx % 6) as f64 * 180.0), Some(40.0 + (idx / 6) as f64 * 140.0)),   // 导入缺坐标 → 默认排布
    };
    let bindings = if n["bindings"].is_null() { None } else { Some(serde_json::to_string(&n["bindings"]).unwrap()) };
    let retry = if n["retry"].is_null() { None } else { Some(serde_json::to_string(&n["retry"]).unwrap()) };
    let op_id = n["opId"].as_str().unwrap_or("");
    let node_id = n["workflowNodeId"].as_str().unwrap_or(&uuid32()).to_string();
    conn.execute(
        "INSERT INTO workflow_nodes(workflow_node_id,label,workflow_id,kind,op_id,op_version,client_id,bindings,retry,position_x,position_y)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![node_id, stx(&n["label"]), wid, stx(&n["kind"]),
                if op_id.is_empty() { None } else { Some(op_id.to_string()) },
                n["opVersion"].as_i64(), txt(&n["clientId"]), bindings, retry, px, py],
    ).unwrap();
    let _ = now;
}

// ==================== Job ====================
pub fn job_json(conn: &Connection, row: &Row) -> Value {
    let m = q_map(row, &["job_id", "name", "description", "kind", "version", "target", "workspace", "inputs", "trigger", "concurrency", "enabled", "created_at_ms", "updated_at_ms"]);
    let mut v = json!({
        "jobId": m["job_id"], "name": m["name"], "description": m["description"], "kind": m["kind"], "version": m["version"],
        "target": m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "workspace": m["workspace"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({})),
        "trigger": m["trigger"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "concurrency": m["concurrency"], "enabled": m["enabled"].as_i64().unwrap_or(0) == 1,
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    v["needsUpdate"] = json!(job_needs_update(conn, &v));
    v
}
pub fn job_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM jobs WHERE job_id=?1", params![id], |r| Ok(job_json(conn, r))).ok()
}
pub fn job_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM jobs WHERE name=?1", params![name], |r| Ok(job_json(conn, r))).ok()
}
pub fn list_jobs(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM jobs ORDER BY created_at_ms DESC").unwrap();
    st.query_map([], |r| Ok(job_json(conn, r))).unwrap().filter_map(|x| x.ok()).collect()
}
pub fn insert_job(conn: &Connection, j: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO jobs(job_id,name,description,kind,version,target,workspace,inputs,trigger,concurrency,enabled,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,'persistent',?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![id, stx(&j["name"]), txt(&j["description"]), version,
                serde_json::to_string(&j["target"]).unwrap(), stx(&j["workspace"]),
                serde_json::to_string(&j["inputs"]).unwrap(), serde_json::to_string(&j["trigger"]).unwrap(),
                stx(&j["concurrency"]), j["enabled"].as_bool().unwrap_or(true) as i64, now, now],
    ).unwrap();
}

/// crud-04 3.4.12：Job.needsUpdate 动态计算
pub fn job_needs_update(conn: &Connection, job: &Value) -> bool {
    let t = &job["target"];
    if t["kind"].as_str() == Some("op") {
        let op_id = t["opId"].as_str().unwrap_or("");
        match op_by_id(conn, op_id) {
            Some(op) => op["version"].as_i64().unwrap_or(-2) != t["opVersion"].as_i64().unwrap_or(-1),
            None => true,
        }
    } else {
        let wid = t["workflowId"].as_str().unwrap_or("");
        match wf_by_id(conn, wid) {
            Some(wf) => wf["version"].as_i64().unwrap_or(-2) != t["workflowVersion"].as_i64().unwrap_or(-1) || wf["needsUpdate"].as_bool().unwrap_or(false),
            None => true,
        }
    }
}

// ==================== Run / steps ====================
pub fn step_json(row: &Row) -> Value {
    let m = q_map(row, &["record_id", "run_id", "step_id", "activation_seq", "retry_seq", "op_id", "op_version", "op_name", "client_id", "source", "status", "inputs", "body_snapshot", "workspace", "outputs", "raw_output", "exit_code", "error", "timeout_ms", "timed_out", "not_before_ms", "created_at_ms", "started_at_ms", "finished_at_ms", "duration_ms"]);
    json!({
        "recordId": m["record_id"], "runId": m["run_id"], "stepId": m["step_id"],
        "activationSeq": m["activation_seq"], "retrySeq": m["retry_seq"],
        "opId": m["op_id"], "opVersion": m["op_version"], "opName": m["op_name"], "clientId": m["client_id"],
        "source": m["source"], "status": m["status"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({})),
        "bodySnapshot": m["body_snapshot"], "workspace": m["workspace"],
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "rawOutput": m["raw_output"], "exitCode": m["exit_code"], "error": m["error"],
        "timeoutMs": m["timeout_ms"], "timedOut": m["timed_out"].as_i64().unwrap_or(0) == 1,
        "notBeforeMs": m["not_before_ms"], "createdAtMs": m["created_at_ms"],
        "startedAtMs": m["started_at_ms"], "finishedAtMs": m["finished_at_ms"], "durationMs": m["duration_ms"]
    })
}
pub fn run_steps(conn: &Connection, run_id: &str) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM step_records WHERE run_id=?1 ORDER BY created_at_ms, activation_seq, retry_seq").unwrap();
    st.query_map(params![run_id], |r| Ok(step_json(r))).unwrap().filter_map(|x| x.ok()).collect()
}
pub fn run_json(conn: &Connection, row: &Row, with_steps: bool, with_result: bool) -> Value {
    let m = q_map(row, &["run_id", "job_id", "job_kind", "job_version", "triggered_by", "target_kind", "target_id", "target_version", "target_name", "name", "inputs", "workspace", "status", "terminated_by", "timeout_step_id", "timeout_op_name", "retry_from_run_id", "retry_from_step_id", "started_at_ms", "finished_at_ms", "duration_ms", "created_at_ms", "updated_at_ms"]);
    let run_id = m["run_id"].as_str().unwrap_or("").to_string();
    let steps = if with_steps { run_steps(conn, &run_id) } else { vec![] };
    let target = if m["target_kind"].as_str() == Some("op") {
        json!({"kind":"op","opId":m["target_id"],"opVersion":m["target_version"],"workflowId":Value::Null,"workflowVersion":Value::Null,"name":m["target_name"]})
    } else {
        json!({"kind":"workflow","opId":Value::Null,"opVersion":Value::Null,"workflowId":m["target_id"],"workflowVersion":m["target_version"],"name":m["target_name"]})
    };
    let mut v = json!({
        "runId": m["run_id"], "name": m["name"], "jobId": m["job_id"], "jobKind": m["job_kind"], "jobVersion": m["job_version"],
        "triggeredBy": m["triggered_by"], "target": target,
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({})),
        "workspace": m["workspace"], "status": m["status"], "terminatedBy": m["terminated_by"],
        "timeoutStepId": m["timeout_step_id"], "timeoutOpName": m["timeout_op_name"],
        "steps": steps,
        "retryFromRunId": m["retry_from_run_id"], "retryFromStepId": m["retry_from_step_id"],
        "startedAtMs": m["started_at_ms"], "finishedAtMs": m["finished_at_ms"], "durationMs": m["duration_ms"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    if with_result {
        v["result"] = run_result(&v);
    }
    v
}
pub fn run_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM job_runs WHERE run_id=?1", params![id], |r| Ok(run_json(conn, r, true, true))).ok()
}
pub fn list_runs(conn: &Connection) -> Vec<Value> {
    let ids: Vec<String> = {
        let mut st = conn.prepare("SELECT run_id FROM job_runs ORDER BY COALESCE(started_at_ms, created_at_ms) DESC").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().filter_map(|x| x.ok()).collect()
    };
    ids.iter().filter_map(|id| run_by_id(conn, id)).collect()
}

/// M3：RunResult —— 不落库，详情按 steps 聚合（末条）
pub fn run_result(run: &Value) -> Value {
    let steps = run["steps"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() { return Value::Null; }
    let last = steps.last().unwrap();
    let mut res = json!({ "outputs": last["outputs"].clone() });
    if run["target"]["kind"].as_str() == Some("op") {
        res["rawOutput"] = last["rawOutput"].clone();
        res["error"] = last["error"].clone();
        res["exitCode"] = last["exitCode"].clone();
        res["timedOut"] = last["timedOut"].clone();
    }
    res["durationMs"] = last["durationMs"].clone();
    res
}

pub fn count_runs_status(conn: &Connection, statuses: &[&str]) -> i64 {
    let placeholders: Vec<String> = statuses.iter().map(|_| "?".to_string()).collect();
    let sql = format!("SELECT COUNT(*) FROM job_runs WHERE status IN ({})", placeholders.join(","));
    conn.query_row(&sql, rusqlite::params_from_iter(statuses.iter().copied()), |r| r.get(0)).unwrap_or(0)
}
pub fn job_has_active(conn: &Connection, job_id: &str) -> bool {
    conn.query_row("SELECT 1 FROM job_runs WHERE job_id=?1 AND status IN ('waiting','running','terminating') LIMIT 1",
        params![job_id], |_| Ok(())).is_ok()
}

pub fn insert_step(conn: &Connection, run_id: &str, step_id: &str, activation: i64, retry: i64,
                   op: &Value, node: Option<&Value>, client_id: Option<&str>, source: &str,
                   inputs: &Value, workspace: &str, status: &str, created: &str) -> String {
    let record_id = uuid32();
    let body = op["content"].as_str().unwrap_or("");
    let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,timeout_ms,timed_out,created_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,0,?16)",
        params![record_id, run_id, step_id, activation, retry, stx(&op["opId"]), op["version"].as_i64().unwrap_or(1),
                stx(&op["name"]), client_id, source, status, serde_json::to_string(inputs).unwrap(), body, workspace, timeout_ms, created],
    ).unwrap();
    let _ = node;
    record_id
}

pub fn update_step_status(conn: &Connection, record_id: &str, status: &str, started: Option<i64>, finished: Option<i64>) {
    match (started, finished) {
        (Some(s), _) => { conn.execute("UPDATE step_records SET status=?2, started_at_ms=?3 WHERE record_id=?1", params![record_id, status, s.to_string()]).unwrap(); }
        (None, Some(f)) => { conn.execute("UPDATE step_records SET status=?2, finished_at_ms=?3 WHERE record_id=?1", params![record_id, status, f.to_string()]).unwrap(); }
        _ => { conn.execute("UPDATE step_records SET status=?2 WHERE record_id=?1", params![record_id, status]).unwrap(); }
    }
}

pub fn finish_step(conn: &Connection, record_id: &str, status: &str, outputs: &Value, raw: &str, exit_code: Option<i64>, error: Option<&str>, timed_out: bool, started: i64, duration: i64) {
    let finished = now_ms();
    conn.execute(
        "UPDATE step_records SET status=?2, outputs=?3, raw_output=?4, exit_code=?5, error=?6, timed_out=?7, finished_at_ms=?8, duration_ms=?9 WHERE record_id=?1",
        params![record_id, status, serde_json::to_string(outputs).unwrap(), raw, exit_code, error, timed_out as i64, finished.to_string(), duration],
    ).unwrap();
}

/// 终态化 Run（status / terminated_by / finished / duration / updated）
pub fn finalize_run(conn: &Connection, run_id: &str, status: &str, terminated_by: Option<&str>,
                    timeout_step: Option<&str>, timeout_op: Option<&str>) {
    let finished = now_ms();
    let started: Option<String> = conn.query_row("SELECT started_at_ms FROM job_runs WHERE run_id=?1", params![run_id], |r| r.get(0)).ok();
    let duration: Option<i64> = started.as_ref().and_then(|s| s.parse::<i64>().ok()).map(|s| finished - s);
    conn.execute(
        "UPDATE job_runs SET status=?2, terminated_by=?3, timeout_step_id=?4, timeout_op_name=?5, finished_at_ms=?6, duration_ms=?7, updated_at_ms=?8 WHERE run_id=?1",
        params![run_id, status, terminated_by, timeout_step, timeout_op, finished.to_string(), duration, finished.to_string()],
    ).unwrap();
    // 终态化时把仍在 waiting 的步骤置 cancelled（停止后续调度）
    conn.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![run_id]).unwrap();
}

pub fn touch_run(conn: &Connection, run_id: &str) {
    conn.execute("UPDATE job_runs SET updated_at_ms=?2 WHERE run_id=?1", params![run_id, now_ms().to_string()]).unwrap();
}

/// run 状态翻转 waiting→running。必须与首个 step 落库同批次调用（running ⇒ step 已存在），
/// 使 terminate 处理器始终能看到待收敛步骤；WHERE status='waiting' 保证终态/terminating 不被覆盖
/// （竞态防护：handler 先瞬时 finalize 的场景，引擎侧翻转不得复活该 run）。
pub fn flip_run_running(conn: &Connection, run_id: &str, now: &str) {
    conn.execute(
        "UPDATE job_runs SET status='running', started_at_ms=?2, updated_at_ms=?2 WHERE run_id=?1 AND status='waiting'",
        params![run_id, now],
    ).unwrap();
}

// ==================== workspaces（D6：job_runs.workspace 去重 + 最近使用倒序） ====================
pub fn workspaces(conn: &Connection, limit: i64, keyword: Option<&str>) -> Vec<String> {
    let mut st = conn.prepare("SELECT workspace, MAX(CAST(created_at_ms AS INTEGER)) AS last FROM job_runs WHERE workspace<>'' GROUP BY workspace ORDER BY last DESC").unwrap();
    let rows: Vec<(String, i64)> = st.query_map([], |r| {
        Ok((r.get::<_, String>(0).unwrap_or_default(), r.get::<_, i64>(1).unwrap_or(0)))
    }).unwrap().filter_map(|x| x.ok()).collect();
    rows.into_iter()
        .filter(|(w, _)| keyword.map(|k| w.contains(k)).unwrap_or(true))
        .take(limit.max(0) as usize)
        .map(|(w, _)| w)
        .collect()
}

// ==================== 存量库迁移 ====================
/// 存量库补列：缺列则 ALTER TABLE ADD COLUMN（新库由 schema.sql 直接建出；重复调用幂等）
pub fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) {
    let mut st = conn.prepare(&format!("PRAGMA table_info({})", table)).unwrap();
    let exists = st.query_map([], |r| r.get::<_, String>(1)).unwrap()
        .filter_map(|x| x.ok()).any(|name| name == column);
    drop(st);
    if !exists {
        conn.execute(&format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, ddl), params![]).unwrap();
    }
}

#[cfg(test)]
#[path = "tests/repo.rs"]
mod tests;
