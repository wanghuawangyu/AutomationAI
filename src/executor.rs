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
            let outputs = parse_outputs(&stdout);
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
