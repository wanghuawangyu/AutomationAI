//! src/api/run.rs 的单元测试。文档：src/tests/api/UT-run.md
use super::*;
use axum::body::to_bytes;
use axum::extract::{Path as AxPath, Query, State};
use r2d2_sqlite::SqliteConnectionManager;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};

static SEQ: AtomicUsize = AtomicUsize::new(0);
static INIT: Once = Once::new();

/// workflow 终止一律 terminating，状态/不变量
#[test]
fn ut_001_terminate_via_terminating_workflow_always_converges() {
    assert!(terminate_via_terminating("workflow", false));
    assert!(terminate_via_terminating("workflow", true));
}

/// op 终止需 running step，状态/不变量
#[test]
fn ut_002_terminate_via_terminating_op_requires_running_step() {
    assert!(!terminate_via_terminating("op", false), "op 无 running step → 瞬时 cancelled");
    assert!(terminate_via_terminating("op", true));
}

fn test_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("ai-api-live-{}", std::process::id()));
    INIT.call_once(|| {
        std::fs::create_dir_all(&root).unwrap();
        executor::set_run_dir(root.clone());
    });
    root
}

struct Env {
    app: Arc<App>,
    run_id: String,
    step_id: String,
    dir: PathBuf,
}

fn make_env(step_id: &str, status: &str) -> Env {
    let root = test_root();
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = root.join(format!("case-{}-{}", std::process::id(), n));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let db_path = dir.join("data").join("data.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY);
         CREATE TABLE step_records(
            record_id TEXT PRIMARY KEY, run_id TEXT, step_id TEXT,
            activation_seq INTEGER, retry_seq INTEGER, status TEXT
         );",
    ).unwrap();
    let run_id = format!("run{}", n);
    conn.execute("INSERT INTO job_runs(run_id) VALUES(?1)", params![run_id]).unwrap();
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,status)
         VALUES(?1,?2,?3,1,1,?4)",
        params![format!("rec{}", n), run_id, step_id, status],
    ).unwrap();
    drop(conn);
    let manager = SqliteConnectionManager::file(&db_path);
    let pool = r2d2::Pool::builder().max_size(2).build(manager).unwrap();
    let app = Arc::new(App {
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
    });
    Env { app, run_id, step_id: step_id.to_string(), dir }
}

fn output_dir(env: &Env, activation: i64, retry: i64) -> PathBuf {
    let ids = executor::ExecIds {
        run_id: &env.run_id, step_id: &env.step_id, activation, retry,
    };
    executor::result_dir(&ids).unwrap()
}

async fn call(
    env: &Env,
    run_id: Option<&str>,
    step_id: Option<&str>,
    q: &[(&str, &str)],
) -> (StatusCode, HashMap<String, String>, Value) {
    let mut map = HashMap::new();
    for (k, v) in q { map.insert((*k).to_string(), (*v).to_string()); }
    let resp = run_step_output(
        State(env.app.clone()),
        AxPath((run_id.unwrap_or(&env.run_id).to_string(), step_id.unwrap_or(&env.step_id).to_string())),
        Query(map),
    ).await;
    let status = resp.status();
    let mut headers = HashMap::new();
    if let Some(v) = resp.headers().get(header::CACHE_CONTROL) {
        headers.insert("cache-control".into(), v.to_str().unwrap().to_string());
    }
    let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn write_out(env: &Env, stdout: &str, stderr: &str) {
    let dir = output_dir(env, 1, 1);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stdout"), stdout).unwrap();
    std::fs::write(dir.join("stderr"), stderr).unwrap();
}

async fn cleanup(env: &Env) {
    executor::cleanup_result_dir(&executor::ExecIds {
        run_id: &env.run_id, step_id: &env.step_id, activation: 1, retry: 1,
    });
    std::fs::remove_dir_all(&env.dir).ok();
}

/// API-LIVE-01：运行中目录存在，返回增量与 next offset，正常路径
#[tokio::test]
async fn api_live_01_running_reads_increment() {
    let env = make_env("step", "running");
    write_out(&env, "abc", "err");
    let (st, h, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(h.get("cache-control").map(String::as_str), Some("no-store"));
    assert_eq!(b["stdout"], "abc");
    assert_eq!(b["stderr"], "err");
    assert_eq!(b["stdoutOffset"], 3);
    assert_eq!(b["stderrOffset"], 3);
    assert_eq!(b["status"], "running");
    cleanup(&env).await;
}

/// API-LIVE-02：运行中目录未创建 → 200 空增量，正常路径
#[tokio::test]
async fn api_live_02_missing_dir_is_empty_running() {
    let env = make_env("step", "running");
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["stdout"], "");
    assert_eq!(b["hasMore"], false);
    cleanup(&env).await;
}

/// API-LIVE-03：单文件缺失，该路为空另一路正常，边界
#[tokio::test]
async fn api_live_03_one_file_missing() {
    let env = make_env("step", "running");
    let dir = output_dir(&env, 1, 1);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stderr"), "only-err").unwrap();
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["stdout"], "");
    assert_eq!(b["stderr"], "only-err");
    cleanup(&env).await;
}

/// API-LIVE-04：终态即使目录存在也 404 OUTPUT_NOT_FOUND，异常
#[tokio::test]
async fn api_live_04_terminal_with_dir_is_404() {
    let env = make_env("step", "success");
    write_out(&env, "must-not-read", "");
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "OUTPUT_NOT_FOUND");
    cleanup(&env).await;
}

/// API-LIVE-05：终态目录已删除 → 404 OUTPUT_NOT_FOUND，异常
#[tokio::test]
async fn api_live_05_terminal_without_dir_is_404() {
    let env = make_env("step", "failed");
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "OUTPUT_NOT_FOUND");
    cleanup(&env).await;
}

/// API-LIVE-06：Run 不存在 → 404 RUN_NOT_FOUND，异常
#[tokio::test]
async fn api_live_06_run_not_found() {
    let env = make_env("step", "running");
    let (st, _, b) = call(&env, Some("nope"), None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "RUN_NOT_FOUND");
    cleanup(&env).await;
}

/// API-LIVE-07：StepRecord 不存在 → 404 STEP_NOT_FOUND，异常
#[tokio::test]
async fn api_live_07_step_not_found() {
    let env = make_env("step", "running");
    let (st, _, b) = call(&env, None, Some("nope"), &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "STEP_NOT_FOUND");
    cleanup(&env).await;
}

/// API-LIVE-08：半组三元组/非法数值 → 400，异常
#[tokio::test]
async fn api_live_08_half_triplet_and_bad_number() {
    let env = make_env("step", "running");
    for q in [
        vec![("activationSeq", "1")],
        vec![("retrySeq", "1")],
        vec![("activationSeq", "0"), ("retrySeq", "1")],
        vec![("stdoutOffset", "-1")],
        vec![("stdoutOffset", "x")],
    ] {
        let (st, _, b) = call(&env, None, None, &q).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{:?}", q);
        assert_eq!(b["error"]["code"], "VALIDATION_ERROR");
    }
    cleanup(&env).await;
}

/// API-LIVE-09：offset 非法（含负数）→ 400，异常
#[tokio::test]
async fn api_live_09_negative_offset() {
    let env = make_env("step", "running");
    let (st, _, b) = call(&env, None, None, &[("stderrOffset", "-5")]).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(b["error"]["code"], "VALIDATION_ERROR");
    cleanup(&env).await;
}

/// API-LIVE-10：路径穿越（Windows 编码值）→ 400，异常
#[tokio::test]
async fn api_live_10_path_traversal_rejected() {
    let env = make_env("step", "running");
    for bad in [r"..\x", "../x", r"C:\x", "a/b"] {
        let (st, _, b) = call(&env, None, Some(bad), &[]).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(b["error"]["code"], "VALIDATION_ERROR");
    }
    cleanup(&env).await;
}

/// API-LIVE-11：200 响应带 Cache-Control: no-store，正常路径
#[tokio::test]
async fn api_live_11_cache_control_no_store() {
    let env = make_env("step", "waiting");
    let (st, h, _) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(h.get("cache-control").map(String::as_str), Some("no-store"));
    cleanup(&env).await;
}

/// API-LIVE-12：64 KiB + hasMore，续读不重复，边界
#[tokio::test]
async fn api_live_12_cap_and_continue() {
    let env = make_env("step", "running");
    let body = "y".repeat(100 * 1024);
    write_out(&env, &body, "");
    let (st, _, b1) = call(&env, None, None, &[("stdoutOffset", "0")]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b1["stdout"].as_str().unwrap().len(), 64 * 1024);
    assert_eq!(b1["hasMore"], true);
    let off = b1["stdoutOffset"].as_u64().unwrap().to_string();
    let (_, _, b2) = call(&env, None, None, &[("stdoutOffset", &off)]).await;
    assert_eq!(b2["stdoutOffset"], body.len());
    assert_eq!(format!("{}{}", b1["stdout"].as_str().unwrap(), b2["stdout"].as_str().unwrap()), body);
    cleanup(&env).await;
}

/// API-LIVE-13：结束竞态，仍 running 空增量 / 已终态 404，异常
#[tokio::test]
async fn api_live_13_finish_race() {
    let env = make_env("step", "running");
    let (st, _, _) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    let conn = env.app.db.get().unwrap();
    conn.execute("UPDATE step_records SET status='success' WHERE run_id=?1", params![env.run_id]).unwrap();
    drop(conn);
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(b["error"]["code"], "OUTPUT_NOT_FOUND");
    cleanup(&env).await;
}

/// API-LIVE-14：三元组精确定位不同 activation/retry，正常路径
#[tokio::test]
async fn api_live_14_exact_triplet() {
    let env = make_env("step", "running");
    let conn = env.app.db.get().unwrap();
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,status)
         VALUES('r2',?1,?2,2,1,'running')",
        params![env.run_id, env.step_id],
    ).unwrap();
    drop(conn);
    let d1 = output_dir(&env, 1, 1);
    let d2 = output_dir(&env, 2, 1);
    std::fs::create_dir_all(&d1).unwrap();
    std::fs::create_dir_all(&d2).unwrap();
    std::fs::write(d1.join("stdout"), "old").unwrap();
    std::fs::write(d2.join("stdout"), "new").unwrap();
    let (_, _, b) = call(&env, None, None, &[("activationSeq", "2"), ("retrySeq", "1")]).await;
    assert_eq!(b["stdout"], "new");
    cleanup(&env).await;
    executor::cleanup_result_dir(&executor::ExecIds {
        run_id: &env.run_id, step_id: &env.step_id, activation: 2, retry: 1,
    });
}

/// API-LIVE-15：合法 Unicode/空格 step_id 不误杀，边界
#[tokio::test]
async fn api_live_15_unicode_space_step_id_ok() {
    let step = "节点 A";
    let env = make_env(step, "running");
    write_out(&env, "中文", "");
    let (st, _, b) = call(&env, None, None, &[]).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["stdout"], "中文");
    cleanup(&env).await;
}

/// UT-RESET-01：仅 stdout offset 越界 → 两路从 0 重读，正常路径
#[tokio::test]
async fn ut_reset_01_stdout_only_resets_both() {
    let env = make_env("step", "running");
    write_out(&env, "out-new", "err-new");
    let (_, _, b) = call(&env, None, None, &[("stdoutOffset", "999")]).await;
    assert_eq!(b["reset"], true);
    assert_eq!(b["stdout"], "out-new");
    assert_eq!(b["stderr"], "err-new");
    cleanup(&env).await;
}

/// UT-RESET-02：仅 stderr offset 越界 → 两路从 0 重读，正常路径
#[tokio::test]
async fn ut_reset_02_stderr_only_resets_both() {
    let env = make_env("step", "running");
    write_out(&env, "out-new", "err-new");
    let (_, _, b) = call(&env, None, None, &[("stderrOffset", "999")]).await;
    assert_eq!(b["reset"], true);
    assert_eq!(b["stdout"], "out-new");
    assert_eq!(b["stderr"], "err-new");
    cleanup(&env).await;
}

/// UT-RESET-03：两路未越界 → 各自增量，正常路径
#[tokio::test]
async fn ut_reset_03_no_reset_keeps_incremental() {
    let env = make_env("step", "running");
    write_out(&env, "out-new", "err-new");
    let (_, _, b) = call(&env, None, None, &[("stdoutOffset", "3"), ("stderrOffset", "3")]).await;
    assert_eq!(b["reset"], false);
    assert_eq!(b["stdout"], "-new");
    assert_eq!(b["stderr"], "-new");
    cleanup(&env).await;
}

/// UT-REC-03：半组三元组解析失败，异常
#[test]
fn ut_rec_03_half_triplet_parse_error() {
    let mut q = HashMap::new();
    q.insert("activationSeq".to_string(), "1".to_string());
    assert!(parse_output_query(&q).is_err());
}

const LIST_SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn list_app() -> Arc<App> {
    let dir = std::env::temp_dir().join(format!("ai-api-run-sort-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let db_path = dir.join("data").join("data.db");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    conn.execute_batch(LIST_SCHEMA).unwrap();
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
async fn ut_run_list_sort_rejects_unknown_field_with_400() {
    let app = list_app();
    let q = HashMap::from([("sortBy".to_string(), "startedAt".to_string())]);
    let (status, body) = runs_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body.0["error"]["code"], "VALIDATION_ERROR");
}

#[tokio::test]
async fn ut_run_list_accepts_duration_sort() {
    let app = list_app();
    let q = HashMap::from([
        ("sortBy".to_string(), "durationMs".to_string()),
        ("sortOrder".to_string(), "asc".to_string()),
    ]);
    let (status, body) = runs_list(State(app), Query(q)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.0["total"], 0);
}

#[test]
fn ut_ft_parse_force_01_defaults_and_errors() {
    assert_eq!(parse_force(None), Ok(false));
    assert_eq!(parse_force(Some(Json(json!({})))), Ok(false));
    assert_eq!(parse_force(Some(Json(json!({"force": false})))), Ok(false));
    assert_eq!(parse_force(Some(Json(json!({"force": true})))), Ok(true));
    assert!(parse_force(Some(Json(json!({"force": "true"})))).is_err());
    assert!(parse_force(Some(Json(json!({"force": 1})))).is_err());
    assert!(parse_force(Some(Json(json!({"force": null})))).is_err());
    assert!(parse_force(Some(Json(json!([])))).is_err());
}
