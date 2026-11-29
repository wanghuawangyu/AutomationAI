// 单次执行器（Executor，crud-01 第 5 章 简化实现）：
// 启动可执行二进制，注入入参（环境变量 + stdin 协议），捕获 stdout/stderr/退出码，按 OUTPUT_ARGS 协议解析出参，超时按进程 kill。
use crate::util::{b64_decode, now_ms, uuid32};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

static RUN_DIR: OnceLock<PathBuf> = OnceLock::new();
pub fn set_run_dir(p: PathBuf) { let _ = RUN_DIR.set(p); }

/// 工作区归一化：盘符路径原样；POSIX 风格 `/x/y` → `<run_dir>/workspaces/x/y`（Windows 落地）
fn normalize_workspace(w: &PathBuf) -> PathBuf {
    let s = w.to_string_lossy();
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return w.clone();
    }
    let root = RUN_DIR.get().cloned().unwrap_or_else(|| PathBuf::from("."));
    let rel = s.trim_start_matches(|c| c == '/' || c == '\\');
    if rel.is_empty() { root.join("workspaces") } else { root.join("workspaces").join(rel) }
}

pub struct ExecOutcome {
    pub status: &'static str,       // success | failed | timeout
    pub outputs: Value,
    pub raw_output: String,
    pub error: Option<String>,
    pub exit_code: Option<i64>,
    pub timed_out: bool,
    pub duration_ms: i64,
}

/// shell 风格分词（尊重 "..." / '...'）；{{prompt}} / {{prompt-file}} 占位符按 input_mode 替换
fn tokenize_args(tpl: &str, prompt: &str, prompt_file: &str, input_mode: &str) -> Vec<String> {
    let mut toks = Vec::new();
    let mut cur = String::new();
    let mut in_q: Option<char> = None;
    let mut chars = tpl.chars().peekable();
    while let Some(c) = chars.next() {
        if in_q.is_none() && c.is_whitespace() {
            if !cur.is_empty() { toks.push(cur.clone()); cur.clear(); }
            continue;
        }
        if Some(c) == in_q {
            in_q = None;
            continue;
        }
        if in_q.is_none() && (c == '"' || c == '\'') {
            in_q = Some(c);
            continue;
        }
        if c == '{' && chars.peek() == Some(&'{') {
            chars.next();
            let mut ph = String::new();
            for pc in chars.by_ref() {
                if pc == '}' { break; }
                ph.push(pc);
            }
            let rep = match ph.trim() {
                "prompt" => match input_mode { "arg" => prompt.to_string(), _ => String::new() },
                "prompt-file" => prompt_file.to_string(),
                _ => format!("{{{{{}}}}}", ph),
            };
            cur.push_str(&rep);
            continue;
        }
        cur.push(c);
    }
    if !cur.is_empty() { toks.push(cur); }
    toks
}

pub async fn execute(
    client: &Value,
    op: &Value,
    inputs: &Value,
    workspace: &PathBuf,
    timeout_ms: i64,
) -> ExecOutcome {
    let started = now_ms();
    let exec_id = uuid32();
    let op_id = op["opId"].as_str().unwrap_or("op");
    let ctype = client["type"].as_str().unwrap_or("bash");
    let content = op["content"].as_str().unwrap_or("");
    let prompt_mode = ctype == "prompt";
    let mut stdin_data: Option<String> = None;

    let ws = normalize_workspace(workspace);
    let _ = tokio::fs::create_dir_all(&ws).await;
    let ws_abs: PathBuf = tokio::fs::canonicalize(&ws).await.unwrap_or(ws.clone());
    // 去除 verbatim 前缀 \\?\（MSYS bash 不识别）
    let ws_str = ws_abs.to_string_lossy().to_string();
    let ws_str = ws_str.strip_prefix(r"\\?\").unwrap_or(&ws_str).to_string();
    let ws_abs = PathBuf::from(ws_str);
    let ext = match ctype { "bash" => "bash", "python" => "py", "powershell" => "ps1", _ => "prompt" };
    let main_file = ws_abs.join(format!(".main-{}-{}.{}", exec_id, op_id, ext));
    let _ = tokio::fs::write(&main_file, content).await;
    let main_path = main_file.to_string_lossy().replace('/', "\\");
    // outputs_file（crud-01 5.5）：AI 写出的出参结果 JSON（可选协议），prompt 类注入路径供 CLI 写出；运行后清理
    let outputs_file = ws_abs.join(format!(".outputs-{}-{}.json", exec_id, op_id));

    // 构造命令（bash/python/powershell/prompt 四类；prompt 的 argsTemplate 占位符按 input_mode 替换）
    let mut cmd = match ctype {
        "bash" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("bash"));
            c.arg(&main_file);
            c
        }
        "python" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("python"));
            c.arg(&main_file);
            c
        }
        "powershell" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("powershell"));
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&main_file);
            c
        }
        _ => {
            // prompt：command + argsTemplate；inputMode: arg={{prompt}} 文本 / file={{prompt-file}} 路径 / stdin=经 stdin
            let mut c = Command::new(client["command"].as_str().unwrap_or("cmd"));
            let mode = client["inputMode"].as_str().unwrap_or("arg");
            let tpl = client["argsTemplate"].as_str().unwrap_or("");
            let toks = tokenize_args(tpl, content, &main_path, mode);
            if !toks.is_empty() { c.args(toks); }
            if mode == "stdin" { stdin_data = Some(content.to_string()); }
            // 输出解析配置注入（crud-01 5.5，轻量）：OUTPUTS_FILE 供 AI 写出出参 JSON；MODE/JSON_PATH 供参考
            c.env("W_AI_AUTO_OP_OUTPUTS_FILE", &outputs_file);
            c.env("W_AI_AUTO_OP_OUTPUT_MODE", client["outputMode"].as_str().unwrap_or(""));
            c.env("W_AI_AUTO_OP_OUTPUT_JSON_PATH", client["outputJsonPath"].as_str().unwrap_or(""));
            c
        }
    };

    // 注入执行上下文：入参以用户定义名为环境变量注入（bash/python/powershell/prompt 通用）
    if let Some(obj) = inputs.as_object() {
        for (k, v) in obj {
            cmd.env(k, v.as_str().unwrap_or(""));
        }
    }
    cmd.env("W_AI_AUTO_RUN_ID", exec_id.as_str());
    cmd.env("W_AI_AUTO_OP_NAME", op["name"].as_str().unwrap_or(""));
    cmd.current_dir(&ws_abs);

    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some(format!("spawn 失败: {}", e)), exit_code: None, timed_out: false,
                duration_ms: now_ms() - started,
            };
        }
    };
    if let Some(data) = stdin_data {
        if let Some(mut si) = child.stdin.take() {
            let _ = si.write_all(data.as_bytes()).await;
            let _ = si.shutdown().await;
        }
    }
    let wait = child.wait_with_output();
    let outcome = match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms.max(1) as u64), wait).await {
        Err(_) => ExecOutcome {
            status: "timeout", outputs: json!(null),
            raw_output: format!("Timeout after {}ms", timeout_ms),
            error: Some("timeout".into()), exit_code: None, timed_out: true,
            duration_ms: now_ms() - started,
        },
        Ok(Err(e)) => ExecOutcome {
            status: "failed", outputs: json!(null), raw_output: String::new(),
            error: Some(format!("wait 失败: {}", e)), exit_code: None, timed_out: false,
            duration_ms: now_ms() - started,
        },
        Ok(Ok(out)) => {
            let stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();
            let code = out.status.code().map(|c| c as i64);
            // prompt 类按 outputMode/outputJsonPath/outputs_file 解析（crud-01 5.5）；脚本类按 OUTPUT_ARGS 协议
            let outputs = if prompt_mode {
                parse_prompt_outputs(client, op, &stdout, &outputs_file)
            } else {
                parse_outputs(&stdout)
            };
            let success = code.unwrap_or(1) == 0;
            ExecOutcome {
                status: if success { "success" } else { "failed" },
                outputs, raw_output: stdout,
                error: if stderr.trim().is_empty() { None } else { Some(stderr.trim().to_string()) },
                exit_code: code, timed_out: false,
                duration_ms: now_ms() - started,
            }
        }
    };

    let _ = tokio::fs::remove_file(&main_file).await;   // 运行后清理 main 文件
    if prompt_mode { let _ = tokio::fs::remove_file(&outputs_file).await; }   // 运行后清理 outputs_file
    outcome
}

/// OUTPUT_ARGS: <name>: <base64Value> 出参协议（crud-01 5.4）
fn parse_outputs(stdout: &str) -> Value {
    let mut map = serde_json::Map::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("OUTPUT_ARGS: ") {
            if let Some(idx) = rest.find(": ") {
                let name = rest[..idx].trim().to_string();
                let b64 = rest[idx + 2..].trim();
                if let Some(bytes) = b64_decode(b64) {
                    map.insert(name, json!(String::from_utf8_lossy(&bytes).to_string()));
                }
            }
        }
    }
    if map.is_empty() { json!(null) } else { Value::Object(map) }
}

/// 极简 JSON 点路径解析（crud-01 5.5）：`$.a.b` / `a.b` / `$.list.0`；`$` 或空串 → 根节点
fn resolve_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let p = path.trim();
    let p = p.strip_prefix('$').unwrap_or(p);
    let p = p.strip_prefix('.').unwrap_or(p);
    let mut cur = root;
    if p.is_empty() { return Some(cur); }
    for seg in p.split('.') {
        if seg.is_empty() { continue; }
        cur = match cur {
            Value::Object(m) => m.get(seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// prompt 类出参解析（crud-01 5.5）：按 outputMode/outputJsonPath 从 CLI stdout 解析 + outputs_file 优先级。
/// 步骤 1（stdout 解析）：json=整体解析后按 jsonPath 提取；jsonl=逐行解析提取为数组；提取失败兜底 stdout 原文；text/未配置=null。
/// 步骤 2（outputs_file 权威）：OP 声明了 outputs → 文件存在时按出参名取值（缺失键回退 stdout 解析值），文件缺失时出参全空（设计口径）。
/// 未声明 outputs → outputs_file 存在则取文件 JSON，否则直接取 stdout 解析值（jsonPath 命中即最终值）。
fn parse_prompt_outputs(client: &Value, op: &Value, stdout: &str, outputs_file: &PathBuf) -> Value {
    let mode = client["outputMode"].as_str().unwrap_or("");
    let path = client["outputJsonPath"].as_str().unwrap_or("");

    // 步骤 1：stdout 解析结果
    let stdout_res: Value = match mode {
        "json" => {
            match serde_json::from_str::<Value>(stdout.trim()) {
                Ok(root) => match resolve_json_path(&root, path) {
                    Some(node) => node.clone(),
                    None => json!(stdout),   // 路径不存在 → stdout 原文兜底
                },
                Err(_) => if stdout.trim().is_empty() { json!(null) } else { json!(stdout) },
            }
        }
        "jsonl" => {
            let mut arr = Vec::new();
            for line in stdout.lines() {
                let line = line.trim();
                if line.is_empty() { continue; }
                match serde_json::from_str::<Value>(line) {
                    Ok(root) => arr.push(resolve_json_path(&root, path).cloned().unwrap_or_else(|| json!(line))),
                    Err(_) => arr.push(json!(line)),
                }
            }
            if arr.is_empty() { json!(null) } else { json!(arr) }
        }
        _ => json!(null),
    };

    // 步骤 2：outputs_file（可选，AI 写出的出参结果 JSON）
    let file_res: Option<Value> = std::fs::read_to_string(outputs_file).ok()
        .and_then(|s| serde_json::from_str::<Value>(s.trim()).ok());

    // OP 声明了出参 → 5.5 优先级：outputs_file 权威，缺失键回退 stdout 解析值，文件缺失出参全空
    let declared: Vec<String> = op["outputs"].as_array().map(|a| {
        a.iter().filter_map(|o| o["name"].as_str().map(String::from)).collect()
    }).unwrap_or_default();
    if !declared.is_empty() {
        let mut map = serde_json::Map::new();
        for name in &declared {
            let v = match &file_res {
                Some(f) => f.get(name).cloned().unwrap_or_else(|| {
                    if stdout_res.is_null() { json!(String::new()) } else { stdout_res.clone() }
                }),
                None => json!(String::new()),
            };
            map.insert(name.clone(), v);
        }
        return Value::Object(map);
    }

    // 未声明出参：outputs_file 存在 → 文件 JSON；否则 stdout 解析值（jsonPath 命中即最终值）
    match file_res {
        Some(f) => f,
        None => stdout_res,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn client_cfg(mode: &str, path: &str) -> Value {
        json!({ "type": "prompt", "outputMode": mode, "outputJsonPath": path })
    }
    fn op_no_outputs() -> Value { json!({ "outputs": [] }) }
    fn op_with_outputs(names: &[&str]) -> Value {
        json!({ "outputs": names.iter().map(|n| json!({ "name": n, "type": "string" })).collect::<Vec<_>>() })
    }
    fn temp_file(content: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "ai-auto-ut-{}-{}.json", std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&p, content).unwrap();
        p
    }

    /* ---------- resolve_json_path ---------- */

    #[test]
    fn path_hit_top_level_field() {
        let root = json!({ "text": "hello word" });
        assert_eq!(resolve_json_path(&root, "$.text"), Some(&json!("hello word")));
    }
    #[test]
    fn path_hit_nested_object() {
        let root = json!({ "usage": { "input_tokens": 17112 } });
        assert_eq!(resolve_json_path(&root, "$.usage.input_tokens"), Some(&json!(17112)));
    }
    #[test]
    fn path_hit_array_index() {
        let root = json!({ "list": [ { "text": "a" }, { "text": "b" } ] });
        assert_eq!(resolve_json_path(&root, "$.list.1.text"), Some(&json!("b")));
    }
    #[test]
    fn path_dollar_or_empty_returns_root() {
        let root = json!({ "a": 1 });
        assert_eq!(resolve_json_path(&root, "$"), Some(&root));
        assert_eq!(resolve_json_path(&root, ""), Some(&root));
        assert_eq!(resolve_json_path(&root, "$."), Some(&root));
    }
    #[test]
    fn path_bare_name_without_dollar() {
        let root = json!({ "text": "x" });
        assert_eq!(resolve_json_path(&root, "text"), Some(&json!("x")));
    }
    #[test]
    fn path_miss_returns_none() {
        let root = json!({ "text": "x" });
        assert_eq!(resolve_json_path(&root, "$.nope"), None);
        assert_eq!(resolve_json_path(&root, "$.text.sub"), None);          // 标量下继续取 → None
        assert_eq!(resolve_json_path(&root, "$.list.0"), None);            // 对象按数组下标取 → None
        assert_eq!(resolve_json_path(&root, "$.arr.99"), None);            // 下标越界 → None
    }

    /* ---------- parse_prompt_outputs：json 模式 ---------- */

    #[test]
    fn json_hit_outputs_value_itself() {
        // 用户口径：$.text 命中 → 最终输出值本身 "hello word"
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_no_outputs(),
                                       "{\"text\":\"hello word\"}", &PathBuf::new());
        assert_eq!(out, json!("hello word"));
    }
    #[test]
    fn json_hit_object_node() {
        // 命中对象节点（$.usage）→ 整个对象作为 outputs
        let out = parse_prompt_outputs(&client_cfg("json", "$.usage"), &op_no_outputs(),
                                       "{\"usage\":{\"input_tokens\":41}}", &PathBuf::new());
        assert_eq!(out, json!({ "input_tokens": 41 }));
    }
    #[test]
    fn json_miss_falls_back_to_stdout_raw() {
        // 路径未命中 → stdout 原文兜底（设计 5.5 优先级规则 1）
        let stdout = "{\"other\":\"x\"}\r\n";
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_no_outputs(), stdout, &PathBuf::new());
        assert_eq!(out, json!(stdout));
    }
    #[test]
    fn json_invalid_stdout_falls_back_to_raw() {
        // stdout 非合法 JSON → 原文兜底
        let stdout = "plain text output";
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_no_outputs(), stdout, &PathBuf::new());
        assert_eq!(out, json!(stdout));
    }
    #[test]
    fn json_blank_stdout_yields_null() {
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_no_outputs(), "  \r\n", &PathBuf::new());
        assert_eq!(out, json!(null));
    }

    /* ---------- parse_prompt_outputs：jsonl 模式 ---------- */

    #[test]
    fn jsonl_extracts_array_of_values() {
        let stdout = "{\"text\":\"line1\"}\n{\"text\":\"line2\"}\n";
        let out = parse_prompt_outputs(&client_cfg("jsonl", "$.text"), &op_no_outputs(), stdout, &PathBuf::new());
        assert_eq!(out, json!([ "line1", "line2" ]));
    }
    #[test]
    fn jsonl_broken_line_kept_as_raw() {
        // 某行非 JSON → 该行原文入数组（逐行兜底）
        let stdout = "{\"text\":\"ok\"}\nnot-json\n";
        let out = parse_prompt_outputs(&client_cfg("jsonl", "$.text"), &op_no_outputs(), stdout, &PathBuf::new());
        assert_eq!(out, json!([ "ok", "not-json" ]));
    }
    #[test]
    fn jsonl_empty_output_yields_null() {
        let out = parse_prompt_outputs(&client_cfg("jsonl", "$.text"), &op_no_outputs(), "", &PathBuf::new());
        assert_eq!(out, json!(null));
    }

    /* ---------- parse_prompt_outputs：text / 未配置 ---------- */

    #[test]
    fn text_mode_not_structured() {
        let out = parse_prompt_outputs(&client_cfg("text", ""), &op_no_outputs(),
                                       "{\"text\":\"x\"}", &PathBuf::new());
        assert_eq!(out, json!(null));
    }
    #[test]
    fn no_output_mode_not_structured() {
        let out = parse_prompt_outputs(&json!({ "type": "prompt" }), &op_no_outputs(),
                                       "{\"text\":\"x\"}", &PathBuf::new());
        assert_eq!(out, json!(null));
    }

    /* ---------- parse_prompt_outputs：outputs_file 优先级（设计 5.5） ---------- */

    #[test]
    fn undeclared_outputs_file_present_wins() {
        let f = temp_file("{\"text\":\"from-file\"}");
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_no_outputs(),
                                       "{\"text\":\"from-stdout\"}", &f);
        assert_eq!(out, json!({ "text": "from-file" }));
        std::fs::remove_file(&f).ok();
    }
    #[test]
    fn declared_outputs_take_from_file() {
        // 声明出参 + outputs_file 存在 → 按出参名取值（权威）
        let f = temp_file("{\"answer\":\"A\",\"score\":9}");
        let out = parse_prompt_outputs(&client_cfg("json", "$"), &op_with_outputs(&[ "answer", "score" ]),
                                       "ignored", &f);
        assert_eq!(out, json!({ "answer": "A", "score": 9 }));
        std::fs::remove_file(&f).ok();
    }
    #[test]
    fn declared_outputs_missing_key_falls_back_to_stdout_parse() {
        // 文件缺失某出参键 → 该键回退 stdout 解析值
        let f = temp_file("{\"answer\":\"A\"}");
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_with_outputs(&[ "answer", "text" ]),
                                       "{\"text\":\"from-stdout\"}", &f);
        assert_eq!(out, json!({ "answer": "A", "text": "from-stdout" }));
        std::fs::remove_file(&f).ok();
    }
    #[test]
    fn declared_outputs_without_file_all_empty() {
        // 设计口径：outputs_file 缺失 → 出参全部置空字符串
        let out = parse_prompt_outputs(&client_cfg("json", "$.text"), &op_with_outputs(&[ "a", "b" ]),
                                       "{\"text\":\"x\"}", &PathBuf::new());
        assert_eq!(out, json!({ "a": "", "b": "" }));
    }
    #[test]
    fn declared_outputs_fallback_null_stdout_parse_is_empty() {
        // 文件缺失键 + stdout 解析结果为 null（text 模式）→ 回退空字符串
        let f = temp_file("{\"answer\":\"A\"}");
        let out = parse_prompt_outputs(&client_cfg("text", ""), &op_with_outputs(&[ "answer", "text" ]),
                                       "raw", &f);
        assert_eq!(out, json!({ "answer": "A", "text": "" }));
        std::fs::remove_file(&f).ok();
    }
}
