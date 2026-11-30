// AI 自动化 daemon：CLI 入口 + axum HTTP + Scheduler
mod engine;
mod executor;
mod api;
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
    let static_dir_used = app.static_dir.clone();

    let router = api::build_router(app);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("端口绑定失败");
    eprintln!(
        "ai-automation listening on http://{} (run_dir={} static_dir={})",
        addr,
        run_dir.display(),
        static_dir_used.display()
    );
    axum::serve(listener, router).await.expect("server error");
}

fn dirs_home() -> PathBuf {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
