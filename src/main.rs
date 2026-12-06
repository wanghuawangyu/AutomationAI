// AI 自动化 daemon：CLI 入口 + axum HTTP + Scheduler
mod engine;
mod executor;
mod api;
mod io;
mod repo;
mod scripts;
mod settings;
mod util;

use engine::App;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SCHEMA: &str = include_str!("../resource/schema.sql");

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
    // 存量库迁移：早期版本 clients 无 client_env 列（Client 级环境变量，JSON 数组文本，默认 '[]'）
    repo::ensure_column(&conn, "clients", "client_env", "TEXT NOT NULL DEFAULT '[]'");
    // 存量库迁移：早期版本 step_records 无 client_name 列（Client 名称快照）
    repo::ensure_column(&conn, "step_records", "client_name", "TEXT");
    // 存量库迁移：早期版本 job_runs 无 job_name 列（Job 名称快照，虚拟运行保持 NULL）
    repo::migrate_job_runs_job_name(&conn);
    // 回填：仅补 client_name 仍为 NULL 的历史行（有值的不覆盖，保证快照语义不被 Client 改名污染）
    let _ = conn.execute(
        "UPDATE step_records SET client_name=(SELECT name FROM clients c WHERE c.client_id=step_records.client_id)
         WHERE client_name IS NULL AND client_id IS NOT NULL", []);
    // 存量库迁移：run_node_state.status 早期 CHECK 不含 'dropped'。SQLite 不能改 CHECK，
    // 该表目前无读写路径（运行态在内存 RunContext），故仅在表为空时 DROP 后按新 schema 重建；有数据则保持原样。
    let node_state_ddl: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='run_node_state'", [], |r| r.get(0))
        .unwrap_or_default();
    if !node_state_ddl.is_empty() && !node_state_ddl.contains("'dropped'") {
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM run_node_state", [], |r| r.get(0)).unwrap_or(0);
        if rows == 0 {
            let _ = conn.execute_batch("DROP TABLE IF EXISTS run_node_state;");
            let _ = conn.execute_batch(SCHEMA);   // 全部 CREATE ... IF NOT EXISTS，重建缺失表
        } else {
            eprintln!("warn: run_node_state 有 {} 条数据，且 CHECK 不含 'dropped'，跳过重建（需人工迁移）", rows);
        }
    }

    let db_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(1);
    let st = settings::Settings::load(&run_dir, db_version);

    let static_dir = static_dir.unwrap_or_else(|| {
        // 默认顺序：
        // 1) 当前工作目录下的 .automation/ui、resource/ui 或 ui/（开发态：改完页面直接刷新即生效，无需重新编译）；
        // 2) exe 所在目录下的 .automation/ui（部署约定：ui 在 exe 同级 .automation 下，build.rs 也会把 resource/ui 同步到产物目录）；
        // 3) 兼容页面文件直接铺在 exe 旁的布局。
        let cwd = std::env::current_dir().unwrap_or_default();
        for cand in [cwd.join(".automation").join("ui"), cwd.join("resource").join("ui"), cwd.join("ui")] {
            if cand.join("index.html").exists() { return cand; }
        }
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            let ui = exe_dir.join(".automation").join("ui");
            if ui.join("index.html").exists() { return ui; }
            if exe_dir.join("index.html").exists() { return exe_dir; }
        }
        run_dir.join("workspaces")
    });
    // 静态目录不可用时明确告警：否则 GET / 会直接 404
    if !static_dir.join("index.html").exists() {
        eprintln!(
            "warn: 静态目录缺少 index.html（{}）——页面将返回 404；请把 .automation/ui/ 放到 exe 同级目录，或用 --static <目录> 指定",
            static_dir.display()
        );
    }

    executor::set_run_dir(run_dir.clone());
    // 包装脚本（crud-01 §5.5）：启动时把内嵌脚本还原到 <exe 同级>/.automation/scripts
    let scripts_dir = scripts::ensure_scripts();
    println!("scripts_dir={}", scripts_dir.display());
    // 启动清理：上一次进程遗留的 .ai_auto_result-<executionId>/ 临时结果目录
    if let Ok(ents) = std::fs::read_dir(&run_dir) {
        for e in ents.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(".ai_auto_result-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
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
