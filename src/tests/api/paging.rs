//! src/api/paging.rs 的单元测试。
use super::*;
use std::collections::HashMap;

fn q(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn ut_paging_defaults() {
    let pq = parse_page_query(&HashMap::new(), 10).unwrap();
    assert_eq!(pq.page, 1);
    assert_eq!(pq.page_size, 10);
    assert_eq!(pq.offset().unwrap(), 0);
}

#[test]
fn ut_paging_reads_page_size_not_legacy_alias() {
    let pq = parse_page_query(&q(&[("page", "2"), ("pageSize", "50")]), 10).unwrap();
    assert_eq!(pq.page, 2);
    assert_eq!(pq.page_size, 50);
    assert_eq!(pq.offset().unwrap(), 50);
    let legacy = parse_page_query(&q(&[("page_size", "50")]), 10).unwrap();
    assert_eq!(legacy.page_size, 10, "旧参数不生效");
}

#[test]
fn ut_paging_rejects_invalid_values() {
    for pairs in [
        vec![("page", "0")],
        vec![("pageSize", "0")],
        vec![("pageSize", "1001")],
        vec![("page", "x")],
        vec![("pageSize", "-1")],
    ] {
        assert!(parse_page_query(&q(&pairs), 10).is_err(), "{:?}", pairs);
    }
}

#[test]
fn ut_paging_blank_uses_default_and_options_default() {
    let pq = parse_page_query(&q(&[("page", ""), ("pageSize", "")]), 10).unwrap();
    assert_eq!((pq.page, pq.page_size), (1, 10));
    let op = parse_options_query(&HashMap::new()).unwrap();
    assert_eq!(op.page_size, 1000);
}

#[test]
fn ut_paging_json_contract() {
    let v = page_json(vec![serde_json::json!(1)], 11, PageQuery { page: 2, page_size: 10 });
    assert_eq!(v["total"], 11);
    assert_eq!(v["page"], 2);
    assert_eq!(v["pageSize"], 10);
    assert!(v.get("page_size").is_none());
}

#[test]
fn ut_paging_rejects_offset_overflow() {
    let huge = i64::MAX.to_string();
    assert!(parse_page_query(&q(&[("page", &huge), ("pageSize", "1000")]), 10).is_err());
    assert!(parse_page_query(&q(&[("page", &huge), ("pageSize", "1")]), 10).is_ok());
}
