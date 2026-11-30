// workflows / workflow_nodes 表：Workflow DAG 与节点定义
use super::op::op_by_id;
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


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

#[cfg(test)]
#[path = "../tests/repo/workflow.rs"]
mod tests;
