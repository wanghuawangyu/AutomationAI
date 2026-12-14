//! src/retry.rs 的单元测试。文档：docs/202612/20261211-1751_Workflow重试锚点语义/test-case.md
use super::*;
use rusqlite::{params, Connection};

const SCHEMA: &str = include_str!("../../resource/schema.sql");

type Node<'a> = (&'a str, &'a str, Option<&'a str>, &'a str, i64);

fn setup(
    nodes: &[Node],
    edges: &[(&str, &str, &str)],
    run_status: &str,
    cancel_mode: Option<&str>,
    steps: &[(&str, &str, i64, bool)],
) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute(
        "INSERT INTO ops(op_id,name,type,content,version,timeout_seconds,created_at_ms,updated_at_ms) VALUES('op1','OP1','bash','echo 1',1,60,'1','1')",
        [],
    ).unwrap();
    let edges_json = serde_json::to_string(&edges.iter().map(|(f, t, c)| serde_json::json!({"from":f,"to":t,"condition":c})).collect::<Vec<_>>()).unwrap();
    conn.execute(
        "INSERT INTO workflows(workflow_id,name,version,edges,created_at_ms,updated_at_ms) VALUES('wf1','WF',1,?1,'1','1')",
        params![edges_json],
    ).unwrap();
    for (id, kind, op_id, label, op_version) in nodes {
        conn.execute(
            "INSERT INTO workflow_nodes(workflow_node_id,label,workflow_id,kind,op_id,op_version) VALUES(?1,?2,'wf1',?3,?4,?5)",
            params![id, label, kind, op_id, op_version],
        ).unwrap();
    }
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,retry_from_step_ids,cancel_mode,created_at_ms,updated_at_ms) \
         VALUES('r1','','virtual','manual','workflow','wf1',1,'WF','run','{}','ws',?1,'[]',?2,'1','1')",
        params![run_status, cancel_mode],
    ).unwrap();
    for (i, (step_id, status, activation, cancel_requested)) in steps.iter().enumerate() {
        conn.execute(
            "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,source,status,cancel_requested,created_at_ms) \
             VALUES(?1,'r1',?2,?3,1,'op1',1,'OP1','step',?4,?5,?6)",
            params![format!("rec{}", i), step_id, activation, status, *cancel_requested as i64, (1000 + i).to_string()],
        ).unwrap();
    }
    conn
}

fn one(anchors: &[RetryAnchor]) -> &RetryAnchor {
    assert_eq!(anchors.len(), 1, "anchors={anchors:?}");
    &anchors[0]
}

#[test]
fn ut_retry_001_failed_caught_by_failure_edge_is_not_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
            ("d", "op", Some("op1"), "D", 1),
            ("e", "end", None, "End", 1),
        ],
        &[("s", "b", "on_success"), ("b", "c", "on_success"), ("b", "d", "on_failure"), ("d", "e", "on_success")],
        "success", None,
        &[("b", "failed", 1, false), ("d", "success", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "success", &[]).unwrap();
    assert!(anchors.is_empty(), "anchors={anchors:?}");
}

#[test]
fn ut_retry_002_failed_without_failure_edge_is_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
        ],
        &[("s", "b", "on_success"), ("b", "c", "on_success")],
        "failed", None, &[("b", "failed", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "failed", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str(), a.synthetic), ("b", "failed", "failed_no_outgoing", false));
}

#[test]
fn ut_retry_003_success_dead_end_is_anchor() {
    let conn = setup(
        &[("s", "start", None, "Start", 1), ("b", "op", Some("op1"), "B", 1)],
        &[("s", "b", "on_success")],
        "failed", None, &[("b", "success", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "failed", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str(), a.synthetic), ("b", "success", "success_no_outgoing", false));
}

#[test]
fn ut_retry_004_timeout_caught_by_failure_edge_is_not_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("d", "op", Some("op1"), "D", 1),
            ("e", "end", None, "End", 1),
        ],
        &[("s", "b", "on_success"), ("b", "d", "on_failure"), ("d", "e", "on_success")],
        "success", None, &[("b", "timeout", 1, false), ("d", "success", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "success", &[]).unwrap();
    assert!(anchors.is_empty(), "anchors={anchors:?}");
}

#[test]
fn ut_retry_005_timeout_without_failure_edge_is_anchor() {
    let conn = setup(
        &[("s", "start", None, "Start", 1), ("b", "op", Some("op1"), "B", 1)],
        &[("s", "b", "on_success")],
        "failed", None, &[("b", "timeout", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "failed", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str()), ("b", "timeout", "timeout_no_outgoing"));
}

#[test]
fn ut_retry_006_force_cancelled_running_node_is_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("a", "op", Some("op1"), "A", 1),
            ("b", "op", Some("op1"), "B", 1),
        ],
        &[("s", "a", "on_success"), ("a", "b", "on_success")],
        "cancelled", Some("force"), &[("a", "success", 1, false), ("b", "cancelled", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str()), ("b", "cancelled", "cancelled_running"));
    let stale = anchors_for_force(&conn, "r1", &["a".to_string()]).unwrap();
    assert!(stale.is_empty(), "已完成节点不得按旧快照标记为取消运行中: {stale:?}");
}

#[test]
fn ut_retry_007_graceful_cancel_successor_is_synthetic_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
        ],
        &[("s", "b", "on_success"), ("b", "c", "on_success")],
        "cancelled", Some("graceful"), &[("b", "success", 1, true)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str(), a.synthetic), ("c", "cancelled", "cancelled_successor", true));
    assert_eq!(a.activation_seq, Some(1));
}

#[test]
fn ut_retry_008_graceful_cancel_multiple_successors_dedup() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
            ("d", "op", Some("op1"), "D", 1),
        ],
        &[("s", "b", "on_success"), ("s", "c", "on_success"), ("b", "d", "on_success"), ("c", "d", "on_success")],
        "cancelled", Some("graceful"), &[("b", "success", 1, true), ("c", "success", 1, true)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.reason.as_str(), a.synthetic), ("d", "cancelled_successor", true));
}

#[test]
fn ut_retry_009_graceful_cancel_running_failed_without_failure_edge() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
        ],
        &[("s", "b", "on_success"), ("b", "c", "on_success")],
        "cancelled", Some("graceful"), &[("b", "failed", 1, true)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &[]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.status.as_str(), a.reason.as_str()), ("b", "failed", "failed_no_outgoing"));

    let to_end = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("e", "end", None, "End", 1),
        ],
        &[("s", "b", "on_success"), ("b", "e", "on_failure")],
        "cancelled", Some("graceful"), &[("b", "failed", 1, true)],
    );
    let anchors = anchors_for_terminal(&to_end, "r1", "cancelled", &[]).unwrap();
    assert!(anchors.is_empty(), "失败出边直达 End 时不应产生锚点: {anchors:?}");
}

#[test]
fn ut_retry_010_graceful_cancel_frontier_is_synthetic_anchor() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("a", "op", Some("op1"), "A", 1),
            ("c", "op", Some("op1"), "C", 1),
        ],
        &[("s", "a", "on_success"), ("a", "c", "on_success")],
        "cancelled", Some("graceful"), &[("a", "success", 1, false)],
    );
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &["c".to_string()]).unwrap();
    let a = one(&anchors);
    assert_eq!((a.step_id.as_str(), a.reason.as_str(), a.synthetic), ("c", "cancelled_successor", true));
}

#[test]
fn ut_retry_011_downstream_scope_bfs_excludes_unrelated_branch() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
            ("d", "op", Some("op1"), "D", 1),
            ("e", "op", Some("op1"), "E", 1),
            ("f", "op", Some("op1"), "F", 1),
            ("x", "end", None, "End", 1),
        ],
        &[
            ("s", "b", "on_success"), ("b", "c", "on_success"), ("c", "d", "on_success"), ("d", "x", "on_success"),
            ("s", "e", "on_success"), ("e", "f", "on_success"),
        ],
        "failed", None, &[("b", "failed", 1, false)],
    );
    let anchor = RetryAnchor {
        step_id: "b".into(), op_id: "op1".into(), op_version: 1, op_name: "B".into(),
        status: "failed".into(), reason: "failed_no_outgoing".into(), synthetic: false,
        activation_seq: Some(1), retry_seq: Some(1), sort_order: 0,
    };
    let scope = downstream_scope(&conn, "r1", &[anchor]).unwrap();
    for id in ["b", "c", "d"] { assert!(scope.contains(id), "missing {id}: {scope:?}"); }
    for id in ["e", "f", "s", "x"] { assert!(!scope.contains(id), "unexpected {id}: {scope:?}"); }
}

#[test]
fn ut_retry_012_can_retry_matrix() {
    let wf = serde_json::json!({"needsUpdate": false, "version": 1});
    let job = serde_json::json!({"needsUpdate": false});
    let run = |status: &str, kind: &str, version: i64| serde_json::json!({
        "status": status,
        "target": {"kind": kind, "workflowVersion": version}
    });
    let anchors = [serde_json::json!({"stepId": "b"})];
    assert!(!can_retry(&run("success", "workflow", 1), Some(&wf), Some(&job), &anchors).0);
    assert!(!can_retry(&run("timeout", "workflow", 1), Some(&wf), Some(&job), &anchors).0);
    for status in ["waiting", "running", "terminating"] {
        assert!(!can_retry(&run(status, "workflow", 1), Some(&wf), Some(&job), &anchors).0);
    }
    assert!(!can_retry(&run("failed", "workflow", 1), Some(&wf), Some(&job), &[]).0);
    assert!(can_retry(&run("cancelled", "workflow", 1), Some(&wf), Some(&job), &anchors).0);
    assert!(!can_retry(&run("failed", "op", 1), Some(&wf), Some(&job), &anchors).0);
    assert!(!can_retry(&run("failed", "workflow", 2), Some(&wf), Some(&job), &anchors).0);
    let wf_need = serde_json::json!({"needsUpdate": true, "version": 1});
    assert!(!can_retry(&run("failed", "workflow", 1), Some(&wf_need), Some(&job), &anchors).0);
    let job_need = serde_json::json!({"needsUpdate": true});
    assert!(!can_retry(&run("failed", "workflow", 1), Some(&wf), Some(&job_need), &anchors).0);
}

#[test]
fn ut_retry_013_parse_retry_step_ids_compat() {
    let new = serde_json::json!({"retryFromStepIds": ["b", "c"], "retryFromStepId": "b"});
    assert_eq!(parse_retry_step_ids(&new), vec!["b".to_string(), "c".to_string()]);
    let old = serde_json::json!({"retryFromStepIds": [], "retryFromStepId": "b"});
    assert_eq!(parse_retry_step_ids(&old), vec!["b".to_string()]);
    let empty = serde_json::json!({"retryFromStepIds": [], "retryFromStepId": ""});
    assert!(parse_retry_step_ids(&empty).is_empty());
}

#[test]
fn ut_retry_014_anchor_sort_and_reason_priority() {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("b", "op", Some("op1"), "B", 1),
            ("c", "op", Some("op1"), "C", 1),
        ],
        &[("s", "b", "on_success"), ("b", "c", "on_success")],
        "running", None, &[("b", "failed", 1, false), ("c", "failed", 1, false)],
    );
    let anchors = anchors_for_force(&conn, "r1", &["b".to_string()]).unwrap();
    assert_eq!(anchors.len(), 2, "anchors={anchors:?}");
    assert_eq!((anchors[0].step_id.as_str(), anchors[0].reason.as_str()), ("b", "failed_no_outgoing"));
    assert_eq!((anchors[1].step_id.as_str(), anchors[1].reason.as_str()), ("c", "failed_no_outgoing"));
    assert_eq!((anchors[0].sort_order, anchors[1].sort_order), (0, 1));
    assert_eq!(anchors.iter().filter(|a| a.step_id == "b").count(), 1);

    // 同一 step 同时命中两个 reason 时，保留优先级更高的 cancelled_running。
    let mut m = std::collections::HashMap::new();
    let mut running = anchors[0].clone();
    running.reason = "cancelled_running".into();
    add_anchor(&mut m, running);
    let mut failed = anchors[0].clone();
    failed.reason = "failed_no_outgoing".into();
    add_anchor(&mut m, failed);
    assert_eq!(m["b"].reason, "cancelled_running");
}

fn synthetic_for(label: &str, op_id: Option<&str>, op_exists: bool) -> RetryAnchor {
    let conn = setup(
        &[
            ("s", "start", None, "Start", 1),
            ("a", "op", Some("op1"), "A", 1),
            ("c", "op", op_id, label, 2),
        ],
        &[("s", "a", "on_success"), ("a", "c", "on_success")],
        "cancelled", Some("graceful"), &[("a", "success", 1, true)],
    );
    if op_exists {
        conn.execute(
            "INSERT INTO ops(op_id,name,type,content,version,timeout_seconds,created_at_ms,updated_at_ms) VALUES('op_c','抓取数据OP','bash','echo 1',2,60,'1','1')",
            [],
        ).unwrap();
    }
    let anchors = anchors_for_terminal(&conn, "r1", "cancelled", &[]).unwrap();
    one(&anchors).clone()
}

#[test]
fn ut_retry_015_synthetic_anchor_metadata_fallback() {
    let exists = synthetic_for("抓取数据", Some("op_c"), true);
    assert_eq!((exists.op_id.as_str(), exists.op_version, exists.op_name.as_str(), exists.synthetic, exists.reason.as_str()),
               ("op_c", 2, "抓取数据OP", true, "cancelled_successor"));

    let deleted = synthetic_for("抓取数据", Some("op_c"), false);
    assert_eq!((deleted.op_id.as_str(), deleted.op_version, deleted.op_name.as_str()), ("op_c", 2, "抓取数据"));

    let no_op_id = synthetic_for("抓取数据", None, false);
    assert_eq!((no_op_id.op_id.as_str(), no_op_id.op_name.as_str()), ("c", "抓取数据"));

    let no_label = synthetic_for("", None, false);
    assert_eq!((no_label.op_id.as_str(), no_label.op_name.as_str()), ("c", "c"));
}
