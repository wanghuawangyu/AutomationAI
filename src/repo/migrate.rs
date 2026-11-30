// 存量库迁移：补列（ALTER TABLE ADD COLUMN）
use super::utils::{q_map, stx, txt};
use crate::util::{now_ms, uuid32};
use rusqlite::{params, Connection, Row};
use serde_json::{json, Value};


/// 存量库补列：缺列则 ALTER TABLE ADD COLUMN（新库由 schema.sql 直接建出；重复调用幂等）
pub fn ensure_column(conn: &Connection, table: &str, column: &str, ddl: &str) {
    let mut st = conn.prepare(&format!("PRAGMA table_info({})", table)).unwrap();
    let exists = st.query_map([], |r| r.get::<_, String>(1)).unwrap()
        .filter_map(|x| x.ok()).any(|name| name == column);
    drop(st);
    if !exists {
        conn.execute(&format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, ddl), params![]).unwrap();
    }
}

#[cfg(test)]
#[path = "../tests/repo/migrate.rs"]
mod tests;
