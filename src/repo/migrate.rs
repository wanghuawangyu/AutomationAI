// 存量库迁移：补列（ALTER TABLE ADD COLUMN）
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


/// 存量库补列：缺列则 ALTER TABLE ADD COLUMN（新库由 schema.sql 直接建出；重复调用幂等）
pub fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) {
    if !try_ensure_column(conn, table, column, ddl) {
        panic!("ensure_column failed: {}.{}", table, column);
    }
}

/// 可失败的补列：用于启动迁移，失败时由调用方记录告警而不是中断启动。
pub fn try_ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) -> bool {
    let mut st = match conn.prepare(&format!("PRAGMA table_info({})", table)) {
        Ok(st) => st,
        Err(e) => { eprintln!("[migrate] PRAGMA table_info({}) failed: {}", table, e); return false; }
    };
    let exists = match st.query_map([], |r| r.get::<_, String>(1)) {
        Ok(rows) => rows.filter_map(|x| x.ok()).any(|name| name == column),
        Err(e) => { eprintln!("[migrate] read table_info({}) failed: {}", table, e); return false; }
    };
    drop(st);
    if !exists {
        if let Err(e) = conn.execute(&format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, ddl), params![]) {
            eprintln!("[migrate] ALTER TABLE {}.{} failed: {}", table, column, e);
            return false;
        }
    }
    true
}

/// job_runs.job_name 存量迁移：补列 + 回填空快照。
/// 持久运行优先当前 Job 名称，其次运行自身的 name；单次 OP/Workflow 取对象名称；
/// Job 删除后的虚拟 rerun/retry 保持 NULL。
/// 迁移失败只记录告警，不阻塞进程启动（design.md §6.3 / UC-01）。
pub fn migrate_job_runs_job_name(conn: &Connection) {
    if !try_ensure_column(conn, "job_runs", "job_name", "TEXT") {
        eprintln!("[migrate] skip job_runs.job_name backfill: column unavailable");
        return;
    }
    if let Err(e) = conn.execute(
        "UPDATE job_runs SET job_name=COALESCE(
            (SELECT j.name FROM jobs j WHERE j.job_id=job_runs.job_id), name)
         WHERE job_kind='persistent' AND (job_name IS NULL OR job_name='')", []) {
        eprintln!("[migrate] backfill job_runs.job_name failed: {}", e);
    }
    // 直接执行 OP / Workflow 的虚拟运行：历史 Job 名称取对象名称（target_name），
    // 老数据回填一次；Job 删除后的 rerun/retry 不在此列，继续按“单次执行”降级。
    if let Err(e) = conn.execute(
        "UPDATE job_runs SET job_name=COALESCE(NULLIF(target_name,''), name)
         WHERE job_kind='virtual'
           AND triggered_by IN ('single_op','single_workflow')
           AND (job_name IS NULL OR job_name='')", []) {
        eprintln!("[migrate] backfill virtual job_runs.job_name failed: {}", e);
    }
}

#[cfg(test)]
#[path = "../tests/repo/migrate.rs"]
mod tests;
