// workflows / workflow_nodes 表：Workflow DAG 与节点定义
use super::job::jobs_referencing;
use super::op::op_by_id;
use super::utils::{q_map, stx, txt};
use super::{order_by_mapped_sql, parse_bool_param, parse_sort, DeleteError, ListSort, SqlFilter};
use crate::util::uuid32;
use rusqlite::{params, params_from_iter, Connection, Row, Transaction, TransactionBehavior};
use serde_json::{json, Value};
use std::collections::HashMap;

const WORKFLOW_SORT_MAPPING: &[(&str, &str)] = &[
    ("createdAt", "created_at_ms"),
    ("name", "name"),
    ("updatedAt", "updated_at_ms"),
];

pub fn parse_workflow_sort(q: &HashMap<String, String>) -> Result<ListSort, String> {
    parse_sort(q, &["createdAt", "name", "updatedAt"], "createdAt")
}

#[derive(Debug, Default, Clone)]
pub struct WorkflowFilter {
    pub keyword: Option<String>,
    pub needs_update: Option<bool>,
}

impl WorkflowFilter {
    pub fn from_query(q: &std::collections::HashMap<String, String>) -> Result<Self, String> {
        Ok(Self {
            keyword: q.get("keyword").cloned(),
            needs_update: parse_bool_param(q.get("needsUpdate"), "needsUpdate")?,
        })
    }

    fn sql_filter(&self) -> SqlFilter {
        let mut f = SqlFilter::new();
        f.keyword(&["name", "description"], self.keyword.as_deref());
        if let Some(v) = self.needs_update {
            f.raw("needs_update = ?", vec![rusqlite::types::Value::Integer(v as i64)]);
        }
        f
    }
}

const WF_CTE: &str = "WITH wf_rows AS (\
    SELECT w.workflow_id,w.name,w.description,w.version,w.inputs,w.outputs,w.created_at_ms,w.updated_at_ms,\
           (SELECT COUNT(*) FROM workflow_nodes n WHERE n.workflow_id=w.workflow_id AND n.kind='op') AS node_count,\
           EXISTS(SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id \
                  WHERE n.workflow_id=w.workflow_id AND n.kind='op' \
                    AND (o.op_id IS NULL OR o.version<>n.op_version)) AS needs_update \
    FROM workflows w)";


pub fn node_json(row: &Row) -> Value {
    let m = q_map(row, &["workflow_node_id", "label", "kind", "op_id", "op_version", "client_id", "bindings", "retry", "position_x", "position_y"]);
    let mut v = json!({
        "workflowNodeId": m["workflow_node_id"], "label": m["label"], "kind": m["kind"],
    });
    if let Some(x) = m["position_x"].as_f64() {
        v["position"] = json!({"x": x, "y": m["position_y"].as_f64().unwrap_or(0.0)});
    }
    let op_id = m["op_id"].as_str().map(|s| s.to_string());
    if let Some(oid) = op_id {
        if !oid.is_empty() {
            v["opId"] = json!(oid);
            v["opVersion"] = m["op_version"].clone();
            v["clientId"] = m["client_id"].clone();
            v["bindings"] = m["bindings"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!({}));
            v["retry"] = m["retry"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
        }
    }
    v
}

pub fn workflow_json(conn: &Connection, row: &Row, with_nodes: bool) -> Value {
    let m = q_map(row, &["workflow_id", "name", "description", "workspace", "version", "inputs", "outputs", "edges", "created_at_ms", "updated_at_ms"]);
    let wid = m["workflow_id"].as_str().unwrap_or("").to_string();
    let nodes: Vec<Value> = if with_nodes {
        let mut st = conn.prepare("SELECT * FROM workflow_nodes WHERE workflow_id=?1 ORDER BY rowid").unwrap();
        st.query_map(params![wid], |r| Ok(node_json(r))).unwrap().filter_map(|x| x.ok()).collect()
    } else { vec![] };
    let wf = json!({
        "workflowId": m["workflow_id"], "name": m["name"], "description": m["description"], "workspace": m["workspace"], "version": m["version"],
        "inputs": m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "outputs": m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "nodes": nodes,
        "edges": m["edges"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(json!([])),
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    });
    wf
}

/// 列表轻型对象：只含列表展示/筛选字段与计数，不含 nodes / edges / inputs / outputs / workspace
pub fn workflow_summary_json(row: &Row) -> Value {
    let m = q_map(row, &["workflow_id", "name", "description", "version", "inputs", "outputs", "created_at_ms", "updated_at_ms", "node_count", "needs_update"]);
    let input_count = m["inputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0);
    let output_count = m["outputs"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.as_array().map(|a| a.len())).unwrap_or(0);
    json!({
        "workflowId": m["workflow_id"], "name": m["name"], "description": m["description"], "version": m["version"],
        "inputCount": input_count, "outputCount": output_count, "nodeCount": m["node_count"],
        "needsUpdate": m["needs_update"].as_i64().unwrap_or(0) != 0,
        "createdAtMs": m["created_at_ms"], "updatedAtMs": m["updated_at_ms"]
    })
}

pub fn wf_by_id(conn: &Connection, id: &str) -> Option<Value> {
    let wf = conn.query_row("SELECT * FROM workflows WHERE workflow_id=?1", params![id], |r| Ok(workflow_json(conn, r, false))).ok()?;
    let full = conn.query_row("SELECT * FROM workflows WHERE workflow_id=?1", params![id], |r| Ok(workflow_json(conn, r, true))).ok()?;
    let mut v = wf;
    v["nodes"] = full["nodes"].clone();
    v["needsUpdate"] = json!(wf_needs_update_light(conn, id));
    Some(v)
}
pub fn wf_by_name(conn: &Connection, name: &str) -> Option<Value> {
    let id: String = conn.query_row("SELECT workflow_id FROM workflows WHERE name=?1", params![name], |r| r.get(0)).ok()?;
    wf_by_id(conn, &id)
}
/// 管理列表专用：SQL 只投影列表字段并计算计数/状态，不构造节点、连线、入参、出参
pub fn list_workflows_summary(conn: &Connection) -> Vec<Value> {
    let mut st = conn.prepare(
        "SELECT w.workflow_id,w.name,w.description,w.version,w.inputs,w.outputs,w.created_at_ms,w.updated_at_ms, \
                (SELECT COUNT(*) FROM workflow_nodes n WHERE n.workflow_id=w.workflow_id AND n.kind='op') AS node_count, \
                EXISTS(SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id \
                       WHERE n.workflow_id=w.workflow_id AND n.kind='op' \
                         AND (o.op_id IS NULL OR o.version<>n.op_version)) AS needs_update \
         FROM workflows w ORDER BY w.created_at_ms DESC, w.workflow_id DESC").unwrap();
    st.query_map([], |r| Ok(workflow_summary_json(r))).unwrap().filter_map(|x| x.ok()).collect()
}

fn page_workflow_rows(
    conn: &Connection,
    filter: &SqlFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> rusqlite::Result<Vec<Value>> {
    let order = order_by_mapped_sql(sort, WORKFLOW_SORT_MAPPING, "workflow_id");
    let sql = format!(
        "{} SELECT * FROM wf_rows WHERE {} ORDER BY {} LIMIT ? OFFSET ?",
        WF_CTE,
        filter.where_sql(),
        order
    );
    let mut st = conn.prepare(&sql)?;
    let mut params: Vec<rusqlite::types::Value> = filter.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let rows = st.query_map(params_from_iter(params.iter()), |r| Ok(workflow_summary_json(r)))?;
    Ok(rows.filter_map(|x| x.ok()).collect())
}

pub fn list_workflows_page(
    conn: &Connection,
    filter: &WorkflowFilter,
    sort: &ListSort,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("{} SELECT COUNT(*) FROM wf_rows WHERE {}", WF_CTE, f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let items =
        page_workflow_rows(&tx, &f, sort, page_size, offset).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

pub fn list_workflows_options(
    conn: &Connection,
    filter: &WorkflowFilter,
    page_size: i64,
    offset: i64,
) -> Result<(Vec<Value>, i64), String> {
    let f = filter.sql_filter();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Deferred)
        .map_err(|e| e.to_string())?;
    let count_sql = format!("{} SELECT COUNT(*) FROM wf_rows WHERE {}", WF_CTE, f.where_sql());
    let total: i64 = tx
        .query_row(&count_sql, params_from_iter(f.params.iter()), |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "{} SELECT workflow_id,name,version,needs_update FROM wf_rows WHERE {} ORDER BY created_at_ms DESC, workflow_id DESC LIMIT ? OFFSET ?",
        WF_CTE,
        f.where_sql()
    );
    let mut st = tx.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<rusqlite::types::Value> = f.params.clone();
    params.push(rusqlite::types::Value::Integer(page_size));
    params.push(rusqlite::types::Value::Integer(offset));
    let items: Vec<Value> = st
        .query_map(params_from_iter(params.iter()), |r| {
            let m = q_map(r, &["workflow_id", "name", "version", "needs_update"]);
            Ok(json!({
                "workflowId": m["workflow_id"], "name": m["name"], "version": m["version"],
                "needsUpdate": m["needs_update"].as_i64().unwrap_or(0) != 0
            }))
        })
        .map_err(|e| e.to_string())?
        .filter_map(|x| x.ok())
        .collect();
    drop(st);
    tx.commit().map_err(|e| e.to_string())?;
    Ok((items, total))
}

/// 轻量 needsUpdate：只查 workflow_nodes 与 ops 的版本/存在性，不构造完整节点
pub fn wf_needs_update_light(conn: &Connection, workflow_id: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_nodes n LEFT JOIN ops o ON o.op_id=n.op_id \
                       WHERE n.workflow_id=?1 AND n.kind='op' \
                         AND (o.op_id IS NULL OR o.version<>n.op_version))",
        params![workflow_id],
        |r| r.get::<_, i64>(0),
    ).unwrap_or(1) != 0
}
pub fn outdated_nodes(conn: &Connection, wf: &Value) -> Vec<String> {
    let mut outs = Vec::new();
    if let Some(nodes) = wf["nodes"].as_array() {
        for n in nodes {
            if n["kind"].as_str() != Some("op") { continue; }
            let op_id = n["opId"].as_str().unwrap_or("");
            let node_ver = n["opVersion"].as_i64().unwrap_or(-1);
            match op_by_id(conn, op_id) {
                Some(op) => { if op["version"].as_i64().unwrap_or(-2) != node_ver { outs.push(n["workflowNodeId"].as_str().unwrap_or("").to_string()); } }
                None => outs.push(n["workflowNodeId"].as_str().unwrap_or("").to_string()),
            }
        }
    }
    outs
}

pub fn insert_workflow(conn: &Connection, wf: &Value, id: &str, version: i64, now: &str) {
    conn.execute(
        "INSERT INTO workflows(workflow_id,name,description,workspace,version,inputs,outputs,edges,created_at_ms,updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![id, stx(&wf["name"]), txt(&wf["description"]), stx(&wf["workspace"]), version,
                serde_json::to_string(&wf["inputs"]).unwrap(), serde_json::to_string(&wf["outputs"]).unwrap(),
                serde_json::to_string(&wf["edges"]).unwrap(), now, now],
    ).unwrap();
    for (i, n) in wf["nodes"].as_array().unwrap_or(&vec![]).iter().enumerate() {
        insert_node(conn, id, n, i, now);
    }
}
pub fn insert_node(conn: &Connection, wid: &str, n: &Value, idx: usize, now: &str) {
    let (px, py) = match (n["position"]["x"].as_f64(), n["position"]["y"].as_f64()) {
        (Some(x), Some(y)) => (Some(x), Some(y)),
        _ => (Some(40.0 + (idx % 6) as f64 * 180.0), Some(40.0 + (idx / 6) as f64 * 140.0)),   // 导入缺坐标 → 默认排布
    };
    let bindings = if n["bindings"].is_null() { None } else { Some(serde_json::to_string(&n["bindings"]).unwrap()) };
    let retry = if n["retry"].is_null() { None } else { Some(serde_json::to_string(&n["retry"]).unwrap()) };
    let op_id = n["opId"].as_str().unwrap_or("");
    let node_id = n["workflowNodeId"].as_str().unwrap_or(&uuid32()).to_string();
    conn.execute(
        "INSERT INTO workflow_nodes(workflow_node_id,label,workflow_id,kind,op_id,op_version,client_id,bindings,retry,position_x,position_y)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![node_id, stx(&n["label"]), wid, stx(&n["kind"]),
                if op_id.is_empty() { None } else { Some(op_id.to_string()) },
                n["opVersion"].as_i64(), txt(&n["clientId"]), bindings, retry, px, py],
    ).unwrap();
    let _ = now;
}

/// 删除 Workflow。被 Job.target 引用时拒绝；workflow_nodes 由数据库外键级联清理。
pub fn delete_workflow(conn: &Connection, id: &str) -> Result<(), DeleteError> {
    if wf_by_id(conn, id).is_none() {
        return Err(DeleteError::NotFound);
    }
    let jobs = jobs_referencing(conn, "workflow", id).map_err(|e| DeleteError::Db(e.to_string()))?;
    if !jobs.is_empty() {
        return Err(DeleteError::Referenced(format!("Job「{}」", jobs.join("、"))));
    }
    conn.execute("DELETE FROM workflows WHERE workflow_id=?1", params![id])
        .map_err(|e| DeleteError::Db(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
#[path = "../tests/repo/workflow.rs"]
mod tests;
