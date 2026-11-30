//! src/repo/utils.rs 的单元测试。文档：src/tests/repo/UT-utils.md
use super::*;
use rusqlite::Connection;
use serde_json::json;

/// txt 三态映射，边界
#[test]
fn ut_001_txt_maps_null_string_and_scalar() {
    assert_eq!(txt(&Value::Null), None);
    assert_eq!(txt(&json!("abc")), Some("abc".to_string()));
    assert_eq!(txt(&json!(42)), Some("42".to_string()));
    assert_eq!(txt(&json!(true)), Some("true".to_string()));
}

/// stx null→空串，边界
#[test]
fn ut_002_stx_defaults_null_to_empty() {
    assert_eq!(stx(&Value::Null), "");
    assert_eq!(stx(&json!("/w")), "/w");
}

/// q_map 按名映射 + 缺列 Null，边界
#[test]
fn ut_003_q_map_maps_by_name_and_missing_col_is_null() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t(id TEXT, n INTEGER); INSERT INTO t VALUES('x', 7);")
        .unwrap();
    let m: serde_json::Map<String, Value> = conn
        .query_row("SELECT * FROM t", [], |r| {
            Ok(q_map(r, &["id", "n", "ghost"]))
        })
        .unwrap();
    assert_eq!(m["id"], json!("x"));
    assert_eq!(m["n"], json!(7));
    assert_eq!(m["ghost"], Value::Null, "不存在的列 → Null（容错不 panic）");
}
