//! src/executor.rs 的单元测试。文档：src/tests/UT-executor.md
//!
//! 覆盖：脚本字节构造（PowerShell 中文编码防护）、JSON 路径解析、
//! prompt 出参解析 json/jsonl/text 模式、outputs_file 优先级。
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

// ---------- build_script_bytes：PowerShell 中文编码防护 ----------

/// PowerShell 脚本字节为 UTF-8 BOM + 输出编码前导 + 用户正文，且前导先于正文，正常路径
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

/// bash / python / prompt 三类脚本字节为纯 UTF-8，不加 BOM 与前导，正常路径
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

/// 空正文的 PowerShell 脚本仍带 BOM 与输出编码前导，边界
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

// ---------- resolve_json_path ----------

/// `$.字段` 命中顶层字段时返回字段值，正常路径
#[test]
fn ut_004_path_hit_top_level_field() {
    let root = json!({ "text": "hello word" });
    assert_eq!(
        resolve_json_path(&root, "$.text"),
        Some(&json!("hello word"))
    );
}
/// 多级 `$.a.b` 命中嵌套对象字段，正常路径
#[test]
fn ut_005_path_hit_nested_object() {
    let root = json!({ "usage": { "input_tokens": 17112 } });
    assert_eq!(
        resolve_json_path(&root, "$.usage.input_tokens"),
        Some(&json!(17112))
    );
}
/// 路径中的数组下标定位元素，正常路径
#[test]
fn ut_006_path_hit_array_index() {
    let root = json!({ "list": [ { "text": "a" }, { "text": "b" } ] });
    assert_eq!(resolve_json_path(&root, "$.list.1.text"), Some(&json!("b")));
}
/// `$`、空串、`$.` 三种根路径写法均返回根节点，边界
#[test]
fn ut_007_path_dollar_or_empty_returns_root() {
    let root = json!({ "a": 1 });
    assert_eq!(resolve_json_path(&root, "$"), Some(&root));
    assert_eq!(resolve_json_path(&root, ""), Some(&root));
    assert_eq!(resolve_json_path(&root, "$."), Some(&root));
}
/// 不带 `$` 前缀的裸字段名同样命中（宽松口径），边界
#[test]
fn ut_008_path_bare_name_without_dollar() {
    let root = json!({ "text": "x" });
    assert_eq!(resolve_json_path(&root, "text"), Some(&json!("x")));
}
/// 键不存在、标量续取、对象取下标、下标越界四类未命中均返回 None，异常
#[test]
fn ut_009_path_miss_returns_none() {
    let root = json!({ "text": "x" });
    assert_eq!(resolve_json_path(&root, "$.nope"), None);
    assert_eq!(resolve_json_path(&root, "$.text.sub"), None); // 标量下继续取 → None
    assert_eq!(resolve_json_path(&root, "$.list.0"), None); // 对象按数组下标取 → None
    assert_eq!(resolve_json_path(&root, "$.arr.99"), None); // 下标越界 → None
}

// ---------- parse_prompt_outputs：json 模式 ----------

/// json 模式路径命中时，输出值就是命中值本身，正常路径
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
/// json 模式命中对象节点时，整个对象作为 outputs，正常路径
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
/// json 路径未命中时回退 stdout 原文（保留 CRLF），异常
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
/// stdout 不是合法 JSON 时回退原文，异常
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
/// stdout 全空白时输出 null，边界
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

// ---------- parse_prompt_outputs：jsonl 模式 ----------

/// jsonl 模式逐行解析，各行路径值组成数组，正常路径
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
/// jsonl 中某行非 JSON 时该行原文入数组，异常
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
/// jsonl 模式空输出返回 null，边界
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

// ---------- parse_prompt_outputs：text / 未配置 ----------

/// text 模式不做结构化解析，输出 null，正常路径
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
/// 未配置 `outputMode` 的 prompt Client 不解析，输出 null，边界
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

// ---------- parse_prompt_outputs：outputs_file 优先级 ----------

/// 未声明出参时结果为 stdout 按 jsonPath 的解析值；即使 outputs_file 存在也不参与（避免 AI 自拟结果覆盖文本），正常路径
#[test]
fn ut_020_undeclared_outputs_use_stdout_parse() {
    let f = temp_file("{\"text\":\"from-file\"}");
    let out = parse_prompt_outputs(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "{\"text\":\"from-stdout\"}",
        &f,
    );
    assert_eq!(out, json!("from-stdout"));
    std::fs::remove_file(&f).ok();
}
/// 声明出参且文件存在时按出参名从文件取值，正常路径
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
/// 文件中缺某出参键时，该键回退 stdout 解析值，异常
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
/// `outputs_file` 缺失时声明出参全部置空字符串，边界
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
/// 文件缺键且 stdout 解析结果为 null（text 模式）时回退空字符串，边界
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
