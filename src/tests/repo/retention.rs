//! src/repo/retention.rs 的单元测试。文档：src/tests/repo/UT-retention.md
use super::*;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn seed_run(conn: &Connection, id: &str, job: &str, status: &str, created: i64) {
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms)
         VALUES(?1,?2,'virtual','manual','op','o1',1,'op','n','ws',?3,?4,?4)",
        params![id, job, status, created.to_string()],
    ).unwrap();
}

/// 只清理终态；单 Job 超限删最旧，保留最新 N 条
#[test]
fn ut_retention_001_per_job_keeps_newest_and_skips_active() {
    let conn = mem_schema();
    seed_run(&conn, "a", "j1", "success", 1);
    seed_run(&conn, "b", "j1", "failed", 2);
    seed_run(&conn, "c", "j1", "running", 3);
    seed_run(&conn, "d", "j1", "success", 4);
    let deleted = cleanup_history(&conn, 2, 100, 180, 10 * 86_400_000);
    assert_eq!(deleted.len(), 1);
    assert!(deleted.contains(&"a".to_string()));
    let left: i64 = conn.query_row("SELECT COUNT(*) FROM job_runs", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 3, "running 不参与清理");
}

/// 保存天数超限清理；整体上限保留最新
#[test]
fn ut_retention_002_age_and_total() {
    let conn = mem_schema();
    seed_run(&conn, "old", "j1", "success", 1);
    seed_run(&conn, "mid", "j2", "success", 200 * 86_400_000);
    seed_run(&conn, "new", "j3", "success", 201 * 86_400_000);
    let deleted = cleanup_history(&conn, 100, 1, 180, 202 * 86_400_000);
    assert!(deleted.contains(&"old".to_string()));
    assert_eq!(deleted.len(), 2, "age 已删 old，total 再删 mid");
    let left: String = conn.query_row("SELECT run_id FROM job_runs", [], |r| r.get(0)).unwrap();
    assert_eq!(left, "new");
}

/// Engine 事件：已处理超期软删；软删超过 retention+1 天硬删；未处理不动
#[test]
fn ut_retention_003_engine_events_soft_then_hard() {
    let conn = mem_schema();
    seed_run(&conn, "r1", "j1", "failed", 1);
    conn.execute(
        "INSERT INTO engine_events(event_id,run_id,event_type,processed,created_at_ms) VALUES('e1','r1','engine_start',1,'1')", [],
    ).unwrap();
    conn.execute(
        "INSERT INTO engine_events(event_id,run_id,event_type,processed,created_at_ms) VALUES('e2','r1','engine_start',0,'1')", [],
    ).unwrap();
    let (soft, hard) = cleanup_engine_events(&conn, 1, 3 * 86_400_000 / 2);
    assert_eq!((soft, hard), (1, 0));
    let (_, hard2) = cleanup_engine_events(&conn, 1, 3 * 86_400_000 / 2);
    assert_eq!(hard2, 0, "软删未满 retention+1 天不硬删");
    let (_, hard3) = cleanup_engine_events(&conn, 1, 4 * 86_400_000);
    assert_eq!(hard3, 1);
    let unprocessed: i64 = conn.query_row("SELECT COUNT(*) FROM engine_events WHERE event_id='e2'", [], |r| r.get(0)).unwrap();
    assert_eq!(unprocessed, 1);
}
