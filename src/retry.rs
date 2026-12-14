// Workflow 重试锚点语义：只重试导致 Workflow 无法继续的节点，而不是所有 failed/timeout。
use crate::repo::{self, RetryAnchor};
use rusqlite::{params, Connection};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

const REASON_PRIORITY: &[&str] = &[
    "cancelled_running",
    "cancelled_successor",
    "failed_no_outgoing",
    "timeout_no_outgoing",
    "success_no_outgoing",
];

#[derive(Debug, Clone)]
struct StepInfo {
    step_id: String,
    status: String,
    op_id: String,
    op_version: i64,
    op_name: String,
    activation_seq: i64,
    retry_seq: i64,
    cancel_requested: bool,
}

#[derive(Debug, Default)]
struct Graph {
    nodes: HashMap<String, Value>,
    order: HashMap<String, usize>,
    edges: Vec<(String, String, String)>,
    end_id: Option<String>,
}

fn load_run_and_wf(conn: &Connection, run_id: &str) -> Result<(Value, Value), String> {
    let run = repo::run_by_id(conn, run_id).ok_or_else(|| format!("Run 不存在: {}", run_id))?;
    let wid = run["target"]["workflowId"].as_str().unwrap_or("");
    if wid.is_empty() {
        return Err("仅 Workflow 支持重试锚点".into());
    }
    let wf = repo::wf_by_id(conn, wid).ok_or_else(|| format!("Workflow 不存在: {}", wid))?;
    Ok((run, wf))
}

fn build_graph(wf: &Value) -> Graph {
    let mut g = Graph::default();
    if let Some(nodes) = wf["nodes"].as_array() {
        for (i, n) in nodes.iter().enumerate() {
            if let Some(id) = n["workflowNodeId"].as_str() {
                g.nodes.insert(id.to_string(), n.clone());
                g.order.insert(id.to_string(), i);
                if n["kind"].as_str() == Some("end") {
                    g.end_id = Some(id.to_string());
                }
            }
        }
    }
    if let Some(edges) = wf["edges"].as_array() {
        for e in edges {
            let f = e["from"].as_str().unwrap_or("");
            let t = e["to"].as_str().unwrap_or("");
            if f.is_empty() || t.is_empty() {
                continue;
            }
            let cond = e["condition"].as_str().unwrap_or("on_success");
            g.edges.push((f.to_string(), t.to_string(), cond.to_string()));
        }
    }
    g
}

fn latest_steps(conn: &Connection, run_id: &str) -> Result<HashMap<String, StepInfo>, String> {
    let mut st = conn.prepare(
        "SELECT step_id,status,op_id,op_version,op_name,activation_seq,retry_seq,cancel_requested \
         FROM step_records WHERE run_id=?1 \
         ORDER BY step_id, activation_seq DESC, retry_seq DESC, CAST(created_at_ms AS INTEGER) DESC",
    ).map_err(|e| e.to_string())?;
    let rows = st.query_map(params![run_id], |r| Ok(StepInfo {
        step_id: r.get(0)?,
        status: r.get(1)?,
        op_id: r.get(2)?,
        op_version: r.get(3)?,
        op_name: r.get(4)?,
        activation_seq: r.get(5)?,
        retry_seq: r.get(6)?,
        cancel_requested: r.get::<_, i64>(7)? != 0,
    })).map_err(|e| e.to_string())?;
    let mut out = HashMap::new();
    for row in rows {
        let s = row.map_err(|e| e.to_string())?;
        out.entry(s.step_id.clone()).or_insert(s);
    }
    Ok(out)
}

fn targets(g: &Graph, from: &str, failure: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (f, t, cond) in &g.edges {
        if f != from {
            continue;
        }
        let matched = if failure { cond == "on_failure" } else { cond != "on_failure" };
        if !matched {
            continue;
        }
        // 只有 OP / End 能承接执行流；数据异常目标按无出边处理。
        if let Some(n) = g.nodes.get(t) {
            if matches!(n["kind"].as_str(), Some("op") | Some("end")) {
                out.push(t.clone());
            }
        }
    }
    out
}

/// 合成锚点只能指向可派发的 OP；End 是终态标记，不能作为重试起点。
fn op_targets(g: &Graph, from: &str, failure: bool) -> Vec<String> {
    targets(g, from, failure)
        .into_iter()
        .filter(|t| g.nodes.get(t).and_then(|n| n["kind"].as_str()) == Some("op"))
        .collect()
}

fn current_op_name(conn: &Connection, g: &Graph, step_id: &str) -> Option<String> {
    let node = g.nodes.get(step_id)?;
    let op_id = node["opId"].as_str().unwrap_or("");
    if !op_id.is_empty() {
        if let Some(op) = repo::op_by_id(conn, op_id) {
            if let Some(name) = op["name"].as_str().filter(|s| !s.is_empty()) {
                return Some(name.to_string());
            }
        }
    }
    node["label"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string())
}

fn make_anchor(
    conn: &Connection,
    g: &Graph,
    step_id: &str,
    status: &str,
    reason: &str,
    synthetic: bool,
    step: Option<&StepInfo>,
    fallback_seq: Option<i64>,
) -> RetryAnchor {
    let node = g.nodes.get(step_id);
    let node_op_id = node.and_then(|n| n["opId"].as_str()).unwrap_or("");
    let node_op_version = node.and_then(|n| n["opVersion"].as_i64()).unwrap_or(1);
    let op_id = step.map(|s| s.op_id.as_str()).filter(|s| !s.is_empty())
        .or_else(|| (!node_op_id.is_empty()).then_some(node_op_id))
        .unwrap_or(step_id)
        .to_string();
    let op_version = step.filter(|s| s.op_version > 0).map(|s| s.op_version).unwrap_or(node_op_version).max(1);
    let op_name = step.map(|s| s.op_name.as_str()).filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| current_op_name(conn, g, step_id))
        .or_else(|| node.and_then(|n| n["label"].as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()))
        .unwrap_or_else(|| step_id.to_string());
    RetryAnchor {
        step_id: step_id.to_string(),
        op_id,
        op_version,
        op_name,
        status: status.to_string(),
        reason: reason.to_string(),
        synthetic,
        activation_seq: step.map(|s| s.activation_seq).or(fallback_seq),
        retry_seq: step.map(|s| s.retry_seq),
        sort_order: g.order.get(step_id).copied().unwrap_or(usize::MAX) as i64,
    }
}

fn add_anchor(out: &mut HashMap<String, RetryAnchor>, a: RetryAnchor) {
    match out.get(&a.step_id) {
        Some(old) => {
            let old_p = REASON_PRIORITY.iter().position(|r| *r == old.reason).unwrap_or(usize::MAX);
            let new_p = REASON_PRIORITY.iter().position(|r| *r == a.reason).unwrap_or(usize::MAX);
            if new_p < old_p {
                out.insert(a.step_id.clone(), a);
            }
        }
        None => {
            out.insert(a.step_id.clone(), a);
        }
    }
}

fn add_failed_or_timeout(
    out: &mut HashMap<String, RetryAnchor>,
    conn: &Connection,
    g: &Graph,
    step: &StepInfo,
) {
    if !matches!(step.status.as_str(), "failed" | "timeout") {
        return;
    }
    if targets(g, &step.step_id, true).is_empty() {
        let reason = if step.status == "timeout" { "timeout_no_outgoing" } else { "failed_no_outgoing" };
        add_anchor(out, make_anchor(conn, g, &step.step_id, &step.status, reason, false, Some(step), None));
    }
}

fn add_success_dead_end(
    out: &mut HashMap<String, RetryAnchor>,
    conn: &Connection,
    g: &Graph,
    step: &StepInfo,
) {
    if step.status != "success" {
        return;
    }
    if targets(g, &step.step_id, false).is_empty() {
        add_anchor(out, make_anchor(conn, g, &step.step_id, "success", "success_no_outgoing", false, Some(step), None));
    }
}

fn sort_anchors(mut v: Vec<RetryAnchor>, g: &Graph) -> Vec<RetryAnchor> {
    v.sort_by(|a, b| {
        let ka = (g.order.get(&a.step_id).copied().unwrap_or(usize::MAX), a.step_id.clone());
        let kb = (g.order.get(&b.step_id).copied().unwrap_or(usize::MAX), b.step_id.clone());
        ka.cmp(&kb)
    });
    for (i, a) in v.iter_mut().enumerate() {
        a.sort_order = i as i64;
    }
    v
}

fn max_activation(steps: &HashMap<String, StepInfo>) -> Option<i64> {
    steps.values().map(|s| s.activation_seq).max()
}

/// 终态 failed / graceful cancelled 的锚点计算。
pub fn anchors_for_terminal(
    conn: &Connection,
    run_id: &str,
    status: &str,
    cancel_frontier: &[String],
) -> Result<Vec<RetryAnchor>, String> {
    let (run, wf) = load_run_and_wf(conn, run_id)?;
    let g = build_graph(&wf);
    let latest = latest_steps(conn, run_id)?;
    let last_seq = max_activation(&latest);
    let mut out = HashMap::new();

    if status == "failed" {
        for s in latest.values() {
            add_failed_or_timeout(&mut out, conn, &g, s);
            add_success_dead_end(&mut out, conn, &g, s);
        }
        return Ok(sort_anchors(out.into_values().collect(), &g));
    }
    if status != "cancelled" {
        return Ok(Vec::new());
    }

    let cancel_mode = run["cancelMode"].as_str().unwrap_or("");
    if cancel_mode == "force" {
        let running = latest.values().filter(|s| s.status == "cancelled").map(|s| s.step_id.clone()).collect::<Vec<_>>();
        return anchors_for_force(conn, run_id, &running);
    }

    // graceful：取消时正在运行、随后完成的节点，决定其直接后继是否成为合成锚点。
    // 取消请求与 step 完成存在竞态：运行中记录可能先变为 success/failed 再被标记，
    // 因此把取消瞬间的 active 快照也并入判断，避免漏掉直接后继。
    let mut affected: HashSet<String> = latest
        .values()
        .filter(|s| s.cancel_requested)
        .map(|s| s.step_id.clone())
        .collect();
    affected.extend(cancel_frontier.iter().cloned());
    for id in affected {
        let Some(s) = latest.get(&id) else { continue };
        match s.status.as_str() {
            "success" => {
                for t in op_targets(&g, &s.step_id, false) {
                    if !latest.contains_key(&t) {
                        add_anchor(&mut out, make_anchor(conn, &g, &t, "cancelled", "cancelled_successor", true, None, last_seq));
                    }
                }
            }
            "failed" | "timeout" => {
                let continuations = targets(&g, &s.step_id, true);
                if continuations.is_empty() {
                    let reason = if s.status == "timeout" { "timeout_no_outgoing" } else { "failed_no_outgoing" };
                    add_anchor(&mut out, make_anchor(conn, &g, &s.step_id, &s.status, reason, false, Some(s), None));
                } else {
                    for t in op_targets(&g, &s.step_id, true) {
                        if !latest.contains_key(&t) {
                            add_anchor(&mut out, make_anchor(conn, &g, &t, "cancelled", "cancelled_successor", true, None, last_seq));
                        }
                    }
                }
            }
            "cancelled" => {
                add_anchor(&mut out, make_anchor(conn, &g, &s.step_id, "cancelled", "cancelled_running", false, Some(s), None));
            }
            _ => {}
        }
    }

    // 取消瞬间尚未派发的就绪节点。
    for t in cancel_frontier {
        if g.nodes.get(t).and_then(|n| n["kind"].as_str()) == Some("op") && !latest.contains_key(t) {
            add_anchor(&mut out, make_anchor(conn, &g, t, "cancelled", "cancelled_successor", true, None, last_seq));
        }
    }

    for s in latest.values() {
        add_failed_or_timeout(&mut out, conn, &g, s);
        add_success_dead_end(&mut out, conn, &g, s);
    }
    Ok(sort_anchors(out.into_values().collect(), &g))
}

/// 强制终止：被 kill 的运行中节点本身就是锚点；既有失败/成功死路继续保留。
pub fn anchors_for_force(
    conn: &Connection,
    run_id: &str,
    running_step_ids: &[String],
) -> Result<Vec<RetryAnchor>, String> {
    let (_run, wf) = load_run_and_wf(conn, run_id)?;
    let g = build_graph(&wf);
    let latest = latest_steps(conn, run_id)?;
    let last_seq = max_activation(&latest);
    let mut out = HashMap::new();
    for id in running_step_ids {
        let step = latest.get(id);
        // 快照与 kill 之间存在竞态：若 step 已自然完成，不再把旧快照当成强制终止锚点。
        if let Some(s) = step {
            if !matches!(s.status.as_str(), "running" | "cancelled") {
                continue;
            }
        }
        add_anchor(&mut out, make_anchor(conn, &g, id, "cancelled", "cancelled_running", step.is_none(), step, last_seq));
    }
    for s in latest.values() {
        add_failed_or_timeout(&mut out, conn, &g, s);
        add_success_dead_end(&mut out, conn, &g, s);
    }
    Ok(sort_anchors(out.into_values().collect(), &g))
}

/// 锚点及其下游的全部节点；只返回可派发的 OP 节点。
pub fn downstream_scope(
    conn: &Connection,
    run_id: &str,
    anchors: &[RetryAnchor],
) -> Result<HashSet<String>, String> {
    let (_, wf) = load_run_and_wf(conn, run_id)?;
    let g = build_graph(&wf);
    let mut visited = HashSet::new();
    let mut q = VecDeque::new();
    for a in anchors {
        if visited.insert(a.step_id.clone()) {
            q.push_back(a.step_id.clone());
        }
    }
    while let Some(cur) = q.pop_front() {
        for (f, t, _) in &g.edges {
            if f == &cur && visited.insert(t.clone()) {
                q.push_back(t.clone());
            }
        }
    }
    Ok(visited.into_iter().filter(|id| {
        g.nodes.get(id).and_then(|n| n["kind"].as_str()) == Some("op")
    }).collect())
}

/// 重试资格：只有最终 failed/cancelled 的 Workflow Run 才可能重试。
pub fn can_retry(run: &Value, wf: Option<&Value>, job: Option<&Value>, anchors: &[Value]) -> (bool, Option<String>) {
    let status = run["status"].as_str().unwrap_or("");
    if status == "success" {
        return (false, Some("Workflow 已成功，不存在可重试的阻塞节点。".into()));
    }
    if status == "timeout" {
        return (false, Some("存量 timeout Run 不可重试。".into()));
    }
    if !matches!(status, "failed" | "cancelled") {
        return (false, Some("Run 未结束，无法重试。".into()));
    }
    if run["target"]["kind"].as_str() != Some("workflow") {
        return (false, Some("仅 Workflow 支持重试。".into()));
    }
    let Some(wf) = wf else {
        return (false, Some("版本已更新，无法重试。请使用 [重跑]。".into()));
    };
    if wf["needsUpdate"].as_bool().unwrap_or(false) || job.map(|j| j["needsUpdate"].as_bool().unwrap_or(false)).unwrap_or(false) {
        return (false, Some("Workflow 或 Job 需要更新，无法重试。".into()));
    }
    if wf["version"].as_i64().unwrap_or(-1) != run["target"]["workflowVersion"].as_i64().unwrap_or(-2) {
        return (false, Some("版本已更新，无法重试。请使用 [重跑]。".into()));
    }
    if anchors.is_empty() {
        return (false, Some("没有可重试的阻塞节点。".into()));
    }
    (true, None)
}

pub fn retry_step_ids(anchors: &[RetryAnchor]) -> Vec<String> {
    anchors.iter().map(|a| a.step_id.clone()).collect()
}

/// 优先新数组，回退旧的单值字段；保持服务端计算顺序。
pub fn parse_retry_step_ids(run: &Value) -> Vec<String> {
    if let Some(arr) = run["retryFromStepIds"].as_array() {
        let v: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).filter(|s| !s.is_empty()).collect();
        if !v.is_empty() {
            return v;
        }
    }
    run["retryFromStepId"].as_str().filter(|s| !s.is_empty()).map(|s| vec![s.to_string()]).unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/retry.rs"]
mod tests;
