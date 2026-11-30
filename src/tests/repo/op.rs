//! src/repo/op.rs 的单元测试。文档：src/tests/repo/UT-op.md
use super::super::migrate::ensure_column;
use super::*;
use rusqlite::Connection;
use serde_json::json;

/// insert_op 缺省 workspace，边界
#[test]
fn ut_001_insert_op_defaults_workspace_to_empty() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE ops(op_id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, type TEXT NOT NULL, description TEXT, content TEXT NOT NULL,
            timeout_seconds INTEGER NOT NULL DEFAULT 60, interactive INTEGER NOT NULL DEFAULT 0, version INTEGER NOT NULL DEFAULT 1,
            inputs TEXT NOT NULL DEFAULT '[]', outputs TEXT NOT NULL DEFAULT '[]', created_at_ms TEXT NOT NULL, updated_at_ms TEXT NOT NULL);",
    ).unwrap();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let op = json!({"name": "op-a", "type": "bash", "content": "echo hi"});
    insert_op(&conn, &op, "oid", 1, "1");
    let got = op_by_id(&conn, "oid").unwrap();
    assert_eq!(
        got["workspace"],
        json!(""),
        "请求未带 workspace 时落库为空串"
    );
}
