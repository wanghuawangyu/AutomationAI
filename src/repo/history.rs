// 执行历史分页查询：Job / Workflow / OP 三个维度
use rusqlite::{params, Connection};
use serde_json::{json, Value};

use super::q_map;
use super::run::run_json;

fn offset_of(page: i64, page_size: i64) -> i64 {
    (page - 1) * page_size
}

/// 某个 Job 的运行历史（含虚拟运行过滤不可能命中：job_id 为虚拟随机值，仍按 job_id 精确过滤）。
pub fn job_runs_page(conn: &Connection, job_id: &str, page: i64, page_size: i64) -> (Vec<Value>, i64) {
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM job_runs WHERE job_id=?1", params![job_id], |r| r.get(0))
        .unwrap_or(0);
    let mut st = match conn.prepare(
        "SELECT * FROM job_runs WHERE job_id=?1
         ORDER BY COALESCE(started_at_ms, created_at_ms) DESC, created_at_ms DESC
         LIMIT ?2 OFFSET ?3",
    ) {
        Ok(s) => s,
        Err(_) => return (vec![], total),
    };
    let items = st
        .query_map(params![job_id, page_size, offset_of(page, page_size)], |r| {
            Ok(run_json(conn, r, false, false))
        })
        .map(|rows| rows.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();
    (items, total)
}

/// 某个 Workflow 的运行历史（按 target 快照过滤）。
pub fn workflow_runs_page(conn: &Connection, workflow_id: &str, page: i64, page_size: i64) -> (Vec<Value>, i64) {
    let total: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM job_runs WHERE target_kind='workflow' AND target_id=?1",
            params![workflow_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut st = match conn.prepare(
        "SELECT * FROM job_runs WHERE target_kind='workflow' AND target_id=?1
         ORDER BY COALESCE(started_at_ms, created_at_ms) DESC, created_at_ms DESC
         LIMIT ?2 OFFSET ?3",
    ) {
        Ok(s) => s,
        Err(_) => return (vec![], total),
    };
    let items = st
        .query_map(params![workflow_id, page_size, offset_of(page, page_size)], |r| {
            Ok(run_json(conn, r, false, false))
        })
        .map(|rows| rows.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();
    (items, total)
}

/// 某个 OP 的步骤执行历史（JOIN 所属 Run，返回扁平结构）。
pub fn op_runs_page(conn: &Connection, op_id: &str, page: i64, page_size: i64) -> (Vec<Value>, i64) {
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM step_records WHERE op_id=?1", params![op_id], |r| r.get(0))
        .unwrap_or(0);
    let mut st = match conn.prepare(
        "SELECT r.run_id, r.job_kind, r.job_name, r.triggered_by, r.status AS run_status,
                r.started_at_ms AS run_started_at_ms, r.duration_ms AS run_duration_ms,
                s.step_id, s.activation_seq, s.retry_seq,
                s.started_at_ms AS step_started_at_ms, s.status AS step_status,
                s.duration_ms AS step_duration_ms
         FROM step_records s JOIN job_runs r ON r.run_id=s.run_id
         WHERE s.op_id=?1
         ORDER BY COALESCE(s.started_at_ms, s.created_at_ms) DESC,
                  s.activation_seq DESC, s.retry_seq DESC
         LIMIT ?2 OFFSET ?3",
    ) {
        Ok(s) => s,
        Err(_) => return (vec![], total),
    };
    let items = st
        .query_map(params![op_id, page_size, offset_of(page, page_size)], |r| {
            let m = q_map(
                r,
                &[
                    "run_id",
                    "job_kind",
                    "job_name",
                    "triggered_by",
                    "run_status",
                    "run_started_at_ms",
                    "run_duration_ms",
                    "step_id",
                    "activation_seq",
                    "retry_seq",
                    "step_started_at_ms",
                    "step_status",
                    "step_duration_ms",
                ],
            );
            Ok(json!({
                "runId": m["run_id"],
                "jobName": m["job_name"],
                "jobKind": m["job_kind"],
                "triggeredBy": m["triggered_by"],
                "stepId": m["step_id"],
                "activationSeq": m["activation_seq"],
                "retrySeq": m["retry_seq"],
                "runStartedAtMs": m["run_started_at_ms"],
                "runStatus": m["run_status"],
                "runDurationMs": m["run_duration_ms"],
                "stepStartedAtMs": m["step_started_at_ms"],
                "stepStatus": m["step_status"],
                "stepDurationMs": m["step_duration_ms"]
            }))
        })
        .map(|rows| rows.filter_map(|x| x.ok()).collect())
        .unwrap_or_default();
    (items, total)
}

#[cfg(test)]
#[path = "../tests/repo/history.rs"]
mod tests;
