// 编排引擎（crud-03 4.3/4.4 简化实现）+ Task Runner 并发控制 + Scheduler
// 语义对齐：waiting→running→终态；重试（retry_seq）、循环回跳（activation_seq）与上限
// min(max×3, max_loop_multiplier)；超时=终止信号（不走边、不重试、不回跳）；终止=停派发+取消 waiting+等在跑 OP 收敛。
use crate::executor;
use crate::process;
use crate::repo;
use crate::util::now_ms;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, RwLock, Semaphore};
use tokio::time::{sleep, Duration};
use tokio_cron_scheduler::{Job, JobScheduler};
use chrono::Local;

pub struct LiveRun {
    pub cancel: AtomicBool,
    pub reason: Mutex<Option<&'static str>>,   // "timeout" | "user" | "force"
    pub force_pending: AtomicBool,
    pub dispatch_gate: RwLock<()>,
    /// 当前批次正在执行的节点；取消发生时用于标记 cancel_requested。
    pub active_nodes: Mutex<HashSet<String>>,
    /// 最近一轮就绪但尚未派发的节点；取消时作为合成锚点候选。
    pub frontier_nodes: Mutex<Vec<String>>,
    /// 取消时冻结的快照，供终态锚点计算使用。
    pub cancel_frontier: Mutex<Vec<String>>,
}

pub type DbPool = r2d2::Pool<r2d2_sqlite::SqliteConnectionManager>;

pub struct App {
    pub db: DbPool,
    pub settings: Mutex<crate::settings::Settings>,
    pub run_dir: PathBuf,
    pub static_dir: PathBuf,
    pub live: Mutex<HashMap<String, Arc<LiveRun>>>,
    pub force_inflight: tokio::sync::Mutex<HashSet<String>>,
    /// Task Runner 唤醒信号：新建 waiting Run 后立即触发一轮扫描。
    pub runner_notify: Arc<Notify>,
    /// 已被 Runner 准入、尚未结束的 Run（含已准入但首个 step 尚未落库的极短窗口）。
    pub runner_active: Mutex<HashSet<String>>,
    /// Worker 并发上限：同时执行的 OP 数 = min(worker_pool_size, worker_max_concurrency)。
    pub worker_sem: Arc<Semaphore>,
    pub started_at: i64,
    pub shutdown: tokio::sync::watch::Sender<bool>,
}

impl App {
    pub fn live_of(&self, run_id: &str) -> Arc<LiveRun> {
        self.live.lock().unwrap().entry(run_id.to_string()).or_insert_with(|| Arc::new(LiveRun {
            cancel: AtomicBool::new(false),
            reason: Mutex::new(None),
            force_pending: AtomicBool::new(false),
            dispatch_gate: RwLock::new(()),
            active_nodes: Mutex::new(HashSet::new()),
            frontier_nodes: Mutex::new(Vec::new()),
            cancel_frontier: Mutex::new(Vec::new()),
        })).clone()
    }
    pub fn settings_snapshot(&self) -> crate::settings::Settings {
        let s = self.settings.lock().unwrap();
        crate::settings::Settings { value: s.value.clone(), path: s.path.clone(), run_dir: s.run_dir.clone(), db_version: s.db_version }
    }
    pub fn cancel(&self, run_id: &str, reason: &'static str) {
        let live = self.live_of(run_id);
        live.cancel.store(true, Ordering::SeqCst);
        *live.reason.lock().unwrap() = Some(reason);
    }
    /// 取消前快照：运行中节点 + 当前 ready 前沿；终态锚点计算只认这份快照。
    pub fn snapshot_cancel_frontier(&self, run_id: &str) -> Vec<String> {
        let live = self.live_of(run_id);
        let mut out: Vec<String> = live.active_nodes.lock().unwrap().iter().cloned().collect();
        for id in live.frontier_nodes.lock().unwrap().iter() {
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    }
    pub async fn begin_force(&self, run_id: &str) -> bool {
        self.force_inflight.lock().await.insert(run_id.to_string())
    }
    pub async fn end_force(&self, run_id: &str) {
        self.force_inflight.lock().await.remove(run_id);
    }
    pub async fn is_force_inflight(&self, run_id: &str) -> bool {
        self.force_inflight.lock().await.contains(run_id)
    }
    /// 持 dispatch_gate.write() 且重读 Run 为 active 后调用；顺序必须 pending → cancel。
    pub fn arm_force(&self, run_id: &str) {
        let live = self.live_of(run_id);
        live.force_pending.store(true, Ordering::SeqCst);
        *live.reason.lock().unwrap() = Some("force");
        live.cancel.store(true, Ordering::SeqCst);
    }
    /// 只读已有 live，不存在返回 false，不创建。
    pub fn force_pending(&self, run_id: &str) -> bool {
        self.live.lock().unwrap().get(run_id)
            .map(|l| l.force_pending.load(Ordering::SeqCst)).unwrap_or(false)
    }
    pub fn forget_live_if_terminal(&self, run_id: &str) {
        let status: Option<String> = db(self, |c| c.query_row(
            "SELECT status FROM job_runs WHERE run_id=?1", rusqlite::params![run_id], |r| r.get(0)).ok());
        if !matches!(status.as_deref(), Some("success") | Some("failed") | Some("timeout") | Some("cancelled")) {
            return;
        }
        self.live.lock().unwrap().remove(run_id);
    }
}

/// 将用户输入归一化为 `tokio-cron-scheduler` 可解析的 6/7 字段表达式。
/// 标准 5 字段 cron（分 时 日 月 周）在秒位补 `0`，其余 6/7 字段原样交给 crate。
pub fn normalize_cron(expr: &str) -> Result<String, String> {
    let expr = expr.trim();
    let n = expr.split_whitespace().count();
    match n {
        5 => Ok(format!("0 {}", expr)),
        6 | 7 => Ok(expr.to_string()),
        _ => Err(format!("需要 5/6/7 个字段，实际 {} 个", n)),
    }
}

/// 使用 `tokio-cron-scheduler` 的解析器校验 cron；返回归一化后的表达式。
pub fn validate_cron(expr: &str) -> Result<String, String> {
    let normalized = normalize_cron(expr)?;
    Job::new_async_tz(normalized.as_str(), Local, |_, _| Box::pin(async {}))
        .map_err(|e| e.to_string())?;
    Ok(normalized)
}

fn db<F, T>(app: &App, f: F) -> T
where F: FnOnce(&rusqlite::Connection) -> T {
    let conn = app.db.get().expect("获取数据库连接失败");
    f(&conn)
}

// ==================== Run 启动（Runner：per-round batch + running_max） ====================
/// 新建 waiting Run 后仅唤醒 Runner；实际派发统一由 `spawn_runner` 的扫描循环完成，
/// 这样 `runner_batch_size` 才能真实约束「单轮最多取多少条 waiting 候选」。
pub fn spawn_run(app: Arc<App>, _run_id: String) {
    app.runner_notify.notify_one();
}

struct RunnerSlot {
    app: Arc<App>,
    run_id: String,
}

impl Drop for RunnerSlot {
    fn drop(&mut self) {
        if let Ok(mut active) = self.app.runner_active.lock() {
            active.remove(&self.run_id);
        }
        // 终态 Run 清理 live 表；force 未收敛的 Run 仍保留，供强制终止继续处理。
        self.app.forget_live_if_terminal(&self.run_id);
        self.app.runner_notify.notify_one();
    }
}

/// Runner 常驻扫描：每轮按 created_at FIFO 取 `runner_batch_size` 条 waiting，
/// 在 `job_queue_running_max` 配额内准入；空闲时按 `runner_poll_interval_ms` 轮询，新建 Run 会立即唤醒。
pub fn spawn_runner(app: Arc<App>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(async move {
        loop {
            let poll = app.settings_snapshot().runner_poll_interval_ms();
            tokio::select! {
                _ = app.runner_notify.notified() => {}
                _ = sleep(Duration::from_millis(poll)) => {}
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() { break; }
                }
            }
            if *shutdown.borrow() { break; }
            fill_runner(&app).await;
        }
    });
}

async fn fill_runner(app: &Arc<App>) {
    let batch = app.settings_snapshot().runner_batch_size();
    let mut admitted_total = 0usize;
    loop {
        let s = app.settings_snapshot();
        let max = s.running_max().max(0) as usize;
        if max == 0 { return; }
        let active_count = app.runner_active.lock().map(|v| v.len()).unwrap_or(0);
        if active_count >= max { return; }
        let remaining = batch.saturating_sub(admitted_total);
        let want = remaining.min(max - active_count);
        if want == 0 { return; }
        // active 中的 Run 仍可能是 waiting（首个 step 尚未落库）；多取一些避免它们占满窗口。
        let fetch = want.saturating_add(active_count).min(10_000) as i64;
        let candidates = db(app, |c| repo::waiting_run_ids(c, Some(fetch)));
        if candidates.is_empty() { return; }
        let mut started = 0usize;
        for run_id in candidates {
            if admitted_total >= batch { return; }
            let mut active = match app.runner_active.lock() { Ok(v) => v, Err(_) => return };
            if active.len() >= max { return; }
            if !active.insert(run_id.clone()) { continue; }
            drop(active);
            let app2 = app.clone();
            let id2 = run_id.clone();
            tokio::spawn(async move {
                let _slot = RunnerSlot { app: app2.clone(), run_id: id2.clone() };
                let kind: String = db(&app2, |c| {
                    c.query_row("SELECT target_kind FROM job_runs WHERE run_id=?1", rusqlite::params![id2], |r| r.get(0)).unwrap_or_default()
                });
                if kind == "op" { drive_op(app2.clone(), id2.clone()).await; }
                else { drive_wf(app2.clone(), id2.clone()).await; }
            });
            started += 1;
            admitted_total += 1;
        }
        // 本轮候选全是已被其它轮准入的 Run，或已无更多 waiting：交给下一轮唤醒。
        if started < want || admitted_total >= batch { return; }
    }
}

/// 所有 Engine 终态写入的唯一入口：与强制终止的写锁互斥，pending 时放弃。
async fn engine_finalize(app: &App, live: &LiveRun, run_id: &str, status: &str,
                         terminated_by: Option<&str>, timeout_step: Option<&str>, timeout_op: Option<&str>) -> usize {
    let _gate = live.dispatch_gate.read().await;
    if live.force_pending.load(Ordering::SeqCst) {
        return 0;
    }
    let is_wf = db(app, |c| repo::run_by_id(c, run_id))
        .map(|r| r["target"]["kind"].as_str() == Some("workflow"))
        .unwrap_or(false);
    let anchors = if is_wf && matches!(status, "failed" | "cancelled") {
        let frontier = live.cancel_frontier.lock().unwrap().clone();
        match db(app, |c| crate::retry::anchors_for_terminal(c, run_id, status, &frontier)) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[engine] 计算重试锚点失败 {}: {}", run_id, e);
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    let cancel_mode = if status == "cancelled" { Some("graceful") } else { None };
    let n = db(app, |c| repo::finalize_run(
        c, run_id, status, terminated_by, timeout_step, timeout_op, cancel_mode, &anchors,
    ).unwrap_or(0));
    if n > 0 {
        if status == "success" {
            // 成功 Run 完成即物理删除本 Run 事件（crud-06）。
            db(app, |c| repo::delete_engine_events_for_run(c, run_id));
        } else {
            db(app, |c| repo::record_engine_event(
                c, run_id, "terminate", None, None,
                &serde_json::json!({
                    "status": status,
                    "terminatedBy": terminated_by,
                    "timeoutStepId": timeout_step,
                    "timeoutOpName": timeout_op,
                    "retryAnchorCount": anchors.len(),
                    "retryStepIds": anchors.iter().map(|a| a.step_id.clone()).collect::<Vec<_>>(),
                }),
            ));
        }
    }
    n
}

fn load_run(app: &App, run_id: &str) -> Option<Value> {
    db(app, |c| repo::run_by_id(c, run_id))
}

// ==================== 单 OP Run ====================
async fn drive_op(app: Arc<App>, run_id: String) {
    let live = app.live_of(&run_id);
    if live.cancel.load(Ordering::SeqCst) {
        if !live.force_pending.load(Ordering::SeqCst) {
            engine_finalize(&app, &live, &run_id, "cancelled", Some("cancelled"), None, None).await;
        }
        return;
    }
    let run = match load_run(&app, &run_id) { Some(r) => r, None => return };
    let rec = run["steps"].as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null);
    let record_id = rec["recordId"].as_str().unwrap_or("").to_string();
    let op_id = run["target"]["opId"].as_str().unwrap_or("").to_string();
    let op = match db(&app, |c| repo::op_by_id(c, &op_id)) { Some(o) => o, None => {
        engine_finalize(&app, &live, &run_id, "failed", Some("error"), None, None).await;
        return;
    } };
    let client_id = rec["clientId"].as_str().map(|s| s.to_string());
    let client = client_id.as_ref().and_then(|cid| db(&app, |c| repo::client_by_id(c, cid)));
    let Some(client) = client else {
        let started = now_ms();
        let gate = live.dispatch_gate.read().await;
        if live.cancel.load(Ordering::SeqCst) || live.force_pending.load(Ordering::SeqCst)
            || !db(&app, |c| repo::start_step(c, &record_id, &run_id, started)) {
            return;
        }
        drop(gate);
        let n = db(&app, |c| repo::finish_step(c, &record_id, "failed", &Value::Null, "", None,
            Some("OP 未绑定 Client 或 Client 不存在，无法执行"), false, started, 0));
        if n > 0 {
            engine_finalize(&app, &live, &run_id, "failed", Some("error"), None, None).await;
        }
        return;
    };
    let workspace = PathBuf::from(run["workspace"].as_str().unwrap_or("."));
    let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;
    let step_id = rec["stepId"].as_str().unwrap_or("op").to_string();
    let activation = rec["activationSeq"].as_i64().unwrap_or(1);
    let retry = rec["retrySeq"].as_i64().unwrap_or(1);
    let ids = executor::ExecIds { run_id: &run_id, step_id: &step_id, activation, retry };

    let started = now_ms();
    let _worker = app.worker_sem.clone().acquire_owned().await.ok();
    {
        let _gate = live.dispatch_gate.read().await;
        if live.cancel.load(Ordering::SeqCst) || live.force_pending.load(Ordering::SeqCst) {
            return;
        }
        if !db(&app, |c| repo::start_step(c, &record_id, &run_id, started)) {
            return;
        }
    }
    db(&app, |c| repo::record_engine_event(c, &run_id, "dispatch_step", Some(&step_id), None,
        &serde_json::json!({"activation": activation, "retry": retry})));
    let out = executor::execute(&client, &op, &run["inputs"], &workspace, timeout_ms, &ids).await;
    let n = {
        let _gate = live.dispatch_gate.read().await;
        if live.force_pending.load(Ordering::SeqCst) {
            0
        } else {
            db(&app, |c| repo::finish_step(c, &record_id, out.status, &out.outputs, &out.raw_output,
                out.exit_code, out.error.as_deref(), out.timed_out, started, out.duration_ms))
        }
    };
    if n > 0 {
        executor::cleanup_result_dir(&ids);
        db(&app, |c| repo::record_engine_event(c, &run_id, "step_completed", Some(&step_id), Some(out.status),
            &serde_json::json!({"exitCode": out.exit_code, "timedOut": out.timed_out})));
    }
    if n == 0 { return; }
    let (status, tby, ts, to) = match out.status {
        "timeout" => ("timeout", Some("timeout"), Some(run_id.as_str()), op["name"].as_str()),
        "success" => ("success", None, None, None),
        _ => ("failed", Some("error"), None, None),
    };
    engine_finalize(&app, &live, &run_id, status, tby, ts, to).await;
}

// ==================== Workflow Run（DAG 引擎） ====================
async fn drive_wf(app: Arc<App>, run_id: String) {
    let live = app.live_of(&run_id);
    let run = match load_run(&app, &run_id) { Some(r) => r, None => return };
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = match db(&app, |c| repo::wf_by_id(c, &wid)) { Some(w) => w, None => {
        engine_finalize(&app, &live, &run_id, "failed", Some("error"), None, None).await;
        return;
    } };
    let nodes: Vec<Value> = wf["nodes"].as_array().cloned().unwrap_or_default();
    let edges: Vec<Value> = wf["edges"].as_array().cloned().unwrap_or_default();
    let mut st: HashMap<String, &'static str> = HashMap::new();   // "from>to" → activated/dropped
    let mut run_failed = false;
    let mut triggers: std::collections::HashSet<String> = std::collections::HashSet::new();   // 本轮被(再)触发的节点

    let start_id = nodes.iter().find(|n| n["kind"].as_str() == Some("start"))
        .and_then(|n| n["workflowNodeId"].as_str().map(|s| s.to_string()));
    let end_id = nodes.iter().find(|n| n["kind"].as_str() == Some("end"))
        .and_then(|n| n["workflowNodeId"].as_str().map(|s| s.to_string()));

    let in_edges = group_edges(&edges, true);
    let out_edges = group_edges(&edges, false);
    let node_map: HashMap<String, Value> = nodes.iter()
        .filter(|n| n["kind"].as_str() == Some("op"))
        .map(|n| (n["workflowNodeId"].as_str().unwrap_or_default().to_string(), n.clone())).collect();
    let end_in: Vec<(String, String, String)> = end_id.as_ref()
        .and_then(|e| in_edges.get(e).cloned()).unwrap_or_default();

    // 重试场景：从多个锚点恢复；锚点入边视为已激活（复用已复制的上游上下文）。
    let resume_nodes: HashSet<String> = crate::retry::parse_retry_step_ids(&run).into_iter().collect();
    if resume_nodes.is_empty() {
        // Start 出边恒 activated（Start 无失败语义）→ 触发直接后继
        if let Some(sid) = &start_id {
            for (f, t, _) in out_edges.get(sid).cloned().unwrap_or_default() {
                st.insert(format!("{}>{}", f, t), "activated");
                triggers.insert(t);
            }
        }
    } else {
        for rn in &resume_nodes {
            for (f, t, _) in in_edges.get(rn).cloned().unwrap_or_default() {
                st.insert(format!("{}>{}", f, t), "activated");
            }
        }
    }
    let retry_scope: Option<HashSet<String>> = if resume_nodes.is_empty() {
        None
    } else {
        let src = run["retryFromRunId"].as_str().unwrap_or("").to_string();
        if src.is_empty() {
            Some(resume_nodes.clone())
        } else {
            db(&app, |c| {
                let anchors = repo::retry_anchor_records(c, &src);
                crate::retry::downstream_scope(c, &src, &anchors)
            }).ok().map(|s| if s.is_empty() { resume_nodes.clone() } else { s })
        }
    };
    // 复制到新 Run 的 success 记录没有 walk_edge 过程，重建其出边状态，否则汇合节点会被 AND-join 卡住。
    if !resume_nodes.is_empty() {
        for s in run["steps"].as_array().cloned().unwrap_or_default() {
            if s["status"].as_str() != Some("success") { continue; }
            let sid = s["stepId"].as_str().unwrap_or("");
            for (f, t, cond) in out_edges.get(sid).cloned().unwrap_or_default() {
                let act = if cond == "on_failure" { "dropped" } else { "activated" };
                st.insert(format!("{}>{}", f, t), act);
                if act == "activated" { triggers.insert(t); }
            }
        }
    }

    loop {
        // 终止检查：Workflow 只有用户取消（graceful/force）；强制终止由处理器负责终态。
        if live.cancel.load(Ordering::SeqCst) {
            if live.force_pending.load(Ordering::SeqCst) { return; }
            {
                let mut cf = live.cancel_frontier.lock().unwrap();
                if cf.is_empty() {
                    *cf = app.snapshot_cancel_frontier(&run_id);
                }
            }
            engine_finalize(&app, &live, &run_id, "cancelled", Some("cancelled"), None, None).await;
            return;
        }
        if run_failed {
            engine_finalize(&app, &live, &run_id, "failed", Some("error"), None, None).await;
            return;
        }

        // 计算就绪节点（AND-join：所有入边已决定且 ≥1 activated；无 waiting/running 记录）
        let running: HashSet<String> = db(&app, |c| {
            let mut stq = c.prepare("SELECT step_id FROM step_records WHERE run_id=?1 AND status IN ('waiting','running')").unwrap();
            stq.query_map(rusqlite::params![run_id], |r| r.get::<_, String>(0)).unwrap().filter_map(|x| x.ok()).collect()
        });
        let mut ready: Vec<String> = Vec::new();
        let mut progressed = false;
        for nid in node_map.keys() {
            if running.contains(nid) { continue; }
            if let Some(scope) = &retry_scope {
                if !scope.contains(nid) { continue; }
            }
            // 重试场景：仅锚点及下游重新执行；已复制的 success 记录不重复执行。
            if !resume_nodes.is_empty() && !resume_nodes.contains(nid)
                && db(&app, |c| node_has_records(c, &run_id, nid)) { continue; }
            let ins = in_edges.get(nid).cloned().unwrap_or_default();
            if ins.is_empty() { continue; }
            let decided = ins.iter().all(|(f, t, _)| st.contains_key(&format!("{}>{}", f, t)));
            let any_act = ins.iter().any(|(f, t, _)| st.get(&format!("{}>{}", f, t)) == Some(&"activated"));
            // 触发语义：节点仅在「首次」或「本轮被上游完成再触发（回跳/重入）」时派发
            let has_record = db(&app, |c| node_has_records(c, &run_id, nid));
            let triggered = triggers.contains(nid);
            // 未决定入边的源节点从未执行过（如循环回跳边、未走到的条件分支）→ 不阻塞首次派发（§15.3）；
            // 源节点已产生记录（在跑 / 已完成）→ 严格 AND-join 等待
            let blocked = ins.iter().any(|(f, _, _)| {
                !st.contains_key(&format!("{}>{}", f, nid)) && db(&app, |c| node_has_records(c, &run_id, f))
            });
            if any_act && !blocked && (!has_record || triggered) {
                ready.push(nid.clone());
            } else if decided && !any_act {
                // skipped 传播：全部入边 dropped → 出边置 dropped
                for (f, t, _) in out_edges.get(nid).cloned().unwrap_or_default() {
                    if st.insert(format!("{}>{}", f, t), "dropped").is_none() { progressed = true; }
                }
            }
        }
        *live.frontier_nodes.lock().unwrap() = ready.clone();
        if progressed { continue; }

        if ready.is_empty() {
            // 收敛判定：End 已到达（所有入边已决定且 ≥1 activated）且未置失败 → success；否则 failed（V11-B）
            let end_ok = end_reached_for(&end_in, &st);
            if end_ok && !run_failed {
                engine_finalize(&app, &live, &run_id, "success", None, None, None).await;
            } else {
                engine_finalize(&app, &live, &run_id, "failed", Some("error"), None, None).await;
            }
            return;
        }

        // 并发执行本轮就绪节点；join 后统一 walk_edge（同一节点多次 activation 串行：轮间收敛保证）
        let mut tasks = Vec::new();
        *live.active_nodes.lock().unwrap() = ready.iter().cloned().collect();
        live.frontier_nodes.lock().unwrap().clear();
        for nid in &ready {
            triggers.remove(nid);
        }
        for nid in ready {
            let node = match node_map.get(&nid) { Some(n) => n.clone(), None => continue };
            let app2 = app.clone();
            let run_id2 = run_id.clone();
            tasks.push(tokio::spawn(async move { run_node_once(app2, run_id2, node).await }));
        }
        let mut results: Vec<(String, String)> = Vec::new();
        for t in tasks {
            if let Ok(r) = t.await { results.push(r); }
        }
        live.active_nodes.lock().unwrap().clear();

        // walk_edge：按结果决定出边（V11-B / 循环上限）
        for (nid, status) in &results {
            match status.as_str() {
                "cancelled" => { continue; }   // 终止分支在下一轮收敛
                "loopcap" => { run_failed = true; continue; }
                _ => {}
            }
            for (f, t, cond) in out_edges.get(nid).cloned().unwrap_or_default() {
                let act = match status.as_str() {
                    "success" => if cond == "on_failure" { "dropped" } else { "activated" },
                    _ => if cond == "on_success" { "dropped" } else { "activated" },
                };
                st.insert(format!("{}>{}", f, t), act);
                if act == "activated" {
                    triggers.insert(t);   // 本轮 walk_edge 再触发目标节点（回跳/重入）
                }
            }
            let any_act = out_edges.get(nid).cloned().unwrap_or_default().iter()
                .any(|(f, t, _)| st.get(&format!("{}>{}", f, t)) == Some(&"activated"));
            // 节点自身状态不是锚点判据：执行后 Workflow 是否还能沿边继续才是。
            if !any_act {
                run_failed = true;
            }
        }
    }
}

fn node_has_records(c: &rusqlite::Connection, run_id: &str, node_id: &str) -> bool {
    c.query_row("SELECT 1 FROM step_records WHERE run_id=?1 AND step_id=?2 LIMIT 1",
        rusqlite::params![run_id, node_id], |_| Ok(())).is_ok()
}

/// End 到达语义：所有入边已决定且至少一条 activated（互斥条件下达到任一即可）
fn end_reached_for(end_in: &[(String, String, String)], st: &HashMap<String, &'static str>) -> bool {
    if end_in.is_empty() { return false; }
    let decided = end_in.iter().all(|(f, t, _)| st.contains_key(&format!("{}>{}", f, t)));
    let any_act = end_in.iter().any(|(f, t, _)| st.get(&format!("{}>{}", f, t)) == Some(&"activated"));
    decided && any_act
}

fn group_edges(edges: &[Value], by_target: bool) -> HashMap<String, Vec<(String, String, String)>> {
    let mut m: HashMap<String, Vec<(String, String, String)>> = HashMap::new();
    for e in edges {
        let f = e["from"].as_str().unwrap_or_default().to_string();
        let t = e["to"].as_str().unwrap_or_default().to_string();
        let c = e["condition"].as_str().unwrap_or("on_success").to_string();
        let key = if by_target { t.clone() } else { f.clone() };
        m.entry(key).or_default().push((f, t, c));
    }
    m
}

/// 单节点执行（含节点级重试：同 activation 内 retry_seq 递增；回跳 = 新 activation）
async fn run_node_once(app: Arc<App>, run_id: String, node: Value) -> (String, String) {
    let nid = node["workflowNodeId"].as_str().unwrap_or_default().to_string();
    let live = app.live_of(&run_id);
    let op_id = node["opId"].as_str().unwrap_or_default().to_string();
    let op = match db(&app, |c| repo::op_by_id(c, &op_id)) { Some(o) => o, None => return (nid, "failed".into()) };
    let client_id = node["clientId"].as_str().map(|s| s.to_string());
    let client = client_id.as_ref().and_then(|cid| db(&app, |c| repo::client_by_id(c, cid)));
    let run = load_run(&app, &run_id).unwrap_or(Value::Null);
    let workspace = PathBuf::from(run["workspace"].as_str().unwrap_or("."));

    // activation：已有记录 → 回跳重入 activation+1；否则 1
    let activation: i64 = db(&app, |c| {
        let a: i64 = c.query_row("SELECT COALESCE(MAX(activation_seq),0) FROM step_records WHERE run_id=?1 AND step_id=?2",
            rusqlite::params![run_id, nid], |r| r.get(0)).unwrap_or(0);
        a + 1
    });

    let retry_cfg = node["retry"].clone();
    let max_retry = retry_cfg["max"].as_i64().unwrap_or(1).max(1);
    let mult = app.settings_snapshot().loop_multiplier();
    let cap = if mult > 0 { (max_retry * 3).min(mult) } else { max_retry * 3 };

    let bindings = node["bindings"].clone();
    let mut retry_seq: i64 = 1;
    let mut attempts_in_act: i64 = 0;
    loop {
        if live.cancel.load(Ordering::SeqCst) { return (nid.clone(), "cancelled".into()); }
        // 循环上限（即将再次执行同一节点时判定）
        let total: i64 = db(&app, |c| {
            c.query_row("SELECT COUNT(*) FROM step_records WHERE run_id=?1 AND step_id=?2",
                rusqlite::params![run_id, nid], |r| r.get(0)).unwrap_or(0)
        });
        if total >= cap {
            return (nid.clone(), "loopcap".into());
        }

        let inputs = resolve_bindings(&run, &bindings, &app, &run_id);
        let ws_str = workspace.to_string_lossy().to_string();
        let started = now_ms();
        let created = started.to_string();
        let _worker = app.worker_sem.clone().acquire_owned().await.ok();
        let record_id = {
            let _gate = live.dispatch_gate.read().await;
            if live.cancel.load(Ordering::SeqCst) || live.force_pending.load(Ordering::SeqCst) {
                return (nid.clone(), "cancelled".into());
            }
            let rid = match db(&app, |c| repo::insert_step_if_run_active(c, &run_id, &nid, activation, retry_seq,
                &op, None, client_id.as_deref(), "step", &inputs, &ws_str, "waiting", &created)) {
                Some(v) => v,
                None => return (nid.clone(), "cancelled".into()),
            };
            if !db(&app, |c| repo::start_step(c, &rid, &run_id, started)) {
                return (nid.clone(), "cancelled".into());
            }
            rid
        };
        db(&app, |c| repo::record_engine_event(c, &run_id, "dispatch_step", Some(&nid), None,
            &serde_json::json!({"activation": activation, "retry": retry_seq})));
        let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;
        let ids = executor::ExecIds { run_id: &run_id, step_id: &nid, activation, retry: retry_seq };
        // 未绑定/不存在 Client：该步直接失败，绝不静默回退为 bash 执行
        let out = match &client {
            Some(c) => executor::execute(c, &op, &inputs, &workspace, timeout_ms, &ids).await,
            None => executor::ExecOutcome {
                status: "failed", outputs: Value::Null, raw_output: String::new(),
                error: Some("op 节点未绑定 Client 或 Client 不存在，无法执行".into()),
                exit_code: None, timed_out: false, duration_ms: 0,
            },
        };
        let n = {
            let _gate = live.dispatch_gate.read().await;
            if live.force_pending.load(Ordering::SeqCst) {
                0
            } else {
                db(&app, |c| repo::finish_step(c, &record_id, out.status, &out.outputs, &out.raw_output,
                    out.exit_code, out.error.as_deref(), out.timed_out, started, out.duration_ms))
            }
        };
        // 先写库、后删目录：终态对前端可见后才清理临时结果目录。
        // 强制终止或条件更新未命中时保留目录，交给强制终止处理器读取/清理。
        if n > 0 {
            executor::cleanup_result_dir(&ids);
            db(&app, |c| repo::record_engine_event(c, &run_id, "step_completed", Some(&nid), Some(out.status),
                &serde_json::json!({"activation": activation, "retry": retry_seq, "exitCode": out.exit_code, "timedOut": out.timed_out})));
        }
        if n == 0 {
            return (nid.clone(), "cancelled".into());
        }

        if out.status == "timeout" {
            // Workflow 内 op 节点超时按失败处理：不走边、不重试、不回跳；由 drive_wf 按失败出边规则收敛。
            // 独立 OP Run 的超时仍由 drive_op 终态化，不在此处改 Run 状态。
            return (nid.clone(), "timeout".into());
        }

        attempts_in_act += 1;
        let on = retry_cfg["on"].as_str().unwrap_or("");
        let matched = (on == "failure" && out.status == "failed") || (on == "success" && out.status == "success");
        if matched && attempts_in_act < max_retry {
            let backoff = retry_backoff(&retry_cfg, attempts_in_act);
            db(&app, |c| repo::record_engine_event(c, &run_id, "apply_retry", Some(&nid), Some(out.status),
                &serde_json::json!({"activation": activation, "retry": retry_seq, "backoffMs": backoff})));
            sleep(Duration::from_millis(backoff.min(1200) as u64)).await;
            retry_seq += 1;
            continue;
        }
        return (nid.clone(), out.status.to_string());
    }
}

fn retry_backoff(retry: &Value, attempts: i64) -> i64 {
    let base = retry["interval"].as_i64().unwrap_or(500).max(1);
    match retry["backoff"].as_str().unwrap_or("constant") {
        "linear" => base * attempts.max(1),
        "exponential" => base * (1i64 << (attempts.max(1) - 1).min(10)),
        _ => base,
    }
}

/// 绑定解析（literal / workflow_input / node_output）
fn resolve_bindings(run: &Value, bindings: &Value, app: &App, run_id: &str) -> Value {
    let mut out = serde_json::Map::new();
    if let Some(obj) = bindings.as_object() {
        for (k, b) in obj {
            let v = match b["kind"].as_str().unwrap_or("literal") {
                "workflow_input" => run["inputs"][b["inputName"].as_str().unwrap_or("")].clone(),
                "node_output" => {
                    let src = b["workflowNodeId"].as_str().or_else(|| b["nodeId"].as_str()).unwrap_or("").to_string();
                    let name = b["outputName"].as_str().unwrap_or("").to_string();
                    db(app, |c| {
                        c.query_row(
                            "SELECT outputs FROM step_records WHERE run_id=?1 AND step_id=?2 AND outputs IS NOT NULL ORDER BY created_at_ms DESC, activation_seq DESC LIMIT 1",
                            rusqlite::params![run_id, src],
                            |r| {
                                let s: String = r.get(0).unwrap_or_default();
                                let parsed: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
                                Ok(parsed.get(&name).cloned().unwrap_or(Value::Null))
                            }).unwrap_or(Value::Null)
                    })
                }
                _ => b["value"].clone(),
            };
            out.insert(k.clone(), v);
        }
    }
    Value::Object(out)
}

// ==================== 启动恢复（服务重启自动终止遗留 active Run） ====================
pub async fn recover_stale_runs(app: &App) -> Result<(), String> {
    let cleanup = process::cleanup_startup(&app.run_dir).await;
    let runs = db(app, |c| repo::active_runs(c));
    let mut runs_cancelled = 0;
    for run_id in &runs {
        match db(app, |c| repo::cancel_run_immediately(c, run_id, "服务重启自动终止", &HashMap::new(), "force", &[])) {
            Ok(true) => runs_cancelled += 1,
            Ok(false) => {}
            Err(e) => return Err(format!("启动恢复取消 Run {} 失败: {}", run_id, e)),
        }
    }
    log::info!(
        "启动恢复完成：killed={} already_exited={} failed={} runs_cancelled={}",
        cleanup.killed, cleanup.already_exited, cleanup.failed, runs_cancelled
    );
    Ok(())
}

/// 运行历史 + Engine 事件清理：仅终态 Run；Run 日志随记录删除。
/// 返回 (deleted_runs, soft_events, hard_events)。
pub fn cleanup_retention(app: &App) -> (usize, usize, usize) {
    let s = app.settings_snapshot();
    let now = now_ms();
    let deleted = db(app, |c| repo::cleanup_history(c, s.history_max_per_job(), s.history_max_total(), s.history_max_age_days(), now));
    for run_id in &deleted {
        let path = app.run_dir.join("logs").join("runs").join(format!("{}.log", run_id));
        let _ = std::fs::remove_file(path);
    }
    let (soft, hard) = db(app, |c| repo::cleanup_engine_events(c, s.engine_event_retention_days(), now));
    if !deleted.is_empty() || soft > 0 || hard > 0 {
        log::info!("保留策略清理完成：runs={} events_soft={} events_hard={}", deleted.len(), soft, hard);
    }
    (deleted.len(), soft, hard)
}

/// 定时 Job 注册上限：按 jobId 稳定排序截断，返回 (保留集合, 被忽略数)。
fn cap_desired(
    desired: HashMap<String, (String, String)>,
    limit: usize,
) -> (HashMap<String, (String, String)>, usize) {
    let over = desired.len().saturating_sub(limit);
    if over == 0 {
        return (desired, 0);
    }
    let mut selected: Vec<(String, (String, String))> = desired.into_iter().collect();
    selected.sort_by(|a, b| a.0.cmp(&b.0));
    selected.truncate(limit);
    (selected.into_iter().collect(), over)
}

// ==================== Scheduler（tokio-cron-scheduler 驱动，固定 skip 语义） ====================
/// 使用 `tokio-cron-scheduler` 解析 cron 并按本机时区触发。
/// 后台每秒与数据库对账一次：新增/修改 cron/启停/失效 Job 会同步注册或移除。
pub fn spawn_scheduler(app: Arc<App>, mut shutdown: tokio::sync::watch::Receiver<bool>) {
    tokio::spawn(async move {
        let scheduler = match JobScheduler::new().await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[scheduler] 初始化失败: {e}");
                return;
            }
        };
        if let Err(e) = scheduler.start().await {
            eprintln!("[scheduler] 启动失败: {e}");
            return;
        }

        // jobId -> (已注册的 Job 句柄, 原始 cron, 归一化 cron)；句柄用于后续 remove
        let mut registered: HashMap<String, (Job, String, String)> = HashMap::new();
        let mut last_over_limit: Option<usize> = None;
        let mut ticks: u64 = 0;
        loop {
            // 每 60 秒顺带执行一次保留策略清理（与 Scheduler 对账共用常驻任务）。
            if ticks % 60 == 0 {
                cleanup_retention(&app);
            }
            ticks = ticks.wrapping_add(1);
            let jobs = db(&app, |c| repo::list_jobs(c));
            let max_jobs = app.settings_snapshot().scheduler_max_jobs().max(0) as usize;
            // jobId -> (归一化 cron, 原始 cron)
            let mut desired: HashMap<String, (String, String)> = HashMap::new();

            for job in &jobs {
                let trig = &job["trigger"];
                if trig["kind"].as_str() != Some("schedule") { continue; }
                if !job["enabled"].as_bool().unwrap_or(false) { continue; }
                if job["needsUpdate"].as_bool().unwrap_or(false) { continue; }

                let job_id = job["jobId"].as_str().unwrap_or_default().to_string();
                if job_id.is_empty() { continue; }
                let cron = trig["cron"].as_str().unwrap_or("");
                // 原始表达式未变则沿用已注册结果，避免每秒重复解析
                if let Some((_, raw, normalized)) = registered.get(&job_id) {
                    if raw == cron {
                        desired.insert(job_id, (normalized.clone(), raw.clone()));
                        continue;
                    }
                }
                let normalized = match validate_cron(cron) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("[scheduler] job={job_id} cron 非法 ({cron}): {e}");
                        continue;
                    }
                };
                desired.insert(job_id, (normalized, cron.to_string()));
            }

            // 上限：按 jobId 稳定截断，避免每秒对账时注册集合抖动；超限只记录一次日志。
            let (desired, over) = cap_desired(desired, max_jobs);
            if last_over_limit != Some(over) {
                if over > 0 {
                    log::warn!("[scheduler] 已启用定时 Job 数超过上限 {}，本次忽略 {} 个（按 jobId 排序）", max_jobs, over);
                }
                last_over_limit = Some(over);
            }

            // 移除已删除、停用、needsUpdate 或 cron 已变化的旧注册
            let stale: Vec<String> = registered
                .iter()
                .filter(|(id, (_, _, sig))| desired.get(*id).map(|(s, _)| s) != Some(sig))
                .map(|(id, _)| id.clone())
                .collect();
            for id in stale {
                if let Some((old, _, _)) = registered.remove(&id) {
                    if let Err(e) = scheduler.remove(&old.guid()).await {
                        eprintln!("[scheduler] 移除 job={id} 失败: {e}");
                    }
                }
            }

            // 注册新增或 cron 已变化的 Job
            for (job_id, (normalized, raw)) in desired {
                if registered.contains_key(&job_id) { continue; }
                let app2 = app.clone();
                let id2 = job_id.clone();
                let built = Job::new_async_tz(normalized.as_str(), Local, move |_, _| {
                    let app = app2.clone();
                    let job_id = id2.clone();
                    Box::pin(async move { fire_scheduled_job(app, job_id).await; })
                });
                match built {
                    Ok(job) => {
                        let handle = job.clone();
                        match scheduler.add(job).await {
                            Ok(_) => { registered.insert(job_id, (handle, raw, normalized)); }
                            Err(e) => eprintln!("[scheduler] 注册 job={job_id} 失败: {e}"),
                        }
                    }
                    Err(e) => eprintln!("[scheduler] 构建 job={job_id} 失败: {e}"),
                }
            }

            tokio::select! {
                _ = sleep(Duration::from_secs(1)) => {}
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });
}

/// cron 到点回调：重新读取 Job 当前状态并执行既有的并发/在途检查。
async fn fire_scheduled_job(app: Arc<App>, job_id: String) {
    let job = match db(&app, |c| repo::job_by_id(c, &job_id)) {
        Some(j) => j,
        None => return,
    };
    let trig = &job["trigger"];
    if trig["kind"].as_str() != Some("schedule") { return; }
    if !job["enabled"].as_bool().unwrap_or(false) { return; }
    if job["needsUpdate"].as_bool().unwrap_or(false) { return; }

    if db(&app, |c| repo::job_has_active(c, &job_id)) { return; }
    let waiting_max = app.settings_snapshot().waiting_max();
    if db(&app, |c| repo::count_runs_status(c, &["waiting"])) >= waiting_max { return; }
    if let Some(rid) = create_run_for_job(&app, &job, "schedule") {
        spawn_run(app.clone(), rid);
    }
}

/// 由 Job 创建 persistent Run（快照 target/inputs/workspace；triggered_by=manual/schedule）
pub fn create_run_for_job(app: &App, job: &Value, triggered_by: &str) -> Option<String> {
    let t = &job["target"];
    let now = now_ms().to_string();
    let run_id = crate::util::uuid32();
    let job_id = job["jobId"].as_str().unwrap_or("").to_string();
    let name = job["name"].as_str().unwrap_or("").to_string();
    let target_kind = t["kind"].as_str().unwrap_or("op").to_string();
    let (target_id, target_version, target_name) = if target_kind == "op" {
        let op = db(app, |c| repo::op_by_id(c, t["opId"].as_str().unwrap_or("")));
        let op = op?;
        (op["opId"].as_str().unwrap_or("").to_string(), op["version"].as_i64().unwrap_or(1), op["name"].as_str().unwrap_or("").to_string())
    } else {
        let wf = db(app, |c| repo::wf_by_id(c, t["workflowId"].as_str().unwrap_or("")));
        let wf = wf?;
        (wf["workflowId"].as_str().unwrap_or("").to_string(), wf["version"].as_i64().unwrap_or(1), wf["name"].as_str().unwrap_or("").to_string())
    };
    let jv = job["version"].as_i64();
    let inputs = serde_json::to_string(&job["inputs"]).unwrap_or("{}".into());
    let workspace = job["workspace"].as_str().unwrap_or("").to_string();
    let waiting_max = app.settings_snapshot().waiting_max();
    let created = db(app, |c| {
        // BEGIN IMMEDIATE 串行化 waiting 计数与插入，避免多连接 check-then-insert 竞态。
        if c.execute_batch("BEGIN IMMEDIATE").is_err() { return false; }
        let ok = repo::count_runs_status(c, &["waiting"]) < waiting_max
            && c.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)
                 VALUES(?1,?2,'persistent',?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'waiting',?13,?13)",
                rusqlite::params![run_id, job_id, jv, name, triggered_by, target_kind, target_id, target_version, target_name, name, inputs, workspace, now],
            ).is_ok();
        if ok {
            let recorded = repo::record_engine_event(c, &run_id, "engine_start", None, None,
                &serde_json::json!({"kind":"persistent","targetKind":target_kind,"triggeredBy":triggered_by}));
            if !recorded {
                let _ = c.execute_batch("ROLLBACK");
                return false;
            }
        }
        let _ = c.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" });
        ok
    });
    if !created { return None; }
    // target=op：预置单条 waiting step（step_id = run_id，clientId 来自 target）；workflow 的步骤由引擎派发时创建
    if target_kind == "op" {
        if let Some(op) = db(app, |c| repo::op_by_id(c, &target_id)) {
            let cid = t["clientId"].as_str().map(|s| s.to_string());
            db(app, |c| repo::insert_step(c, &run_id, &run_id, 1, 1, &op, None, cid.as_deref(), "job", &job["inputs"], &workspace, "waiting", &now));
        }
    }
    Some(run_id)
}

/// virtual Run（单次执行 OP / Workflow）：kind=op 预置单步；workflow 不预置（引擎派发时创建）
pub fn create_virtual_run(app: &App, kind: &str, def: &Value, inputs: &Value, workspace: &str,
                          client_id: Option<&str>, triggered_by: &str) -> Option<String> {
    let now = now_ms().to_string();
    let run_id = crate::util::uuid32();
    let name = def["name"].as_str().unwrap_or("").to_string();
    // 直接执行 OP / Workflow：运行历史中的 Job 名称使用对象名称。
    // Job 已删除后的 rerun/retry 仍保持空快照，由前端按 virtual 退化为“单次执行”。
    let job_name = if triggered_by == "single_op" || triggered_by == "single_workflow" {
        Some(name.as_str())
    } else {
        None
    };
    let target_kind = kind.to_string();
    let def_id = if kind == "op" { def["opId"].as_str().unwrap_or("") } else { def["workflowId"].as_str().unwrap_or("") };
    let version = def["version"].as_i64().unwrap_or(1);
    let waiting_max = app.settings_snapshot().waiting_max();
    let created = db(app, |c| {
        // 与 persistent 一致：BEGIN IMMEDIATE 内完成 waiting 计数、插入与 engine_start 事件。
        if c.execute_batch("BEGIN IMMEDIATE").is_err() { return false; }
        let ok = repo::count_runs_status(c, &["waiting"]) < waiting_max
            && c.execute(
                "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)
                 VALUES(?1,?2,'virtual',NULL,?3,?4,?5,?6,?7,?8,?8,?9,?10,'waiting',?11,?11)",
                rusqlite::params![run_id, crate::util::uuid32(), job_name, triggered_by, target_kind, def_id, version, name,
                    serde_json::to_string(inputs).unwrap(), workspace, now],
            ).is_ok();
        if ok {
            let recorded = repo::record_engine_event(c, &run_id, "engine_start", None, None,
                &serde_json::json!({"kind":"virtual","targetKind":target_kind,"triggeredBy":triggered_by}));
            if !recorded {
                let _ = c.execute_batch("ROLLBACK");
                return false;
            }
        }
        let _ = c.execute_batch(if ok { "COMMIT" } else { "ROLLBACK" });
        ok
    });
    if !created { return None; }
    if kind == "op" {
        let op = def.clone();
        let inputs_v = inputs.clone();
        let ws = workspace.to_string();
        let cid = client_id.map(|s| s.to_string());
        db(app, |c| repo::insert_step(c, &run_id, &run_id, 1, 1, &op, None, cid.as_deref(), "job", &inputs_v, &ws, "waiting", &now));
    }
    Some(run_id)
}

#[cfg(test)]
#[path = "tests/engine.rs"]
mod tests;
