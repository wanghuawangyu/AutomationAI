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

// ---------- W11：powershell 顶层 exit 改写（dot-source 不传播进程退出码） ----------

/// 顶层 `exit <整数>` 改写为设置全局退出码变量后 return
#[test]
fn ut_034_powershell_top_level_exit_number_rewritten() {
    let s = String::from_utf8(build_script_bytes("powershell", "Write-Output before\nexit 1")).unwrap();
    assert!(s.contains("$global:W_AI_AUTO_EXIT_CODE = 1\nreturn"), "s={:?}", s);
    assert!(!s.contains("\nexit 1"), "原 exit 行必须被改写");
    assert!(s.contains("Write-Output before"), "非 exit 行保留");
}

/// 顶层裸 `exit` 改写为退出码 0
#[test]
fn ut_035_powershell_bare_exit_rewritten_to_zero() {
    let s = String::from_utf8(build_script_bytes("powershell", "do-work\nexit")).unwrap();
    assert!(s.contains("$global:W_AI_AUTO_EXIT_CODE = 0\nreturn"), "s={:?}", s);
}

/// 带缩进的顶层 exit 同样改写（trim 后匹配）
#[test]
fn ut_036_powershell_indented_exit_rewritten() {
    let s = String::from_utf8(build_script_bytes("powershell", "if ($x) {\n    exit 2\n}")).unwrap();
    assert!(s.contains("$global:W_AI_AUTO_EXIT_CODE = 2\nreturn"), "s={:?}", s);
}

/// 表达式形式 `exit ($code)` 与非 exit 开头的行不误伤、保持原样
#[test]
fn ut_037_powershell_expression_exit_kept_as_is() {
    let src = "exit ($code)\nWrite-Output \"exit 1 is text\"\n";
    let s = String::from_utf8(build_script_bytes("powershell", src)).unwrap();
    assert!(s.contains("exit ($code)"), "表达式形式不误伤");
    assert!(s.contains("Write-Output \"exit 1 is text\""), "字符串内 exit 不误伤");
    assert!(!s.contains("$global:W_AI_AUTO_EXIT_CODE"), "非整数 exit 不产生改写");
}

/// 无 exit 的脚本逐字节保留（changed=false 走原样路径），尾部换行不丢失
#[test]
fn ut_038_powershell_no_exit_keeps_content_verbatim() {
    let src = "Write-Output a\nWrite-Output b\n";
    let s = String::from_utf8(build_script_bytes("powershell", src)).unwrap();
    assert!(s.ends_with(src), "无 exit 时正文原样保留（含尾部换行）");
}

/// exit 改写后尾部换行仍保留
#[test]
fn ut_039_powershell_exit_rewrite_keeps_trailing_newline() {
    let s = String::from_utf8(build_script_bytes("powershell", "exit 1\n")).unwrap();
    assert!(s.ends_with("return\n"), "改写后保留尾部换行，s={:?}", s);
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

// ---------- parse_prompt_result：json 模式 ----------

/// json 命中：rawOutput = jsonPath 命中值（text 字段），无出参声明时 outputs 为空对象，正常路径
#[test]
fn ut_010_json_hit_raw_output_is_parsed_value() {
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "{\"text\":\"hello word\"}",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "hello word");
}
/// json 命中对象节点：rawOutput 为该节点的 JSON 序列化字符串，正常路径
#[test]
fn ut_011_json_hit_object_serialized_to_raw() {
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.usage"),
        &op_no_outputs(),
        "{\"usage\":{\"input_tokens\":41}}",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "{\"input_tokens\":41}");
}
/// json 路径未命中：rawOutput 回退 stdout 原文（保留 CRLF），异常
#[test]
fn ut_012_json_miss_falls_back_to_stdout_raw() {
    let stdout = "{\"other\":\"x\"}\r\n";
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, stdout);
}
/// stdout 不是合法 JSON：rawOutput 回退原文，异常
#[test]
fn ut_013_json_invalid_stdout_falls_back_to_raw() {
    let stdout = "plain text output";
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, stdout);
}
/// stdout 全空白：解析不到，rawOutput 回退原文，边界
#[test]
fn ut_014_json_blank_stdout_falls_back_to_blank_raw() {
    let stdout = "  \r\n";
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, stdout);
}

// ---------- parse_prompt_result：jsonl 模式 ----------

/// jsonl 逐行解析：rawOutput 为各行路径值组成的 JSON 数组字符串，正常路径
#[test]
fn ut_015_jsonl_extracts_array_of_values() {
    let stdout = "{\"text\":\"line1\"}\n{\"text\":\"line2\"}\n";
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "[\"line1\",\"line2\"]");
}
/// jsonl 中某行非 JSON：该行原文入数组，异常
#[test]
fn ut_016_jsonl_broken_line_kept_as_raw() {
    let stdout = "{\"text\":\"ok\"}\nnot-json\n";
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        stdout,
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "[\"ok\",\"not-json\"]");
}
/// jsonl 空输出：解析不到，rawOutput 回退空原文，边界
#[test]
fn ut_017_jsonl_empty_output_falls_back_to_blank_raw() {
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("jsonl", "$.text"),
        &op_no_outputs(),
        "",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "");
}

// ---------- parse_prompt_result：text / 未配置 ----------

/// text 模式不做结构化解析：rawOutput = stdout 原文，正常路径
#[test]
fn ut_018_text_mode_raw_is_stdout() {
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("text", ""),
        &op_no_outputs(),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "{\"text\":\"x\"}");
}
/// 未配置 outputMode：rawOutput = stdout 原文，边界
#[test]
fn ut_019_no_output_mode_raw_is_stdout() {
    let (outputs, raw) = parse_prompt_result(
        &json!({ "type": "prompt" }),
        &op_no_outputs(),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "{\"text\":\"x\"}");
}

// ---------- parse_prompt_result：outputs_file 与声明出参 ----------

/// 未声明出参：outputs 为空对象，rawOutput 取 jsonPath 解析值，outputs_file 不参与，正常路径
#[test]
fn ut_020_undeclared_outputs_ignore_file() {
    let f = temp_file("{\"text\":\"from-file\"}");
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_no_outputs(),
        "{\"text\":\"from-stdout\"}",
        &f,
    );
    assert_eq!(outputs, json!({}));
    assert_eq!(raw, "from-stdout");
    std::fs::remove_file(&f).ok();
}
/// 声明出参且文件存在：outputs 按出参名从文件取值，正常路径
#[test]
fn ut_021_declared_outputs_take_from_file() {
    let f = temp_file("{\"answer\":\"A\",\"score\":9}");
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$"),
        &op_with_outputs(&["answer", "score"]),
        "ignored",
        &f,
    );
    assert_eq!(outputs, json!({ "answer": "A", "score": 9 }));
    assert_eq!(raw, "ignored");   // stdout 非合法 JSON → 回退原文
    std::fs::remove_file(&f).ok();
}
/// 文件缺某出参键：该键回退 stdout 解析值，异常
#[test]
fn ut_022_declared_outputs_missing_key_falls_back_to_stdout_parse() {
    let f = temp_file("{\"answer\":\"A\"}");
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_with_outputs(&["answer", "text"]),
        "{\"text\":\"from-stdout\"}",
        &f,
    );
    assert_eq!(outputs, json!({ "answer": "A", "text": "from-stdout" }));
    assert_eq!(raw, "from-stdout");
    std::fs::remove_file(&f).ok();
}
/// outputs_file 缺失：声明出参全部置空字符串，边界
#[test]
fn ut_023_declared_outputs_without_file_all_empty() {
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("json", "$.text"),
        &op_with_outputs(&["a", "b"]),
        "{\"text\":\"x\"}",
        &PathBuf::new(),
    );
    assert_eq!(outputs, json!({ "a": "", "b": "" }));
    assert_eq!(raw, "x");
}
/// 文件缺键且 text 模式无结构化解析：该键回退空字符串，边界
#[test]
fn ut_024_declared_outputs_fallback_null_stdout_parse_is_empty() {
    let f = temp_file("{\"answer\":\"A\"}");
    let (outputs, raw) = parse_prompt_result(
        &client_cfg("text", ""),
        &op_with_outputs(&["answer", "text"]),
        "raw",
        &f,
    );
    assert_eq!(outputs, json!({ "answer": "A", "text": "" }));
    assert_eq!(raw, "raw");
    std::fs::remove_file(&f).ok();
}

// ---------- result_dir：路径公式与安全 ----------

fn ids<'a>(run: &'a str, step: &'a str, a: i64, r: i64) -> ExecIds<'a> {
    ExecIds { run_id: run, step_id: step, activation: a, retry: r }
}

/// 正常 ID：直接子目录 + 固定命名，正常路径
#[test]
fn ut_025_result_dir_formula() {
    let root = PathBuf::from(r"C:\run");
    let p = result_dir_in(&root, &ids("run1", "node_001", 2, 1)).unwrap();
    assert_eq!(p, root.join(".ai_auto_result-run1_node_001_2_1"));
    assert_eq!(p.parent(), Some(root.as_path()), "必须是 run_dir 直接子目录");
}

/// client-test 使用同一公式，正常路径
#[test]
fn ut_026_result_dir_client_test_formula() {
    let root = PathBuf::from(r"C:\run");
    let p = result_dir_in(&root, &ids("client-test", "test", 1, 1)).unwrap();
    assert_eq!(p, root.join(".ai_auto_result-client-test_test_1_1"));
}

/// 路径穿越/分隔符/盘符/非法字符全部拒绝，异常
#[test]
fn ut_027_result_dir_rejects_unsafe_components() {
    let root = PathBuf::from(r"C:\run");
    for (r, s) in [
        ("..", "step"),
        ("run", ".."),
        ("a/b", "step"),
        ("run", r"a\b"),
        ("C:", "step"),
        ("run", "a:b"),
        ("run", "a*b"),
        ("run", "a?b"),
        ("run", "a<b"),
        ("run", "a>b"),
        ("run", "a|b"),
        ("run", "a\"b"),
    ] {
        assert!(result_dir_in(&root, &ids(r, s, 1, 1)).is_err(), "{r}/{s} 应被拒绝");
    }
    assert!(result_dir_in(&root, &ids("run", "step", 0, 1)).is_err());
    assert!(result_dir_in(&root, &ids("run", "step", 1, 0)).is_err());
    assert!(result_dir_in(&root, &ids(&"x".repeat(129), "step", 1, 1)).is_err());
}

/// Unicode 与空格合法，且仍为直接子目录，边界
#[test]
fn ut_028_result_dir_allows_unicode_and_space() {
    let root = PathBuf::from(r"C:\run");
    let p = result_dir_in(&root, &ids("运行 1", "节点 A", 1, 1)).unwrap();
    assert_eq!(p.parent(), Some(root.as_path()));
    assert!(p.file_name().unwrap().to_string_lossy().contains("节点 A"));
}

/// cleanup 只删除生成目录，不影响同根其他文件，正常路径
#[test]
fn ut_029_cleanup_result_dir_removes_only_target() {
    let root = std::env::temp_dir().join(format!("ai-exec-clean-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let keep = root.join("keep.txt");
    std::fs::write(&keep, b"keep").unwrap();
    let ids_v = ids("r", "s", 1, 1);
    let dir = result_dir_in(&root, &ids_v).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stdout"), b"x").unwrap();
    cleanup_result_dir_at(&root, &ids_v);
    assert!(!dir.exists());
    assert!(keep.exists());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn ut_030_ensure_result_dir_reports_path_conflict() {
    let root = std::env::temp_dir().join(format!("ai-exec-dirconf-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let blocked = root.join("blocked");
    std::fs::write(&blocked, b"file").unwrap();
    let err = ensure_result_dir(&blocked).await.unwrap_err();
    assert!(err.contains("创建结果目录失败"), "err={err}");
    assert!(err.contains("blocked"), "err={err}");
    std::fs::remove_dir_all(&root).ok();
}

/// cleanup_exec_files 只删除本次 execId 的 main/origin，且可重复调用
#[test]
fn ut_031_cleanup_exec_files_only_target_and_idempotent() {
    let ws = std::env::temp_dir().join(format!("ai-exec-files-{}", std::process::id()));
    std::fs::create_dir_all(&ws).unwrap();
    let keep = ws.join("keep.txt");
    std::fs::write(&keep, b"keep").unwrap();
    let main1 = ws.join(".main-e1-op.bash");
    let origin1 = ws.join(".origin-e1-op.prompt");
    let main2 = ws.join(".main-e2-op.bash");
    std::fs::write(&main1, b"main1").unwrap();
    std::fs::write(&origin1, b"origin1").unwrap();
    std::fs::write(&main2, b"main2").unwrap();
    assert_eq!(cleanup_exec_files(&ws, "e1"), 2);
    assert_eq!(cleanup_exec_files(&ws, "e1"), 0);
    assert!(!main1.exists());
    assert!(!origin1.exists());
    assert!(main2.exists());
    assert!(keep.exists());
    std::fs::remove_dir_all(&ws).ok();
}

/// read_partial_output 读取已落盘内容；缺失文件按空串处理
#[tokio::test]
async fn ut_032_read_partial_output_reads_and_defaults_empty() {
    let root = std::env::temp_dir().join(format!("ai-exec-partial-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let ids_v = ids("r", "s", 1, 1);
    let dir = result_dir_in(&root, &ids_v).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stdout"), b"hello").unwrap();
    std::fs::write(dir.join("stderr"), b"warn").unwrap();
    let got = read_partial_output(&root, &ids_v).await;
    assert_eq!(got.stdout, "hello");
    assert_eq!(got.stderr, "warn");

    let missing = read_partial_output(&root, &ids("r", "missing", 1, 1)).await;
    assert!(missing.stdout.is_empty());
    assert!(missing.stderr.is_empty());
    std::fs::remove_dir_all(&root).ok();
}

/// compose_cancel_error：空 stderr 只返回原因，非空以换行追加原因
#[test]
fn ut_033_compose_cancel_error() {
    assert_eq!(compose_cancel_error("", "强制终止"), "强制终止");
    assert_eq!(compose_cancel_error("warn\n", "强制终止"), "warn\n强制终止");
    assert_eq!(compose_cancel_error("  ", "强制终止"), "强制终止");
}

// ---------- M4 包装脚本：T4.5 WR-* ----------
// 真实启动 resource/scripts/run.*，验证“边执行边落盘”、协议隔离、并发读与截断。

#[cfg(windows)]
mod wrapper_live {
    use super::*;
    use std::io::Read;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    fn scripts_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resource").join("scripts")
    }
    fn script(name: &str) -> PathBuf { scripts_dir().join(name) }
    fn case_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ai-wrap-{}-{}-{}", tag, std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn child_env(cmd: &mut Command) {
        cmd.env_remove("PYTHONHOME").env_remove("PYTHONPATH")
            .env_remove("W_AI_AUTO_OP_INPUT_COUNT").env_remove("W_AI_AUTO_OP_OUTPUT_COUNT")
            .env_remove("W_AI_AUTO_OP_INPUT_MODE").env_remove("W_AI_AUTO_OP_ARGS_TEMPLATE")
            .env_remove("W_AI_AUTO_OP_COMMAND").env("W_AI_AUTO_EXECUTION_ID", "wr-test");
    }
    fn ps(script_name: &str, args: &[&std::ffi::OsStr], dir: &Path) -> Child {
        let s = script(script_name);
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&s).args(args)
            .current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        child_env(&mut cmd);
        cmd.spawn().unwrap()
    }
    fn bash(script_name: &str, args: &[&std::ffi::OsStr], dir: &Path) -> Child {
        let s = script(script_name).to_string_lossy().replace('\\', "/");
        let mut cmd = Command::new("bash");
        cmd.arg(s).args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        child_env(&mut cmd);
        cmd.spawn().unwrap()
    }
    fn py(script_name: &str, args: &[&std::ffi::OsStr], dir: &Path) -> Child {
        let s = script(script_name);
        let exe = if Path::new(r"C:\develop\Python312\python.exe").exists() { PathBuf::from(r"C:\develop\Python312\python.exe") } else { PathBuf::from("python") };
        let mut cmd = Command::new(exe);
        cmd.arg(s).args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        child_env(&mut cmd);
        cmd.spawn().unwrap()
    }
    fn read(path: &Path) -> String { std::fs::read_to_string(path).unwrap_or_default() }
    fn wait_contains(path: &Path, needle: &str, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if read(path).contains(needle) { return true; }
            std::thread::sleep(Duration::from_millis(30));
        }
        false
    }
    fn finish(mut c: Child) -> i32 { c.wait().unwrap().code().unwrap_or(-1) }
    fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }
    fn write_bom(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice(body.as_bytes());
        std::fs::write(&p, b).unwrap();
        p
    }
    fn outputs(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        (dir.join("stdout"), dir.join("stderr"), dir.join("rc"))
    }
    fn arg<'a>(p: &'a Path) -> &'a std::ffi::OsStr { p.as_os_str() }

    #[test]
    fn wr_py_01_basic_streams_and_rc() {
        let d = case_dir("py01");
        let main = write(&d, "main.py", "import time,sys\nprint('out-1')\nprint('err-1', file=sys.stderr)\ntime.sleep(0.2)\nprint('out-2')\n");
        let (o, e, r) = outputs(&d);
        let c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("out-1") && read(&o).contains("out-2"));
        assert!(read(&e).contains("err-1"));
        assert!(read(&r).trim().is_empty() || read(&r).trim() == "0");
    }

    #[test]
    fn wr_py_02_subprocess_streams_while_running() {
        let d = case_dir("py02sub");
        let main = write(
            &d,
            "main.py",
            "import subprocess,sys\ncode=\"import time,sys;print('child-first',flush=True);time.sleep(2.5);print('child-second')\"\nr=subprocess.run([sys.executable,'-c',code])\nsys.exit(r.returncode)\n",
        );
        let (o, e, r) = outputs(&d);
        let mut c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert!(wait_contains(&o, "child-first", Duration::from_millis(3000)), "子进程首行必须在退出前落盘");
        assert!(c.try_wait().unwrap().is_none(), "子进程首行落盘时父进程仍应运行");
        let _ = finish(c);
        assert!(read(&o).contains("child-second"), "stdout={:?}", read(&o));
        assert_eq!(read(&r).trim(), "0");
    }

    #[test]
    fn wr_py_03_protocol_does_not_pollute_stdout() {
        let d = case_dir("py02");
        let main = write(&d, "main.py", "print('body-only')\nanswer='42'\n");
        let (o, e, r) = outputs(&d);
        let c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("body-only"));
        assert!(!read(&o).contains("OUTPUT_ARGS"), "协议不得进入 stdout 文件");
    }

    #[test]
    fn wr_py_03_incremental_while_running() {
        let d = case_dir("py03");
        let main = write(&d, "main.py", "import time\nprint('first', flush=True)\ntime.sleep(4.0)\nprint('second')\n");
        let (o, e, r) = outputs(&d);
        let mut c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert!(wait_contains(&o, "first", Duration::from_millis(3000)), "首行必须在进程退出前落盘");
        assert!(c.try_wait().unwrap().is_none(), "首行落盘时进程仍应运行");
        let _ = finish(c);
        assert!(read(&o).contains("second"));
    }

    #[test]
    fn wr_py_04_function_reads_toplevel_variable() {
        let d = case_dir("py04");
        let main = write(
            &d,
            "main.py",
            "x = 'global-value'\n\ndef show():\n    print('fn=' + x, flush=True)\n\nshow()\nanswer = x\n",
        );
        let (o, e, r) = outputs(&d);
        let c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0, "stderr={}", read(&e));
        assert!(read(&o).contains("fn=global-value"), "stdout={:?}", read(&o));
        assert_eq!(read(&e).trim(), "", "stderr={:?}", read(&e));
        assert_eq!(read(&r).trim(), "0");
    }

    #[test]
    fn wr_bash_01_basic_and_incremental() {
        let d = case_dir("bash01");
        let main = write(&d, "main.sh", "echo out-1\necho err-1 >&2\nsleep 4.0\necho out-2\n");
        let (o, e, r) = outputs(&d);
        let mut c = bash("run.bash", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert!(wait_contains(&o, "out-1", Duration::from_millis(3000)));
        assert!(c.try_wait().unwrap().is_none());
        let _ = finish(c);
        assert!(read(&o).contains("out-2"));
        assert!(read(&e).contains("err-1"));
        assert_eq!(read(&r).trim(), "0");
    }

    #[test]
    fn wr_ps_01_basic_streams_and_rc() {
        let d = case_dir("ps01");
        let main = write(&d, "main.ps1", "1..5 | ForEach-Object { Write-Output \"out-$_\"; if ($_ -eq 1) { [Console]::Error.WriteLine('err-1') }; Start-Sleep -Milliseconds 300 }\n");
        let (o, e, r) = outputs(&d);
        let mut c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert!(wait_contains(&o, "out-3", Duration::from_millis(5000)), "5s 内至少 3 行可读");
        assert!(c.try_wait().unwrap().is_none(), "读到第 3 行时任务仍应运行");
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("out-1") && read(&o).contains("out-5"));
        assert!(read(&e).contains("err-1"));
        assert_eq!(read(&r).trim(), "0");
        assert!(script("run.ps1").exists(), "包装脚本自身不得被误删");
    }

    #[test]
    fn wr_ps_02_incremental_while_running() {
        let d = case_dir("ps02");
        let main = write(&d, "main.ps1", "Write-Output 'first'\nStart-Sleep -Milliseconds 4000\nWrite-Output 'second'\n");
        let (o, e, r) = outputs(&d);
        let mut c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert!(wait_contains(&o, "first", Duration::from_millis(8000)), "PS 首行必须实时落盘");
        assert!(c.try_wait().unwrap().is_none());
        let _ = finish(c);
        assert!(read(&o).contains("second"));
    }

    #[test]
    fn wr_ps_03_utf8_chinese_roundtrip() {
        let d = case_dir("ps03");
        let main = write_bom(&d, "main.ps1", "Write-Output '中文输出'\n[Console]::Error.WriteLine('中文错误')\n");
        let (o, e, r) = outputs(&d);
        let c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("中文输出"), "stdout={:?}", read(&o));
        assert!(read(&e).contains("中文错误"));
    }

    #[test]
    fn wr_ps_04_missing_workspace_fails_fast() {
        let d = case_dir("ps04");
        let main = write(&d, "main.ps1", "Write-Output 'never'\n");
        let (o, e, r) = outputs(&d);
        let missing = d.join("missing-ws");
        let c = ps("run.ps1", &[arg(&missing), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 2);
        assert_eq!(read(&r).trim(), "2");
        assert!(read(&e).contains("workspace not found"), "stderr={:?}", read(&e));
        assert!(!read(&o).contains("never"));
    }

    /// W11：executor 会把用户脚本顶层 `exit 1` 改写为设置全局退出码变量后 return（ut_034 已锁）；
    /// 本用例以「改写后的 main」驱动 run.ps1，验证 inner 读取该变量 → rc 文件落 1、wrapper 退出码 1
    /// （dot-source 不传播退出码的缺陷回归），且 stdout/stderr 正常保留。
    #[test]
    fn wr_ps_05_user_exit_code_propagates_and_protocol_kept() {
        let d = case_dir("ps05");
        // 模拟 executor.execute 产出的 main（convert_powershell_exit 之后的形态）
        let main = write(&d, "main.ps1", "Write-Output 'before'\n$global:W_AI_AUTO_EXIT_CODE = 1\nreturn\n");
        let (o, e, r) = outputs(&d);
        let c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0, "外层 wrapper 正常收尾（rc 信息由 rc 文件承载）");
        assert_eq!(read(&r).trim(), "1", "rc 文件必须为 1（用户脚本 exit 值）");
        assert!(read(&o).contains("before"), "stdout 保留");
        assert!(read(&e).trim().is_empty(), "无异常时 stderr 应为空");
    }

    #[test]
    fn wr_prompt_04_missing_workspace_fails_fast() {
        let d = case_dir("prompt04");
        let main = write(&d, "prompt.txt", "p");
        let (o, e, r) = outputs(&d);
        let missing = d.join("missing-ws");
        let c = ps("run.prompt.ps1", &[arg(&missing), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 2);
        assert_eq!(read(&r).trim(), "2");
        assert!(read(&e).contains("workspace not found"), "stderr={:?}", read(&e));
    }

    #[test]
    fn wr_prompt_01_arg_mode() {
        let d = case_dir("prompt01");
        let cli = write(&d, "cli.ps1", "param([string]$p)\nWrite-Output (\"got=\" + $p)\n");
        let main = write(&d, "prompt.txt", "hello prompt");
        let (o, e, r) = outputs(&d);
        let s = script("run.prompt.ps1");
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&s)
            .args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)]);
        child_env(&mut cmd);
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", "arg")
            .env("W_AI_AUTO_OP_COMMAND", "powershell")
            .env("W_AI_AUTO_OP_ARGS_TEMPLATE", format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\" \"{{{{prompt}}}}\"", cli.display()));
        let c = cmd.spawn().unwrap();
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("got=hello prompt"), "stdout={:?}", read(&o));
    }

    #[test]
    fn wr_prompt_02_stdin_large_prompt_no_deadlock() {
        let d = case_dir("prompt02");
        let cli = write(&d, "cli.ps1", "$s=[Console]::In.ReadToEnd()\nWrite-Output (\"len=\" + $s.Length)\n");
        let big = "x".repeat(200_000);
        let main = write(&d, "prompt.txt", &big);
        let (o, e, r) = outputs(&d);
        let s = script("run.prompt.ps1");
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&s)
            .args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)]);
        child_env(&mut cmd);
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", "stdin")
            .env("W_AI_AUTO_OP_COMMAND", "powershell")
            .env("W_AI_AUTO_OP_ARGS_TEMPLATE", format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\"", cli.display()));
        let c = cmd.spawn().unwrap();
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("len=200000") || read(&o).contains("len=200001"), "stdout={:?}", read(&o));
    }

    #[test]
    fn wr_prompt_03_incremental_while_running() {
        let d = case_dir("prompt03");
        let cli = write(&d, "cli.ps1", "param([string]$p)\nWrite-Output 'first'\nStart-Sleep -Milliseconds 4000\nWrite-Output 'second'\n");
        let main = write(&d, "prompt.txt", "p");
        let (o, e, r) = outputs(&d);
        let s = script("run.prompt.ps1");
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&s)
            .args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)]);
        child_env(&mut cmd);
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", "arg")
            .env("W_AI_AUTO_OP_COMMAND", "powershell")
            .env("W_AI_AUTO_OP_ARGS_TEMPLATE", format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\" \"{{{{prompt}}}}\"", cli.display()));
        let mut c = cmd.spawn().unwrap();
        assert!(wait_contains(&o, "first", Duration::from_millis(5000)), "prompt ps 首行必须实时落盘");
        assert!(c.try_wait().unwrap().is_none());
        let _ = finish(c);
        assert!(read(&o).contains("second"));
    }

    #[test]
    fn wr_prompt_03_bash_incremental_while_running() {
        let d = case_dir("prompt03b");
        let cli = write(&d, "cli.sh", "echo 'first'\necho 'err-first' >&2\nsleep 4.0\necho 'second'\n");
        let main = write(&d, "prompt.txt", "hello prompt");
        let (o, e, r) = outputs(&d);
        let s = script("run.prompt.bash").to_string_lossy().replace('\\', "/");
        let cli_s = cli.to_string_lossy().replace('\\', "/");
        let mut cmd = Command::new("bash");
        cmd.arg(s).args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)]);
        child_env(&mut cmd);
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", "arg")
            .env("W_AI_AUTO_OP_COMMAND", "bash")
            .env("W_AI_AUTO_OP_ARGS_TEMPLATE", format!("\"{}\" \"{{{{prompt}}}}\"", cli_s));
        let mut c = cmd.spawn().unwrap();
        assert!(wait_contains(&o, "first", Duration::from_millis(3000)), "prompt bash 首行必须实时落盘");
        assert!(wait_contains(&e, "err-first", Duration::from_millis(1000)));
        assert!(c.try_wait().unwrap().is_none());
        let _ = finish(c);
        assert!(read(&o).contains("second"), "stdout={:?}", read(&o));
        assert_eq!(read(&r).trim(), "0");
    }

    #[test]
    fn wr_concurrent_01_read_while_python_writes() {
        let d = case_dir("conc01");
        let main = write(&d, "main.py", "import time,sys\nfor i in range(20):\n print('row-%d' % i, flush=True)\n time.sleep(0.08)\n");
        let (o, e, r) = outputs(&d);
        let c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        let mut ok = 0;
        for _ in 0..40 {
            if let Ok(mut f) = std::fs::File::open(&o) {
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                ok += 1;
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = finish(c);
        assert!(ok >= 8, "写入期间应可并发读，成功 {ok} 次");
        assert!(read(&o).contains("row-19"));
    }

    #[test]
    fn wr_concurrent_02_read_while_ps_writes() {
        let d = case_dir("conc02");
        let main = write_bom(&d, "main.ps1", "1..20 | ForEach-Object { Write-Output \"row-$_\" ; Start-Sleep -Milliseconds 80 }\n");
        let (o, e, r) = outputs(&d);
        let c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        let mut ok = 0;
        for _ in 0..40 {
            if let Ok(mut f) = std::fs::File::open(&o) { let mut s = String::new(); f.read_to_string(&mut s).unwrap(); ok += 1; }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = finish(c);
        assert!(ok >= 8, "PS 写入期间应可并发读，成功 {ok} 次");
        assert!(read(&o).contains("row-20"));
    }

    #[test]
    fn wr_concurrent_03_read_while_prompt_ps_writes() {
        let d = case_dir("conc03");
        let cli = write_bom(&d, "cli.ps1", "param([string]$p)\n1..20 | ForEach-Object { Write-Output \"prow-$_\"; Start-Sleep -Milliseconds 80 }\n");
        let main = write(&d, "prompt.txt", "p");
        let (o, e, r) = outputs(&d);
        let s = script("run.prompt.ps1");
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&s)
            .args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)]);
        child_env(&mut cmd);
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", "arg")
            .env("W_AI_AUTO_OP_COMMAND", "powershell")
            .env("W_AI_AUTO_OP_ARGS_TEMPLATE", format!("-NoProfile -ExecutionPolicy Bypass -File \"{}\" \"{{{{prompt}}}}\"", cli.display()));
        let c = cmd.spawn().unwrap();
        let mut ok = 0;
        for _ in 0..40 {
            if let Ok(mut f) = std::fs::File::open(&o) { let mut s = String::new(); f.read_to_string(&mut s).unwrap(); ok += 1; }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = finish(c);
        assert!(ok >= 8, "prompt PS 写入期间应可并发读，成功 {ok} 次");
        assert!(read(&o).contains("prow-20"));
    }

    #[test]
    fn wr_concurrent_04_read_while_bash_writes() {
        let d = case_dir("conc04");
        let main = write(&d, "main.sh", "for i in $(seq 1 20); do echo \"brow-$i\"; sleep 0.08; done\n");
        let (o, e, r) = outputs(&d);
        let c = bash("run.bash", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        let mut ok = 0;
        for _ in 0..40 {
            if let Ok(mut f) = std::fs::File::open(&o) { let mut s = String::new(); f.read_to_string(&mut s).unwrap(); ok += 1; }
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = finish(c);
        assert!(ok >= 8, "bash 写入期间应可并发读，成功 {ok} 次");
        assert!(read(&o).contains("brow-20"));
    }

    #[test]
    fn wr_env_01_protocol_and_inner_cleaned() {
        let d = case_dir("env01");
        let main = write(&d, "main.ps1", "Write-Output $env:W_AI_AUTO_EXECUTION_ID\n");
        let (o, e, r) = outputs(&d);
        let c = ps("run.ps1", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0);
        assert!(read(&o).contains("wr-test"), "用户脚本应能读取执行上下文环境变量");
        assert!(!d.join("protocol-wr-test.txt").exists());
        assert!(!d.join("inner-wr-test.ps1").exists());
    }

    #[test]
    fn wr_env_02_python_env_inherited() {
        let d = case_dir("env02");
        let main = write(
            &d,
            "main.py",
            "import os\nprint((os.environ.get('PYTHONUNBUFFERED') or '') + '|' + (os.environ.get('PYTHONIOENCODING') or ''))\n",
        );
        let (o, e, r) = outputs(&d);
        let exe = if Path::new(r"C:\develop\Python312\python.exe").exists() { PathBuf::from(r"C:\develop\Python312\python.exe") } else { PathBuf::from("python") };
        let mut cmd = Command::new(exe);
        cmd.arg(script("run.py")).args([arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)])
            .current_dir(&d).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        child_env(&mut cmd);
        cmd.env("PYTHONUNBUFFERED", "1").env("PYTHONIOENCODING", "utf-8");
        assert_eq!(finish(cmd.spawn().unwrap()), 0, "stderr={}", read(&e));
        assert_eq!(read(&o).trim(), "1|utf-8");
    }

    #[test]
    fn wr_trunc_01_existing_output_is_truncated_at_start() {
        let d = case_dir("trunc01");
        let main = write(&d, "main.py", "print('fresh')\n");
        let (o, e, r) = outputs(&d);
        std::fs::write(&o, "y".repeat(100_000)).unwrap();
        std::fs::write(&e, "z".repeat(100_000)).unwrap();
        let c = py("run.py", &[arg(&d), arg(&main), arg(&o), arg(&e), arg(&r)], &d);
        assert_eq!(finish(c), 0);
        assert_eq!(read(&o).trim(), "fresh", "旧内容必须在启动时截断");
        assert!(read(&e).is_empty());
    }
}
