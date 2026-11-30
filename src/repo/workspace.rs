// job_runs.workspace 派生查询（D6：最近使用的工作区枚举）
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


pub fn workspaces(conn: &Connection, limit: i64, keyword: Option<&str>) -> Vec<String> {
    let mut st = conn.prepare("SELECT workspace, MAX(CAST(created_at_ms AS INTEGER)) AS last FROM job_runs WHERE workspace<>'' GROUP BY workspace ORDER BY last DESC").unwrap();
    let rows: Vec<(String, i64)> = st.query_map([], |r| {
        Ok((r.get::<_, String>(0).unwrap_or_default(), r.get::<_, i64>(1).unwrap_or(0)))
    }).unwrap().filter_map(|x| x.ok()).collect();
    rows.into_iter()
        .filter(|(w, _)| keyword.map(|k| w.contains(k)).unwrap_or(true))
        .take(limit.max(0) as usize)
        .map(|(w, _)| w)
        .collect()
}

#[cfg(test)]
#[path = "../tests/repo/workspace.rs"]
mod tests;
