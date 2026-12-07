// ops 表：OP 定义（最小执行单元）的 CRUD 与行结构
use super::job::jobs_referencing;
use super::utils::{q_map, stx, txt};
use super::DeleteError;
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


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

/// 列表轻型对象：不含正文/工作区；保留列表展示、OP 库与节点绑定所需的 inputs/outputs
pub fn op_summary_json(row: &Row) -> Value {
    let m = q_map(row, &["op_id", "name", "type", "description", "version", "timeout_seconds", "inputs", "outputs", "updated_at_ms"]);
    json!({
        "opId": m["op_id"], "name": m["name"], "type": m["type"], "description": m["description"],
        "version": m["version"], "timeoutSeconds": m["timeout_seconds"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "updatedAtMs": m["updated_at_ms"]
    })
}
pub fn op_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE op_id=?1", params![id], |r| Ok(op_json(r))).ok()
}
pub fn op_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE name=?1", params![name], |r| Ok(op_json(r))).ok()
}
/// 管理列表专用：SQL 只投影列表字段，不读取/解析 content、workspace；保留 inputs/outputs 供 OP 库与节点绑定引用
pub fn list_ops_summary(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare(
        "SELECT op_id,name,type,description,version,timeout_seconds,inputs,outputs,updated_at_ms \
         FROM ops ORDER BY created_at_ms DESC").unwrap();
    st.query_map([], |r| Ok(op_summary_json(r))).unwrap().filter_map(|x| x.ok()).collect()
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

fn workflows_referencing_op(conn: &Connection, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT DISTINCT w.name FROM workflows w \
         JOIN workflow_nodes n ON n.workflow_id=w.workflow_id \
         WHERE n.op_id=?1 ORDER BY w.name")?;
    let rows = st.query_map(params![id], |r| r.get::<_, String>(0))?;
    let names: rusqlite::Result<Vec<String>> = rows.collect();
    names
}

fn reference_desc(workflows: &[String], jobs: &[String]) -> String {
    let mut parts = Vec::new();
    if !workflows.is_empty() {
        parts.push(format!("Workflow「{}」", workflows.join("、")));
    }
    if !jobs.is_empty() {
        parts.push(format!("Job「{}」", jobs.join("、")));
    }
    parts.join("、")
}

/// 删除 OP。被 Workflow 节点或 Job.target 引用时拒绝；引用检查与删除同处 repo，
/// 避免任何调用方绕过 API 层直接删除造成悬挂引用。
pub fn delete_op(conn: &Connection, id: &str) -> Result<(), DeleteError> {
    if op_by_id(conn, id).is_none() {
        return Err(DeleteError::NotFound);
    }
    let workflows = workflows_referencing_op(conn, id).map_err(|e| DeleteError::Db(e.to_string()))?;
    let jobs = jobs_referencing(conn, "op", id).map_err(|e| DeleteError::Db(e.to_string()))?;
    if !workflows.is_empty() || !jobs.is_empty() {
        return Err(DeleteError::Referenced(reference_desc(&workflows, &jobs)));
    }
    conn.execute("DELETE FROM ops WHERE op_id=?1", params![id])
        .map_err(|e| DeleteError::Db(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/repo/op.rs"]
mod tests;
