// ops 表：OP 定义（最小执行单元）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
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

#[cfg(test)]
#[path = "../tests/repo/op.rs"]
mod tests;
