//! src/repo/migrate.rs 的单元测试。文档：src/tests/repo/UT-migrate.md
use super::*;
use serde_json::json;

fn old_shape_db() -> Connection {
    // 模拟未含 workspace 列的存量库（其余列与 schema.sql 一致）
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE ops(op_id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, type TEXT NOT NULL, description TEXT, content TEXT NOT NULL,
            timeout_seconds INTEGER NOT NULL DEFAULT 60, interactive INTEGER NOT NULL DEFAULT 0, version INTEGER NOT NULL DEFAULT 1,
            inputs TEXT NOT NULL DEFAULT '[]', outputs TEXT NOT NULL DEFAULT '[]', created_at_ms TEXT NOT NULL, updated_at_ms TEXT NOT NULL);
         INSERT INTO ops(op_id, name, type, content, created_at_ms, updated_at_ms) VALUES('o1', 'n1', 'bash', 'echo hi', '1', '1');",
    ).unwrap();
    conn
}

/// 缺列 ALTER 补列 + DEFAULT，正常路径
#[test]
fn ut_001_ensure_column_adds_missing_column_with_default() {
    let conn = old_shape_db();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let ws: String = conn
        .query_row("SELECT workspace FROM ops WHERE op_id='o1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(ws, "", "存量行应得到 DEFAULT ''");
}

/// 重复迁移幂等，状态/不变量
#[test]
fn ut_002_ensure_column_idempotent_and_preserves_values() {
    let conn = old_shape_db();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    conn.execute("UPDATE ops SET workspace='/w1' WHERE op_id='o1'", params![])
        .unwrap();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let ws: String = conn
        .query_row("SELECT workspace FROM ops WHERE op_id='o1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(ws, "/w1", "重复迁移不得改写已有值");
}

fn old_job_runs_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE jobs(job_id TEXT PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, job_id TEXT NOT NULL, job_kind TEXT NOT NULL,
            job_version INTEGER, name TEXT NOT NULL, target_name TEXT, triggered_by TEXT);
         INSERT INTO jobs(job_id,name) VALUES('j1','Job 新名');
         INSERT INTO job_runs(run_id,job_id,job_kind,job_version,name,target_name,triggered_by) VALUES
            ('r1','j1','persistent',1,'Run 旧名','OP 旧名','manual'),
            ('r2','missing','persistent',1,'孤儿 Job 名','OP 旧名','manual'),
            ('r3','virtual-r3','virtual',NULL,'单次执行','WF 名称','single_workflow'),
            ('r4','virtual-r4','virtual',NULL,'单次重跑','WF 名称','retry');",
    ).unwrap();
    conn
}

#[test]
fn ut_003_migrate_job_runs_backfills_persistent_and_direct_virtual() {
    let conn = old_job_runs_db();
    migrate_job_runs_job_name(&conn);
    let got: Vec<(String, Option<String>)> = conn
        .prepare("SELECT run_id,job_name FROM job_runs ORDER BY run_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .filter_map(|x| x.ok())
        .collect();
    assert_eq!(got, vec![
        ("r1".into(), Some("Job 新名".into())),
        ("r2".into(), Some("孤儿 Job 名".into())),
        ("r3".into(), Some("WF 名称".into())),
        ("r4".into(), None),
    ]);
}

#[test]
fn ut_004_migrate_job_runs_keeps_existing_snapshot() {
    let conn = old_job_runs_db();
    migrate_job_runs_job_name(&conn);
    conn.execute("UPDATE job_runs SET job_name='冻结快照' WHERE run_id='r1'", []).unwrap();
    migrate_job_runs_job_name(&conn);
    let name: String = conn.query_row("SELECT job_name FROM job_runs WHERE run_id='r1'", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "冻结快照", "已有快照不得被 Job 改名覆盖");
}
