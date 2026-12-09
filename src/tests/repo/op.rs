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

/// UT-OP-005：分页列表不返回 content/workspace/inputs/outputs
#[test]
fn ut_005_list_ops_page_omits_heavy_fields() {
    let conn = mem_schema();
    for (id, name, ty) in [("o1", "alpha", "bash"), ("o2", "beta", "python"), ("o3", "gamma", "bash")] {
        insert_op(&conn, &json!({"name": name, "type": ty, "content": "echo hi",
            "inputs": [{"name": "x"}], "outputs": [{"name": "y"}]}), id, 1, "1000");
    }
    let filter = OpFilter { keyword: Some("a".into()), op_type: Some("bash".into()) };
    let (items, total) = list_ops_page(&conn, &filter, &ListSort::default_for("createdAt"), 1, 0).unwrap();
    assert_eq!(total, 2, "keyword/type 必须先过滤再分页");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["name"], json!("gamma"));
    for key in ["content", "workspace", "inputs", "outputs"] {
        assert!(items[0].get(key).is_none(), "列表不应返回 {key}");
    }
}

/// UT-OP-006：options 仅返回 opId/name/type
#[test]
fn ut_006_list_ops_options_projects_minimal_fields() {
    let conn = mem_schema();
    seed_op(&conn, "oid", "op-a");
    let (items, total) = list_ops_options(&conn, &OpFilter::default(), 1000, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0], json!({"opId": "oid", "name": "op-a", "type": "bash", "version": 1}));
}
