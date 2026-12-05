//! src/repo/client.rs 的单元测试。文档：src/tests/repo/UT-client.md
//!
//! clients 表 CRUD 为薄 SQL 封装，由 tests/ui/test_client.py 集成覆盖。
//! 本文件覆盖 client_env（JSON 数组，元素 {name,value,description}）的解析与序列化纯函数。

#[allow(unused_imports)]
use super::*;
use serde_json::json;

/// UT-CLIENT-001：数组按原顺序返回，name 去首尾空格，缺失 description 补空串
#[test]
fn ut_client_001_env_array_normalizes() {
    let raw = r#"[{"name":" B ","value":"2"},{"name":"A","value":"1","description":"说明"}]"#;
    assert_eq!(env_array(Some(raw)), json!([
        {"name":"B","value":"2","description":""},
        {"name":"A","value":"1","description":"说明"}
    ]));
}

/// UT-CLIENT-002：兼容历史对象写法 {"K":"V"}，值取字符串，description 为空串
#[test]
fn ut_client_002_env_array_accepts_legacy_object() {
    assert_eq!(env_array(Some(r#"{"HTTP_PROXY":"http://127.0.0.1:7890"}"#)),
               json!([{"name":"HTTP_PROXY","value":"http://127.0.0.1:7890","description":""}]));
}

/// UT-CLIENT-003：兼容 "K=V" 字符串元素；非法元素 / 空值 / NULL 一律回 []
#[test]
fn ut_client_003_env_array_edge_cases() {
    assert_eq!(env_array(Some(r#"["A=1"]"#)), json!([{"name":"A","value":"1","description":""}]));
    assert_eq!(env_array(Some("[]")), json!([]));
    assert_eq!(env_array(Some("{}")), json!([]));
    assert_eq!(env_array(Some("null")), json!([]));
    assert_eq!(env_array(Some("not-json")), json!([]));
    assert_eq!(env_array(None), json!([]));
    // 空 name / 非对象元素被丢弃
    assert_eq!(env_array(Some(r#"[{"name":"  ","value":"1"},1]"#)), json!([]));
}

/// UT-CLIENT-004：落库文本为规范化数组；非数组输入存 '[]'
/// （对象键序不参与比较：serde_json 默认按 key 排序输出，规范化后再解析比对）
#[test]
fn ut_client_004_env_text_canonical() {
    let parse = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
    assert_eq!(parse(&env_text(&json!([{"name":"A","value":"1","description":"d"}]))),
               json!([{"name":"A","value":"1","description":"d"}]));
    assert_eq!(parse(&env_text(&json!([{"name":"A","value":"1"}]))),
               json!([{"name":"A","value":"1","description":""}]));
    assert_eq!(parse(&env_text(&json!({"A":"1"}))),
               json!([{"name":"A","value":"1","description":""}]));
    assert_eq!(env_text(&json!(null)), "[]");
    assert_eq!(env_text(&json!("x")), "[]");
}
