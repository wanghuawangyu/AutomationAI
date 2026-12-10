//! src/api/op.rs 的单元测试。文档：src/tests/api/UT-op.md
//!
//! op CRUD/execute 处理器依赖 Arc<App> 与 DB；共享纯函数已移入 utils（见 UT-api/utils.md），由 test_op.py/test_exec.py 覆盖。
//! 列表排序参数校验在下方直接调用处理器覆盖。

#[allow(unused_imports)]
use super::*;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use r2d2_sqlite::SqliteConnectionManager;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn test_app() -> Arc<App> {
    let dir = std::env::temp_dir().join(format!("ai-api-op-sort-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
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

#[tokio::test]
async fn ut_op_list_sort_rejects_unknown_field_with_400() {
    let app = test_app();
    let q = HashMap::from([("sortBy".to_string(), "updated_at".to_string())]);
    let (status, body) = ops_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body.0["error"]["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn ut_op_list_accepts_updated_at_sort() {
    let app = test_app();
    let q = HashMap::from([
        ("sortBy".to_string(), "updatedAt".to_string()),
        ("sortOrder".to_string(), "desc".to_string()),
    ]);
    let (status, body) = ops_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.0["total"], 0);
}
