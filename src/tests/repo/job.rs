//! src/repo/job.rs 的单元测试。文档：src/tests/repo/UT-job.md
use super::*;
use crate::repo::insert_op;
use serde_json::json;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn seed_job(conn: &Connection, id: &str, name: &str, op_id: &str) {
    insert_job(
        conn,
        &json!({"name": name, "target": {"kind": "op", "opId": op_id, "opVersion": 1},
                "workspace": "/ws", "inputs": {"x": "1"}, "trigger": {"kind": "manual"},
                "concurrency": "skip", "enabled": true}),
        id,
        1,
        "1000",
    );
}

fn insert_run(conn: &Connection, run_id: &str, job_id: &str, status: &str, created: &str) {
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms,started_at_ms,duration_ms)
         VALUES(?1,?2,'persistent',1,'job','manual','op','o1',1,'op-a','run','/ws',?3,?4,?4,?4,10)",
        params![run_id, job_id, status, created],
    )
    .unwrap();
}

/// UT-JOB-001：列表返回 targetName/needsUpdate/lastRun，且不含 inputs
#[test]
fn ut_001_list_jobs_page_returns_derived_fields_without_inputs() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    insert_run(&conn, "r1", "j1", "failed", "1000");
    let (items, total) = list_jobs_page(&conn, &JobFilter::default(), 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0]["targetName"], json!("op-a"));
    assert_eq!(items[0]["needsUpdate"], json!(false));
    assert_eq!(items[0]["lastRun"]["runId"], json!("r1"));
    assert_eq!(items[0]["lastRun"]["status"], json!("failed"));
    assert!(items[0].get("inputs").is_none(), "列表不应返回 inputs");
}

/// UT-JOB-002：lastFailed/needsUpdate 在 CTE 层过滤后再分页
#[test]
fn ut_002_list_jobs_page_filters_before_paging() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    insert_run(&conn, "r1", "j1", "failed", "1000");
    let failed = JobFilter { last_failed: Some(true), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &failed, 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items.len(), 1);
    let healthy = JobFilter { last_failed: Some(false), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &healthy, 10, 0).unwrap();
    assert_eq!(total, 1, "lastFailed=false 表示不按失败过滤");
    assert_eq!(items.len(), 1);
}

/// UT-JOB-003：options 只返回选择字段；enabled 仅在 options 生效
#[test]
fn ut_003_list_jobs_options_projects_minimal_fields() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    let (items, total) = list_jobs_options(&conn, &JobFilter::default(), 1000, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(
        items[0],
        json!({"jobId": "j1", "name": "job-a", "version": 1, "enabled": true, "targetKind": "op"})
    );
    let disabled = JobFilter { enabled: Some(false), ..Default::default() };
    assert_eq!(list_jobs_options(&conn, &disabled, 1000, 0).unwrap().1, 0);
}
