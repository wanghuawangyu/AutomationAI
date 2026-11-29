// AI 自动化 daemon：CLI 入口 + axum HTTP + Scheduler
mod engine;
mod executor;
mod handlers;
mod io;
mod repo;
mod settings;
mod util;

use engine::App;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = include_str!("schema.sql");

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut run_dir = dirs_home().join(".ai-automation");
    let mut port: u16 = 7878;
    let mut static_dir: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "start" | "run" | "export" | "import" | "version" => {}
            "-c" => { i += 1; if i < args.len() { run_dir = PathBuf::from(&args[i]); } }
            "--port" => { i += 1; if i < args.len() { port = args[i].parse().unwrap_or(7878); } }
            "--static" => { i += 1; if i < args.len() { static_dir = Some(PathBuf::from(&args[i])); } }
            "--help" | "-h" => { println!("ai-automation start [-c <run-dir>] [--port N] [--static <dir>]"); return; }
            _ => {}
        }
        i += 1;
    }

    // 运行目录结构：{run}/data、logs、workspaces
    let _ = std::fs::create_dir_all(run_dir.join("data"));
    let _ = std::fs::create_dir_all(run_dir.join("logs"));
    let _ = std::fs::create_dir_all(run_dir.join("workspaces"));
    let db_path = run_dir.join("data").join("data.db");
    let conn = rusqlite::Connection::open(&db_path).expect("打开 SQLite 失败");
    conn.pragma_update(None, "journal_mode", "WAL").ok();
    conn.pragma_update(None, "foreign_keys", "ON").ok();
    conn.execute_batch(SCHEMA).expect("建表失败");
    // 存量库迁移：早期版本 ops/workflows 无 workspace 列（schema.sql 对新库直接建出，此处补齐老库）
    repo::ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    repo::ensure_column(&conn, "workflows", "workspace", "TEXT NOT NULL DEFAULT ''");

    let db_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(1);
    let st = settings::Settings::load(&run_dir, db_version);

    let static_dir = static_dir.unwrap_or_else(|| {
        // 默认：与 exe 同级或当前目录下的 ui/（找不到则用 run_dir/workspaces 占位）
        let mut cand = std::env::current_dir().unwrap_or_default().join("ui");
        if !cand.exists() {
            if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                // exe 位于 cargo target 目录，向上找包含 ui/ 的工程根
                let mut dir = exe.as_path();
                for _ in 0..6 {
                    dir = match dir.parent() { Some(p) => p, None => break };
                    let c = dir.join("ui");
                    if c.join("index.html").exists() { cand = c; break; }
                }
            }
        }
        if cand.exists() { cand } else { run_dir.join("workspaces") }
    });

    executor::set_run_dir(run_dir.clone());
    let app = Arc::new(App {
        db: Mutex::new(conn),
        settings: Mutex::new(st),
        run_dir: run_dir.clone(),
        static_dir,
        live: Mutex::new(HashMap::new()),
        started_at: util::now_ms(),
        fired: Mutex::new(HashSet::new()),
    });

    engine::spawn_scheduler(app.clone());

    let router = build_router(app);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("端口绑定失败");
    eprintln!("ai-automation listening on http://{} (run_dir={} )", addr, run_dir.display());
    axum::serve(listener, router).await.expect("server error");
}

fn dirs_home() -> PathBuf {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

fn build_router(app: Arc<App>) -> axum::Router {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/api/system/status", get(handlers::system_status))
        .route("/api/system/version", get(handlers::system_version))
        .route("/api/settings", get(handlers::settings_get).put(handlers::settings_put))
        .route("/api/settings/reset", post(handlers::settings_reset))
        .route("/api/workspaces", get(handlers::workspaces))
        // Client
        .route("/api/clients", get(handlers::clients_list).post(handlers::clients_create))
        .route("/api/clients/import", post(handlers::client_import))
        .route("/api/clients/:id", get(handlers::client_get).put(handlers::client_put).delete(handlers::client_delete))
        .route("/api/clients/:id/test", post(handlers::client_test))
        .route("/api/clients/:id/export", post(handlers::client_export))
        // OP
        .route("/api/ops", get(handlers::ops_list).post(handlers::ops_create))
        .route("/api/ops/import", post(handlers::op_import))
        .route("/api/ops/:id", get(handlers::op_get).put(handlers::op_put).delete(handlers::op_delete))
        .route("/api/ops/:id/execute", post(handlers::op_execute))
        .route("/api/ops/:id/export", post(handlers::op_export))
        // Workflow
        .route("/api/workflows", get(handlers::workflows_list).post(handlers::workflows_create))
        .route("/api/workflows/import", post(handlers::workflow_import))
        .route("/api/workflows/:id", get(handlers::workflow_get).put(handlers::workflow_put).delete(handlers::workflow_delete))
        .route("/api/workflows/:id/validate", post(handlers::workflow_validate))
        .route("/api/workflows/:id/execute", post(handlers::workflow_execute))
        .route("/api/workflows/:id/needs-update", get(handlers::workflow_needs_update))
        .route("/api/workflows/:id/outdated-nodes", get(handlers::workflow_outdated_nodes))
        .route("/api/workflows/:id/export", post(handlers::workflow_export))
        // Job
        .route("/api/jobs", get(handlers::jobs_list).post(handlers::jobs_create))
        .route("/api/jobs/import", post(handlers::job_import))
        .route("/api/jobs/:id", get(handlers::job_get).put(handlers::job_put).delete(handlers::job_delete))
        .route("/api/jobs/:id/run", post(handlers::job_run))
        .route("/api/jobs/:id/enable", post(handlers::job_enable))
        .route("/api/jobs/:id/disable", post(handlers::job_disable))
        .route("/api/jobs/:id/export", post(handlers::job_export))
        .route("/api/jobs/:id/last-run", get(handlers::job_last_run))
        .route("/api/jobs/:id/needs-update", get(handlers::job_needs_update))
        // Runs
        .route("/api/runs", get(handlers::runs_list))
        .route("/api/runs/export", post(handlers::runs_export))
        .route("/api/runs/:id", get(handlers::run_get))
        .route("/api/runs/:id/status", get(handlers::run_status))
        .route("/api/runs/:id/steps", get(handlers::run_steps))
        .route("/api/runs/:id/steps/:step", get(handlers::run_step_records))
        .route("/api/runs/:id/terminate", post(handlers::run_terminate))
        .route("/api/runs/:id/rerun", post(handlers::run_rerun))
        .route("/api/runs/:id/retry", post(handlers::run_retry))
        .route("/api/runs/:id/can-retry", get(handlers::run_can_retry))
        .fallback(handlers::static_file)
        .with_state(app)
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
