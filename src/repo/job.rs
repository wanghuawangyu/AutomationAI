// jobs 表：Job 定义（执行载体）的 CRUD 与行结构
use super::utils::{q_map, stx, txt};
use super::workflow::wf_needs_update_light;
use super::{order_by_mapped_sql, parse_bool_param, parse_sort, ListSort, SqlFilter};
use rusqlite::{params, params_from_iter, Connection, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::HashMap;

const JOB_SORT_MAPPING: &[(&str, &str)] = &[
    ("createdAt", "created_at_ms"),
    ("name", "name"),
    ("lastRunAt", "last_run_at"),
    ("updatedAt", "updated_at_ms"),
];

pub fn parse_job_sort(q: &HashMap<String, String>) -> Result<ListSort, String> {
    parse_sort(
        q,
        &["createdAt", "name", "lastRunAt", "updatedAt"],
        "createdAt",
    )
}

fn enum_param(
    q: &HashMap<String, String>,
    name: &str,
    allowed: &[&str],
) -> Result<Option<String>, String> {
    let value = q.get(name).map(String::as_str).unwrap_or("").trim();
    if value.is_empty() {
        return Ok(None);
    }
    if !allowed.contains(&value) {
        return Err(format!("{} 非法: {}", name, value));
    }
    Ok(Some(value.to_string()))
}

#[derive(Debug, Default, Clone)]
pub struct JobFilter {
    pub keyword: Option<String>,
    pub needs_update: Option<bool>,
    pub last_failed: Option<bool>,
    pub enabled: Option<bool>,
    pub trigger_kind: Option<String>,
    pub cron_keyword: Option<String>,
    pub enabled_state: Option<String>,
    pub last_status: Option<String>,
}

impl JobFilter {
    pub fn from_query(
        q: &std::collections::HashMap<String, String>,
        with_enabled: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            keyword: q.get("keyword").cloned(),
            needs_update: parse_bool_param(q.get("needsUpdate"), "needsUpdate")?,
            last_failed: parse_bool_param(q.get("lastFailed"), "lastFailed")?,
            enabled: if with_enabled {
                parse_bool_param(q.get("enabled"), "enabled")?
            } else {
                None
            },
            trigger_kind: enum_param(q, "triggerKind", &["schedule", "manual"])?,
            cron_keyword: q
                .get("cronKeyword")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            enabled_state: enum_param(q, "enabledState", &["yes", "no", "na"])?,
            last_status: enum_param(
                q,
                "lastStatus",
                &[
                    "success",
                    "abnormal",
                    "failed",
                    "timeout",
                    "waiting",
                    "running",
                    "terminating",
                    "cancelled",
                ],
            )?,
        })
    }

    fn sql_filter(&self) -> SqlFilter {
        let mut f = SqlFilter::new();
        f.keyword(&["name", "target_name", "description"], self.keyword.as_deref());
        if let Some(v) = self.needs_update {
            f.raw("needs_update = ?", vec![rusqlite::types::Value::Integer(v as i64)]);
        }
        if self.last_failed == Some(true) {
            f.raw(
                "last_status IN ('failed','timeout','cancelled')",
                Vec::new(),
            );
        }
        if let Some(v) = self.enabled {
            f.raw("enabled = ?", vec![rusqlite::types::Value::Integer(v as i64)]);
        }
        if let Some(kind) = &self.trigger_kind {
            f.raw(
                "json_extract(trigger,'$.kind') = ?",
                vec![rusqlite::types::Value::Text(kind.clone())],
            );
        }
        if let Some(keyword) = &self.cron_keyword {
            f.raw(
                "json_extract(trigger,'$.kind')='schedule' \
                 AND instr(lower(COALESCE(json_extract(trigger,'$.cron'),'')), lower(?))>0",
                vec![rusqlite::types::Value::Text(keyword.clone())],
            );
        }
        match self.enabled_state.as_deref() {
            Some("yes") => f.raw(
                "json_extract(trigger,'$.kind')='schedule' AND enabled=1",
                Vec::new(),
            ),
            Some("no") => f.raw(
                "json_extract(trigger,'$.kind')='schedule' AND enabled=0",
                Vec::new(),
            ),
            Some("na") => f.raw("json_extract(trigger,'$.kind')='manual'", Vec::new()),
            _ => {}
        }
        match self.last_status.as_deref() {
            Some("abnormal") => f.raw(
                "last_status IN ('failed','timeout','cancelled','terminating')",
                Vec::new(),
            ),
            Some(status) => f.raw(
                "last_status = ?",
                vec![rusqlite::types::Value::Text(status.to_string())],
            ),
            None => {}
        }
        f
    }
}


const JOB_CTE: &str = "WITH job_rows AS (
    SELECT j.*,
      CASE json_extract(j.target, '$.kind')
        WHEN 'op' THEN (SELECT name FROM ops WHERE op_id = json_extract(j.target, '$.opId'))
        WHEN 'workflow' THEN (SELECT name FROM workflows WHERE workflow_id = json_extract(j.target, '$.workflowId'))
      END AS target_name,
      CASE json_extract(j.target, '$.kind')
        WHEN 'op' THEN COALESCE((SELECT version FROM ops WHERE op_id = json_extract(j.target, '$.opId')), -1) <> COALESCE(json_extract(j.target, '$.opVersion'), -1)
        WHEN 'workflow' THEN (
          COALESCE((SELECT version FROM workflows WHERE workflow_id = json_extract(j.target, '$.workflowId')), -1) <> COALESCE(json_extract(j.target, '$.workflowVersion'), -1)
          OR EXISTS(SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id
                    WHERE n.workflow_id=json_extract(j.target, '$.workflowId') AND n.kind='op'
                      AND (o.op_id IS NULL OR o.version<>n.op_version))
        )
        ELSE 1
      END AS needs_update,
      (SELECT r.status FROM job_runs r WHERE r.job_id=j.job_id
       ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC LIMIT 1) AS last_status
    FROM jobs j)";


fn job_base_json(conn: &Connection, row: &Row, with_inputs: bool) -> Value {
    let m = q_map(row, &["job_id", "name", "description", "kind", "version", "target", "workspace", "inputs", "trigger", "concurrency", "enabled", "created_at_ms", "updated_at_ms"]);
    let target = m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
    let mut v = json!({
        "jobId": m["job_id"], "name": m["name"], "description": m["description"], "kind": m["kind"], "version": m["version"],
        "target": target,
        "targetName": job_target_name(conn, &m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null)),
        "workspace": m["workspace"],
        "trigger": m["trigger"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "concurrency": m["concurrency"], "enabled": m["enabled"].as_i64().unwrap_or(0) == 1,
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    if with_inputs {
        v["inputs"] = m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({}));
    }
    v["needsUpdate"] = json!(job_needs_update(conn, &v));
    v
}

pub fn job_json(conn: &Connection, row: &Row) -> Value {
    job_base_json(conn, row, true)
}

/// 管理列表专用：不返回 inputs；其余字段与详情一致
pub fn job_summary_json(conn: &Connection, row: &Row) -> Value {
    job_base_json(conn, row, false)
}

fn job_target_name(conn: &Connection, target: &Value) -> String {
    let kind = target["kind"].as_str().unwrap_or("");
    let name: Option<String> = match kind {
        "op" => conn.query_row("SELECT name FROM ops WHERE op_id=?1", params![target["opId"].as_str().unwrap_or("")], |r| r.get(0)).ok(),
        "workflow" => conn.query_row("SELECT name FROM workflows WHERE workflow_id=?1", params![target["workflowId"].as_str().unwrap_or("")], |r| r.get(0)).ok(),
        _ => None,
    };
    name.unwrap_or_else(|| "(已删除)".to_string())
}

/// 返回 target 指向指定对象的 Job 名称（按名称排序）。
/// Job.target 是 JSON 逻辑引用，没有数据库外键，删除前必须统一走这里检查。
pub fn jobs_referencing(conn: &Connection, kind: &str, id: &str) -> rusqlite::Result<Vec<String>> {
    let id_key = match kind {
        "op" => "opId",
        "workflow" => "workflowId",
        _ => return Ok(Vec::new()),
    };
    let mut st = conn.prepare("SELECT name,target FROM jobs ORDER BY name")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut names = Vec::new();
    for (name, target_text) in rows.flatten() {
        let target = match serde_json::from_str::<Value>(&target_text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if target["kind"].as_str() == Some(kind) && target[id_key].as_str() == Some(id) {
            names.push(name);
        }
    }
    Ok(names)
}

pub fn job_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM jobs WHERE job_id=?1", params![id], |r| Ok(job_json(conn, r))).ok()
}
pub fn job_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM jobs WHERE name=?1", params![name], |r| Ok(job_json(conn, r))).ok()
}
pub fn list_jobs(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare("SELECT * FROM jobs ORDER BY created_at_ms DESC").unwrap();
    st.query_map([], |r| Ok(job_json(conn, r))).unwrap().filter_map(|x| x.ok()).collect()
}

/// 管理列表专用：不读取/解析 inputs
pub fn list_jobs_summary(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare(
        "SELECT job_id,name,description,kind,version,target,workspace,trigger,concurrency,enabled,created_at_ms,updated_at_ms \
         FROM jobs ORDER BY created_at_ms DESC, job_id DESC").unwrap();
    st.query_map([], |r| Ok(job_summary_json(conn, r))).unwrap().filter_map(|x| x.ok()).collect()
}

fn job_page_json(row: &Row) -> Value {
    let m = q_map(row, &["job_id", "name", "description", "kind", "version", "target", "workspace", "trigger", "concurrency", "enabled", "created_at_ms", "updated_at_ms", "target_name", "needs_update", "last_run_id"]);
    let target = m["target"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
    json!({
        "jobId": m["job_id"], "name": m["name"], "description": m["description"], "kind": m["kind"], "version": m["version"],
        "target": target,
        "targetName": m["target_name"].as_str().unwrap_or("(已删除)"),
        "workspace": m["workspace"],
        "trigger": m["trigger"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null),
        "concurrency": m["concurrency"], "enabled": m["enabled"].as_i64().unwrap_or(0) == 1,
        "needsUpdate": m["needs_update"].as_i64().unwrap_or(1) != 0,
        "lastRun": Value::Null,
        "_lastRunId": m["last_run_id"],
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}

/// 当前页 Run ID → 最近运行摘要，一次 IN 查询完成，禁止逐 Job 查询。
pub fn last_runs_by_ids(conn: &Connection, run_ids: &[String]) -> HashMap<String, Value> {
    if run_ids.is_empty() {
        return HashMap::new();
    }
    let placeholders = vec!["?"; run_ids.len()].join(",");
    let sql = format!(
        "SELECT run_id,status,started_at_ms,finished_at_ms,duration_ms FROM job_runs WHERE run_id IN ({})",
        placeholders
    );
    let mut st = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(_) => return HashMap::new(),
    };
    let rows = st.query_map(params_from_iter(run_ids.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            json!({
                "runId": r.get::<_, String>(0)?,
                "status": r.get::<_, String>(1)?,
                "startedAtMs": r.get::<_, Option<String>>(2)?,
                "finishedAtMs": r.get::<_, Option<String>>(3)?,
                "durationMs": r.get::<_, Option<i64>>(4)?,
            }),
        ))
    });
    rows.map(|it| it.filter_map(|x| x.ok()).collect()).unwrap_or_default()
}

fn collect_last_run_id(items: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = items
        .iter()
        .filter_map(|v| v["_lastRunId"].as_str().map(|s| s.to_string()))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn attach_last_runs(conn: &Connection, items: &mut [Value]) {
    let ids = collect_last_run_id(items);
    let map = last_runs_by_ids(conn, &ids);
    for it in items.iter_mut() {
        let last_run_id = it["_lastRunId"].as_str().map(|s| s.to_string());
        it["lastRun"] = last_run_id
            .and_then(|id| map.get(&id).cloned())
            .unwrap_or(Value::Null);
        if let Some(o) = it.as_object_mut() {
            o.remove("_lastRunId");
        }
    }
}

pub fn list_jobs_page(
    conn: &Connection,
    filter: &JobFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let order = order_by_mapped_sql(sort, JOB_SORT_MAPPING, "job_id");
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("{} SELECT COUNT(*) FROM job_rows WHERE {}", JOB_CTE, f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "{} , job_page_rows AS (SELECT jr.*, \
           (SELECT r.started_at_ms FROM job_runs r WHERE r.job_id=jr.job_id \
            ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC LIMIT 1) AS last_run_at \
         FROM job_rows jr WHERE {} ORDER BY {} LIMIT ? OFFSET ?) \
         SELECT p.*, (SELECT r.run_id FROM job_runs r WHERE r.job_id=p.job_id \
                      ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC LIMIT 1) AS last_run_id \
         FROM job_page_rows p ORDER BY {}",
        JOB_CTE,
        f.where_sql(),
        order,
        order
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let mut items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| Ok(job_page_json(r)))
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    attach_last_runs(&tx, &mut items);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

pub fn list_jobs_options(
    conn: &Connection,
    filter: &JobFilter,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("{} SELECT COUNT(*) FROM job_rows WHERE {}", JOB_CTE, f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "{} SELECT job_id,name,version,enabled,json_extract(target,'$.kind') AS target_kind \
         FROM job_rows WHERE {} ORDER BY created_at_ms DESC, job_id DESC LIMIT ? OFFSET ?",
        JOB_CTE,
        f.where_sql()
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| {
            let m = q_map(r, &["job_id", "name", "version", "enabled", "target_kind"]);
            Ok(json!({
                "jobId": m["job_id"], "name": m["name"], "version": m["version"],
                "enabled": m["enabled"].as_i64().unwrap_or(0) == 1, "targetKind": m["target_kind"]
            }))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}
pub fn insert_job(conn: &Connection, j: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO jobs(job_id,name,description,kind,version,target,workspace,inputs,trigger,concurrency,enabled,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,'persistent',?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![id, stx(&j["name"]), txt(&j["description"]), version,
                serde_json::to_string(&j["target"]).unwrap(), stx(&j["workspace"]),
                serde_json::to_string(&j["inputs"]).unwrap(), serde_json::to_string(&j["trigger"]).unwrap(),
                stx(&j["concurrency"]), j["enabled"].as_bool().unwrap_or(true) as i64, now, now],
    ).unwrap();
}

/// crud-04 3.4.12：Job.needsUpdate 动态计算（轻量：不加载 OP 正文/Workflow 节点）
pub fn job_needs_update(conn: &Connection, job: &Value) -> bool {
    let t = &job["target"];
    if t["kind"].as_str() == Some("op") {
        let op_id = t["opId"].as_str().unwrap_or("");
        match conn.query_row("SELECT version FROM ops WHERE op_id=?1", params![op_id], |r| r.get::<_, i64>(0)) {
            Ok(ver) => ver != t["opVersion"].as_i64().unwrap_or(-1),
            Err(_) => true,
        }
    } else {
        let wid = t["workflowId"].as_str().unwrap_or("");
        match conn.query_row("SELECT version FROM workflows WHERE workflow_id=?1", params![wid], |r| r.get::<_, i64>(0)) {
            Ok(ver) => ver != t["workflowVersion"].as_i64().unwrap_or(-1) || wf_needs_update_light(conn, wid),
            Err(_) => true,
        }
    }
}

#[cfg(test)]
#[path = "../tests/repo/job.rs"]
mod tests;
