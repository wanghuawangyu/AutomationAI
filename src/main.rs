// AI 自动化 daemon：CLI 入口 + axum HTTP + Scheduler
mod api;
mod assets;
mod engine;
mod executor;
mod io;
mod repo;
mod scripts;
mod settings;
mod util;

use assets::Assets;
use clap::{Args, Parser, Subcommand};
use engine::App;
use r2d2_sqlite::SqliteConnectionManager;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type DbPool = r2d2::Pool<SqliteConnectionManager>;

#[derive(Parser)]
#[command(name = "ai-automation", version, about = "AI 自动化工作流编排器")]
struct Cli {
    /// 运行目录（默认 ~/.ai-automation）
    #[arg(short = 'c', long = "run-dir", global = true)]
    run_dir: Option<PathBuf>,
    /// 监听端口
    #[arg(long, global = true, default_value_t = 7878)]
    port: u16,
    /// 监听地址（默认仅本机 127.0.0.1）
    #[arg(long, global = true, default_value = "127.0.0.1")]
    host: String,
    /// 静态资源目录；省略时优先使用本地 resource/ui，最终回退到内嵌 UI
    #[arg(long = "static", global = true)]
    static_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 启动 daemon 服务
    #[command(alias = "run")]
    Start,
    /// 查询 daemon 运行状态
    Status(ClientArgs),
    /// 查询 daemon 版本
    Version(ClientArgs),
}

#[derive(Args)]
struct ClientArgs {
    /// daemon 地址
    #[arg(long, default_value = "http://127.0.0.1:7878")]
    base_url: String,
}

struct StartArgs {
    run_dir: Option<PathBuf>,
    port: u16,
    host: String,
    static_dir: Option<PathBuf>,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let cmd = cli.command.unwrap_or(Command::Start);
    let start_args = StartArgs {
        run_dir: cli.run_dir,
        port: cli.port,
        host: cli.host,
        static_dir: cli.static_dir,
    };
    let result = match cmd {
        Command::Start => run_daemon(start_args).await,
        Command::Status(args) => print_remote_json(&args.base_url, "/api/system/status").await,
        Command::Version(args) => print_remote_json(&args.base_url, "/api/system/version").await,
    };
    if let Err(e) = result {
        eprintln!("err: {e}");
        std::process::exit(1);
    }
}

async fn print_remote_json(base_url: &str, path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let url = format!("{}{}", base_url.trim_end_matches('/'), path);
    let resp = reqwest::get(url).await?.error_for_status()?;
    let value: serde_json::Value = resp.json().await?;
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}

async fn run_daemon(args: StartArgs) -> Result<(), Box<dyn std::error::Error>> {
    let run_dir = args.run_dir.unwrap_or_else(|| dirs_home().join(".ai-automation"));
    let port = args.port;
    let host = args.host;

    // 运行目录结构：{run}/data、logs、workspaces
    std::fs::create_dir_all(run_dir.join("data"))?;
    std::fs::create_dir_all(run_dir.join("logs"))?;
    std::fs::create_dir_all(run_dir.join("workspaces"))?;
    init_logging(&run_dir);

    let db_path = run_dir.join("data").join("data.db");
    let pool = build_db_pool(&db_path)?;
    let schema = Assets::get("schema.sql").ok_or("内嵌 schema.sql 缺失")?;
    let schema = std::str::from_utf8(&schema.data).map_err(|e| format!("schema.sql 非 UTF-8: {e}"))?;

    // 存量库迁移与初始化在同一个池连接上完成；完成后释放连接再交给 App
    {
        let conn = pool.get()?;
        conn.execute_batch(schema)?;
        // 存量库迁移：早期版本 ops/workflows 无 workspace 列（schema.sql 对新库直接建出，此处补齐老库）
        repo::ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
        repo::ensure_column(&conn, "workflows", "workspace", "TEXT NOT NULL DEFAULT ''");
        // 存量库迁移：早期版本 clients 无 client_env 列（Client 级环境变量，JSON 数组文本，默认 '[]'）
        repo::ensure_column(&conn, "clients", "client_env", "TEXT NOT NULL DEFAULT '[]'");
        // 存量库迁移：早期版本 step_records 无 client_name 列（Client 名称快照）
        repo::ensure_column(&conn, "step_records", "client_name", "TEXT");
        // 存量库迁移：早期版本 job_runs 无 job_name 列（Job/对象名称快照）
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
                let _ = conn.execute_batch(schema);   // 全部 CREATE ... IF NOT EXISTS，重建缺失表
            } else {
                eprintln!("warn: run_node_state 有 {} 条数据，且 CHECK 不含 'dropped'，跳过重建（需人工迁移）", rows);
            }
        }
    }

    let db_version: i64 = {
        let conn = pool.get()?;
        conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(1)
    };
    let st = settings::Settings::load(&run_dir, db_version);

    let static_dir = args.static_dir.unwrap_or_else(|| {
        // 默认顺序：
        // 1) 当前工作目录下的 .automation/ui、resource/ui 或 ui/（开发态：改完页面直接刷新即生效，无需重新编译）；
        // 2) exe 所在目录下的 .automation/ui（部署约定：ui 在 exe 同级 .automation 下）；
        // 3) 兼容页面文件直接铺在 exe 旁的布局；都不存在时 static_file 回退到 rust-embed 内嵌 UI。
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

    executor::set_run_dir(run_dir.clone());
    // 包装脚本（crud-01 §5.5）：启动时把内嵌脚本还原到 <exe 同级>/.automation/scripts
    let scripts_dir = scripts::ensure_scripts();
    log::info!("scripts_dir={}", scripts_dir.display());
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
        db: pool,
        settings: Mutex::new(st),
        run_dir: run_dir.clone(),
        static_dir,
        live: Mutex::new(HashMap::new()),
        started_at: util::now_ms(),
    });

    engine::spawn_scheduler(app.clone());
    let static_dir_used = app.static_dir.clone();

    let router = api::build_router(app);
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    let addr = listener.local_addr()?;
    log::info!(
        "ai-automation listening on http://{} (host={} port={} run_dir={} static_dir={})",
        addr,
        host,
        port,
        run_dir.display(),
        static_dir_used.display()
    );
    axum::serve(listener, router).await?;
    Ok(())
}

fn build_db_pool(path: &Path) -> Result<DbPool, Box<dyn std::error::Error>> {
    let manager = SqliteConnectionManager::file(path).with_init(|c| {
        // journal_mode=WAL 由 schema 在建库时设置一次；若放到每个连接初始化里，
        // r2d2 并发建连会同时抢 WAL 切换锁，启动日志出现 database is locked。
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.pragma_update(None, "foreign_keys", "ON")?;
        Ok(())
    });
    Ok(r2d2::Pool::builder().max_size(8).build(manager)?)
}

fn init_logging(run_dir: &Path) {
    let log_path = run_dir.join("logs").join("ai-automation.log");
    let file = fern::log_file(log_path).ok();
    let mut dispatch = fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "{} [{}] {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                record.level(),
                message
            ))
        })
        .level(log::LevelFilter::Info)
        .chain(std::io::stderr());
    if let Some(file) = file {
        dispatch = dispatch.chain(file);
    }
    let _ = dispatch.apply();
}

fn dirs_home() -> PathBuf {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
