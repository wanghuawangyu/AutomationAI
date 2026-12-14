use super::paging::{page_json, parse_page_query};
use super::utils::*;
use super::Resp;
use crate::engine;
use crate::executor;
use crate::io;
use crate::live_output;
use crate::process;
use crate::repo;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::task::JoinSet;

pub async fn runs_list(
    State(app): State<std::sync::Arc<App>>,
    Query(q): Query<HashMap<String, String>>,
) -> Resp {
    let pq = match parse_page_query(&q, 10) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let filter = match repo::RunFilter::from_query(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let sort = match repo::parse_run_sort(&q) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let offset = pq.offset().unwrap_or(0);
    let result = db(&app, |c| -> Result<(Vec<Value>, i64), String> {
        let (mut items, total) = repo::list_runs_page(c, &filter, &sort, pq.page_size, offset)?;
        let ids: Vec<String> = items.iter().filter_map(|v| v["runId"].as_str().map(|s| s.to_string())).collect();
        let anchors = repo::retry_anchors_by_run_ids(c, &ids)?;
        let mut wf_ids: Vec<String> = items.iter()
            .filter_map(|v| v["target"]["workflowId"].as_str().map(|s| s.to_string()))
            .collect::<HashSet<_>>().into_iter().collect();
        let mut job_ids: Vec<String> = items.iter()
            .filter_map(|v| v["jobId"].as_str().map(|s| s.to_string()))
            .collect::<HashSet<_>>().into_iter().collect();
        wf_ids.sort();
        job_ids.sort();
        let (wfs, jobs) = repo::retry_context_by_ids(c, &wf_ids, &job_ids);
        for run in items.iter_mut() {
            let rid = run["runId"].as_str().unwrap_or("").to_string();
            let anchors = anchors.get(&rid).cloned().unwrap_or_default();
            let wid = run["target"]["workflowId"].as_str().unwrap_or("");
            let jid = run["jobId"].as_str().unwrap_or("");
            let (can, reason) = can_retry_check_with(
                run,
                wfs.get(wid),
                if jid.is_empty() { None } else { jobs.get(jid) },
                &anchors,
            );
            run["retryAnchors"] = json!(anchors);
            run["retryStepIds"] = json!(anchors.iter().filter_map(|a| a["stepId"].as_str()).collect::<Vec<_>>());
            run["failedStep"] = anchors.iter()
                .find(|a| matches!(a["status"].as_str(), Some("failed" | "timeout")))
                .cloned().unwrap_or(Value::Null);
            run["canRetry"] = json!(can);
            run["canRetryReason"] = json!(reason);
        }
        Ok((items, total))
    });
    match result {
        Ok((items, total)) => ok(page_json(items, total, pq)),
        Err(e) => {
            log::error!("runs_list 失败: {}", e);
            err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Run 列表查询失败")
        }
    }
}

pub async fn run_get(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let v = db(&app, |c| {
        let mut v = repo::run_by_id(c, &id)?;
        let anchors = repo::retry_anchors(c, &id);
        let wid = v["target"]["workflowId"].as_str().unwrap_or("").to_string();
        let jid = v["jobId"].as_str().unwrap_or("").to_string();
        let wf = if wid.is_empty() { None } else { repo::wf_by_id(c, &wid) };
        let job = if jid.is_empty() { None } else { repo::job_by_id(c, &jid) };
        let (can, reason) = can_retry_check_with(&v, wf.as_ref(), job.as_ref(), &anchors);
        v["retryAnchors"] = json!(anchors);
        v["retryStepIds"] = json!(anchor_step_ids(&anchors));
        v["canRetry"] = json!(can);
        v["canRetryReason"] = json!(reason);
        Some(v)
    });
    match v { Some(v) => ok(v), None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") }
}

pub async fn run_status(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => ok(json!({"status": v["status"], "updatedAtMs": v["updatedAtMs"]})),
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

pub async fn run_steps(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => ok(v["steps"].clone()),
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

pub async fn run_step_records(State(app): State<std::sync::Arc<App>>, Path((id, step)): Path<(String, String)>) -> Resp {
    match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => {
            let mut recs: Vec<Value> = v["steps"].as_array().cloned().unwrap_or_default()
                .into_iter().filter(|s| s["stepId"].as_str() == Some(step.as_str())).collect();
            recs.sort_by(|a, b| {
                let ka = (a["activationSeq"].as_i64().unwrap_or(0), a["retrySeq"].as_i64().unwrap_or(0));
                let kb = (b["activationSeq"].as_i64().unwrap_or(0), b["retrySeq"].as_i64().unwrap_or(0));
                kb.cmp(&ka)
            });
            ok(json!(recs))
        }
        None => err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在"),
    }
}

/// 终止分支判定：workflow run 一律走 terminating 收敛（首个 step 可能尚未派发，
/// 交给引擎 cancel 标记在下一调度点收敛为 cancelled，中间态对用户可见）；
/// op run 仅在有 running step 时走 terminating（否则瞬时 cancelled——引擎侧驱动函数
/// 无 cancel 检查点，瞬时终态不得与之竞争）。
fn terminate_via_terminating(target_kind: &str, has_running_step: bool) -> bool {
    has_running_step || target_kind == "workflow"
}

#[derive(Debug, PartialEq)]
struct OutputQuery {
    activation: Option<i64>,
    retry: Option<i64>,
    stdout_offset: u64,
    stderr_offset: u64,
}

struct StreamParts {
    text: String,
    next: u64,
    more: bool,
}

impl From<live_output::StreamChunk> for StreamParts {
    fn from(c: live_output::StreamChunk) -> Self {
        Self { text: c.text, next: c.next_offset, more: c.has_more }
    }
}

fn parse_output_query(q: &HashMap<String, String>) -> Result<OutputQuery, String> {
    let parse_seq = |name: &str| -> Result<Option<i64>, String> {
        match q.get(name) {
            None => Ok(None),
            Some(s) if s.trim().is_empty() => Ok(None),
            Some(s) => s.parse::<i64>().ok().filter(|v| *v >= 1)
                .map(Some).ok_or_else(|| format!("{} 必须为大于等于 1 的整数", name)),
        }
    };
    let activation = parse_seq("activationSeq")?;
    let retry = parse_seq("retrySeq")?;
    if activation.is_some() != retry.is_some() {
        return Err("activationSeq 与 retrySeq 必须同时提供".into());
    }
    let parse_offset = |name: &str| -> Result<u64, String> {
        match q.get(name) {
            None => Ok(0),
            Some(s) if s.trim().is_empty() => Ok(0),
            Some(s) => s.parse::<u64>().map_err(|_| format!("{} 必须为非负整数", name)),
        }
    };
    Ok(OutputQuery {
        activation,
        retry,
        stdout_offset: parse_offset("stdoutOffset")?,
        stderr_offset: parse_offset("stderrOffset")?,
    })
}

fn output_response(status: StatusCode, body: Value) -> Response {
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

fn output_err(status: StatusCode, code: &str, msg: impl Into<String>) -> Response {
    output_response(status, json!({"error": {"code": code, "message": msg.into()}}))
}

/// GET /api/runs/{run_id}/steps/{step_id}/output
/// 运行中读取临时结果目录；状态终态一律 404 OUTPUT_NOT_FOUND，由前端回退数据库。
pub async fn run_step_output(
    State(app): State<std::sync::Arc<App>>,
    Path((run_id, step_id)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let params = match parse_output_query(&q) {
        Ok(v) => v,
        Err(e) => return output_err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    if let Err(e) = executor::validate_exec_ids(&executor::ExecIds {
        run_id: &run_id, step_id: &step_id, activation: 1, retry: 1,
    }) {
        return output_err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e);
    }

    if !db(&app, |c| repo::run_exists(c, &run_id)) {
        return output_err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在");
    }
    let rec = match db(&app, |c| repo::step_record_for_output(
        c, &run_id, &step_id, params.activation, params.retry,
    )) {
        Some(v) => v,
        None => return output_err(StatusCode::NOT_FOUND, "STEP_NOT_FOUND", "StepRecord 不存在"),
    };
    let status = rec["status"].as_str().unwrap_or("").to_string();
    if !matches!(status.as_str(), "waiting" | "running") {
        return output_err(StatusCode::NOT_FOUND, "OUTPUT_NOT_FOUND", "步骤已结束，输出以数据库为准");
    }
    let activation = rec["activationSeq"].as_i64().unwrap_or(1);
    let retry = rec["retrySeq"].as_i64().unwrap_or(1);
    let ids = executor::ExecIds { run_id: &run_id, step_id: &step_id, activation, retry };
    let dir = match executor::result_dir(&ids) {
        Ok(p) => p,
        Err(e) => return output_err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let stdout_path = dir.join("stdout");
    let stderr_path = dir.join("stderr");

    let mut out = match live_output::read_stream(&stdout_path, params.stdout_offset, live_output::READ_CAP).await {
        Ok(v) => v,
        Err(e) => return output_err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e.to_string()),
    };
    let mut err = match live_output::read_stream(&stderr_path, params.stderr_offset, live_output::READ_CAP).await {
        Ok(v) => v,
        Err(e) => return output_err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e.to_string()),
    };
    let reset = out.reset || err.reset;
    if reset {
        // reset 以两路为单位：任一路 offset 越界，两路都从 0 重读，避免只重置一路丢内容。
        out = match live_output::read_stream(&stdout_path, 0, live_output::READ_CAP).await {
            Ok(v) => v,
            Err(e) => return output_err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e.to_string()),
        };
        err = match live_output::read_stream(&stderr_path, 0, live_output::READ_CAP).await {
            Ok(v) => v,
            Err(e) => return output_err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e.to_string()),
        };
    }

    // 结束竞态：目录已被清理时重新查询状态；已终态则 404，仍运行则空增量等待下一轮。
    if !dir.exists() {
        let latest = db(&app, |c| repo::step_record_for_output(
            c, &run_id, &step_id, Some(activation), Some(retry),
        ));
        if let Some(r) = latest {
            if !matches!(r["status"].as_str().unwrap_or(""), "waiting" | "running") {
                return output_err(StatusCode::NOT_FOUND, "OUTPUT_NOT_FOUND", "步骤已结束，输出以数据库为准");
            }
        }
    }

    let StreamParts { text: stdout_text, next: stdout_next, more: stdout_more } = StreamParts::from(out);
    let StreamParts { text: stderr_text, next: stderr_next, more: stderr_more } = StreamParts::from(err);
    let body = json!({
        "stdout": stdout_text,
        "stderr": stderr_text,
        "stdoutOffset": stdout_next,
        "stderrOffset": stderr_next,
        "hasMore": stdout_more || stderr_more,
        "reset": reset,
        "status": status,
    });
    output_response(StatusCode::OK, body)
}

fn parse_force(body: Option<Json<Value>>) -> Result<bool, String> {
    let Some(Json(v)) = body else { return Ok(false) };
    let obj = v.as_object().ok_or_else(|| "请求体必须是 JSON 对象".to_string())?;
    match obj.get("force") {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err("force 必须是布尔值".to_string()),
    }
}

fn is_terminal(status: &str) -> bool {
    matches!(status, "success" | "failed" | "timeout" | "cancelled")
}

fn force_failed(failed: Vec<Value>) -> Resp {
    let first = failed.first().and_then(|v| v["reason"].as_str()).unwrap_or("KILL_FAILED");
    let msg = format!("强制终止失败：{} 个进程未能确认退出（{}）", failed.len(), first);
    (StatusCode::CONFLICT, Json(json!({
        "error": { "code": "FORCE_TERMINATE_FAILED", "message": msg, "details": { "failedSteps": failed } }
    })))
}

/// 写库成功后清理成功强杀 step 的结果目录与 workspace 临时文件。
fn cleanup_killed_steps(run_id: &str, workspace: &std::path::PathBuf,
                        killed: &[(String, String, i64, i64)]) {
    for (_, step_id, activation, retry) in killed {
        let ids = executor::ExecIds {
            run_id,
            step_id: step_id.as_str(),
            activation: *activation,
            retry: *retry,
        };
        executor::cleanup_result_dir(&ids);
        executor::cleanup_exec_files(workspace, &executor::exec_id(&ids));
    }
}

async fn force_terminate(app: Arc<App>, id: String) -> Resp {
    if !app.begin_force(&id).await {
        return err(StatusCode::CONFLICT, "FORCE_TERMINATE_IN_PROGRESS", "强制终止正在进行中");
    }
    let live = app.live_of(&id);
    let gate = live.dispatch_gate.write().await;
    let run = match db(&app, |c| repo::run_by_id(c, &id)) {
        Some(v) => v,
        None => {
            drop(gate);
            app.end_force(&id).await;
            app.forget_live_if_terminal(&id);
            return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在");
        }
    };
    let status = run["status"].as_str().unwrap_or("").to_string();
    if !matches!(status.as_str(), "waiting" | "running" | "terminating") {
        drop(gate);
        app.end_force(&id).await;
        app.forget_live_if_terminal(&id);
        return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "Run 已处于终态，不可终止");
    }
    app.arm_force(&id);
    db(&app, |c| repo::cancel_waiting_steps(c, &id));
    let workspace = std::path::PathBuf::from(run["workspace"].as_str().unwrap_or("."));
    let running: Vec<Value> = run["steps"].as_array().cloned().unwrap_or_default()
        .into_iter().filter(|s| s["status"].as_str() == Some("running")).collect();
    let mut jobs = JoinSet::new();
    for s in running {
        let root = app.run_dir.clone();
        let run_id = id.clone();
        jobs.spawn(async move {
            let step_id = s["stepId"].as_str().unwrap_or("").to_string();
            let op_name = s["opName"].as_str().unwrap_or("").to_string();
            let record_id = s["recordId"].as_str().unwrap_or("").to_string();
            let activation = s["activationSeq"].as_i64().unwrap_or(1);
            let retry = s["retrySeq"].as_i64().unwrap_or(1);
            let ids = executor::ExecIds {
                run_id: &run_id, step_id: &step_id, activation, retry,
            };
            let exec = executor::exec_id(&ids);
            // start_step 先于 spawn 置 running；极短时间内注册文件可能尚未落盘，做有界等待。
            let mut meta = None;
            for _ in 0..30 {
                meta = process::read_meta(&root, &exec);
                if meta.is_some() { break; }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            let meta = match meta {
                Some(m) => m,
                None => return (record_id, step_id, op_name, activation, retry, Err("PROCESS_NOT_FOUND".to_string())),
            };
            match process::kill_tree(&meta).await {
                process::KillOutcome::Killed | process::KillOutcome::AlreadyExited => {
                    let captured = executor::read_partial_output(&root, &ids).await;
                    (record_id, step_id, op_name, activation, retry, Ok(captured))
                }
                process::KillOutcome::Failed(e) => {
                    (record_id, step_id, op_name, activation, retry, Err(e))
                }
            }
        });
    }
    let mut killed: Vec<(String, String, i64, i64)> = Vec::new();
    let mut outputs: HashMap<String, repo::CancelOutput> = HashMap::new();
    let mut failed = Vec::new();
    while let Some(joined) = jobs.join_next().await {
        let (record_id, step_id, op_name, activation, retry, res) = match joined {
            Ok(v) => v,
            Err(e) => {
                failed.push(json!({"stepId":"", "opName":"", "reason":format!("KILL_FAILED: {}", e)}));
                continue;
            }
        };
        match res {
            Ok(captured) => {
                outputs.insert(record_id.clone(), repo::CancelOutput {
                    raw_output: Some(captured.stdout),
                    error: executor::compose_cancel_error(&captured.stderr, "强制终止"),
                });
                killed.push((record_id, step_id, activation, retry));
            }
            Err(reason) => failed.push(json!({"stepId": step_id, "opName": op_name, "reason": reason})),
        }
    }
    let killed_ids: Vec<String> = killed.iter().map(|v| v.0.clone()).collect();

    if !failed.is_empty() {
        if let Err(e) = db(&app, |c| repo::cancel_steps(c, &id, &killed_ids, "强制终止", &outputs)) {
            drop(gate);
            app.end_force(&id).await;
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e);
        }
        cleanup_killed_steps(&id, &workspace, &killed);
        if run["target"]["kind"].as_str() == Some("workflow") {
            db(&app, |c| repo::set_run_terminating_if_running(c, &id));
        }
        drop(gate);
        app.end_force(&id).await;
        return force_failed(failed);
    }

    let killed_step_ids: Vec<String> = killed.iter().map(|v| v.1.clone()).collect();
    let anchors = db(&app, |c| crate::retry::anchors_for_force(c, &id, &killed_step_ids).unwrap_or_default());
    let cancelled = db(&app, |c| repo::cancel_run_immediately(c, &id, "强制终止", &outputs, "force", &anchors));
    let result = match cancelled {
        Err(e) => {
            drop(gate);
            app.end_force(&id).await;
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e);
        }
        Ok(true) => Ok(()),
        Ok(false) => {
            let now = db(&app, |c| repo::run_by_id(c, &id));
            match now.as_ref().and_then(|r| r["status"].as_str()) {
                Some("cancelled") => Ok(()),
                _ => Err(()),
            }
        }
    };
    if result.is_ok() {
        cleanup_killed_steps(&id, &workspace, &killed);
    }
    drop(gate);
    app.end_force(&id).await;
    app.forget_live_if_terminal(&id);
    match result {
        Ok(()) => ok(json!({"ok": true})),
        Err(()) => (
            StatusCode::CONFLICT,
            Json(json!({"error": {"code": "FORCE_TERMINATE_FAILED", "message": "强制终止失败：Run 已进入其它终态", "details": {"failedSteps": [{"stepId": "", "opName": "", "reason": "RUN_ALREADY_TERMINAL"}]}}})),
        ),
    }
}

pub async fn run_terminate(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>,
                           body: Option<Json<Value>>) -> Resp {
    let force = match parse_force(body) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    if force {
        return force_terminate(app, id).await;
    }
    if app.is_force_inflight(&id).await || app.force_pending(&id) {
        return err(StatusCode::CONFLICT, "FORCE_TERMINATE_IN_PROGRESS", "强制终止正在进行或待重试，请继续使用强制终止");
    }
    let status = run["status"].as_str().unwrap_or("");
    if is_terminal(status) {
        return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "Run 已处于终态，不可终止");
    }
    if status == "terminating" {
        return ok(json!({"ok": true}));   // 幂等：已有终止意图
    }
    // target=OP 且该 OP 步骤已 running → 409（判定依据 = step_records.status=running）
    let op_running = run["target"]["kind"].as_str() == Some("op")
        && run["steps"].as_array().cloned().unwrap_or_default().iter().any(|s| s["status"].as_str() == Some("running"));
    if op_running {
        return err(StatusCode::CONFLICT, "RUN_NOT_TERMINABLE", "终止失败：OP 正在运行，不可终止");
    }
    if status == "waiting" {
        if let Err(e) = db(&app, |c| {
            let anchors = if run["target"]["kind"].as_str() == Some("workflow") {
                crate::retry::anchors_for_terminal(c, &id, "cancelled", &[]).unwrap_or_default()
            } else { Vec::new() };
            repo::finalize_run(c, &id, "cancelled", Some("cancelled"), None, None, Some("graceful"), &anchors)
        }) {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e);
        }
        app.forget_live_if_terminal(&id);
        return ok(json!({"ok": true}));
    }
    // running：Workflow → 停派发 + 取消 waiting + 等在跑 OP 收敛（terminating 中间态）
    let has_running = run["steps"].as_array().cloned().unwrap_or_default().iter().any(|s| s["status"].as_str() == Some("running"));
    if has_running {
        if let Err(e) = db(&app, |c| repo::mark_cancel_requested(c, &id)) {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e);
        }
    }
    {
        let snapshot = app.snapshot_cancel_frontier(&id);
        let live = app.live_of(&id);
        *live.cancel_frontier.lock().unwrap() = snapshot;
    }
    app.cancel(&id, "user");
    if terminate_via_terminating(run["target"]["kind"].as_str().unwrap_or(""), has_running) {
        db(&app, |c| {
            c.execute("UPDATE job_runs SET status='terminating', updated_at_ms=?2 WHERE run_id=?1", params![id, now_str()]).unwrap();
            c.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![id]).unwrap();
        });
    } else {
        if let Err(e) = db(&app, |c| {
            let anchors = if run["target"]["kind"].as_str() == Some("workflow") {
                crate::retry::anchors_for_terminal(c, &id, "cancelled", &[]).unwrap_or_default()
            } else { Vec::new() };
            repo::finalize_run(c, &id, "cancelled", Some("cancelled"), None, None, Some("graceful"), &anchors)
        }) {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e);
        }
        app.forget_live_if_terminal(&id);
    }
    ok(json!({"ok": true}))
}

pub async fn run_rerun(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let status = run["status"].as_str().unwrap_or("");
    if !matches!(status, "success" | "failed" | "timeout" | "cancelled") {
        return err(StatusCode::CONFLICT, "RERUN_NOT_ALLOWED", "Run 未结束，不可重跑（waiting / running / terminating）");
    }
    // target 仍存在？
    let (kind, tid) = (run["target"]["kind"].as_str().unwrap_or("op").to_string(), run["target"].clone());
    let target_id = tid["opId"].as_str().or(tid["workflowId"].as_str()).unwrap_or("").to_string();
    let def = db(&app, |c| if kind == "op" { repo::op_by_id(c, &target_id) } else { repo::wf_by_id(c, &target_id) });
    let def = match def { Some(d) => d, None => return err(StatusCode::NOT_FOUND, "TARGET_NOT_FOUND", "目标（op / workflow）已删除") };
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let job = run["jobId"].as_str().and_then(|jid| db(&app, |c| repo::job_by_id(c, jid)));
    let run_id = match job {
        Some(j) if j["target"]["kind"].as_str() == Some(kind.as_str()) => {
            // 持久 Job：按最新定义重跑（triggeredBy=manual）
            engine::create_run_for_job(&app, &j, "manual")
        }
        _ => {
            let client_id = if kind == "op" {
                run["steps"].as_array().and_then(|a| a.first()).and_then(|s| s["clientId"].as_str()).map(|s| s.to_string())
            } else { None };
            engine::create_virtual_run(&app, &kind, &def, &run["inputs"], run["workspace"].as_str().unwrap_or(""), client_id.as_deref(), "manual")
        }
    };
    match run_id {
        Some(rid) => { engine::spawn_run(app.clone(), rid.clone()); ok(json!({ "runId": rid })) }
        None => {
            if waiting_full(&app) { err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限") }
            else { err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "重跑创建失败") }
        }
    }
}

/// 重试资格：只允许最终 failed/cancelled 的 Workflow Run，且存在锚点。
fn anchor_step_ids(anchors: &[Value]) -> Vec<String> {
    anchors.iter().filter_map(|a| a["stepId"].as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

fn can_retry_check_with(run: &Value, wf: Option<&Value>, job: Option<&Value>, anchors: &[Value]) -> (bool, Option<String>) {
    crate::retry::can_retry(run, wf, job, anchors)
}

fn can_retry_check(app: &App, run: &Value) -> (bool, Option<String>) {
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = if wid.is_empty() { None } else { db(app, |c| repo::wf_by_id(c, &wid)) };
    let jid = run["jobId"].as_str().unwrap_or("").to_string();
    let job = if jid.is_empty() { None } else { db(app, |c| repo::job_by_id(c, &jid)) };
    let anchors = run["retryAnchors"].as_array().cloned().unwrap_or_default();
    can_retry_check_with(run, wf.as_ref(), job.as_ref(), &anchors)
}

pub async fn run_can_retry(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let (can, reason) = can_retry_check(&app, &run);
    let anchors = run["retryAnchors"].as_array().cloned().unwrap_or_default();
    ok(json!({
        "canRetry": can,
        "reason": reason,
        "retryAnchors": run["retryAnchors"].clone(),
        "retryStepIds": anchor_step_ids(&anchors),
    }))
}

fn copy_success_steps(conn: &rusqlite::Connection, src_run: &str, dst_run: &str, exclude_steps: &HashSet<String>) -> Result<(), String> {
    let recs: Vec<Value> = repo::run_steps(conn, src_run);
    for s in recs {
        if s["status"].as_str() != Some("success") { continue; }
        let step_id = s["stepId"].as_str().unwrap_or("");
        if exclude_steps.contains(step_id) { continue; }
        conn.execute(
            "INSERT OR IGNORE INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'success',?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)",
            rusqlite::params![uuid32(), dst_run, step_id, s["activationSeq"].as_i64().unwrap_or(1), s["retrySeq"].as_i64().unwrap_or(1),
                repo::stx(&s["opId"]), s["opVersion"].as_i64().unwrap_or(1), repo::stx(&s["opName"]), repo::txt(&s["clientId"]), repo::stx(&s["source"]),
                serde_json::to_string(&s["inputs"]).unwrap(), repo::txt(&s["bodySnapshot"]), repo::stx(&s["workspace"]),
                serde_json::to_string(&s["outputs"]).unwrap(), repo::txt(&s["rawOutput"]), s["exitCode"].as_i64(), repo::txt(&s["error"]), s["timeoutMs"].as_i64(), s["timedOut"].as_bool().unwrap_or(false) as i64,
                s["createdAtMs"].as_str().unwrap_or(""), repo::txt(&s["startedAtMs"]), repo::txt(&s["finishedAtMs"]), s["durationMs"].as_i64()])
            .map_err(|e| format!("复制 success step {} 失败: {}", step_id, e))?;
    }
    Ok(())
}

pub async fn run_retry(State(app): State<std::sync::Arc<App>>, Path(id): Path<String>) -> Resp {
    let run = match db(&app, |c| repo::run_by_id(c, &id)) { Some(v) => v, None => return err(StatusCode::NOT_FOUND, "RUN_NOT_FOUND", "Run 不存在") };
    let (can, reason) = can_retry_check(&app, &run);
    if !can { return err(StatusCode::CONFLICT, "RETRY_NOT_ALLOWED", reason.unwrap_or_default()); }
    if waiting_full(&app) { return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"); }
    let wid = run["target"]["workflowId"].as_str().unwrap_or("").to_string();
    let wf = db(&app, |c| repo::wf_by_id(c, &wid));
    let wf = match wf { Some(w) => w, None => return err(StatusCode::CONFLICT, "RETRY_NOT_ALLOWED", "Workflow 不存在") };
    let job = run["jobId"].as_str().and_then(|jid| db(&app, |c| repo::job_by_id(c, jid)));
    let anchors = db(&app, |c| repo::retry_anchor_records(c, &id));
    let step_ids = crate::retry::retry_step_ids(&anchors);
    let new_id = match &job {
        Some(j) if j["target"]["kind"].as_str() == Some("workflow") => engine::create_run_for_job(&app, j, "retry"),
        _ => engine::create_virtual_run(&app, "workflow", &wf, &run["inputs"], run["workspace"].as_str().unwrap_or(""), None, "retry"),
    };
    let new_id = match new_id {
        Some(r) => r,
        None if waiting_full(&app) => return err(StatusCode::CONFLICT, "CONCURRENCY_CONFLICT", "全局 waiting 队列已达上限"),
        None => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "重试创建失败"),
    };
    let step_ids_json = serde_json::to_string(&step_ids).unwrap_or_else(|_| "[]".into());
    let first_step = step_ids.first().cloned().unwrap_or_default();
    let tx_result = db(&app, |c| -> Result<(), String> {
        let tx = rusqlite::Transaction::new_unchecked(c, rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| format!("开启重试事务失败: {}", e))?;
        let scope = crate::retry::downstream_scope(c, &id, &anchors)?;
        tx.execute("UPDATE job_runs SET retry_from_run_id=?2, retry_from_step_id=?3, retry_from_step_ids=?4 WHERE run_id=?1",
            rusqlite::params![new_id, id, first_step, step_ids_json]).map_err(|e| e.to_string())?;
        copy_success_steps(&tx, &id, &new_id, &scope)?;
        tx.commit().map_err(|e| format!("提交重试事务失败: {}", e))
    });
    if let Err(e) = tx_result {
        log::error!("创建重试 Run {} 失败: {}", new_id, e);
        let _ = db(&app, |c| repo::finalize_run(c, &new_id, "cancelled", Some("error"), None, None, None, &[]));
        return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "重试创建失败");
    }
    engine::spawn_run(app.clone(), new_id.clone());
    ok(json!({ "runId": new_id }))
}

pub async fn runs_export(State(app): State<std::sync::Arc<App>>, Json(b): Json<Value>) -> Resp {
    let f = if b["filters"].is_null() { json!({}) } else { b["filters"].clone() };
    let filter = match repo::RunFilter::from_json(&f) {
        Ok(v) => v,
        Err(e) => return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", e),
    };
    let dir = b["filePath"].as_str().unwrap_or("");
    if dir.is_empty() { return err(StatusCode::BAD_REQUEST, "VALIDATION_ERROR", "filePath 缺失"); }
    let matches = match db(&app, |c| repo::list_runs_filtered(c, &filter)) {
        Ok(v) => v,
        Err(e) => {
            log::error!("runs_export 查询失败: {}", e);
            return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", "Run 导出查询失败");
        }
    };
    let matched = matches;
    let count = matched.len();
    let mut sheet1: Vec<Vec<String>> = vec![vec!["runId","name","jobId","jobKind","jobVersion","triggeredBy","workspace","status","terminatedBy","startedAtMs","finishedAtMs","durationMs"].iter().map(|s| s.to_string()).collect()];
    let mut sheet2: Vec<Vec<String>> = vec![vec!["recordId","jobId","stepId","activationSeq","retrySeq","opId","opVersion","opName","clientId","status","exitCode","inputs","bodySnapshot","outputs","rawOutput","timedOut","startedAtMs","finishedAtMs","durationMs"].iter().map(|s| s.to_string()).collect()];
    let js = |v: &Value| match v { Value::Null => String::new(), other => other.to_string() };
    for r in &matched {
        sheet1.push(vec![
            js(&r["runId"]), js(&r["name"]), js(&r["jobId"]), js(&r["jobKind"]), js(&r["jobVersion"]), js(&r["triggeredBy"]),
            js(&r["workspace"]), js(&r["status"]), js(&r["terminatedBy"]), js(&r["startedAtMs"]), js(&r["finishedAtMs"]), js(&r["durationMs"]),
        ]);
        for s in r["steps"].as_array().cloned().unwrap_or_default() {
            sheet2.push(vec![
                js(&s["recordId"]), js(&r["jobId"]), js(&s["stepId"]), js(&s["activationSeq"]), js(&s["retrySeq"]),
                js(&s["opId"]), js(&s["opVersion"]), js(&s["opName"]), js(&s["clientId"]), js(&s["status"]), js(&s["exitCode"]),
                serde_json::to_string(&s["inputs"]).unwrap_or_default(), js(&s["bodySnapshot"]),
                serde_json::to_string(&s["outputs"]).unwrap_or_default(), js(&s["rawOutput"]),
                if s["timedOut"].as_bool().unwrap_or(false) { "true".into() } else { "false".into() },
                js(&s["startedAtMs"]), js(&s["finishedAtMs"]), js(&s["durationMs"]),
            ]);
        }
    }
    let detail_count = sheet2.len() - 1;
    let bytes = io::build_xlsx(&sheet1, &sheet2).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e)).unwrap();
    let default_name = format!("job_result-{}-{}.xlsx", now_ms(), count);
    let file_name = b["fileName"].as_str().unwrap_or(&default_name).to_string();
    let full = match write_out_file(&app, dir, &file_name, &bytes) {
        Ok(p) => p,
        Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", e),
    };
    ok(json!({ "filePath": full, "count": count, "detailCount": detail_count }))
}

#[cfg(test)]
#[path = "../tests/api/run.rs"]
mod tests;
