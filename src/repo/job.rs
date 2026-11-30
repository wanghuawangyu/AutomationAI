// jobs 表：Job 定义（执行载体）的 CRUD 与行结构
use super::op::op_by_id;
use super::utils::{q_map, stx, txt};
use super::workflow::wf_by_id;
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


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

#[cfg(test)]
#[path = "../tests/repo/job.rs"]
mod tests;
