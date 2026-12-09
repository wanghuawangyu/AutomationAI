//! src/repo/query.rs 的单元测试。
use super::*;
use rusqlite::Connection;

#[test]
fn ut_query_builds_keyword_and_eq() {
    let mut f = SqlFilter::new();
    f.keyword(&["name", "description"], Some("Ab"));
    f.eq("type", Some("op"));
    assert_eq!(f.params.len(), 3);
    assert!(f.where_sql().contains("instr(lower"));
    assert!(f.where_sql().contains("type = ?"));
}

#[test]
fn ut_query_blank_conditions_ignored() {
    let mut f = SqlFilter::new();
    f.keyword(&["name"], Some("  "));
    f.eq("type", Some(""));
    assert_eq!(f.where_sql(), "1=1");
    assert!(f.params.is_empty());
}

#[test]
fn ut_query_filters_rows() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t(name TEXT, type TEXT); INSERT INTO t VALUES('Alpha','op'),('beta','wf');")
        .unwrap();
    let mut f = SqlFilter::new();
    f.keyword(&["name"], Some("ALP"));
    let sql = format!("SELECT COUNT(*) FROM t WHERE {}", f.where_sql());
    let n: i64 = conn
        .query_row(&sql, rusqlite::params_from_iter(f.params.iter()), |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn ut_bool_param() {
    assert_eq!(parse_bool_param(None, "x").unwrap(), None);
    assert_eq!(parse_bool_param(Some(&"".into()), "x").unwrap(), None);
    assert_eq!(parse_bool_param(Some(&"true".into()), "x").unwrap(), Some(true));
    assert_eq!(parse_bool_param(Some(&"false".into()), "x").unwrap(), Some(false));
    assert!(parse_bool_param(Some(&"1".into()), "x").is_err());
}
