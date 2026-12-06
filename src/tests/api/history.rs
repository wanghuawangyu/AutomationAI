//! src/api/history.rs 的单元测试
use super::*;

#[test]
fn ut_001_page_args_defaults() {
    let q = HashMap::new();
    assert_eq!(page_args(&q).ok(), Some((1, 5)));
}

#[test]
fn ut_002_page_args_rejects_invalid() {
    let mut q = HashMap::new();
    q.insert("page".into(), "0".into());
    assert!(page_args(&q).is_err());
    q.insert("page".into(), "1".into());
    q.insert("pageSize".into(), "101".into());
    assert!(page_args(&q).is_err());
    q.insert("pageSize".into(), "5".into());
    assert_eq!(page_args(&q).ok(), Some((1, 5)));
}
