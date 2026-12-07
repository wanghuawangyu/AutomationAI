//! src/repo/op.rs 的单元测试。文档：src/tests/repo/UT-op.md
use super::super::migrate::ensure_column;
use super::*;
use crate::repo::DeleteError;
use rusqlite::Connection;
use serde_json::json;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn seed_op(conn: &Connection, id: &str, name: &str) {
    insert_op(conn, &json!({"name": name, "type": "bash", "content": "echo hi"}), id, 1, "1");
}

/// insert_op 缺省 workspace，边界
#[test]
fn ut_002_delete_op_blocked_by_workflow_node() {
    let conn = mem_schema();
    seed_op(&conn, "oid", "op-a");
    crate::repo::insert_workflow(
        &conn,
        &json!({"name": "wf-ref", "workspace": "", "inputs": [], "outputs": [], "edges": [],
                "nodes": [{"workflowNodeId": "n1", "label": "op-a", "kind": "op", "opId": "oid", "opVersion": 1}]}),
        "wid", 1, "1",
    );
    match delete_op(&conn, "oid") {
        Err(DeleteError::Referenced(msg)) => assert!(msg.contains("Workflow「wf-ref」"), "msg={msg}"),
        other => panic!("expected referenced, got {other:?}"),
    }
    assert!(op_by_id(&conn, "oid").is_some(), "被引用的 OP 必须保留");
}

#[test]
fn ut_003_delete_op_blocked_by_job_target() {
    let conn = mem_schema();
    seed_op(&conn, "oid", "op-a");
    crate::repo::insert_job(
        &conn,
        &json!({"name": "job-ref", "target": {"kind": "op", "opId": "oid", "opVersion": 1},
                "workspace": "/ws", "inputs": {}, "trigger": {"kind": "manual"}, "concurrency": "skip", "enabled": true}),
        "jid", 1, "1",
    );
    match delete_op(&conn, "oid") {
        Err(DeleteError::Referenced(msg)) => assert!(msg.contains("Job「job-ref」"), "msg={msg}"),
        other => panic!("expected referenced, got {other:?}"),
    }
    assert!(op_by_id(&conn, "oid").is_some());
}

#[test]
fn ut_004_delete_op_allows_unreferenced() {
    let conn = mem_schema();
    seed_op(&conn, "oid", "op-a");
    assert_eq!(delete_op(&conn, "oid"), Ok(()));
    assert!(op_by_id(&conn, "oid").is_none());
}
