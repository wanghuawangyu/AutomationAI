// daemon 启动：单实例、迁移、日志、HTTP 服务与优雅退出。
use crate::assets::Assets;
use crate::engine::App;
use crate::instance::{self, DaemonInfo};
use crate::settings;
use crate::util;
use crate::cli::GlobalArgs;
use r2d2_sqlite::SqliteConnectionManager;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type DbPool = r2d2::Pool<SqliteConnectionManager>;

pub async fn run(global: GlobalArgs) -> crate::cli::CliResult<()> {
    run_inner(global, true, None).await
}

pub async fn run_service(global: GlobalArgs, stop: tokio::sync::watch::Receiver<bool>) -> crate::cli::CliResult<()> {
    run_inner(global, false, Some(stop)).await
}

async fn run_inner(
    global: GlobalArgs,
    console_log: bool,
    external_stop: Option<tokio::sync::watch::Receiver<bool>>,
) -> crate::cli::CliResult<()> {
    use crate::cli::CliError;

    let run_dir = crate::fsutil::resolve_run_dir(global.run_dir.as_deref());
    std::fs::create_dir_all(run_dir.join("data")).map_err(|e| CliError::start_failed(e.to_string()))?;
    std::fs::create_dir_all(run_dir.join("logs")).map_err(|e| CliError::start_failed(e.to_string()))?;
    std::fs::create_dir_all(run_dir.join("workspaces")).map_err(|e| CliError::start_failed(e.to_string()))?;

    let lock = match instance::acquire_daemon_lock(&run_dir) {
        Ok(l) => l,
        Err(crate::lock::LockError::Timeout) => {
            return Err(CliError::start_failed(format!("已有实例在运行（运行目录 {}）", run_dir.display())))
        }
        Err(crate::lock::LockError::Io(e)) => {
            return Err(CliError::start_failed(format!("运行目录不可用: {}", e)))
        }
    };
    if let Ok(Some(info)) = instance::read_daemon_info(&run_dir) {
        if instance::process_matches(info.pid) {
            return Err(CliError::start_failed(format!("已有实例在运行（PID {}）", info.pid)));
        }
    }

    init_logging(&run_dir, console_log);

    let db_path = run_dir.join("data").join("data.db");
    let pool = build_db_pool(&db_path).map_err(|e| CliError::start_failed(e.to_string()))?;
    let schema = Assets::get("schema.sql").ok_or_else(|| CliError::start_failed("内嵌 schema.sql 缺失"))?;
    let schema = std::str::from_utf8(&schema.data)
        .map_err(|e| CliError::start_failed(format!("schema.sql 非 UTF-8: {}", e)))?;

    {
        let conn = pool.get().map_err(|e| CliError::start_failed(e.to_string()))?;
        conn.execute_batch(schema).map_err(|e| CliError::start_failed(e.to_string()))?;
        crate::repo::ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
        crate::repo::ensure_column(&conn, "workflows", "workspace", "TEXT NOT NULL DEFAULT ''");
        crate::repo::ensure_column(&conn, "clients", "client_env", "TEXT NOT NULL DEFAULT '[]'");
        crate::repo::ensure_column(&conn, "step_records", "client_name", "TEXT");
        crate::repo::migrate_job_runs_job_name(&conn);
        let _ = conn.execute(
            "UPDATE step_records SET client_name=(SELECT name FROM clients c WHERE c.client_id=step_records.client_id)
             WHERE client_name IS NULL AND client_id IS NOT NULL",
            [],
        );
        let node_state_ddl: String = conn
            .query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='run_node_state'", [], |r| r.get(0))
            .unwrap_or_default();
        if !node_state_ddl.is_empty() && !node_state_ddl.contains("'dropped'") {
            let rows: i64 = conn.query_row("SELECT COUNT(*) FROM run_node_state", [], |r| r.get(0)).unwrap_or(0);
            if rows == 0 {
                let _ = conn.execute_batch("DROP TABLE IF EXISTS run_node_state;");
                let _ = conn.execute_batch(schema);
            } else {
                log::warn!("run_node_state 有 {} 条数据，且 CHECK 不含 'dropped'，跳过重建（需人工迁移）", rows);
            }
        }
    }

    let db_version: i64 = {
        let conn = pool.get().map_err(|e| CliError::start_failed(e.to_string()))?;
        conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(1)
    };
    let st = settings::Settings::load(&run_dir, db_version);

    let static_dir = global.static_dir.clone().unwrap_or_else(|| default_static_dir(&run_dir));
    crate::executor::set_run_dir(run_dir.clone());
    let scripts_dir = crate::scripts::ensure_scripts();
    log::info!("scripts_dir={}", scripts_dir.display());

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let app = Arc::new(App {
        db: pool,
        settings: Mutex::new(st),
        run_dir: run_dir.clone(),
        static_dir,
        live: Mutex::new(HashMap::new()),
        force_inflight: tokio::sync::Mutex::new(std::collections::HashSet::new()),
        started_at: util::now_ms(),
        shutdown: shutdown_tx.clone(),
    });

    crate::engine::recover_stale_runs(&app)
        .await
        .map_err(|e| CliError::start_failed(e.to_string()))?;
    crate::executor::cleanup_stale_result_dirs(&run_dir);
    crate::engine::spawn_scheduler(app.clone(), shutdown_rx.clone());

    let static_dir_used = app.static_dir.clone();
    let router = crate::api::build_router(app.clone());
    let host = global.host.clone().unwrap_or_else(|| "127.0.0.1".to_string());
    let port = global.port.unwrap_or(7878);
    let listener = tokio::net::TcpListener::bind((host.as_str(), port))
        .await
        .map_err(|e| CliError::start_failed(format!("监听 {}:{} 失败: {}", host, port, e)))?;
    let addr = listener.local_addr().map_err(|e| CliError::start_failed(e.to_string()))?;

    let advertised_host = if host == "0.0.0.0" || host == "::" { "127.0.0.1".to_string() } else { host.clone() };
    let info = DaemonInfo {
        pid: std::process::id(),
        host: advertised_host,
        port: addr.port(),
        started_at_ms: util::now_ms(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };
    if let Err(e) = instance::write_daemon_info(&run_dir, &info) {
        drop(listener);
        return Err(CliError::start_failed(format!("写入 daemon.json 失败: {}", e)));
    }

    log::info!(
        "ai-automation listening on http://{} (host={} port={} run_dir={} static_dir={})",
        addr,
        host,
        addr.port(),
        run_dir.display(),
        static_dir_used.display()
    );

    let serve_rx = shutdown_rx.clone();
    let mut serve = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let mut rx = serve_rx;
                let _ = rx.changed().await;
            })
            .await
    });

    let external = async move {
        match external_stop {
            Some(mut rx) => {
                let _ = rx.changed().await;
            }
            None => std::future::pending::<()>().await,
        }
    };

    let mut normal = true;
    let mut serve_error: Option<String> = None;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = external => {}
        r = &mut serve => {
            normal = false;
            match r {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    log::error!("HTTP 服务异常退出: {}", e);
                    serve_error = Some(e.to_string());
                }
                Err(e) => {
                    log::error!("HTTP 服务任务异常退出: {}", e);
                    serve_error = Some(e.to_string());
                }
            }
        }
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let _ = app.shutdown.send(true);
    if normal {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let _ = tokio::time::timeout(remaining, serve).await;
    }
    // 等待在途 Run 收敛，与 HTTP 关闭共用同一个 30 秒预算
    while tokio::time::Instant::now() < deadline {
        let active = app.live.lock().map(|m| m.len()).unwrap_or(0);
        if active == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    instance::remove_daemon_info(&run_dir);
    drop(lock);
    log::info!("ai-automation stopped");
    if let Some(e) = serve_error {
        return Err(CliError::start_failed(format!("HTTP 服务异常退出: {}", e)));
    }
    Ok(())
}

fn default_static_dir(run_dir: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_default();
    for cand in [cwd.join(".automation").join("ui"), cwd.join("resource").join("ui"), cwd.join("ui")] {
        if cand.join("index.html").exists() {
            return cand;
        }
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        let ui = exe_dir.join(".automation").join("ui");
        if ui.join("index.html").exists() {
            return ui;
        }
        if exe_dir.join("index.html").exists() {
            return exe_dir;
        }
    }
    run_dir.join("workspaces")
}

fn build_db_pool(path: &Path) -> Result<DbPool, Box<dyn std::error::Error>> {
    let manager = SqliteConnectionManager::file(path).with_init(|c| {
        c.busy_timeout(std::time::Duration::from_secs(5))?;
        c.pragma_update(None, "foreign_keys", "ON")?;
        Ok(())
    });
    Ok(r2d2::Pool::builder().max_size(8).build(manager)?)
}

fn init_logging(run_dir: &Path, console: bool) {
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
        .level(log::LevelFilter::Info);
    if console {
        dispatch = dispatch.chain(std::io::stderr());
    }
    if let Some(file) = file {
        dispatch = dispatch.chain(file);
    }
    let _ = dispatch.apply();
}
