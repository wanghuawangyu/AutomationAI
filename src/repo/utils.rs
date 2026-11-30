// DB 层公共工具：行→JSON 映射、JSON↔TEXT 参数转换
use rusqlite::Row;
use serde_json::{json, Map, Value};

pub fn q_map(row: &Row, cols: &[&str]) -> Map<String, Value> {
    let mut m = Map::new();
    for c in cols {
        let v: Value = match row.get_ref(*c) {
            Ok(rusqlite::types::ValueRef::Null) => Value::Null,
            Ok(rusqlite::types::ValueRef::Integer(i)) => json!(i),
            Ok(rusqlite::types::ValueRef::Real(f)) => json!(f),
            Ok(rusqlite::types::ValueRef::Text(t)) => json!(String::from_utf8_lossy(t).to_string()),
            Ok(rusqlite::types::ValueRef::Blob(b)) => json!(String::from_utf8_lossy(b).to_string()),
            Err(_) => Value::Null,
        };
        m.insert(c.to_string(), v);
    }
    m
}

/// JSON 标量 → TEXT 参数（null → None）
pub fn txt(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}
/// JSON 字符串 → String（null → ""）
pub fn stx(v: &Value) -> String {
    txt(v).unwrap_or_default()
}

#[cfg(test)]
#[path = "../tests/repo/utils.rs"]
mod tests;
