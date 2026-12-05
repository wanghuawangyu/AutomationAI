// 单次执行器（Executor，crud-01 第 5 章）：
// 按设计生成 main 文件 → 以固定 5 参数调用 APP 自带的包装脚本 `<runDir>/scripts/run.xxx` →
// 入参经 stdin（INPUT_ARGS）+ W_AI_AUTO_* 环境变量注入 → 从 `.ai_auto_result-<executionId>/` 回收
// stdout/stderr/rc，包装脚本 stdout 上的 `OUTPUT_ARGS:` 行解析为出参；超时按进程 kill。
use crate::util::{b64_decode, b64_encode, now_ms};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

static RUN_DIR: OnceLock<PathBuf> = OnceLock::new();
pub fn set_run_dir(p: PathBuf) { let _ = RUN_DIR.set(p); }

fn run_dir() -> PathBuf { RUN_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(".")) }

/// 工作区归一化：盘符路径原样；POSIX 风格 `/x/y` → `<run_dir>/workspaces/x/y`（Windows 落地）
fn normalize_workspace(w: &PathBuf) -> PathBuf {
    let s = w.to_string_lossy();
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return w.clone();
    }
    let root = run_dir();
    let rel = s.trim_start_matches(|c| c == '/' || c == '\\');
    if rel.is_empty() { root.join("workspaces") } else { root.join("workspaces").join(rel) }
}

/// 执行实例标识（crud-01 §5.1）：executionId = {run_id}_{step_id}_{activation_seq}_{retry_seq}
pub struct ExecIds<'a> {
    pub run_id: &'a str,
    pub step_id: &'a str,
    pub activation: i64,
    pub retry: i64,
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

/// 脚本字节构造：powershell 加 UTF-8 BOM + 输出编码前导（PS5.1 对无 BOM 文件按 ANSI/GBK 解析、
/// 重定向输出跟随控制台代码页——中文会解析报错/输出乱码）；bash/python 内容原样（python 编码由
/// PYTHONIOENCODING 环境变量控制）。
fn build_script_bytes(ctype: &str, content: &str) -> Vec<u8> {
    if ctype == "powershell" {
        let prologue = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n$OutputEncoding = [System.Text.Encoding]::UTF8\n";
        let mut v = vec![0xEF, 0xBB, 0xBF];
        v.extend_from_slice(prologue.as_bytes());
        v.extend_from_slice(content.as_bytes());
        v
    } else {
        content.as_bytes().to_vec()
    }
}

/// 入参值转字符串（环境变量/stdin 协议均为文本；非字符串按 JSON 文本传递）
fn input_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 退出码是否判定为成功（client.exitCodeSuccess，默认仅 0）
fn exit_ok(client: &Value, code: i64) -> bool {
    match client["exitCodeSuccess"].as_array() {
        Some(a) if !a.is_empty() => a.iter().any(|v| v.as_i64() == Some(code)),
        _ => code == 0,
    }
}

pub async fn execute(
    client: &Value,
    op: &Value,
    inputs: &Value,
    workspace: &PathBuf,
    timeout_ms: i64,
    ids: &ExecIds<'_>,
) -> ExecOutcome {
    let started = now_ms();
    let exec_id = format!("{}_{}_{}_{}", ids.run_id, ids.step_id, ids.activation, ids.retry);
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
    // prompt 类：原始 OP.content 另存 .origin（仅主线程组装 final prompt 时用），main_file 写入组装后的 final prompt
    let origin_file = ws_abs.join(format!(".origin-{}-{}.prompt", exec_id, op_id));
    if prompt_mode {
        let _ = tokio::fs::write(&origin_file, content.as_bytes()).await;
    }

    // 包装脚本目录（启动时已从二进制内嵌资源还原到 <exe 同级>/.automation/scripts）
    let scripts_dir = crate::scripts::ensure_scripts();
    // 运行结果目录：.ai_auto_result-<executionId>/{stdout,stderr,rc,outputs.json}，运行后清理
    let result_dir = run_dir().join(format!(".ai_auto_result-{}", exec_id));
    let _ = tokio::fs::create_dir_all(&result_dir).await;
    let stdout_file = result_dir.join("stdout");
    let stderr_file = result_dir.join("stderr");
    let rc_file = result_dir.join("rc");
    let outputs_file = result_dir.join("outputs.json");

    if prompt_mode {
        // final prompt = OP.content + meta 指令（主线程组装，大内容不进环境变量），写入 main_file
        let final_prompt = build_final_prompt(content, &ws_abs, &main_file, inputs, op, &outputs_file);
        let _ = tokio::fs::write(&main_file, final_prompt.as_bytes()).await;
    } else {
        let _ = tokio::fs::write(&main_file, &build_script_bytes(ctype, content)).await;
    }

    // 出参名（OP 声明顺序）
    let out_names: Vec<String> = op["outputs"].as_array().map(|a| a.iter()
        .filter_map(|o| o.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .collect()).unwrap_or_default();
    let input_count = inputs.as_object().map(|o| o.len()).unwrap_or(0);

    // stdin 协议（crud-01 §5.2）：每行 INPUT_ARGS: <key>: <base64(value)>；随后 OUTPUT_NAMES 行。
    // prompt 类照常写入（协议不变），run.prompt 内部忽略不读取。
    let mut buf = String::new();
    if let Some(obj) = inputs.as_object() {
        for (k, v) in obj {
            buf.push_str(&format!("INPUT_ARGS: {}: {}\n", k, b64_encode(input_text(v).as_bytes())));
        }
    }
    if !out_names.is_empty() {
        buf.push_str(&format!("OUTPUT_NAMES: {}\n", out_names.join(",")));
    }
    stdin_data = Some(buf);

    // 构造命令：脚本类一律经包装脚本执行（固定 5 参数）；prompt 类由主线程直启外部 CLI
    let mut cmd = match ctype {
        "bash" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("bash"));
            c.arg(scripts_dir.join("run.bash"))
                .arg(&ws_abs).arg(&main_file).arg(&stdout_file).arg(&stderr_file).arg(&rc_file);
            c
        }
        "python" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("python"));
            c.arg(scripts_dir.join("run.py"))
                .arg(&ws_abs).arg(&main_file).arg(&stdout_file).arg(&stderr_file).arg(&rc_file);
            // Windows 重定向 stdio 默认跟随 ANSI 代码页（GBK）→ 强制 UTF-8，中文输出/出参不乱码
            c.env("PYTHONIOENCODING", "utf-8");
            c
        }
        "powershell" => {
            let mut c = Command::new(client["binaryPath"].as_str().unwrap_or("powershell"));
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(scripts_dir.join("run.ps1"))
                .arg(&ws_abs).arg(&main_file).arg(&stdout_file).arg(&stderr_file).arg(&rc_file);
            c
        }
        _ => {
            // prompt：主线程已把 final prompt 写入 main_file；这里只起 run.prompt 包装脚本，由它按
            // inputMode/argsTemplate 调外部 CLI，并把 CLI 的 stdout/stderr 落文件（结果解析仍在主线程）
            if cfg!(windows) {
                let shell = client["binaryPath"].as_str().filter(|s| !s.is_empty()).unwrap_or("powershell");
                let mut c = Command::new(shell);
                c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(scripts_dir.join("run.prompt.ps1"))
                    .arg(&ws_abs).arg(&main_file).arg(&stdout_file).arg(&stderr_file).arg(&rc_file);
                c
            } else {
                let mut c = Command::new("bash");
                c.arg(scripts_dir.join("run.prompt.bash"))
                    .arg(&ws_abs).arg(&main_file).arg(&stdout_file).arg(&stderr_file).arg(&rc_file);
                c
            }
        }
    };

    // 注入 Client 级环境变量（定义期配置；元素 {name, value, description}，description 不注入）
    if let Some(arr) = client["clientEnv"].as_array() {
        for e in arr {
            let name = e.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name.is_empty() { continue; }
            cmd.env(name, e.get("value").and_then(|v| v.as_str()).unwrap_or(""));
        }
    }
    // 执行上下文环境变量（crud-01 §5.2）：后注入，保留名不允许被 clientEnv 覆盖
    cmd.env("W_AI_AUTO_WORKSPACE", &ws_abs);
    cmd.env("W_AI_AUTO_RUN_ID", ids.run_id);
    cmd.env("W_AI_AUTO_STEP_ID", ids.step_id);
    cmd.env("W_AI_AUTO_EXECUTION_ID", &exec_id);
    cmd.env("W_AI_AUTO_OP_NAME", op["name"].as_str().unwrap_or(""));
    cmd.env("W_AI_AUTO_OP_VERSION", op["version"].to_string());
    cmd.env("W_AI_AUTO_TIMEOUT_MS", timeout_ms.to_string());
    cmd.env("W_AI_AUTO_OP_INPUT_COUNT", input_count.to_string());
    cmd.env("W_AI_AUTO_OP_OUTPUT_COUNT", out_names.len().to_string());
    cmd.env("W_AI_AUTO_OP_OUTPUT_MODE", client["outputMode"].as_str().unwrap_or(""));
    cmd.env("W_AI_AUTO_OP_OUTPUT_JSON_PATH", client["outputJsonPath"].as_str().unwrap_or(""));
    cmd.env("W_AI_AUTO_OP_OUTPUTS_DEF_JSON", op["outputs"].to_string());
    if prompt_mode {
        cmd.env("W_AI_AUTO_OP_COMMAND", client["command"].as_str().unwrap_or(""));
        cmd.env("W_AI_AUTO_OP_ARGS_TEMPLATE", client["argsTemplate"].as_str().unwrap_or(""));
        cmd.env("W_AI_AUTO_OP_INPUT_MODE", client["inputMode"].as_str().unwrap_or(""));
        cmd.env("W_AI_AUTO_OP_OUTPUTS_FILE", &outputs_file);
    }
    if ctype == "python" { cmd.env("PYTHONIOENCODING", "utf-8"); }
    // 第一层子进程工作目录：一律 = 包装脚本目录（脚本内部再 cd 到 workspace）
    cmd.current_dir(&scripts_dir);

    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tokio::fs::remove_file(&main_file).await;
            let _ = tokio::fs::remove_dir_all(&result_dir).await;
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
            // 包装脚本自身的 stdout 只承载 OUTPUT_ARGS 协议行；用户/CLI stdout 在结果文件里
            let wrapper_stdout = String::from_utf8_lossy(&out.stdout).to_string();
            let raw_output = tokio::fs::read_to_string(&stdout_file).await.unwrap_or_default();
            let err_text = tokio::fs::read_to_string(&stderr_file).await.unwrap_or_default();
            let rc_from_file: Option<i64> = tokio::fs::read_to_string(&rc_file).await.ok()
                .and_then(|s| s.trim().parse::<i64>().ok());
            // prompt 类出参由主线程从 CLI stdout（stdout_file）按 outputMode/jsonPath 解析，
            // outputs.json（AI 写出）优先；脚本类从包装脚本 stdout 的 OUTPUT_ARGS 行解析
            let outputs = if prompt_mode {
                parse_prompt_outputs(client, op, &raw_output, &outputs_file)
            } else {
                parse_outputs(&wrapper_stdout)
            };
            // 退出码统一取 rc_file（prompt 类由 run.prompt 写 CLI 的退出码）
            let code = rc_from_file.or_else(|| out.status.code().map(|c| c as i64));
            let success = code.map(|c| exit_ok(client, c)).unwrap_or(false);
            ExecOutcome {
                status: if success { "success" } else { "failed" },
                outputs, raw_output,
                error: if err_text.trim().is_empty() { None } else { Some(err_text.trim().to_string()) },
                exit_code: code, timed_out: false,
                duration_ms: now_ms() - started,
            }
        }
    };

    let _ = tokio::fs::remove_file(&main_file).await;      // 运行后清理 main 文件
    if prompt_mode { let _ = tokio::fs::remove_file(&origin_file).await; }   // prompt 原始输入
    let _ = tokio::fs::remove_dir_all(&result_dir).await;  // 运行后清理临时结果目录
    outcome
}

/// prompt 类 final prompt 组装（crud-01 §5.5④）：用户 OP.content + meta 指令（入参 K:V、出参定义含描述、
/// 输出要求、main file 指引）。大内容不进环境变量/stdin，统一写在 main_file 里交给 run.prompt。
fn build_final_prompt(
    content: &str,
    workspace: &PathBuf,
    main_file: &PathBuf,
    inputs: &Value,
    op: &Value,
    outputs_file: &PathBuf,
) -> String {
    let mut s = String::new();
    s.push_str(content);
    s.push_str("\n\n本次运行的环境与任务要求如下：\n\n");
    s.push_str(&format!("【工作目录】{}\n", workspace.display()));
    s.push_str(&format!(
        "【main file】{}：请阅读该文件内容，并依据下方入参与出参要求处理其内容。\n",
        main_file.display()
    ));
    s.push_str("\n【入参（K:V 格式，每行一组）】\n");
    if let Some(obj) = inputs.as_object() {
        if obj.is_empty() { s.push_str("（无）\n"); }
        for (k, v) in obj {
            s.push_str(&format!("{}: {}\n", k, input_text(v)));
        }
    } else {
        s.push_str("（无）\n");
    }
    let outs = op["outputs"].as_array().cloned().unwrap_or_default();
    if outs.is_empty() {
        // 无出参要求：不提示写 outputs.json（否则 AI 会自拟 {"result":...} 干扰结果解析），
        // 最终输出仍由主线程按 outputMode/jsonPath 从 CLI stdout 解析
        s.push_str("\n【出参定义】\n（本次任务无出参要求，无需另写结果文件。）\n");
        return s;
    }
    s.push_str("\n【出参定义（请将结果填入对应字段）】\n");
    for o in &outs {
        let name = o["name"].as_str().unwrap_or("");
        let desc = o["description"].as_str().unwrap_or("");
        s.push_str(&format!("{}: {}\n", name, desc));
    }
    s.push_str("\n【输出要求】\n");
    s.push_str("处理完成后，请将上述出参字段的值组装成一个 JSON 对象（字段名=出参名，值=结果），\n");
    s.push_str(&format!(
        "将该 JSON 保存到文件：{}，并把该 JSON 原样打印到标准输出。\n",
        outputs_file.display()
    ));
    s
}

/// OUTPUT_ARGS: <name>: <base64Value> 出参协议（crud-01 §5.4）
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
/// 未声明 outputs → 取 stdout 按 outputMode/jsonPath 的解析值（outputs_file 不参与）。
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

    // 未声明出参：结果为 stdout 按 outputMode/jsonPath 解析出的值（jsonPath 命中即最终值）；
    // outputs_file 只服务于"已声明出参"，此处不参与，避免 AI 自拟 {"result":...} 覆盖文本结果
    stdout_res
}

#[cfg(test)]
#[path = "tests/executor.rs"]
mod tests;
