//! src/repo/event.rs 的单元测试。文档：src/tests/repo/UT-event.md
use super::*;
use rusqlite::params;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms)
         VALUES('r1','j1','virtual','manual','op','o1',1,'op','n','ws','running','1','1')",
        [],
    ).unwrap();
    conn
}

/// 事件写即处理（processed=1 且记录 processed_at_ms）；成功 Run 完成物理删除本 Run 事件
#[test]
fn ut_event_001_record_then_delete_for_run() {
    let conn = mem_schema();
    record_engine_event(&conn, "r1", "engine_start", None, None, &serde_json::json!({"a":1}));
    record_engine_event(&conn, "r1", "dispatch_step", Some("s1"), None, &serde_json::json!({}));
    record_engine_event(&conn, "r1", "step_completed", Some("s1"), Some("success"), &serde_json::json!({}));
    let (n, processed, stamped): (i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), SUM(processed), SUM(CASE WHEN processed_at_ms IS NOT NULL THEN 1 ELSE 0 END) FROM engine_events WHERE run_id='r1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((n, processed, stamped), (3, 3, 3), "事件必须 processed=1 且写入 processed_at_ms");
    assert_eq!(delete_engine_events_for_run(&conn, "r1"), 3);
    let left: i64 = conn.query_row("SELECT COUNT(*) FROM engine_events", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}

/// 事件外键关联 Run；删除 Run 时级联清理
#[test]
fn ut_event_002_cascade_with_run() {
    let conn = mem_schema();
    record_engine_event(&conn, "r1", "terminate", None, None, &serde_json::json!({"status":"failed"}));
    conn.execute("DELETE FROM job_runs WHERE run_id=?1", params!["r1"]).unwrap();
    let left: i64 = conn.query_row("SELECT COUNT(*) FROM engine_events", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}
