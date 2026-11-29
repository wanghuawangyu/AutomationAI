//! src/executor.rs 的单元测试。文档：src/tests/UT-executor.md
//!
//! 覆盖：脚本字节构造（PowerShell 中文编码防护 UT-executor-001~003）、JSON 路径解析（004~009）、
//! prompt 出参解析 json/jsonl/text 模式（010~019）、outputs_file 优先级（020~024）。
//! 异步主流程 execute() 不在此文件测（需要真实子进程与工作区，由 tests/ui/test_encoding.py
//! 端到端覆盖，见 UT-executor.md §7）。

use super::*;
use serde_json::json;

// ---------- 公共构造器 ----------

fn client_cfg(mode: &str, path: &str) -> Value {
    json!({ "type": "prompt", "outputMode": mode, "outputJsonPath": path })
}
fn op_no_outputs() -> Value {
    json!({ "outputs": [] })
}
fn op_with_outputs(names: &[&str]) -> Value {
    json!({ "outputs": names.iter().map(|n| json!({ "name": n, "type": "string" })).collect::<Vec<_>>() })
}
fn temp_file(content: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!(
        "ai-auto-ut-{}-{}.json",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&p, content).unwrap();
    p
}

// ---------- build_script_bytes：PowerShell 中文编码防护（001~003） ----------

/// UT-executor-001: powershell 脚本字节 = UTF-8 BOM + 输出编码前导 + 用户正文（前导先于正文）
#[test]
fn ut_001_powershell_bom_prologue_then_content() {
    let b = build_script_bytes("powershell", "Write-Output \"中国人\"");
    assert_eq!(
        &b[..3],
        &[0xEF, 0xBB, 0xBF],
        "PS5.1 依赖 BOM 识别 UTF-8，无 BOM 按 ANSI/GBK 解析"
    );
    let s = String::from_utf8(b).unwrap();
    let prologue = s
        .find("[Console]::OutputEncoding")
        .expect("缺少输出编码前导");
    let body = s.rfind("Write-Output").expect("缺少用户正文");
    assert!(prologue < body, "编码前导必须先于用户正文执行");
    assert!(
        s.contains("$OutputEncoding = [System.Text.Encoding]::UTF8"),
        "本进程管道写出编码一并强制 UTF-8"
    );
    assert!(
        s.ends_with("Write-Output \"中国人\""),
        "用户正文必须原样保留"
    );
}

/// UT-executor-002: 非 powershell 类型（bash/python/prompt）字节为纯 UTF-8，无 BOM/前导
#[test]
fn ut_002_non_powershell_bytes_are_plain_utf8() {
    for t in ["bash", "python", "prompt"] {
        let b = build_script_bytes(t, "print(\"中国人\")");
        assert_eq!(
            b,
            "print(\"中国人\")".as_bytes(),
            "{} 不加 BOM/前导（python 编码由 PYTHONIOENCODING 控制）",
            t
        );
    }
}

/// UT-executor-003: 空 content 的 powershell 脚本仍含 BOM 与编码前导（边界）
#[test]
fn ut_003_powershell_empty_content_still_has_bom_and_prologue() {
    let b = build_script_bytes("powershell", "");
    assert!(b.len() > 3, "BOM + 前导必须存在");
    let s = String::from_utf8(b[3..].to_vec()).unwrap();
    assert!(
        s.contains("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8"),
        "空正文也必须设置输出编码"
    );
}

// ---------- resolve_json_path（004~009） ----------

/// UT-executor-004: 顶层字段命中 → 返回字段值
#[test]
fn ut_004_path_hit_top_level_field() {
    let root = json!({ "text": "hello word" });
    assert_eq!(
        resolve_json_path(&root, "$.text"),
        Some(&json!("hello word"))
    );
}
/// UT-executor-005: 嵌套对象字段命中 → 返回嵌套值
#[test]
fn ut_005_path_hit_nested_object() {
    let root = json!({ "usage": { "input_tokens": 17112 } });
    assert_eq!(
        resolve_json_path(&root, "$.usage.input_tokens"),
        Some(&json!(17112))
    );
}
/// UT-executor-006: 数组下标命中 → 返回元素
#[test]
fn ut_006_path_hit_array_index() {
    let root = json!({ "list": [ { "text": "a" }, { "text": "b" } ] });
    assert_eq!(resolve_json_path(&root, "$.list.1.text"), Some(&json!("b")));
}
/// UT-executor-007: "$"、""、"$." 均返回根节点
#[test]
fn ut_007_path_dollar_or_empty_returns_root() {
    let root = json!({ "a": 1 });
    assert_eq!(resolve_json_path(&root, "$"), Some(&root));
    assert_eq!(resolve_json_path(&root, ""), Some(&root));
    assert_eq!(resolve_json_path(&root, "$."), Some(&root));
}
/// UT-executor-008: 不带 "$" 的裸字段名同样命中（宽松口径）
#[test]
fn ut_008_path_bare_name_without_dollar() {
    let root = json!({ "text": "x" });
    assert_eq!(resolve_json_path(&root, "text"), Some(&json!("x")));
}
/// UT-executor-009: 各类未命中 → None（不存在/标量续取/对象取下标/越界）
#[test]
fn ut_009_path_miss_returns_none() {
    let root = json!({ "text": "x" });
    assert_eq!(resolve_json_path(&root, "$.nope"), None);
    assert_eq!(resolve_json_path(&root, "$.text.sub"), None); // 标量下继续取 → None
    assert_eq!(resolve_json_path(&root, "$.list.0"), None); // 对象按数组下标取 → None
    assert_eq!(resolve_json_path(&root, "$.arr.99"), None); // 下标越界 → None
}

// ---------- parse_prompt_outputs：json 模式（010~014） ----------

/// UT-executor-010: $.text 命中 → 输出值为命中值本身（用户口径）
#[test]
fn ut_010_json_hit_outputs_value_itself() {
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "{\"text\":\"hello word\"}",
        &PathBuf::new(),
    );
    assert_eq!(out, json!("hello word"));
}
/// UT-executor-011: 命中对象节点（$.usage）→ 整个对象作为 outputs
#[test]
fn ut_011_json_hit_object_node() {
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.usage"),
        &op_no_outputs(),
        "{\"usage\":{\"input_tokens\":41}}",
        &PathBuf::new(),
    );
    assert_eq!(out, json!({ "input_tokens": 41 }));
}
/// UT-executor-012: 路径未命中 → stdout 原文兜底（设计 5.5 优先级规则 1）
#[test]
fn ut_012_json_miss_falls_back_to_stdout_raw() {
    let stdout = "{\"other\":\"x\"}\r\n";
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(out, json!(stdout));
}
/// UT-executor-013: stdout 非合法 JSON → 原文兜底
#[test]
fn ut_013_json_invalid_stdout_falls_back_to_raw() {
    let stdout = "plain text output";
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(out, json!(stdout));
}
/// UT-executor-014: stdout 全空白 → null
#[test]
fn ut_014_json_blank_stdout_yields_null() {
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "  \r\n",
        &PathBuf::new(),
    );
    assert_eq!(out, json!(null));
}

// ---------- parse_prompt_outputs：jsonl 模式（015~017） ----------

/// UT-executor-015: 逐行 JSON → 各行路径值组成数组
#[test]
fn ut_015_jsonl_extracts_array_of_values() {
    let stdout = "{\"text\":\"line1\"}\n{\"text\":\"line2\"}\n";
    let out = parse_prompt_outputs(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(out, json!(["line1", "line2"]));
}
/// UT-executor-016: 某行非 JSON → 该行原文入数组（逐行兜底）
#[test]
fn ut_016_jsonl_broken_line_kept_as_raw() {
    let stdout = "{\"text\":\"ok\"}\nnot-json\n";
    let out = parse_prompt_outputs(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(out, json!(["ok", "not-json"]));
}
/// UT-executor-017: 空输出 → null
#[test]
fn ut_017_jsonl_empty_output_yields_null() {
    let out = parse_prompt_outputs(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        "",
        &PathBuf::new(),
    );
    assert_eq!(out, json!(null));
}

// ---------- parse_prompt_outputs：text / 未配置（018~019） ----------

/// UT-executor-018: text 模式不做结构化解析 → null
#[test]
fn ut_018_text_mode_not_structured() {
    let out = parse_prompt_outputs(
        &client_cfg("text", ""),
        &op_no_outputs(),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(out, json!(null));
}
/// UT-executor-019: 未配置 outputMode → null（prompt Client 缺省）
#[test]
fn ut_019_no_output_mode_not_structured() {
    let out = parse_prompt_outputs(
        &json!({ "type": "prompt" }),
        &op_no_outputs(),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(out, json!(null));
}

// ---------- parse_prompt_outputs：outputs_file 优先级（020~024） ----------

/// UT-executor-020: outputs_file 存在 → 优先于 stdout（即使未声明出参）
#[test]
fn ut_020_undeclared_outputs_file_present_wins() {
    let f = temp_file("{\"text\":\"from-file\"}");
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "{\"text\":\"from-stdout\"}",
        &f,
    );
    assert_eq!(out, json!({ "text": "from-file" }));
    std::fs::remove_file(&f).ok();
}
/// UT-executor-021: 声明出参 + outputs_file 存在 → 按出参名取值（权威）
#[test]
fn ut_021_declared_outputs_take_from_file() {
    let f = temp_file("{\"answer\":\"A\",\"score\":9}");
    let out = parse_prompt_outputs(
        &client_cfg("json", "$"),
        &op_with_outputs(&["answer", "score"]),
        "ignored",
        &f,
    );
    assert_eq!(out, json!({ "answer": "A", "score": 9 }));
    std::fs::remove_file(&f).ok();
}
/// UT-executor-022: 文件缺失某出参键 → 该键回退 stdout 解析值
#[test]
fn ut_022_declared_outputs_missing_key_falls_back_to_stdout_parse() {
    let f = temp_file("{\"answer\":\"A\"}");
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_with_outputs(&["answer", "text"]),
        "{\"text\":\"from-stdout\"}",
        &f,
    );
    assert_eq!(out, json!({ "answer": "A", "text": "from-stdout" }));
    std::fs::remove_file(&f).ok();
}
/// UT-executor-023: outputs_file 缺失 → 声明出参全部置空字符串（设计口径）
#[test]
fn ut_023_declared_outputs_without_file_all_empty() {
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_with_outputs(&["a", "b"]),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(out, json!({ "a": "", "b": "" }));
}
/// UT-executor-024: 文件缺键 + stdout 解析为 null（text 模式）→ 回退空字符串
#[test]
fn ut_024_declared_outputs_fallback_null_stdout_parse_is_empty() {
    let f = temp_file("{\"answer\":\"A\"}");
    let out = parse_prompt_outputs(
        &client_cfg("text", ""),
        &op_with_outputs(&["answer", "text"]),
        "raw",
        &f,
    );
    assert_eq!(out, json!({ "answer": "A", "text": "" }));
    std::fs::remove_file(&f).ok();
}
