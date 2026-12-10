// Engine 事件流（schema.sql 第 8 节）：写即处理，processed=1；由 engine_event_retention_days 清理失败事件。
use rusqlite::{params, Connection};
use serde_json::Value;

/// 记录一条已处理事件。事件保留策略只处理 processed=1 的记录。
pub fn record_engine_event(
    conn: &Connection,
    run_id: &str,
    event_type: &str,
    step_id: Option<&str>,
    step_status: Option<&str>,
    payload: &Value,
) -> bool {
    let event_id = crate::util::uuid32();
    let now = crate::util::now_ms().to_string();
    let payload_text = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
    conn.execute(
        "INSERT INTO engine_events(event_id,run_id,event_type,step_id,step_status,payload,processed,created_at_ms,processed_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,1,?7,?7)",
        params![event_id, run_id, event_type, step_id, step_status, payload_text, now],
    ).is_ok()
}

/// 成功 Run 完成即物理删除本 Run 事件（crud-06 生命周期）。
pub fn delete_engine_events_for_run(conn: &Connection, run_id: &str) -> usize {
    conn.execute("DELETE FROM engine_events WHERE run_id=?1", params![run_id])
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "../tests/repo/event.rs"]
mod tests;
