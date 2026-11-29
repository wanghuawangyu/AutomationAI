//! src/util.rs 的单元测试。文档：src/tests/UT-util.md
//!
//! 覆盖：uuid32 格式、base64 编解码往返与坏输入、错误响应体结构、列表响应结构、
//! 文件名安全校验（D5 定稿）。now_ms 仅断言单调性（不依赖固定系统时间）。

use super::*;
use serde_json::json;

// ---------- uuid32（001~002） ----------

/// UT-util-001: 32 位小写十六进制
#[test]
fn ut_001_uuid32_is_32_lowercase_hex() {
    let id = uuid32();
    assert_eq!(id.len(), 32, "长度 32");
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "小写 hex: {}",
        id
    );
}

/// UT-util-002: 两次生成不重复（128bit 随机空间下确定性检查）
#[test]
fn ut_002_uuid32_unique_across_calls() {
    assert_ne!(uuid32(), uuid32());
}

// ---------- now_ms（003） ----------

/// UT-util-003: now_ms 单调且为毫秒级当前时间
#[test]
fn ut_003_now_ms_is_monotonic_and_current() {
    let a = now_ms();
    let b = now_ms();
    assert!(b >= a, "单调");
    let approx = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!(
        (b - approx).abs() < 5000,
        "与系统时间差 <5s（容 CI 时钟抖动）"
    );
}

// ---------- base64（004~005） ----------

/// UT-util-004: 编解码往返（含中文多字节与空串）
#[test]
fn ut_004_b64_roundtrip() {
    for s in ["", "abc", "中国人", "\u{1F600} emoji"] {
        let enc = b64_encode(s.as_bytes());
        assert_eq!(b64_decode(&enc).unwrap(), s.as_bytes(), "往返保真: {}", s);
    }
}

/// UT-util-005: 坏 base64 → None（容错不 panic）；带空白 trim
#[test]
fn ut_005_b64_decode_invalid_returns_none() {
    assert!(b64_decode("!!!not-b64!!!").is_none());
    assert_eq!(b64_decode("  YWJj  ").unwrap(), b"abc", "首尾空白被 trim");
}

// ---------- err_json / list_json（006~007） ----------

/// UT-util-006: 错误响应体 {"error":{code,message}}
#[test]
fn ut_006_err_json_structure() {
    let v = err_json("VALIDATION_ERROR", "workspace 缺失/空");
    assert_eq!(v["error"]["code"], json!("VALIDATION_ERROR"));
    assert_eq!(v["error"]["message"], json!("workspace 缺失/空"));
}

/// UT-util-007: list_json 结构 {items,total,page,page_size}
#[test]
fn ut_007_list_json_structure() {
    let v = list_json(vec![json!(1), json!(2)]);
    assert_eq!(v["total"], json!(2));
    assert_eq!(v["page"], json!(1));
    assert_eq!(v["page_size"], json!(10));
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    let empty = list_json(vec![]);
    assert_eq!(empty["total"], json!(0));
}

// ---------- bad_file_name：文件名安全校验（D5 定稿，008~009） ----------

/// UT-util-008: 拒绝路径分隔符、.. 与空名
#[test]
fn ut_008_bad_file_name_rejects_traversals() {
    for bad in ["", "a/b", "a\\b", "..", "a..b", "../x", "..\\x"] {
        assert!(bad_file_name(bad), "应拒绝: {:?}", bad);
    }
}

/// UT-util-009: 普通文件名（中文、空格、点、保留字符外的合法形态）通过
#[test]
fn ut_009_bad_file_name_accepts_normal_names() {
    for good in [
        "report.xlsx",
        "导出 文件 v1.2.yaml",
        "a.b.c",
        "结果-2026.csv",
    ] {
        assert!(!bad_file_name(good), "应通过: {:?}", good);
    }
}
