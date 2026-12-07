// 编排引擎（crud-03 4.3/4.4 简化实现）+ Task Runner 并发控制 + Scheduler
// 语义对齐：waiting→running→终态；重试（retry_seq）、循环回跳（activation_seq）与上限
// min(max×3, max_loop_multiplier)；超时=终止信号（不走边、不重试、不回跳）；终止=停派发+取消 waiting+等在跑 OP 收敛。
use crate::executor;
use crate::repo;
use crate::util::now_ms;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::time::{sleep, Duration};

pub struct LiveRun {
    pub cancel: AtomicBool,
    pub reason: Mutex<Option<&'static str>>,   // "timeout" | "user"
}

pub struct App {
    pub db: Mutex<rusqlite::Connection>,
    pub settings: Mutex<crate::settings::Settings>,
    pub run_dir: PathBuf,
    pub static_dir: PathBuf,
    pub live: Mutex<HashMap<String, Arc<LiveRun>>>,
    pub started_at: i64,
    pub fired: Mutex<HashSet<(String, i64)>>,
}

impl App {
    pub fn live_of(&self, run_id: &str) -> Arc<LiveRun> {
        self.live.lock().unwrap().entry(run_id.to_string()).or_insert_with(|| Arc::new(LiveRun {
            cancel: AtomicBool::new(false),
            reason: Mutex::new(None),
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
}

pub fn cron_matches(cron: &str, at_ms: i64) -> bool {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    if fields.len() != 5 { return false; }
    let (min, hour, day, mon, dow) = split_local(at_ms);
    field_match(fields[0], min) && field_match(fields[1], hour) && field_match(fields[2], day)
        && field_match(fields[3], mon) && field_match(fields[4], dow)
}

/// cron 的“本机时区”时间分量（固定 Local，含夏令时）。
/// Windows 下用 `SystemTimeToTzSpecificLocalTime` 转换；其他平台退回 UTC（项目部署目标为 Windows）。
pub fn split_local(at_ms: i64) -> (i64, i64, i64, i64, i64) {
    #[cfg(windows)]
    {
        local_parts_from_utc_ms(at_ms)
    }
    #[cfg(not(windows))]
    {
        split_utc(at_ms)
    }
}

/// 纯 UTC 时间分量（0=周日），用于测试和时区转换的输入。
pub fn split_utc(at_ms: i64) -> (i64, i64, i64, i64, i64) {
    let secs = at_ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let (y, mo, d) = civil_from_days(days);
    let dow = (days + 4).rem_euclid(7);   // 1970-01-01 = 周四 → 0=周日
    let _ = y;
    (min, hour, d, mo, dow)
}

#[cfg(windows)]
#[repr(C)]
pub(crate) struct WinSystemTime {
    pub(crate) w_year: u16,
    pub(crate) w_month: u16,
    pub(crate) w_day_of_week: u16,
    pub(crate) w_day: u16,
    pub(crate) w_hour: u16,
    pub(crate) w_minute: u16,
    pub(crate) w_second: u16,
    pub(crate) w_milliseconds: u16,
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    pub(crate) fn SystemTimeToTzSpecificLocalTime(
        time_zone_information: *const core::ffi::c_void,
        universal_time: *const WinSystemTime,
        local_time: *mut WinSystemTime,
    ) -> i32;
}

#[cfg(windows)]
fn local_parts_from_utc_ms(at_ms: i64) -> (i64, i64, i64, i64, i64) {
    let (min, hour, day, mon, dow) = split_utc(at_ms);
    let secs = at_ms.div_euclid(1000);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, mo, d) = civil_from_days(days);
    let utc = WinSystemTime {
        w_year: y as u16,
        w_month: mo as u16,
        w_day_of_week: 0,
        w_day: d as u16,
        w_hour: hour as u16,
        w_minute: min as u16,
        w_second: (rem % 60) as u16,
        w_milliseconds: (rem % 1000) as u16,
    };
    let mut local: WinSystemTime = unsafe { std::mem::zeroed() };
    // 传 null 表示使用当前系统时区；API 会按目标日期处理夏令时。
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
    if ok == 0 {
        // 转换失败时退回 UTC，至少保持调度器可用。
        return (min, hour, day, mon, dow);
    }
    let local_dow = (days_from_civil(
        local.w_year as i64,
        local.w_month as i64,
        local.w_day as i64,
    ) + 4)
        .rem_euclid(7);
    (
        local.w_minute as i64,
        local.w_hour as i64,
        local.w_day as i64,
        local.w_month as i64,
        local_dow,
    )
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as i64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn field_match(field: &str, val: i64) -> bool {
    field.split(',').any(|p| {
        if p == "*" { return true; }
        if let Some(st) = p.strip_prefix("*/") {
            let n: i64 = st.parse().unwrap_or(1);
            return n > 0 && val % n == 0;
        }
        if let Some(idx) = p.find('-') {
            let a: i64 = p[..idx].parse().unwrap_or(-1);
            let b: i64 = p[idx + 1..].parse().unwrap_or(-1);
            return a >= 0 && b >= 0 && val >= a && val <= b;
        }
        p.parse::<i64>().map(|n| n == val).unwrap_or(false)
    })
}

fn db<F, T>(app: &App, f: F) -> T
where F: FnOnce(&rusqlite::Connection) -> T {
    let conn = app.db.lock().unwrap();
    f(&conn)
}

// ==================== Run 启动（Runner：并发配额 + waiting→running） ====================
pub fn spawn_run(app: Arc<App>, run_id: String) {
    tokio::spawn(async move {
        loop {
            if app.live_of(&run_id).cancel.load(Ordering::SeqCst) {
                db(&app, |c| repo::finalize_run(c, &run_id, "cancelled", Some("cancelled"), None, None));
                app.live.lock().unwrap().remove(&run_id);
                return;
            }
            let (running, rmax) = db(&app, |c| {
                let n = repo::count_runs_status(c, &["running", "terminating"]);
                (n, app.settings_snapshot().running_max())
            });
            if running < rmax {
                break;   // run 保持 waiting；running 状态由首个 step 落库时翻转（running ⇒ step 已存在）
            }
            sleep(Duration::from_millis(150)).await;
        }
        let kind: String = db(&app, |c| {
            c.query_row("SELECT target_kind FROM job_runs WHERE run_id=?1", rusqlite::params![run_id], |r| r.get(0)).unwrap_or_default()
        });
        if kind == "op" { drive_op(app.clone(), run_id.clone()).await; } else { drive_wf(app.clone(), run_id.clone()).await; }
        app.live.lock().unwrap().remove(&run_id);
    });
}

fn load_run(app: &App, run_id: &str) -> Option<Value> {
    db(app, |c| repo::run_by_id(c, run_id))
}

// ==================== 单 OP Run ====================
async fn drive_op(app: Arc<App>, run_id: String) {
    let run = match load_run(&app, &run_id) { Some(r) => r, None => return };
    let rec = run["steps"].as_array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null);
    let record_id = rec["recordId"].as_str().unwrap_or("").to_string();
    let op_id = run["target"]["opId"].as_str().unwrap_or("").to_string();
    let op = match db(&app, |c| repo::op_by_id(c, &op_id)) { Some(o) => o, None => {
        db(&app, |c| repo::finalize_run(c, &run_id, "failed", Some("error"), None, None));
        return;
    } };
    let client_id = rec["clientId"].as_str().map(|s| s.to_string());
    let client = client_id.as_ref().and_then(|cid| db(&app, |c| repo::client_by_id(c, cid)));
    // 未绑定/不存在 Client：该步直接失败，绝不静默回退为 bash 执行（否则 python/powershell 正文会被 bash 解释）
    let Some(client) = client else {
        let now = now_ms();
        db(&app, |c| repo::update_step_status(c, &record_id, "running", Some(now), None));
        db(&app, |c| repo::finish_step(c, &record_id, "failed", &Value::Null, "", None,
            Some("OP 未绑定 Client 或 Client 不存在，无法执行"), false, now, 0));
        db(&app, |c| repo::finalize_run(c, &run_id, "failed", Some("error"), None, None));
        return;
    };
    let workspace = PathBuf::from(run["workspace"].as_str().unwrap_or("."));
    let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;

    let now = now_ms();
    // step 置 running 的同一批次翻转 run 状态（running ⇒ step 已存在，terminate 可见）
    db(&app, |c| {
        repo::update_step_status(c, &record_id, "running", Some(now), None);
        repo::flip_run_running(c, &run_id, &now.to_string());
    });
    let step_id = rec["stepId"].as_str().unwrap_or("op").to_string();
    let activation = rec["activationSeq"].as_i64().unwrap_or(1);
    let retry = rec["retrySeq"].as_i64().unwrap_or(1);
    let out = executor::execute(&client, &op, &run["inputs"], &workspace, timeout_ms,
        &executor::ExecIds { run_id: &run_id, step_id: &step_id, activation, retry }).await;
    db(&app, |c| repo::finish_step(c, &record_id, out.status, &out.outputs, &out.raw_output,
        out.exit_code, out.error.as_deref(), out.timed_out, now, out.duration_ms));
    match out.status {
        "timeout" => db(&app, |c| repo::finalize_run(c, &run_id, "timeout", Some("timeout"), Some(&run_id), op["name"].as_str())),
        "success" => db(&app, |c| repo::finalize_run(c, &run_id, "success", None, None, None)),
        _ => db(&app, |c| repo::finalize_run(c, &run_id, "failed", Some("error"), None, None)),
    }
}

// ==================== Workflow Run（DAG 引擎） ====================
async fn drive_wf(app: Arc<App>, run_id: String) {
    let live = app.live_of(&run_id);
    let run = match load_run(&app, &run_id) { Some(r) => r, None => return };
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = match db(&app, |c| repo::wf_by_id(c, &wid)) { Some(w) => w, None => {
        db(&app, |c| repo::finalize_run(c, &run_id, "failed", Some("error"), None, None));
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

    // Start 出边恒 activated（Start 无失败语义）→ 触发直接后继
    if let Some(sid) = &start_id {
        for (f, t, _) in out_edges.get(sid).cloned().unwrap_or_default() {
            st.insert(format!("{}>{}", f, t), "activated");
            triggers.insert(t);
        }
    }

    // 重试场景：从失败 step 开始（已成功节点保留不重复执行）——该节点入边视为已激活（复用上下文）
    let resume_node: Option<String> = run["retryFromStepId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string());
    if let Some(rn) = &resume_node {
        for (f, t, _) in in_edges.get(rn).cloned().unwrap_or_default() {
            st.insert(format!("{}>{}", f, t), "activated");
        }
    }

    loop {
        // 终止检查（用户终止 / 超时 / 循环上限收敛）：不 kill 在跑 OP —— 本引擎按轮推进，轮间无在飞
        if live.cancel.load(Ordering::SeqCst) {
            let reason = *live.reason.lock().unwrap();
            let status = if reason == Some("timeout") { "timeout" } else { "cancelled" };
            let tby = if reason == Some("timeout") { "timeout" } else { "cancelled" };
            let (ts, to) = if reason == Some("timeout") {
                let r = load_run(&app, &run_id).unwrap_or(Value::Null);
                (Some(r["timeoutStepId"].as_str().unwrap_or("").to_string()), Some(r["timeoutOpName"].as_str().unwrap_or("").to_string()))
            } else { (None, None) };
            db(&app, |c| repo::finalize_run(c, &run_id, status, Some(tby), ts.as_deref(), to.as_deref()));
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
            // 重试场景：已成功的节点不重复执行（仅失败节点重跑）
            if resume_node.is_some() && resume_node.as_deref() != Some(nid.as_str())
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
        if progressed { continue; }

        if ready.is_empty() {
            // 收敛判定：End 已到达（所有入边已决定且 ≥1 activated）且未置失败 → success；否则 failed（V11-B）
            let end_ok = end_reached_for(&end_in, &st);
            if end_ok && !run_failed {
                db(&app, |c| repo::finalize_run(c, &run_id, "success", None, None, None));
            } else {
                db(&app, |c| repo::finalize_run(c, &run_id, "failed", Some("error"), None, None));
            }
            return;
        }

        // 并发执行本轮就绪节点；join 后统一 walk_edge（同一节点多次 activation 串行：轮间收敛保证）
        let mut tasks = Vec::new();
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

        // walk_edge：按结果决定出边（V11-B / 超时终止 / 循环上限）
        let mut timeout_hit = false;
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
            if status == "failed" {
                let any_act = out_edges.get(nid).cloned().unwrap_or_default().iter()
                    .any(|(f, t, _)| st.get(&format!("{}>{}", f, t)) == Some(&"activated"));
                if !any_act { run_failed = true; }   // V11-B：未接住的失败 → 整个 Run failed
            }
            if status == "timeout" { timeout_hit = true; }
        }

        if timeout_hit {
            live.cancel.store(true, Ordering::SeqCst);
            *live.reason.lock().unwrap() = Some("timeout");
            continue;   // 下一轮进入终止分支（本轮已 join，无在飞）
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
        let created = now_ms().to_string();
        let record_id = db(&app, |c| {
            let rid = repo::insert_step(c, &run_id, &nid, activation, retry_seq, &op, None,
                client_id.as_deref(), "step", &inputs, &ws_str, "waiting", &created);
            // 首个 step 落库的同一批次翻转 run 状态（running ⇒ step 已存在，terminate 处理器可见）
            repo::flip_run_running(c, &run_id, &created);
            rid
        });
        let started = now_ms();
        db(&app, |c| repo::update_step_status(c, &record_id, "running", Some(started), None));
        let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;
        // 未绑定/不存在 Client：该步直接失败，绝不静默回退为 bash 执行
        let out = match &client {
            Some(c) => executor::execute(c, &op, &inputs, &workspace, timeout_ms,
                &executor::ExecIds { run_id: &run_id, step_id: &nid, activation, retry: retry_seq }).await,
            None => executor::ExecOutcome {
                status: "failed", outputs: Value::Null, raw_output: String::new(),
                error: Some("op 节点未绑定 Client 或 Client 不存在，无法执行".into()),
                exit_code: None, timed_out: false, duration_ms: 0,
            },
        };
        db(&app, |c| repo::finish_step(c, &record_id, out.status, &out.outputs, &out.raw_output,
            out.exit_code, out.error.as_deref(), out.timed_out, started, out.duration_ms));

        if out.status == "timeout" {
            // 超时是终止信号：不走边、不重试、不回跳；立即终止整个 Run
            db(&app, |c| {
                c.execute("UPDATE job_runs SET timeout_step_id=?2, timeout_op_name=?3 WHERE run_id=?1",
                    rusqlite::params![run_id, nid, op["name"].as_str().unwrap_or("")]).unwrap();
            });
            live.cancel.store(true, Ordering::SeqCst);
            *live.reason.lock().unwrap() = Some("timeout");
            return (nid.clone(), "timeout".into());
        }

        attempts_in_act += 1;
        let on = retry_cfg["on"].as_str().unwrap_or("");
        let matched = (on == "failure" && out.status == "failed") || (on == "success" && out.status == "success");
        if matched && attempts_in_act < max_retry {
            let backoff = retry_backoff(&retry_cfg, attempts_in_act);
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

// ==================== Scheduler（cron 到点触发，固定 skip 语义） ====================
pub fn spawn_scheduler(app: Arc<App>) {
    tokio::spawn(async move {
        loop {
            sleep(Duration::from_millis(500)).await;
            let jobs = db(&app, |c| repo::list_jobs(c));
            let now = now_ms();
            let minute = now / 60000;
            let waiting_max = app.settings_snapshot().waiting_max();
            for job in &jobs {
                let trig = &job["trigger"];
                if trig["kind"].as_str() != Some("schedule") { continue; }
                if !job["enabled"].as_bool().unwrap_or(false) { continue; }
                if job["needsUpdate"].as_bool().unwrap_or(false) { continue; }
                let cron = trig["cron"].as_str().unwrap_or("");
                if !cron_matches(cron, now) { continue; }
                let key = (job["jobId"].as_str().unwrap_or_default().to_string(), minute);
                {
                    let mut fired = app.fired.lock().unwrap();
                    if fired.contains(&key) { continue; }
                    fired.insert(key);
                    if fired.len() > 10000 { fired.clear(); }
                }
                if db(&app, |c| repo::job_has_active(c, job["jobId"].as_str().unwrap_or(""))) { continue; }
                if db(&app, |c| repo::count_runs_status(c, &["waiting"])) >= waiting_max { continue; }
                if let Some(rid) = create_run_for_job(&app, job, "schedule") {
                    spawn_run(app.clone(), rid);
                }
            }
        }
    });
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
    db(app, |c| {
        c.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)
             VALUES(?1,?2,'persistent',?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,'waiting',?13,?13)",
            rusqlite::params![run_id, job_id, jv, name, triggered_by, target_kind, target_id, target_version, target_name, name, inputs, workspace, now],
        ).unwrap();
    });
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
    db(app, |c| {
        c.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)
             VALUES(?1,?2,'virtual',NULL,?3,?4,?5,?6,?7,?8,?8,?9,?10,'waiting',?11,?11)",
            rusqlite::params![run_id, crate::util::uuid32(), job_name, triggered_by, target_kind, def_id, version, name,
                serde_json::to_string(inputs).unwrap(), workspace, now],
        ).unwrap();
    });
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
