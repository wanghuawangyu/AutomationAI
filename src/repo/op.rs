// ops 表：OP 定义（最小执行单元）的 CRUD 与行结构
use super::job::jobs_referencing;
use super::utils::{q_map, stx, txt};
use super::{order_by_mapped_sql, parse_sort, DeleteError, ListSort, SqlFilter};
use rusqlite::{params, params_from_iter, Connection, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::HashMap;

const OP_SORT_MAPPING: &[(&str, &str)] = &[
    ("createdAt", "created_at_ms"),
    ("name", "name"),
    ("updatedAt", "updated_at_ms"),
];

pub fn parse_op_sort(q: &HashMap<String, String>) -> Result<ListSort, String> {
    parse_sort(q, &["createdAt", "name", "updatedAt"], "createdAt")
}

#[derive(Debug, Default, Clone)]
pub struct OpFilter {
    pub keyword: Option<String>,
    pub op_type: Option<String>,
}

impl OpFilter {
    pub fn from_query(q: &std::collections::HashMap<String, String>) -> Self {
        Self {
            keyword: q.get("keyword").cloned(),
            op_type: q.get("type").cloned(),
        }
    }

    fn sql_filter(&self) -> SqlFilter {
        let mut f = SqlFilter::new();
        f.keyword(&["name", "type", "description"], self.keyword.as_deref());
        f.eq("type", self.op_type.as_deref());
        f
    }
}


pub fn op_json(row: &Row) -> Value {
    let m = q_map(row, &["op_id", "name", "type", "description", "content", "workspace", "timeout_seconds", "interactive", "version", "inputs", "outputs", "created_at_ms", "updated_at_ms"]);
    json!({
        "opId": m["op_id"], "name": m["name"], "type": m["type"], "description": m["description"],
        "content": m["content"], "workspace": m["workspace"], "timeoutSeconds": m["timeout_seconds"], "interactive": m["interactive"],
        "version": m["version"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}

/// 列表轻型对象：只含列表展示字段；正文、工作区与入出参一律走详情/options。
pub fn op_summary_json(row: &Row) -> Value {
    let m = q_map(row, &["op_id", "name", "type", "description", "version", "timeout_seconds", "updated_at_ms"]);
    json!({
        "opId": m["op_id"], "name": m["name"], "type": m["type"], "description": m["description"],
        "version": m["version"], "timeoutSeconds": m["timeout_seconds"],
        "updatedAtMs": m["updated_at_ms"]
    })
}
pub fn op_by_id(conn: &Connection, id: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE op_id=?1", params![id], |r| Ok(op_json(r))).ok()
}
pub fn op_by_name(conn: &Connection, name: &str) -> Option<Value> {
    conn.query_row("SELECT * FROM ops WHERE name=?1", params![name], |r| Ok(op_json(r))).ok()
}
/// 管理列表专用：SQL 只投影列表字段，不读取/解析 content、workspace、inputs、outputs。
pub fn list_ops_summary(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare(
        "SELECT op_id,name,type,description,version,timeout_seconds,updated_at_ms \
         FROM ops ORDER BY created_at_ms DESC, op_id DESC").unwrap();
    st.query_map([], |r| Ok(op_summary_json(r))).unwrap().filter_map(|x| x.ok()).collect()
}

fn page_op_rows(
    conn: &Connection,
    filter: &SqlFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> rusqlite::Result<Vec<Value>> {
    let order = order_by_mapped_sql(sort, OP_SORT_MAPPING, "op_id");
    let sql = format!(
        "SELECT op_id,name,type,description,version,timeout_seconds,updated_at_ms \
         FROM ops WHERE {} ORDER BY {} LIMIT ? OFFSET ?",
        filter.where_sql(),
        order
    );
    let mut st = conn.prepare(&sql)?;
    let mut params: Vec<rusqlite::types::Value> = filter.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let rows = st.query_map(params_from_iter(params.iter()), |r| Ok(op_summary_json(r)))?;
    Ok(rows.filter_map(|x| x.ok()).collect())
}

pub fn list_ops_page(
    conn: &Connection,
    filter: &OpFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("SELECT COUNT(*) FROM ops WHERE {}", f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let items = page_op_rows(&tx, &f, sort, page_size, offset).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

/// options 只读选择字段；OP 库与下拉框使用，不返回描述/入出参。
pub fn list_ops_options(
    conn: &Connection,
    filter: &OpFilter,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("SELECT COUNT(*) FROM ops WHERE {}", f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT op_id,name,type,version FROM ops WHERE {} ORDER BY created_at_ms DESC, op_id DESC LIMIT ? OFFSET ?",
        f.where_sql()
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| {
            let m = q_map(r, &["op_id", "name", "type", "version"]);
            Ok(json!({"opId": m["op_id"], "name": m["name"], "type": m["type"], "version": m["version"]}))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}
pub fn insert_op(conn: &Connection, o: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO ops(op_id,name,type,description,content,workspace,timeout_seconds,interactive,version,inputs,outputs,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        params![id, stx(&o["name"]), stx(&o["type"]), txt(&o["description"]), stx(&o["content"]), stx(&o["workspace"]),
                o["timeoutSeconds"].as_i64().unwrap_or(60), o["interactive"].as_i64().unwrap_or(0), version,
                serde_json::to_string(&o["inputs"]).unwrap(), serde_json::to_string(&o["outputs"]).unwrap(), now, now],
    ).unwrap();
}

fn workflows_referencing_op(conn: &Connection, id: &str) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT DISTINCT w.name FROM workflows w \
         JOIN workflow_nodes n ON n.workflow_id=w.workflow_id \
         WHERE n.op_id=?1 ORDER BY w.name")?;
    let rows = st.query_map(params![id], |r| r.get::<_, String>(0))?;
    let names: rusqlite::Result<Vec<String>> = rows.collect();
    names
}

fn reference_desc(workflows: &[String], jobs: &[String]) -> String {
    let mut parts = Vec::new();
    if !workflows.is_empty() {
        parts.push(format!("Workflow「{}」", workflows.join("、")));
    }
    if !jobs.is_empty() {
        parts.push(format!("Job「{}」", jobs.join("、")));
    }
    parts.join("、")
}

/// 删除 OP。被 Workflow 节点或 Job.target 引用时拒绝；引用检查与删除同处 repo，
/// 避免任何调用方绕过 API 层直接删除造成悬挂引用。
pub fn delete_op(conn: &Connection, id: &str) -> Result<(), DeleteError> {
    if op_by_id(conn, id).is_none() {
        return Err(DeleteError::NotFound);
    }
    let workflows = workflows_referencing_op(conn, id).map_err(|e| DeleteError::Db(e.to_string()))?;
    let jobs = jobs_referencing(conn, "op", id).map_err(|e| DeleteError::Db(e.to_string()))?;
    if !workflows.is_empty() || !jobs.is_empty() {
        return Err(DeleteError::Referenced(reference_desc(&workflows, &jobs)));
    }
    conn.execute("DELETE FROM ops WHERE op_id=?1", params![id])
        .map_err(|e| DeleteError::Db(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/repo/op.rs"]
mod tests;
