//! src/repo/workflow.rs 的单元测试。文档：src/tests/repo/UT-workflow.md
use super::*;
use crate::repo::DeleteError;
use serde_json::json;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn seed_wf(conn: &Connection) {
    insert_workflow(
        conn,
        &json!({"name": "wf-a", "workspace": "", "inputs": [], "outputs": [], "edges": [], "nodes": []}),
        "wid", 1, "1", true,
    );
}

fn seed_job(conn: &Connection) {
    crate::repo::insert_job(
        conn,
        &json!({"name": "job-ref", "target": {"kind": "workflow", "workflowId": "wid", "workflowVersion": 1},
                "workspace": "/ws", "inputs": {}, "trigger": {"kind": "manual"}, "concurrency": "skip", "enabled": true}),
        "jid", 1, "1",
    );
}

/// insert_workflow 落库 workspace，正常路径
#[test]
fn ut_001_insert_workflow_persists_workspace() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE workflows(workflow_id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT, workspace TEXT NOT NULL DEFAULT '', version INTEGER, inputs TEXT, outputs TEXT, edges TEXT, created_at_ms TEXT, updated_at_ms TEXT);
         CREATE TABLE workflow_nodes(workflow_node_id TEXT PRIMARY KEY, label TEXT, workflow_id TEXT, kind TEXT, op_id TEXT, op_version INTEGER, client_id TEXT, bindings TEXT, retry TEXT, position_x REAL, position_y REAL);").unwrap();
    let wf =
        json!({"name": "wf-a", "workspace": "/wf-ws", "inputs": [], "outputs": [], "edges": []});
    insert_workflow(&conn, &wf, "wid", 1, "1", true);
    let ws: String = conn
        .query_row(
            "SELECT workspace FROM workflows WHERE workflow_id='wid'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ws, "/wf-ws");
}

#[test]
fn ut_002_delete_workflow_blocked_by_job_target() {
    let conn = mem_schema();
    seed_wf(&conn);
    seed_job(&conn);
    match delete_workflow(&conn, "wid") {
        Err(DeleteError::Referenced(msg)) => assert!(msg.contains("Job「job-ref」"), "msg={msg}"),
        other => panic!("expected referenced, got {other:?}"),
    }
    assert!(wf_by_id(&conn, "wid").is_some(), "被 Job 引用的 Workflow 必须保留");
    let nodes: i64 = conn.query_row("SELECT COUNT(*) FROM workflow_nodes WHERE workflow_id='wid'", [], |r| r.get(0)).unwrap();
    assert_eq!(nodes, 0);
}

#[test]
fn ut_003_delete_workflow_allows_unreferenced_and_cascades_nodes() {
    let conn = mem_schema();
    insert_workflow(
        &conn,
        &json!({"name": "wf-a", "workspace": "", "inputs": [], "outputs": [], "edges": [],
                "nodes": [{"workflowNodeId": "n1", "label": "op-a", "kind": "op", "opId": "oid", "opVersion": 1}]}),
        "wid", 1, "1", true,
    );
    assert_eq!(delete_workflow(&conn, "wid"), Ok(()));
    assert!(wf_by_id(&conn, "wid").is_none());
    let nodes: i64 = conn.query_row("SELECT COUNT(*) FROM workflow_nodes WHERE workflow_id='wid'", [], |r| r.get(0)).unwrap();
    assert_eq!(nodes, 0, "workflow_nodes 应随 Workflow 级联删除");
}

/// UT-WF-004：分页列表返回 nodeCount/needsUpdate，且不含 nodes/edges/inputs/outputs
#[test]
fn ut_004_list_workflows_page_omits_definition() {
    let conn = mem_schema();
    insert_workflow(
        &conn,
        &json!({"name": "wf-a", "workspace": "/ws", "inputs": [{"name": "x"}], "outputs": [], "edges": [{"from": "s", "to": "n1"}],
                "nodes": [
                    {"workflowNodeId": "n1", "label": "op-a", "kind": "op", "opId": "oid", "opVersion": 1},
                    {"workflowNodeId": "n2", "label": "op-b", "kind": "op", "opId": "oid2", "opVersion": 1}
                ]}),
        "wid", 1, "1000", true,
    );
    let (items, total) = list_workflows_page(
        &conn,
        &WorkflowFilter::default(),
        &ListSort::default_for("createdAt"),
        10,
        0,
    )
    .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0]["nodeCount"], json!(2));
    assert_eq!(items[0]["needsUpdate"], json!(true), "OP 不存在时应标记需更新");
    for key in ["nodes", "edges", "inputs", "outputs", "workspace"] {
        assert!(items[0].get(key).is_none(), "列表不应返回 {key}");
    }
}

/// UT-WF-005：options 只返回 workflowId/name/version
#[test]
fn ut_005_list_workflows_options_projects_minimal_fields() {
    let conn = mem_schema();
    seed_wf(&conn);
    let (items, total) = list_workflows_options(&conn, &WorkflowFilter::default(), 1000, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0], json!({"workflowId": "wid", "name": "wf-a", "version": 1, "needsUpdate": false}));
}

/// UT-WF-006：workflow_auto_layout 关闭时缺坐标保持 NULL，开启时按默认网格落位
#[test]
fn ut_006_insert_node_respects_auto_layout_switch() {
    let conn = mem_schema();
    let wf = json!({"name": "wf-a", "workspace": "", "inputs": [], "outputs": [], "edges": [],
        "nodes": [{"workflowNodeId": "n1", "label": "op-a", "kind": "op", "opId": "oid", "opVersion": 1}]});
    insert_workflow(&conn, &wf, "off", 1, "1", false);
    let off: (Option<f64>, Option<f64>) = conn.query_row(
        "SELECT position_x, position_y FROM workflow_nodes WHERE workflow_id='off'", [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!(off, (None, None));

    let wf_on = json!({"name": "wf-b", "workspace": "", "inputs": [], "outputs": [], "edges": [],
        "nodes": [{"workflowNodeId": "n2", "label": "op-b", "kind": "op", "opId": "oid", "opVersion": 1}]});
    insert_workflow(&conn, &wf_on, "on", 1, "1", true);    let on: (f64, f64) = conn.query_row(
        "SELECT position_x, position_y FROM workflow_nodes WHERE workflow_id='on'", [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!(on, (40.0, 40.0));
}
