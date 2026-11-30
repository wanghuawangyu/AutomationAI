//! src/repo/workspace.rs 的单元测试。文档：src/tests/repo/UT-workspace.md
use super::*;
use serde_json::json;

fn ws_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, workspace TEXT, created_at_ms TEXT);
         INSERT INTO job_runs VALUES('r1', '/w-a', '100');
         INSERT INTO job_runs VALUES('r2', '/w-a', '300');   -- 同工作区二次使用（更近）
         INSERT INTO job_runs VALUES('r3', '/w-b', '200');
         INSERT INTO job_runs VALUES('r4', '', '400');       -- 空工作区不入枚举",
    )
    .unwrap();
    conn
}

/// workspaces 去重倒序排除空，正常路径
#[test]
fn ut_001_workspaces_dedup_recent_order_excludes_empty() {
    let conn = ws_db();
    assert_eq!(
        workspaces(&conn, 10, None),
        vec!["/w-a", "/w-b"],
        "w-a 最近使用时间 300 > w-b 200"
    );
}

/// keyword 过滤 + limit，边界
#[test]
fn ut_002_workspaces_keyword_and_limit() {
    let conn = ws_db();
    assert_eq!(workspaces(&conn, 10, Some("w-b")), vec!["/w-b"]);
    assert_eq!(
        workspaces(&conn, 1, None),
        vec!["/w-a"],
        "limit=1 只取最近一个"
    );
    assert!(workspaces(&conn, 10, Some("nope")).is_empty());
}
