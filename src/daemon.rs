// daemon 启动：单实例、迁移、日志、HTTP 服务与优雅退出。
use crate::assets::Assets;
use crate::engine::App;
use crate::instance::{self, DaemonInfo};
use crate::settings;
use crate::util;
use crate::cli::GlobalArgs;
use r2d2_sqlite::SqliteConnectionManager;
use std::collections::HashMap;
use std::io::Write;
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
        crate::repo::ensure_column(&conn, "job_runs", "retry_from_step_ids", "TEXT NOT NULL DEFAULT '[]'");
        crate::repo::ensure_column(&conn, "job_runs", "cancel_mode", "TEXT");
        crate::repo::ensure_column(&conn, "step_records", "cancel_requested", "INTEGER NOT NULL DEFAULT 0");
        crate::repo::migrate_job_runs_job_name(&conn);
        if let Err(e) = crate::repo::cleanup_orphan_retry_anchors(&conn) {
            log::warn!("清理孤儿重试锚点失败: {}", e);
        }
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
    let worker_limit = st.worker_pool_size().min(st.worker_max_concurrency());
    let worker_sem = std::sync::Arc::new(tokio::sync::Semaphore::new(worker_limit));
    let app = Arc::new(App {
        db: pool,
        settings: Mutex::new(st),
        run_dir: run_dir.clone(),
        static_dir,
        live: Mutex::new(HashMap::new()),
        force_inflight: tokio::sync::Mutex::new(std::collections::HashSet::new()),
        runner_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        runner_active: Mutex::new(std::collections::HashSet::new()),
        worker_sem,
        started_at: util::now_ms(),
        shutdown: shutdown_tx.clone(),
    });

    crate::engine::recover_stale_runs(&app)
        .await
        .map_err(|e| CliError::start_failed(e.to_string()))?;
    crate::executor::cleanup_stale_result_dirs(&run_dir);
    crate::engine::cleanup_retention(&app);
    crate::engine::spawn_runner(app.clone(), shutdown_rx.clone());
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

const LOG_ROTATE_BYTES: u64 = 10 * 1024 * 1024;

struct AppLogger {
    file: Mutex<std::fs::File>,
    path: PathBuf,
    max_files: usize,
    level: log::LevelFilter,
    console: bool,
}

impl log::Log for AppLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} [{}] {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            record.level(),
            record.args()
        );
        if self.console {
            eprint!("{}", line);
        }
        let mut file = match self.file.lock() {
            Ok(f) => f,
            Err(_) => return,
        };
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        if size + line.len() as u64 > LOG_ROTATE_BYTES {
            drop(file);
            rotate_log(&self.path, self.max_files);
            if let Ok(f) = open_log_file(&self.path) {
                file = match self.file.lock() {
                    Ok(v) => v,
                    Err(_) => return,
                };
                *file = f;
            } else {
                return;
            }
        }
        let _ = file.write_all(line.as_bytes());
    }

    fn flush(&self) {
        if let Ok(mut f) = self.file.lock() {
            let _ = f.flush();
        }
    }
}

fn open_log_file(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)
}

/// 将当前日志压缩为 `{name}-{YYYYMMDDHHMMSSmmm}.zip`，并按 `max_files` 删除最旧的 zip。
fn rotate_log(path: &Path, max_files: usize) {
    if std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(true) {
        return;
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("ai-automation");
    let stamp = chrono::Local::now().format("%Y%m%d%H%M%S%3f");
    let zip_path = path.with_file_name(format!("{}-{}.zip", stem, stamp));
    let ok = (|| -> std::io::Result<()> {
        let data = std::fs::read(path)?;
        let file = std::fs::File::create(&zip_path)?;
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let entry = path.file_name().and_then(|s| s.to_str()).unwrap_or("ai-automation.log");
        zw.start_file(entry, opts).map_err(std::io::Error::other)?;
        zw.write_all(&data)?;
        zw.finish().map_err(std::io::Error::other)?;
        Ok(())
    })().is_ok();
    if ok {
        let _ = std::fs::remove_file(path);
        prune_log_zips(path, stem, max_files);
    }
}

fn prune_log_zips(path: &Path, stem: &str, max_files: usize) {
    let dir = match path.parent() {
        Some(d) => d,
        None => return,
    };
    let prefix = format!("{}-", stem);
    let mut zips: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|n| n.starts_with(&prefix) && n.ends_with(".zip"))
                .unwrap_or(false)
        })
        .collect();
    zips.sort();
    while zips.len() > max_files {
        let oldest = zips.remove(0);
        let _ = std::fs::remove_file(oldest);
    }
}

fn init_logging(run_dir: &Path, console: bool) {
    let settings = settings::Settings::load(run_dir, 0);
    let level = settings.log_level();
    let max_files = settings.log_max_files();
    let log_path = run_dir.join("logs").join("ai-automation.log");
    rotate_log(&log_path, max_files);
    let file = match open_log_file(&log_path) {
        Ok(f) => f,
        Err(_) => return,
    };
    let logger = AppLogger {
        file: Mutex::new(file),
        path: log_path,
        max_files,
        level,
        console,
    };
    if log::set_boxed_logger(Box::new(logger)).is_ok() {
        log::set_max_level(level);
    }
}

#[cfg(test)]
#[path = "tests/daemon.rs"]
mod tests;
