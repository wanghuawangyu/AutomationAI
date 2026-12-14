// job_runs / step_records 表：运行实例与步骤记录的读写与状态推进
use super::utils::{q_map, stx};
use super::{order_by_mapped_sql, order_by_non_null_sql, parse_sort, ListSort, SqlFilter};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, params_from_iter, Connection, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::HashMap;

const RUN_SORT_MAPPING: &[(&str, &str)] = &[
    ("createdAt", "CAST(created_at_ms AS INTEGER)"),
    ("name", "name"),
    ("targetName", "target_name"),
    ("durationMs", "duration_ms"),
];

pub fn parse_run_sort(q: &HashMap<String, String>) -> Result<ListSort, String> {
    parse_sort(
        q,
        &["createdAt", "name", "targetName", "durationMs"],
        "createdAt",
    )
}

#[derive(Debug, Default, Clone)]
pub struct RunFilter {
    pub status: Option<String>,
    pub target_kind: Option<String>,
    pub job_kind: Option<String>,
    pub triggered_by: Option<String>,
    pub workspace: Option<String>,
    pub version: Option<String>,
    pub time_range: Option<String>,
    pub keyword: Option<String>,
}

/// 强制终止时按 record_id 回写的结果；没有输出时 raw_output 保持原值。
#[derive(Debug, Default, Clone)]
pub struct CancelOutput {
    pub raw_output: Option<String>,
    pub error: String,
}

/// 重试锚点：一个 Run 内导致 Workflow 无法继续的节点。
/// `run_id` 由表主键限定，领域对象不重复携带。
#[derive(Debug, Default, Clone)]
pub struct RetryAnchor {
    pub step_id: String,
    pub op_id: String,
    pub op_version: i64,
    pub op_name: String,
    pub status: String,
    pub reason: String,
    pub synthetic: bool,
    pub activation_seq: Option<i64>,
    pub retry_seq: Option<i64>,
    pub sort_order: i64,
}

fn anchor_json(a: &RetryAnchor) -> Value {
    json!({
        "stepId": a.step_id,
        "opId": a.op_id,
        "opVersion": a.op_version,
        "opName": a.op_name,
        "status": a.status,
        "reason": a.reason,
        "synthetic": a.synthetic,
        "activationSeq": a.activation_seq,
        "retrySeq": a.retry_seq,
        "sortOrder": a.sort_order,
    })
}

/// 读取一个 Run 的锚点；按拓扑顺序返回。
pub fn retry_anchors(conn: &Connection, run_id: &str) -> Vec<Value> {
    let mut st = match conn.prepare(
        "SELECT step_id,op_id,op_version,op_name,status,reason,synthetic,activation_seq,retry_seq,sort_order \
         FROM run_retry_anchors WHERE run_id=?1 ORDER BY sort_order, step_id",
    ) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = match st.query_map(params![run_id], |r| {
        Ok(RetryAnchor {
            step_id: r.get(0)?,
            op_id: r.get(1)?,
            op_version: r.get(2)?,
            op_name: r.get(3)?,
            status: r.get(4)?,
            reason: r.get(5)?,
            synthetic: r.get::<_, i64>(6)? != 0,
            activation_seq: r.get(7).ok(),
            retry_seq: r.get(8).ok(),
            sort_order: r.get(9)?,
        })
    }) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    rows.filter_map(|x| x.ok()).map(|a| anchor_json(&a)).collect()
}

/// 读取锚点结构体（供重试/下游范围计算使用）。
pub fn retry_anchor_records(conn: &Connection, run_id: &str) -> Vec<RetryAnchor> {
    let mut st = match conn.prepare(
        "SELECT step_id,op_id,op_version,op_name,status,reason,synthetic,activation_seq,retry_seq,sort_order \
         FROM run_retry_anchors WHERE run_id=?1 ORDER BY sort_order, step_id",
    ) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = match st.query_map(params![run_id], |r| {
        Ok(RetryAnchor {
            step_id: r.get(0)?,
            op_id: r.get(1)?,
            op_version: r.get(2)?,
            op_name: r.get(3)?,
            status: r.get(4)?,
            reason: r.get(5)?,
            synthetic: r.get::<_, i64>(6)? != 0,
            activation_seq: r.get(7).ok(),
            retry_seq: r.get(8).ok(),
            sort_order: r.get(9)?,
        })
    }) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    rows.filter_map(|x| x.ok()).collect()
}

/// 列表批量读取锚点：一次 SQL，按 run_id 分组，避免 N+1。
pub fn retry_anchors_by_run_ids(
    conn: &Connection,
    run_ids: &[String],
) -> Result<HashMap<String, Vec<Value>>, String> {
    if run_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = vec!["?"; run_ids.len()].join(",");
    let sql = format!(
        "SELECT run_id,step_id,op_id,op_version,op_name,status,reason,synthetic,activation_seq,retry_seq,sort_order \
         FROM run_retry_anchors WHERE run_id IN ({}) ORDER BY run_id,sort_order,step_id",
        placeholders
    );
    let mut st = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = st
        .query_map(params_from_iter(run_ids.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                RetryAnchor {
                    step_id: r.get(1)?,
                    op_id: r.get(2)?,
                    op_version: r.get(3)?,
                    op_name: r.get(4)?,
                    status: r.get(5)?,
                    reason: r.get(6)?,
                    synthetic: r.get::<_, i64>(7)? != 0,
                    activation_seq: r.get(8).ok(),
                    retry_seq: r.get(9).ok(),
                    sort_order: r.get(10)?,
                },
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out: HashMap<String, Vec<Value>> = HashMap::new();
    for row in rows {
        let (run_id, anchor) = row.map_err(|e| e.to_string())?;
        out.entry(run_id).or_default().push(anchor_json(&anchor));
    }
    Ok(out)
}

/// 用给定锚点整体替换 Run 的锚点集合；调用方负责事务。
pub fn replace_retry_anchors(
    conn: &Connection,
    run_id: &str,
    anchors: &[RetryAnchor],
) -> Result<(), String> {
    conn.execute("DELETE FROM run_retry_anchors WHERE run_id=?1", params![run_id])
        .map_err(|e| e.to_string())?;
    let created = now_ms().to_string();
    for a in anchors {
        conn.execute(
            "INSERT OR REPLACE INTO run_retry_anchors(\
             run_id,step_id,op_id,op_version,op_name,status,reason,synthetic,activation_seq,retry_seq,sort_order,created_at_ms)\
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                run_id,
                a.step_id,
                a.op_id,
                a.op_version,
                a.op_name,
                a.status,
                a.reason,
                a.synthetic as i64,
                a.activation_seq,
                a.retry_seq,
                a.sort_order,
                created
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 启动兜底：清理没有对应 Run 的锚点，防止历史文件残留。
pub fn cleanup_orphan_retry_anchors(conn: &Connection) -> Result<usize, String> {
    conn.execute(
        "DELETE FROM run_retry_anchors WHERE run_id NOT IN (SELECT run_id FROM job_runs)",
        [],
    )
    .map_err(|e| e.to_string())
}

/// 普通取消：把当时仍在运行（含取消请求前已进入 running）的 step 标记为待计算直接后继。
pub fn mark_cancel_requested(conn: &Connection, run_id: &str) -> Result<usize, String> {
    conn.execute(
        "UPDATE step_records SET cancel_requested=1 WHERE run_id=?1 AND status='running'",
        params![run_id],
    )
    .map_err(|e| e.to_string())
}


fn nonempty(v: Option<&String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn check_enum(name: &str, val: &Option<String>, allowed: &[&str]) -> Result<(), String> {
    if let Some(v) = val {
        if !allowed.contains(&v.as_str()) {
            return Err(format!("{} 取值非法: {}", name, v));
        }
    }
    Ok(())
}

const STATUSES: &[&str] = &["waiting", "running", "terminating", "success", "failed", "cancelled", "timeout"];
const TRIGGERS: &[&str] = &["manual", "schedule", "single_op", "single_workflow", "retry"];
const TARGET_KINDS: &[&str] = &["op", "workflow"];
const JOB_KINDS: &[&str] = &["persistent", "virtual"];
const TIME_RANGES: &[&str] = &["last_1h", "last_24h", "last_2d", "last_3d", "last_5d", "last_30d"];

impl RunFilter {
    pub fn from_query(q: &HashMap<String, String>) -> Result<Self, String> {
        let f = Self {
            status: nonempty(q.get("status")),
            target_kind: nonempty(q.get("targetKind")),
            job_kind: nonempty(q.get("jobKind")),
            triggered_by: nonempty(q.get("triggeredBy")),
            workspace: nonempty(q.get("workspace")),
            version: nonempty(q.get("version")),
            time_range: nonempty(q.get("timeRange")),
            keyword: nonempty(q.get("keyword")),
        };
        f.validate()
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
        let f = Self {
            status: s("status"),
            target_kind: s("targetKind"),
            job_kind: s("jobKind"),
            triggered_by: s("triggeredBy"),
            workspace: s("workspace"),
            version: s("version"),
            time_range: s("timeRange"),
            keyword: s("keyword"),
        };
        f.validate()
    }

    fn validate(self) -> Result<Self, String> {
        check_enum("status", &self.status, STATUSES)?;
        check_enum("targetKind", &self.target_kind, TARGET_KINDS)?;
        check_enum("jobKind", &self.job_kind, JOB_KINDS)?;
        check_enum("triggeredBy", &self.triggered_by, TRIGGERS)?;
        check_enum("timeRange", &self.time_range, TIME_RANGES)?;
        if let Some(v) = &self.version {
            if !v.chars().all(|c| c.is_ascii_digit()) {
                return Err(format!("version 须为数字: {}", v));
            }
        }
        Ok(self)
    }

    pub fn to_filter(&self, now: i64) -> SqlFilter {
        let mut f = SqlFilter::new();
        f.eq("status", self.status.as_deref());
        f.eq("target_kind", self.target_kind.as_deref());
        f.eq("job_kind", self.job_kind.as_deref());
        f.eq("triggered_by", self.triggered_by.as_deref());
        f.eq("workspace", self.workspace.as_deref());
        if let Some(v) = &self.version {
            f.raw(
                "job_version IS NOT NULL AND CAST(job_version AS TEXT) = ?",
                vec![rusqlite::types::Value::Text(v.clone())],
            );
        }
        if let Some(v) = &self.time_range {
            let span = match v.as_str() {
                "last_1h" => 3_600_000i64,
                "last_24h" => 86_400_000,
                "last_2d" => 172_800_000,
                "last_3d" => 259_200_000,
                "last_5d" => 432_000_000,
                "last_30d" => 2_592_000_000,
                _ => 0,
            };
            f.raw(
                "started_at_ms IS NOT NULL AND CAST(started_at_ms AS INTEGER) >= ?",
                vec![rusqlite::types::Value::Integer(now - span)],
            );
        }
        f.keyword(&["name", "target_name"], self.keyword.as_deref());
        f
    }
}

fn run_summary_json(row: &Row) -> Value {
    let m = q_map(row, &["run_id", "job_id", "job_kind", "job_version", "job_name", "triggered_by", "target_kind", "target_id", "target_version", "target_name", "name", "workspace", "status", "terminated_by", "timeout_step_id", "timeout_op_name", "retry_from_run_id", "retry_from_step_id", "retry_from_step_ids", "cancel_mode", "started_at_ms", "finished_at_ms", "duration_ms", "created_at_ms", "updated_at_ms"]);
    let target = if m["target_kind"].as_str() == Some("op") {
        json!({"kind":"op","opId":m["target_id"],"opVersion":m["target_version"],"workflowId":Value::Null,"workflowVersion":Value::Null,"name":m["target_name"]})
    } else {
        json!({"kind":"workflow","opId":Value::Null,"opVersion":Value::Null,"workflowId":m["target_id"],"workflowVersion":m["target_version"],"name":m["target_name"]})
    };
    let retry_step_ids = parse_retry_step_ids_value(&m["retry_from_step_ids"], &m["retry_from_step_id"]);
    json!({
        "runId": m["run_id"], "name": m["name"], "jobId": m["job_id"], "jobKind": m["job_kind"], "jobVersion": m["job_version"], "jobName": m["job_name"],
        "triggeredBy": m["triggered_by"], "target": target,
        "workspace": m["workspace"], "status": m["status"], "terminatedBy": m["terminated_by"],
        "timeoutStepId": m["timeout_step_id"], "timeoutOpName": m["timeout_op_name"],
        "cancelMode": m["cancel_mode"],
        "retryFromRunId": m["retry_from_run_id"], "retryFromStepId": m["retry_from_step_id"],
        "retryFromStepIds": retry_step_ids,
        "startedAtMs": m["started_at_ms"], "finishedAtMs": m["finished_at_ms"], "durationMs": m["duration_ms"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"],
        "failedStep": Value::Null, "canRetry": false, "canRetryReason": Value::Null
    })
}

fn parse_retry_step_ids_value(raw: &Value, fallback: &Value) -> Value {
    let arr = raw.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    if !arr.is_empty() {
        return json!(arr);
    }
    match fallback.as_str().filter(|s| !s.is_empty()) {
        Some(s) => json!([s]),
        None => json!([]),
    }
}

fn run_order() -> &'static str {
    "COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) DESC, CAST(created_at_ms AS INTEGER) DESC, run_id DESC"
}

fn run_sort_order(sort: &ListSort) -> String {
    if sort.field == "createdAt" {
        return order_by_non_null_sql("CAST(created_at_ms AS INTEGER)", sort.direction, "run_id");
    }
    order_by_mapped_sql(sort, RUN_SORT_MAPPING, "run_id")
}

/// 管理列表后端分页：COUNT 与当前页在同一读事务内完成，列表不返回 inputs/steps。
pub fn list_runs_page(
    conn: &Connection,
    filter: &RunFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.to_filter(now_ms());
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("SELECT COUNT(*) FROM job_runs WHERE {}", f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,terminated_by,timeout_step_id,timeout_op_name,retry_from_run_id,retry_from_step_id,retry_from_step_ids,cancel_mode,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms \
         FROM job_runs WHERE {} ORDER BY {} LIMIT ? OFFSET ?",
        f.where_sql(),
        run_sort_order(sort)
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| Ok(run_summary_json(r)))
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

/// 导出专用：复用 RunFilter，按同一排序取全量完整 Run（含 steps）。
pub fn list_runs_filtered(conn: &Connection, filter: &RunFilter) -> Result<Vec<Value>, String> {
    let f = filter.to_filter(now_ms());
    let sql = format!(
        "SELECT run_id FROM job_runs WHERE {} ORDER BY {}",
        f.where_sql(),
        run_order()
    );
    let mut st = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let ids: Vec<String> = st
        .query_map(params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    Ok(ids.iter().filter_map(|id| run_by_id(conn, id)).collect())
}

/// 当前页 Run 的最后一条 failed/timeout step；窗口函数每 Run 取一条。
#[allow(dead_code)]
pub fn failed_steps_by_run_ids(
    conn: &Connection,
    run_ids: &[String],
) -> Result<HashMap<String, Value>, String> {
    if run_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let placeholders = vec!["?"; run_ids.len()].join(",");
    let sql = format!(
        "SELECT run_id,step_id,op_name FROM (
           SELECT run_id,step_id,op_name,
                  ROW_NUMBER() OVER (PARTITION BY run_id ORDER BY CAST(created_at_ms AS INTEGER) DESC, activation_seq DESC, retry_seq DESC) AS rn
           FROM step_records WHERE run_id IN ({}) AND status IN ('failed','timeout')
         ) t WHERE rn=1",
        placeholders
    );
    let mut st = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = st.query_map(params_from_iter(run_ids.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            json!({"stepId": r.get::<_, String>(1)?, "opName": r.get::<_, String>(2)?}),
        ))
    }).map_err(|e| e.to_string())?;
    let mut out = HashMap::new();
    for row in rows {
        let (rid, v) = row.map_err(|e| e.to_string())?;
        out.insert(rid, v);
    }
    Ok(out)
}

/// 当前页涉及的 Workflow / Job 上下文批量查询：不逐条查详情，只用轻量字段。
pub fn retry_context_by_ids(
    conn: &Connection,
    wf_ids: &[String],
    job_ids: &[String],
) -> (HashMap<String, Value>, HashMap<String, Value>) {
    let mut wfs = HashMap::new();
    if !wf_ids.is_empty() {
        let placeholders = vec!["?"; wf_ids.len()].join(",");
        let sql = format!(
            "SELECT w.workflow_id,w.version,EXISTS(\
               SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id \
               WHERE n.workflow_id=w.workflow_id AND n.kind='op' AND (o.op_id IS NULL OR o.version<>n.op_version)\
             ) AS needs_update FROM workflows w WHERE w.workflow_id IN ({})",
            placeholders
        );
        if let Ok(mut st) = conn.prepare(&sql) {
            if let Ok(rows) = st.query_map(params_from_iter(wf_ids.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    json!({"version": r.get::<_, i64>(1)?, "needsUpdate": r.get::<_, i64>(2)? != 0}),
                ))
            }) {
                wfs = rows.filter_map(|x| x.ok()).collect();
            }
        }
    }
    let mut jobs = HashMap::new();
    if !job_ids.is_empty() {
        let placeholders = vec!["?"; job_ids.len()].join(",");
        let sql = format!(
            "SELECT j.job_id,j.version,\
               CASE json_extract(j.target, '$.kind') \
                 WHEN 'op' THEN COALESCE((SELECT version FROM ops WHERE op_id=json_extract(j.target,'$.opId')),-1) <> COALESCE(json_extract(j.target,'$.opVersion'),-1)\
                 WHEN 'workflow' THEN (\
                   COALESCE((SELECT version FROM workflows WHERE workflow_id=json_extract(j.target,'$.workflowId')),-1) <> COALESCE(json_extract(j.target,'$.workflowVersion'),-1) \
                   OR EXISTS(SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id \
                             WHERE n.workflow_id=json_extract(j.target,'$.workflowId') AND n.kind='op' AND (o.op_id IS NULL OR o.version<>n.op_version))\
                 ) ELSE 1 END AS needs_update \
             FROM jobs j WHERE j.job_id IN ({})",
            placeholders
        );
        if let Ok(mut st) = conn.prepare(&sql) {
            if let Ok(rows) = st.query_map(params_from_iter(job_ids.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    json!({"version": r.get::<_, i64>(1)?, "needsUpdate": r.get::<_, i64>(2)? != 0}),
                ))
            }) {
                jobs = rows.filter_map(|x| x.ok()).collect();
            }
        }
    }
    (wfs, jobs)
}



pub fn step_json(row: &Row) -> Value {
    let m = q_map(row, &["record_id", "run_id", "step_id", "activation_seq", "retry_seq", "op_id", "op_version", "op_name", "client_id", "client_name", "source", "status", "inputs", "body_snapshot", "workspace", "outputs", "raw_output", "exit_code", "error", "timeout_ms", "timed_out", "not_before_ms", "created_at_ms", "started_at_ms", "finished_at_ms", "duration_ms"]);
    json!({
        "recordId": m["record_id"], "runId": m["run_id"], "stepId": m["step_id"],
        "activationSeq": m["activation_seq"], "retrySeq": m["retry_seq"],
        "opId": m["op_id"], "opVersion": m["op_version"], "opName": m["op_name"],
        "clientId": m["client_id"], "clientName": m["client_name"],
        "source": m["source"], "status": m["status"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({})),
        "bodySnapshot": m["body_snapshot"], "workspace": m["workspace"],
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "rawOutput": m["raw_output"], "exitCode": m["exit_code"], "error": m["error"],
        "timeoutMs": m["timeout_ms"], "timedOut": m["timed_out"].as_i64().unwrap_or(0) == 1,
        "notBeforeMs": m["not_before_ms"], "createdAtMs": m["created_at_ms"],
        "startedAtMs": m["started_at_ms"], "finishedAtMs": m["finished_at_ms"], "durationMs": m["duration_ms"]
    })
}
pub fn run_steps(conn: &Connection, run_id: &str) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM step_records WHERE run_id=?1 ORDER BY created_at_ms, activation_seq, retry_seq").unwrap();
    st.query_map(params![run_id], |r| Ok(step_json(r))).unwrap().filter_map(|x| x.ok()).collect()
}
pub fn run_json(conn: &Connection, row: &Row, with_steps: bool, with_result: bool) -> Value {
    let m = q_map(row, &["run_id", "job_id", "job_kind", "job_version", "job_name", "triggered_by", "target_kind", "target_id", "target_version", "target_name", "name", "inputs", "workspace", "status", "terminated_by", "timeout_step_id", "timeout_op_name", "retry_from_run_id", "retry_from_step_id", "retry_from_step_ids", "cancel_mode", "started_at_ms", "finished_at_ms", "duration_ms", "created_at_ms", "updated_at_ms"]);
    let run_id = m["run_id"].as_str().unwrap_or("").to_string();
    let anchors = retry_anchors(conn, &run_id);
    let anchor_map: HashMap<String, Value> = anchors.iter()
        .filter_map(|a| a["stepId"].as_str().map(|s| (s.to_string(), a.clone())))
        .collect();
    let mut steps = if with_steps { run_steps(conn, &run_id) } else { vec![] };
    if with_steps {
        for s in steps.iter_mut() {
            if let Some(a) = s["stepId"].as_str().and_then(|id| anchor_map.get(id)) {
                s["isRetryAnchor"] = json!(true);
                s["retryAnchorReason"] = a["reason"].clone();
            } else {
                s["isRetryAnchor"] = json!(false);
                s["retryAnchorReason"] = Value::Null;
            }
        }
    }
    let target = if m["target_kind"].as_str() == Some("op") {
        json!({"kind":"op","opId":m["target_id"],"opVersion":m["target_version"],"workflowId":Value::Null,"workflowVersion":Value::Null,"name":m["target_name"]})
    } else {
        json!({"kind":"workflow","opId":Value::Null,"opVersion":Value::Null,"workflowId":m["target_id"],"workflowVersion":m["target_version"],"name":m["target_name"]})
    };
    let retry_step_ids = parse_retry_step_ids_value(&m["retry_from_step_ids"], &m["retry_from_step_id"]);
    let retry_anchor_ids: Vec<String> = anchors.iter()
        .filter_map(|a| a["stepId"].as_str().filter(|s| !s.is_empty()).map(|s| s.to_string()))
        .collect();
    let mut v = json!({
        "runId": m["run_id"], "name": m["name"], "jobId": m["job_id"], "jobKind": m["job_kind"], "jobVersion": m["job_version"], "jobName": m["job_name"],
        "triggeredBy": m["triggered_by"], "target": target,
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({})),
        "workspace": m["workspace"], "status": m["status"], "terminatedBy": m["terminated_by"],
        "timeoutStepId": m["timeout_step_id"], "timeoutOpName": m["timeout_op_name"],
        "cancelMode": m["cancel_mode"],
        "steps": steps,
        "retryAnchors": anchors,
        "retryFromRunId": m["retry_from_run_id"], "retryFromStepId": m["retry_from_step_id"],
        "retryFromStepIds": retry_step_ids,
        "retryStepIds": retry_anchor_ids,
        "startedAtMs": m["started_at_ms"], "finishedAtMs": m["finished_at_ms"], "durationMs": m["duration_ms"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    if with_result {
        v["result"] = run_result(&v);
    }
    v
}
pub fn run_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM job_runs WHERE run_id=?1", params![id], |r| Ok(run_json(conn, r, true, true))).ok()
}

/// 实时输出接口用：Run 是否存在（不加载 steps，避免每条轮询重读整棵 Run）。
pub fn run_exists(conn: &Connection, run_id: &str) -> bool {
    conn.query_row("SELECT 1 FROM job_runs WHERE run_id=?1 LIMIT 1", params![run_id], |_| Ok(())).is_ok()
}

/// 实时输出接口用：按 (run_id, step_id) + 可选 (activation, retry) 定位 StepRecord。
/// 三元组缺省时取 (activation_seq, retry_seq) 最大记录；提供时精确匹配。
pub fn step_record_for_output(
    conn: &Connection,
    run_id: &str,
    step_id: &str,
    activation: Option<i64>,
    retry: Option<i64>,
) -> Option<Value> {
    let sql = if activation.is_some() && retry.is_some() {
        "SELECT record_id,run_id,step_id,activation_seq,retry_seq,status FROM step_records
         WHERE run_id=?1 AND step_id=?2 AND activation_seq=?3 AND retry_seq=?4 LIMIT 1"
    } else {
        "SELECT record_id,run_id,step_id,activation_seq,retry_seq,status FROM step_records
         WHERE run_id=?1 AND step_id=?2 ORDER BY activation_seq DESC, retry_seq DESC LIMIT 1"
    };
    let map = |r: &Row| -> rusqlite::Result<Value> {
        Ok(json!({
            "recordId": r.get::<_, String>(0)?,
            "runId": r.get::<_, String>(1)?,
            "stepId": r.get::<_, String>(2)?,
            "activationSeq": r.get::<_, i64>(3)?,
            "retrySeq": r.get::<_, i64>(4)?,
            "status": r.get::<_, String>(5)?,
        }))
    };
    match (activation, retry) {
        (Some(a), Some(b)) => conn.query_row(sql, params![run_id, step_id, a, b], map).ok(),
        _ => conn.query_row(sql, params![run_id, step_id], map).ok(),
    }
}

/// M3：RunResult —— 不落库，详情按 steps 聚合（末条）
pub fn run_result(run: &Value) -> Value {
    let steps = run["steps"].as_array().cloned().unwrap_or_default();
    if steps.is_empty() { return Value::Null; }
    let last = steps.last().unwrap();
    let mut res = json!({ "outputs": last["outputs"].clone() });
    if run["target"]["kind"].as_str() == Some("op") {
        res["rawOutput"] = last["rawOutput"].clone();
        res["error"] = last["error"].clone();
        res["exitCode"] = last["exitCode"].clone();
        res["timedOut"] = last["timedOut"].clone();
    }
    res["durationMs"] = last["durationMs"].clone();
    res
}

pub fn count_runs_status(conn: &Connection, statuses: &[&str]) -> i64 {
    let placeholders: Vec<String> = statuses.iter().map(|_| "?".to_string()).collect();
    let sql = format!("SELECT COUNT(*) FROM job_runs WHERE status IN ({})", placeholders.join(","));
    conn.query_row(&sql, rusqlite::params_from_iter(statuses.iter().copied()), |r| r.get(0)).unwrap_or(0)
}

/// Runner 单轮候选：按入队时间 FIFO 取 waiting Run；`limit=None` 表示取全部。
pub fn waiting_run_ids(conn: &Connection, limit: Option<i64>) -> Vec<String> {
    // 只恢复由 Engine 正常入队（有 engine_start 事件）的 Run；缺少入队事件的脏数据不调度。
    let base = "SELECT r.run_id FROM job_runs r WHERE r.status='waiting' \
                AND EXISTS (SELECT 1 FROM engine_events e WHERE e.run_id=r.run_id AND e.event_type='engine_start') \
                ORDER BY CAST(r.created_at_ms AS INTEGER), r.run_id";
    let sql = match limit {
        Some(_) => format!("{} LIMIT ?1", base),
        None => base.to_string(),
    };
    let mut st = match conn.prepare(&sql) { Ok(v) => v, Err(_) => return Vec::new() };
    let rows: Vec<String> = if let Some(n) = limit {
        match st.query_map(params![n], |r| r.get::<_, String>(0)) {
            Ok(v) => v.filter_map(|x| x.ok()).collect(),
            Err(_) => Vec::new(),
        }
    } else {
        match st.query_map([], |r| r.get::<_, String>(0)) {
            Ok(v) => v.filter_map(|x| x.ok()).collect(),
            Err(_) => Vec::new(),
        }
    };
    rows
}
pub fn job_has_active(conn: &Connection, job_id: &str) -> bool {
    conn.query_row("SELECT 1 FROM job_runs WHERE job_id=?1 AND status IN ('waiting','running','terminating') LIMIT 1",
        params![job_id], |_| Ok(())).is_ok()
}

pub fn insert_step(conn: &Connection, run_id: &str, step_id: &str, activation: i64, retry: i64,
                   op: &Value, node: Option<&Value>, client_id: Option<&str>, source: &str,
                   inputs: &Value, workspace: &str, status: &str, created: &str) -> String {
    let record_id = uuid32();
    let body = op["content"].as_str().unwrap_or("");
    let timeout_ms = op["timeoutSeconds"].as_i64().unwrap_or(60) * 1000;
    // Client 名称快照：落库时按 client_id 查一次并固化，之后 Client 改名/删除都不影响历史展示
    let client_name: Option<String> = client_id.and_then(|id| {
        conn.query_row("SELECT name FROM clients WHERE client_id=?1", params![id], |r| r.get::<_, String>(0)).ok()
    });
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,client_name,source,status,inputs,body_snapshot,workspace,timeout_ms,timed_out,created_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,0,?17)",
        params![record_id, run_id, step_id, activation, retry, stx(&op["opId"]), op["version"].as_i64().unwrap_or(1),
                stx(&op["name"]), client_id, client_name, source, status, serde_json::to_string(inputs).unwrap(), body, workspace, timeout_ms, created],
    ).unwrap();
    let _ = node;
    record_id
}

#[allow(dead_code)]
pub fn update_step_status(conn: &Connection, record_id: &str, status: &str, started: Option<i64>, finished: Option<i64>) {
    match (started, finished) {
        (Some(s), _) => { conn.execute("UPDATE step_records SET status=?2, started_at_ms=?3 WHERE record_id=?1", params![record_id, status, s.to_string()]).unwrap(); }
        (None, Some(f)) => { conn.execute("UPDATE step_records SET status=?2, finished_at_ms=?3 WHERE record_id=?1", params![record_id, status, f.to_string()]).unwrap(); }
        _ => { conn.execute("UPDATE step_records SET status=?2 WHERE record_id=?1", params![record_id, status]).unwrap(); }
    }
}

/// 仅当 Run 仍为 waiting/running 时插入 step，并把 Run 翻为 running；用于 Workflow 派发闸门。
#[allow(clippy::too_many_arguments)]
pub fn insert_step_if_run_active(conn: &Connection, run_id: &str, step_id: &str, activation: i64, retry: i64,
                                 op: &Value, node: Option<&Value>, client_id: Option<&str>, source: &str,
                                 inputs: &Value, workspace: &str, status: &str, created: &str) -> Option<String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate).ok()?;
    let active: bool = tx.query_row(
        "SELECT 1 FROM job_runs WHERE run_id=?1 AND status IN ('waiting','running')",
        params![run_id], |_| Ok(true),
    ).unwrap_or(false);
    if !active { return None; }
    let rid = insert_step(&tx, run_id, step_id, activation, retry, op, node, client_id, source,
        inputs, workspace, status, created);
    flip_run_running(&tx, run_id, created);
    tx.commit().ok()?;
    Some(rid)
}

/// 条件启动 step：Run 必须仍 active，step 必须 waiting；未命中回滚（含 Run 的 waiting→running 翻转）。
pub fn start_step(conn: &Connection, record_id: &str, run_id: &str, started_at: i64) -> bool {
    let Ok(tx) = Transaction::new_unchecked(conn, TransactionBehavior::Immediate) else { return false };
    let now = started_at.to_string();
    flip_run_running(&tx, run_id, &now);
    let n = tx.execute(
        "UPDATE step_records SET status='running', started_at_ms=?3 WHERE record_id=?1 AND run_id=?2 AND status='waiting'
         AND EXISTS(SELECT 1 FROM job_runs WHERE run_id=?2 AND status IN ('waiting','running'))",
        params![record_id, run_id, now],
    ).unwrap_or(0);
    if n == 0 {
        let _ = tx.rollback();
        return false;
    }
    tx.commit().is_ok()
}

pub fn finish_step(conn: &Connection, record_id: &str, status: &str, outputs: &Value, raw: &str, exit_code: Option<i64>, error: Option<&str>, timed_out: bool, _started: i64, duration: i64) -> usize {
    let finished = now_ms();
    conn.execute(
        "UPDATE step_records SET status=?2, outputs=?3, raw_output=?4, exit_code=?5, error=?6, timed_out=?7, finished_at_ms=?8, duration_ms=?9 WHERE record_id=?1 AND status='running'",
        params![record_id, status, serde_json::to_string(outputs).unwrap(), raw, exit_code, error, timed_out as i64, finished.to_string(), duration],
    ).unwrap()
}

/// 终态化 Run（status / terminated_by / finished / duration / updated）；只允许从 active 状态写入。
/// Run 状态、waiting step、锚点集合在同一事务提交，避免终态可见但锚点缺失。
pub fn finalize_run(
    conn: &Connection,
    run_id: &str,
    status: &str,
    terminated_by: Option<&str>,
    timeout_step: Option<&str>,
    timeout_op: Option<&str>,
    cancel_mode: Option<&str>,
    anchors: &[RetryAnchor],
) -> Result<usize, String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| format!("开启终态事务失败: {}", e))?;
    let finished = now_ms();
    let started: Option<String> = tx.query_row(
        "SELECT started_at_ms FROM job_runs WHERE run_id=?1",
        params![run_id],
        |r| r.get(0),
    ).ok();
    let duration: Option<i64> = started.as_ref().and_then(|s| s.parse::<i64>().ok()).map(|s| finished - s);
    let n = tx.execute(
        "UPDATE job_runs SET status=?2, terminated_by=?3, timeout_step_id=?4, timeout_op_name=?5, \
         cancel_mode=COALESCE(?6, cancel_mode), finished_at_ms=?7, duration_ms=?8, updated_at_ms=?7 \
         WHERE run_id=?1 AND status IN ('waiting','running','terminating')",
        params![run_id, status, terminated_by, timeout_step, timeout_op, cancel_mode, finished.to_string(), duration],
    ).map_err(|e| format!("更新 Run 终态失败: {}", e))?;
    if n > 0 {
        tx.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![run_id])
            .map_err(|e| format!("取消 waiting step 失败: {}", e))?;
        replace_retry_anchors(&tx, run_id, anchors)?;
    }
    tx.commit().map_err(|e| format!("提交终态事务失败: {}", e))?;
    Ok(n)
}

pub fn cancel_waiting_steps(conn: &Connection, run_id: &str) -> usize {
    conn.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![run_id]).unwrap_or(0)
}

/// 只取消本次强杀成功的 running step；其它状态（尤其已自然完成）保持不动。
/// `outputs` 按 record_id 提供 kill 前已产生的 stdout/stderr；未提供时沿用默认 error。
pub fn cancel_steps(conn: &Connection, run_id: &str, record_ids: &[String],
                    error: &str, outputs: &HashMap<String, CancelOutput>) -> Result<usize, String> {
    let now = now_ms();
    let mut n = 0;
    for rid in record_ids {
        let out = outputs.get(rid);
        let raw = out.and_then(|o| o.raw_output.clone());
        let err = out.map(|o| o.error.as_str()).filter(|s| !s.is_empty()).unwrap_or(error);
        n += conn.execute(
            "UPDATE step_records SET status='cancelled', raw_output=COALESCE(?5, raw_output), error=?3, finished_at_ms=?4, duration_ms=?4-COALESCE(CAST(started_at_ms AS INTEGER),CAST(created_at_ms AS INTEGER),?4), timed_out=0 WHERE record_id=?1 AND run_id=?2 AND status='running'",
            params![rid, run_id, err, now, raw],
        ).map_err(|e| format!("取消 step 失败 {}: {}", rid, e))?;
    }
    Ok(n)
}

pub fn set_run_terminating_if_running(conn: &Connection, run_id: &str) -> usize {
    conn.execute(
        "UPDATE job_runs SET status='terminating', updated_at_ms=?2 WHERE run_id=?1 AND status='running'",
        params![run_id, now_ms().to_string()],
    ).unwrap_or(0)
}

/// 手工强杀成功与启动恢复的唯一 Run 级收敛入口。
/// 返回 false 表示 Run 已不在 waiting/running/terminating（不修改任何数据）。
pub fn cancel_run_immediately(
    conn: &Connection,
    run_id: &str,
    running_error: &str,
    outputs: &HashMap<String, CancelOutput>,
    cancel_mode: &str,
    anchors: &[RetryAnchor],
) -> Result<bool, String> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(|e| format!("开启取消事务失败: {}", e))?;
    let row: Option<(String, Option<String>, Option<String>)> = tx.query_row(
        "SELECT status, started_at_ms, created_at_ms FROM job_runs WHERE run_id=?1",
        params![run_id],
        |r| Ok((r.get(0)?, r.get(1).ok(), r.get(2).ok())),
    ).ok();
    let Some((status, started, created)) = row else {
        return Ok(false);
    };
    if !matches!(status.as_str(), "waiting" | "running" | "terminating") {
        return Ok(false);
    }
    let now = now_ms();
    let mut running: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    {
        let mut st = tx.prepare("SELECT record_id, started_at_ms, created_at_ms FROM step_records WHERE run_id=?1 AND status='running'")
            .map_err(|e| format!("查询 running step 失败: {}", e))?;
        let rows = st.query_map(params![run_id], |r| Ok((r.get(0)?, r.get(1).ok(), r.get(2).ok())))
            .map_err(|e| format!("查询 running step 失败: {}", e))?;
        for r in rows.flatten() {
            running.push(r);
        }
    }
    for (rid, started, created) in &running {
        let base = started.as_ref().or(created.as_ref()).and_then(|s| s.parse::<i64>().ok()).unwrap_or(now);
        let out = outputs.get(rid);
        let raw = out.and_then(|o| o.raw_output.clone());
        let err = out.map(|o| o.error.as_str()).filter(|s| !s.is_empty()).unwrap_or(running_error);
        tx.execute(
            "UPDATE step_records SET status='cancelled', cancel_requested=1, raw_output=COALESCE(?5, raw_output), error=?2, finished_at_ms=?3, duration_ms=?4, timed_out=0 WHERE record_id=?1 AND status='running'",
            params![rid, err, now.to_string(), now - base, raw],
        ).map_err(|e| format!("取消 running step 失败 {}: {}", rid, e))?;
    }
    tx.execute("UPDATE step_records SET status='cancelled' WHERE run_id=?1 AND status='waiting'", params![run_id])
        .map_err(|e| format!("取消 waiting step 失败: {}", e))?;
    let base = started.as_ref().or(created.as_ref()).and_then(|s| s.parse::<i64>().ok()).unwrap_or(now);
    let n = tx.execute(
        "UPDATE job_runs SET status='cancelled', terminated_by='cancelled', timeout_step_id=NULL, timeout_op_name=NULL, \
         cancel_mode=?4, finished_at_ms=?2, duration_ms=?3, updated_at_ms=?2 \
         WHERE run_id=?1 AND status IN ('waiting','running','terminating')",
        params![run_id, now.to_string(), now - base, cancel_mode],
    ).map_err(|e| format!("取消 Run 失败: {}", e))?;
    if n == 0 {
        return Ok(false);
    }
    replace_retry_anchors(&tx, run_id, anchors)?;
    tx.commit().map_err(|e| format!("提交取消事务失败: {}", e))?;
    Ok(true)
}

pub fn active_runs(conn: &Connection) -> Vec<String> {
    let mut st = match conn.prepare("SELECT run_id FROM job_runs WHERE status IN ('running','terminating') ORDER BY created_at_ms") {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = match st.query_map([], |r| r.get::<_, String>(0)) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    rows.filter_map(|x| x.ok()).collect()
}

/// run 状态翻转 waiting→running。必须与首个 step 落库同批次调用（running ⇒ step 已存在），
/// 使 terminate 处理器始终能看到待收敛步骤；WHERE status='waiting' 保证终态/terminating 不被覆盖
/// （竞态防护：handler 先瞬时 finalize 的场景，引擎侧翻转不得复活该 run）。
pub fn flip_run_running(conn: &Connection, run_id: &str, now: &str) {
    conn.execute(
        "UPDATE job_runs SET status='running', started_at_ms=?2, updated_at_ms=?2 WHERE run_id=?1 AND status='waiting'",
        params![run_id, now],
    ).unwrap();
}

#[cfg(test)]
#[path = "../tests/repo/run.rs"]
mod tests;
