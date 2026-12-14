// 运行历史与 Engine 事件保留策略（crud-06 3.5）：只清理终态 Run，在途 Run 永不进入清理集合。
use rusqlite::{params, Connection};
use std::collections::HashSet;

const TERMINAL: &str = "'success','failed','cancelled','timeout'";

fn terminal_ids(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Vec<String> {
    let mut st = match conn.prepare(sql) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = match st.query_map(args, |r| r.get::<_, String>(0)) {
        Ok(rows) => rows.filter_map(|x| x.ok()).collect(),
        Err(_) => Vec::new(),
    };
    rows
}

fn delete_runs(conn: &Connection, ids: &[String]) -> usize {
    let mut deleted = 0;
    for id in ids {
        if let Ok(n) = conn.execute("DELETE FROM job_runs WHERE run_id=?1", params![id]) {
            // 外键级联已覆盖新库；显式删除兜底旧库/异常外键状态，避免 Run 已删而锚点残留。
            let _ = conn.execute("DELETE FROM run_retry_anchors WHERE run_id=?1", params![id]);
            deleted += n;
        }
    }
    deleted
}

/// 按三条保留策略清理终态 Run，返回被删除的 run_id（调用方据此删除 Run 日志）。
/// 顺序：保存时长 → 单 Job 条数 → 整体条数；每一步都只作用于终态 Run。
pub fn cleanup_history(
    conn: &Connection,
    max_per_job: i64,
    max_total: i64,
    max_age_days: i64,
    now_ms: i64,
) -> Vec<String> {
    let mut deleted: HashSet<String> = HashSet::new();

    // 1) 单条保存时长
    let age_days = max_age_days.max(0);
    let cutoff = now_ms.saturating_sub(age_days.saturating_mul(86_400_000));
    let aged_sql = format!(
        "SELECT run_id FROM job_runs WHERE status IN ({TERMINAL}) \
         AND COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) < ?1"
    );
    let aged = terminal_ids(conn, &aged_sql, &[&cutoff]);
    delete_runs(conn, &aged);
    deleted.extend(aged);

    // 2) 单 Job 保留条数（按创建时间倒序，窗口函数分组）
    let per_job = max_per_job.max(1);
    let per_job_sql = format!(
        "SELECT run_id FROM ( \
           SELECT run_id, ROW_NUMBER() OVER (PARTITION BY job_id ORDER BY CAST(created_at_ms AS INTEGER) DESC, run_id DESC) AS rn \
           FROM job_runs WHERE status IN ({TERMINAL}) \
         ) WHERE rn > ?1"
    );
    let per_job_ids = terminal_ids(conn, &per_job_sql, &[&per_job]);
    delete_runs(conn, &per_job_ids);
    deleted.extend(per_job_ids);

    // 3) 整体保留条数（保留最新 max_total 条终态 Run）
    let total = max_total.max(0);
    let total_sql = format!(
        "SELECT run_id FROM ( \
           SELECT run_id, ROW_NUMBER() OVER (ORDER BY CAST(created_at_ms AS INTEGER) DESC, run_id DESC) AS rn \
           FROM job_runs WHERE status IN ({TERMINAL}) \
         ) WHERE rn > ?1"
    );
    let total_ids = terminal_ids(conn, &total_sql, &[&total]);
    delete_runs(conn, &total_ids);
    deleted.extend(total_ids);

    deleted.into_iter().collect()
}

/// Engine 事件保留：超过 retention_days 的已处理事件先软删，已软删且超过 retention_days+1 天的硬删。
/// 返回 (soft, hard) 条数。无事件写入时自然为 0。
pub fn cleanup_engine_events(conn: &Connection, retention_days: i64, now_ms: i64) -> (usize, usize) {
    let days = retention_days.max(0);
    let soft_cutoff = now_ms.saturating_sub(days.saturating_mul(86_400_000));
    let hard_cutoff = now_ms.saturating_sub(days.saturating_add(1).saturating_mul(86_400_000));

    let soft = conn
        .execute(
            "UPDATE engine_events SET soft_deleted_at_ms=?2 \
             WHERE processed=1 AND soft_deleted_at_ms IS NULL AND CAST(created_at_ms AS INTEGER) < ?1 \
               AND run_id IN (SELECT run_id FROM job_runs WHERE status IN ('success','failed','cancelled','timeout'))",
            params![soft_cutoff, now_ms],
        )
        .unwrap_or(0);
    let hard = conn
        .execute(
            "DELETE FROM engine_events \
             WHERE soft_deleted_at_ms IS NOT NULL AND CAST(created_at_ms AS INTEGER) < ?1 \
               AND run_id IN (SELECT run_id FROM job_runs WHERE status IN ('success','failed','cancelled','timeout'))",
            params![hard_cutoff],
        )
        .unwrap_or(0);
    (soft, hard)
}

#[cfg(test)]
#[path = "../tests/repo/retention.rs"]
mod tests;
