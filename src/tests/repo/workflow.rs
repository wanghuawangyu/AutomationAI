//! src/repo/workflow.rs 的单元测试。文档：src/tests/repo/UT-workflow.md
use super::*;
use serde_json::json;

/// insert_workflow 落库 workspace，正常路径
#[test]
fn ut_001_insert_workflow_persists_workspace() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE workflows(workflow_id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT, workspace TEXT NOT NULL DEFAULT '', version INTEGER, inputs TEXT, outputs TEXT, edges TEXT, created_at_ms TEXT, updated_at_ms TEXT);
         CREATE TABLE workflow_nodes(workflow_node_id TEXT PRIMARY KEY, label TEXT, workflow_id TEXT, kind TEXT, op_id TEXT, op_version INTEGER, client_id TEXT, bindings TEXT, retry TEXT, position_x REAL, position_y REAL);").unwrap();
    let wf =
        json!({"name": "wf-a", "workspace": "/wf-ws", "inputs": [], "outputs": [], "edges": []});
    insert_workflow(&conn, &wf, "wid", 1, "1");
    let ws: String = conn
        .query_row(
            "SELECT workspace FROM workflows WHERE workflow_id='wid'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ws, "/wf-ws");
}
