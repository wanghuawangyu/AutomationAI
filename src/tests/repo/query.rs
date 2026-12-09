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

#[test]
fn ut_sort_parser_defaults_to_created_desc() {
    let q = HashMap::new();
    let s = parse_sort(&q, &["createdAt", "name"], "createdAt").unwrap();
    assert_eq!(s.field, "createdAt");
    assert_eq!(s.direction, SortDirection::Desc);
}

#[test]
fn ut_sort_parser_accepts_whitelisted_field() {
    let q = HashMap::from([
        ("sortBy".to_string(), "name".to_string()),
        ("sortOrder".to_string(), "asc".to_string()),
    ]);
    let s = parse_sort(&q, &["createdAt", "name"], "createdAt").unwrap();
    assert_eq!(s.field, "name");
    assert_eq!(s.direction, SortDirection::Asc);
}

#[test]
fn ut_sort_parser_rejects_unknown_field_and_direction() {
    let unknown = HashMap::from([("sortBy".to_string(), "created_at_ms".to_string())]);
    assert!(parse_sort(&unknown, &["createdAt"], "createdAt").is_err());

    let bad_order = HashMap::from([
        ("sortBy".to_string(), "name".to_string()),
        ("sortOrder".to_string(), "up".to_string()),
    ]);
    assert!(parse_sort(&bad_order, &["name"], "createdAt").is_err());
}

#[test]
fn ut_sort_parser_ignores_direction_without_sort_by_but_validates_it() {
    let asc_only = HashMap::from([("sortOrder".to_string(), "asc".to_string())]);
    let s = parse_sort(&asc_only, &["createdAt", "name"], "createdAt").unwrap();
    assert_eq!(s.direction, SortDirection::Desc);

    let bad_only = HashMap::from([("sortOrder".to_string(), "nope".to_string())]);
    assert!(parse_sort(&bad_only, &["createdAt"], "createdAt").is_err());
}

#[test]
fn ut_sort_sql_nulls_last_and_tiebreaks() {
    let sql = order_by_sql("updated_at_ms", SortDirection::Asc, "op_id");
    assert!(sql.contains("CASE WHEN updated_at_ms IS NULL THEN 1 ELSE 0 END ASC"));
    assert!(sql.contains("updated_at_ms ASC"));
    assert!(sql.contains("op_id ASC"));
}
