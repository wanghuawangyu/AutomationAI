// job_runs / step_records 表：运行实例与步骤记录的读写与状态推进
use super::utils::{q_map, stx};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


pub fn step_json(row: &Row) -> Value {
    let m = q_map(row, &["record_id", "run_id", "step_id", "activation_seq", "retry_seq", "op_id", "op_version", "op_name", "client_id", "client_name", "source", "status", "inputs", "body_snapshot", "workspace", "outputs", "raw_output", "exit_code", "error", "timeout_ms", "timed_out", "not_before_ms", "created_at_ms", "started_at_ms", "finished_at_ms", "duration_ms"]);
    json!({
        "recordId": m["record_id"], "runId": m["run_id"], "stepId": m["step_id"],
        "activationSeq": m["activation_seq"], "retrySeq": m["retry_seq"],
        "opId": m["op_id"], "opVersion": m["op_version"], "opName": m["op_name"],
        "clientId": m["client_id"], "clientName": m["client_name"],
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
    let m = q_map(row, &["run_id", "job_id", "job_kind", "job_version", "job_name", "triggered_by", "target_kind", "target_id", "target_version", "target_name", "name", "inputs", "workspace", "status", "terminated_by", "timeout_step_id", "timeout_op_name", "retry_from_run_id", "retry_from_step_id", "started_at_ms", "finished_at_ms", "duration_ms", "created_at_ms", "updated_at_ms"]);
    let run_id = m["run_id"].as_str().unwrap_or("").to_string();
    let steps = if with_steps { run_steps(conn, &run_id) } else { vec![] };
    let target = if m["target_kind"].as_str() == Some("op") {
        json!({"kind":"op","opId":m["target_id"],"opVersion":m["target_version"],"workflowId":Value::Null,"workflowVersion":Value::Null,"name":m["target_name"]})
    } else {
        json!({"kind":"workflow","opId":Value::Null,"opVersion":Value::Null,"workflowId":m["target_id"],"workflowVersion":m["target_version"],"name":m["target_name"]})
    };
    let mut v = json!({
        "runId": m["run_id"], "name": m["name"], "jobId": m["job_id"], "jobKind": m["job_kind"], "jobVersion": m["job_version"], "jobName": m["job_name"],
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

/// 实时输出接口用：Run 是否存在（不加载 steps，避免每条轮询重读整棵 Run）。
pub fn run_exists(conn: &Connection, run_id: &str) -> bool {
    conn.query_row("SELECT 1 FROM job_runs WHERE run_id=?1 LIMIT 1", params![run_id], |_| Ok(())).is_ok()
}

/// 实时输出接口用：按 (run_id, step_id) + 可选 (activation, retry) 定位 StepRecord。
/// 三元组缺省时取 (activation_seq, retry_seq) 最大记录；提供时精确匹配。
pub fn step_record_for_output(
    conn: &Connection,
    run_id: &str,
    step_id: &str,
    activation: Option<i64>,
    retry: Option<i64>,
) -> Option<Value> {
    let sql = if activation.is_some() && retry.is_some() {
        "SELECT record_id,run_id,step_id,activation_seq,retry_seq,status FROM step_records
         WHERE run_id=?1 AND step_id=?2 AND activation_seq=?3 AND retry_seq=?4 LIMIT 1"
    } else {
        "SELECT record_id,run_id,step_id,activation_seq,retry_seq,status FROM step_records
         WHERE run_id=?1 AND step_id=?2 ORDER BY activation_seq DESC, retry_seq DESC LIMIT 1"
    };
    let map = |r: &Row| -> rusqlite::Result<Value> {
        Ok(json!({
            "recordId": r.get::<_, String>(0)?,
            "runId": r.get::<_, String>(1)?,
            "stepId": r.get::<_, String>(2)?,
            "activationSeq": r.get::<_, i64>(3)?,
            "retrySeq": r.get::<_, i64>(4)?,
            "status": r.get::<_, String>(5)?,
        }))
    };
    match (activation, retry) {
        (Some(a), Some(b)) => conn.query_row(sql, params![run_id, step_id, a, b], map).ok(),
        _ => conn.query_row(sql, params![run_id, step_id], map).ok(),
    }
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
    // Client 名称快照：落库时按 client_id 查一次并固化，之后 Client 改名/删除都不影响历史展示
    let client_name: Option<String> = client_id.and_then(|id| {
        conn.query_row("SELECT name FROM clients WHERE client_id=?1", params![id], |r| r.get::<_, String>(0)).ok()
    });
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,client_name,source,status,inputs,body_snapshot,workspace,timeout_ms,timed_out,created_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,0,?17)",
        params![record_id, run_id, step_id, activation, retry, stx(&op["opId"]), op["version"].as_i64().unwrap_or(1),
                stx(&op["name"]), client_id, client_name, source, status, serde_json::to_string(inputs).unwrap(), body, workspace, timeout_ms, created],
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

#[cfg(test)]
#[path = "../tests/repo/run.rs"]
mod tests;
