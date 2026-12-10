//! src/api/workflow.rs 的单元测试。文档：src/tests/api/UT-workflow.md
use super::*;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use r2d2_sqlite::SqliteConnectionManager;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn test_app() -> Arc<App> {
    let dir = std::env::temp_dir().join(format!("ai-api-workflow-sort-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let db_path = dir.join("data").join("data.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    drop(conn);
    let manager = SqliteConnectionManager::file(&db_path);
    let pool = r2d2::Pool::builder().max_size(2).build(manager).unwrap();
    Arc::new(App {
        db: pool,
        settings: Mutex::new(crate::settings::Settings::load(&dir, 1)),
        run_dir: dir.clone(),
        static_dir: dir.clone(),
        live: Mutex::new(HashMap::new()),
        force_inflight: tokio::sync::Mutex::new(std::collections::HashSet::new()),
        runner_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        runner_active: Mutex::new(std::collections::HashSet::new()),
        worker_sem: std::sync::Arc::new(tokio::sync::Semaphore::new(64)),
        started_at: 0,
        shutdown: tokio::sync::watch::channel(false).0,
    })
}

fn adj(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for (f, t) in pairs {
        m.entry(f.to_string()).or_default().push(t.to_string());
    }
    m
}

/// 可达性：链式/环/空 root，边界
#[test]
fn ut_001_reachable_chain_cycle_and_empty_root() {
    let g = adj(&[("s", "a"), ("a", "b"), ("b", "a"), ("a", "end")]);
    let r = reachable("s", &g);
    for n in ["s", "a", "b", "end"] {
        assert!(r.contains(n), "{:?} 应可达 {}", r, n);
    }
    assert!(reachable("", &g).is_empty(), "空 root → 空集合");
}

/// 反向图孤立子图排除，正常路径
#[test]
fn ut_002_reachable_reverse_graph_excludes_unrelated() {
    let g = adj(&[("end", "b"), ("b", "a"), ("x", "y")]);
    let r = reachable("end", &g);
    assert!(r.contains("end") && r.contains("b") && r.contains("a"));
    assert!(!r.contains("x") && !r.contains("y"), "孤立子图不可达");
}

#[tokio::test]
async fn ut_003_workflow_list_sort_rejects_unknown_field_with_400() {
    let app = test_app();
    let q = HashMap::from([("sortBy".to_string(), "name_desc".to_string())]);
    let (status, body) = workflows_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body.0["error"]["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn ut_005_create_rejects_nodes_over_configured_limit() {
    let app = test_app();
    {
        let mut s = app.settings.lock().unwrap();
        s.value["workflow"]["workflow_max_nodes"] = json!("1");
    }
    let body = json!({
        "name": "wf-limit",
        "nodes": [
            {"workflowNodeId": "s1", "kind": "start", "label": "Start"},
            {"workflowNodeId": "e1", "kind": "end", "label": "End"}
        ],
        "edges": []
    });
    let (status, resp) = workflows_create(State(app), Json(body)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(resp.0["error"]["code"], "VALIDATION_ERROR");
    assert!(resp.0["error"]["message"].as_str().unwrap().contains("超过上限"));
}

#[tokio::test]
async fn ut_004_workflow_list_accepts_name_sort() {
    let app = test_app();
    let q = HashMap::from([
        ("sortBy".to_string(), "name".to_string()),
        ("sortOrder".to_string(), "asc".to_string()),
    ]);
    let (status, body) = workflows_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.0["total"], 0);
}
