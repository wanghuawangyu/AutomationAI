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
