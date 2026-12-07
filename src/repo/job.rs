// jobs 表：Job 定义（执行载体）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
use super::workflow::wf_needs_update_light;
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


fn job_base_json(conn: &Connection, row: &Row, with_inputs: bool) -> Value {
    let m = q_map(row, &["job_id", "name", "description", "kind", "version", "target", "workspace", "inputs", "trigger", "concurrency", "enabled", "created_at_ms", "updated_at_ms"]);
    let target = m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
    let mut v = json!({
        "jobId": m["job_id"], "name": m["name"], "description": m["description"], "kind": m["kind"], "version": m["version"],
        "target": target,
        "targetName": job_target_name(conn, &m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null)),
        "workspace": m["workspace"],
        "trigger": m["trigger"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "concurrency": m["concurrency"], "enabled": m["enabled"].as_i64().unwrap_or(0) == 1,
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    if with_inputs {
        v["inputs"] = m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({}));
    }
    v["needsUpdate"] = json!(job_needs_update(conn, &v));
    v
}

pub fn job_json(conn: &Connection, row: &Row) -> Value {
    job_base_json(conn, row, true)
}

/// 管理列表专用：不返回 inputs；其余字段与详情一致
pub fn job_summary_json(conn: &Connection, row: &Row) -> Value {
    job_base_json(conn, row, false)
}

fn job_target_name(conn: &Connection, target: &Value) -> String {
    let kind = target["kind"].as_str().unwrap_or("");
    let name: Option<String> = match kind {
        "op" => conn.query_row("SELECT name FROM ops WHERE op_id=?1", params![target["opId"].as_str().unwrap_or("")], |r| r.get(0)).ok(),
        "workflow" => conn.query_row("SELECT name FROM workflows WHERE workflow_id=?1", params![target["workflowId"].as_str().unwrap_or("")], |r| r.get(0)).ok(),
        _ => None,
    };
    name.unwrap_or_else(|| "(已删除)".to_string())
}

/// 返回 target 指向指定对象的 Job 名称（按名称排序）。
/// Job.target 是 JSON 逻辑引用，没有数据库外键，删除前必须统一走这里检查。
pub fn jobs_referencing(conn: &Connection, kind: &str, id: &str) -> rusqlite::Result<Vec<String>> {
    let id_key = match kind {
        "op" => "opId",
        "workflow" => "workflowId",
        _ => return Ok(Vec::new()),
    };
    let mut st = conn.prepare("SELECT name,target FROM jobs ORDER BY name")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut names = Vec::new();
    for (name, target_text) in rows.flatten() {
        let target = match serde_json::from_str::<Value>(&target_text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if target["kind"].as_str() == Some(kind) && target[id_key].as_str() == Some(id) {
            names.push(name);
        }
    }
    Ok(names)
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

/// 管理列表专用：不读取/解析 inputs
pub fn list_jobs_summary(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare(
        "SELECT job_id,name,description,kind,version,target,workspace,trigger,concurrency,enabled,created_at_ms,updated_at_ms \
         FROM jobs ORDER BY created_at_ms DESC").unwrap();
    st.query_map([], |r| Ok(job_summary_json(conn, r))).unwrap().filter_map(|x| x.ok()).collect()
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

/// crud-04 3.4.12：Job.needsUpdate 动态计算（轻量：不加载 OP 正文/Workflow 节点）
pub fn job_needs_update(conn: &Connection, job: &Value) -> bool {
    let t = &job["target"];
    if t["kind"].as_str() == Some("op") {
        let op_id = t["opId"].as_str().unwrap_or("");
        match conn.query_row("SELECT version FROM ops WHERE op_id=?1", params![op_id], |r| r.get::<_, i64>(0)) {
            Ok(ver) => ver != t["opVersion"].as_i64().unwrap_or(-1),
            Err(_) => true,
        }
    } else {
        let wid = t["workflowId"].as_str().unwrap_or("");
        match conn.query_row("SELECT version FROM workflows WHERE workflow_id=?1", params![wid], |r| r.get::<_, i64>(0)) {
            Ok(ver) => ver != t["workflowVersion"].as_i64().unwrap_or(-1) || wf_needs_update_light(conn, wid),
            Err(_) => true,
        }
    }
}

#[cfg(test)]
#[path = "../tests/repo/job.rs"]
mod tests;
