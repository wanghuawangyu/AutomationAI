// 单次执行器（Executor，crud-01 第 5 章）：
// 按设计生成 main 文件 → 以固定 5 参数调用 APP 自带的包装脚本 `<runDir>/scripts/run.xxx` →
// 入参经 stdin（INPUT_ARGS）+ W_AI_AUTO_* 环境变量注入 → 从 `.ai_auto_result-<executionId>/` 回收
// stdout/stderr/rc，包装脚本 stdout 上的 `OUTPUT_ARGS:` 行解析为出参；超时按进程 kill。
use crate::process::{self, ProcMeta};
use crate::util::{b64_decode, b64_encode, now_ms};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

static RUN_DIR: OnceLock<PathBuf> = OnceLock::new();
pub fn set_run_dir(p: PathBuf) { let _ = RUN_DIR.set(p); }

fn run_dir() -> PathBuf { RUN_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(".")) }

/// 工作区归一化：盘符路径原样；POSIX 风格 `/x/y` → `<run_dir>/workspaces/x/y`（Windows 落地）
fn normalize_workspace(w: &Path) -> PathBuf {
    let s = w.to_string_lossy();
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        return w.to_path_buf();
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

pub fn exec_id(ids: &ExecIds<'_>) -> String {
    format!("{}_{}_{}_{}", ids.run_id, ids.step_id, ids.activation, ids.retry)
}

fn valid_component(s: &str) -> bool {
    let n = s.chars().count();
    if n == 0 || n > 128 || s == "." || s == ".." {
        return false;
    }
    !s.chars().any(|c| {
        c == '/'
            || c == '\\'
            || c == '\0'
            || c == '*'
            || c == '?'
            || c == '"'
            || c == '<'
            || c == '>'
            || c == '|'
            || c == ':'
    })
}

/// 路径组件校验（run_id / step_id）：拒绝路径分隔符、盘符/UNC 前缀、Windows 非法字符，
/// 允许 Unicode、空格与普通点号。
pub fn validate_exec_ids(ids: &ExecIds<'_>) -> Result<(), String> {
    if !valid_component(ids.run_id) {
        return Err("run_id 不是合法的路径组件".into());
    }
    if !valid_component(ids.step_id) {
        return Err("step_id 不是合法的路径组件".into());
    }
    if ids.activation < 1 || ids.retry < 1 {
        return Err("activation_seq/retry_seq 必须大于等于 1".into());
    }
    Ok(())
}

fn result_dir_in(root: &std::path::Path, ids: &ExecIds<'_>) -> Result<PathBuf, String> {
    validate_exec_ids(ids)?;
    let exec_id = exec_id(ids);
    Ok(root.join(format!(".ai_auto_result-{}", exec_id)))
}

/// 结果目录：`{run_dir}/.ai_auto_result-{run_id}_{step_id}_{activation}_{retry}`。
/// 路径只能由已落库的四元组生成，不接受任意文件路径。
pub fn result_dir(ids: &ExecIds<'_>) -> Result<PathBuf, String> {
    result_dir_in(&run_dir(), ids)
}

pub(crate) async fn ensure_result_dir(path: &std::path::Path) -> Result<(), String> {
    tokio::fs::create_dir_all(path)
        .await
        .map_err(|e| format!("创建结果目录失败 {}: {}", path.display(), e))
}

/// 删除本次执行对应的结果目录；非法四元组不做任何删除。
pub fn cleanup_result_dir(ids: &ExecIds<'_>) {
    cleanup_result_dir_at(&run_dir(), ids);
}

fn cleanup_result_dir_at(root: &std::path::Path, ids: &ExecIds<'_>) {
    if let Ok(p) = result_dir_in(root, ids) {
        let _ = std::fs::remove_dir_all(p);
    }
}

/// kill 前已经从结果目录读到、但还未写入数据库的输出。
#[derive(Debug, Default, Clone)]
pub struct CapturedOutput {
    pub stdout: String,
    pub stderr: String,
}

/// 读取本次执行结果目录中已经落盘的 stdout/stderr；目录或文件缺失按空串处理。
pub async fn read_partial_output(root: &std::path::Path, ids: &ExecIds<'_>) -> CapturedOutput {
    let Ok(dir) = result_dir_in(root, ids) else {
        return CapturedOutput::default();
    };
    let stdout = tokio::fs::read_to_string(dir.join("stdout")).await.unwrap_or_default();
    let stderr = tokio::fs::read_to_string(dir.join("stderr")).await.unwrap_or_default();
    CapturedOutput { stdout, stderr }
}

/// 取消错误 = kill 前 stderr + 取消原因；stderr 为空时只保留取消原因。
pub fn compose_cancel_error(stderr: &str, reason: &str) -> String {
    let stderr = stderr.trim_end();
    if stderr.is_empty() { reason.to_string() } else { format!("{}\n{}", stderr, reason) }
}

/// 清理本次执行留在 workspace 的 `.main-<execId>-*` / `.origin-<execId>-*`。
/// 只按 execId 前缀匹配，不递归、不误删其它执行的文件；返回成功删除的文件数。
pub fn cleanup_exec_files(workspace: &Path, exec_id: &str) -> usize {
    let ws = normalize_workspace(workspace);
    let main_prefix = format!(".main-{}-", exec_id);
    let origin_prefix = format!(".origin-{}-", exec_id);
    let Ok(ents) = std::fs::read_dir(&ws) else { return 0 };
    let mut removed = 0;
    for e in ents.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with(&main_prefix) || name.starts_with(&origin_prefix) {
            match std::fs::remove_file(e.path()) {
                Ok(()) => removed += 1,
                Err(err) => log::warn!("清理 workspace 临时文件失败 {}: {}", e.path().display(), err),
            }
        }
    }
    removed
}

/// 启动清理：删除上次进程遗留的所有 `.ai_auto_result-*` 临时结果目录。
pub fn cleanup_stale_result_dirs(root: &std::path::Path) {
    if let Ok(ents) = std::fs::read_dir(root) {
        for e in ents.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(".ai_auto_result-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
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

/// W11：powershell dot-source 模式下，用户脚本顶层 `exit N` 只会「从脚本返回」，不会传播为
/// inner 进程的退出码——`run.ps1` inner 以 `$rc = 0` 收尾导致 rc 文件恒写 0（`exit 1` 判成功）。
/// 改写：顶层 `exit` / `exit <整数>` → 设置全局退出码变量后 `return`，由 run.ps1 inner 读取该
/// 变量覆盖 rc；副作用消除——原行为下 exit 会跳过 inner 的 OUTPUT_ARGS 协议回写（出参丢失）。
/// 仅匹配行首（trim 后）的 `exit` / `exit <纯整数>`；表达式形式（如 `exit ($code)`）与字符串/
/// 块内出现不误伤，保持原样（此类写法退出码本就依赖 throw/返回值约定）。
fn convert_powershell_exit(content: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut changed = false;
    for line in content.lines() {
        let t = line.trim();
        let lower = t.to_ascii_lowercase();
        if lower == "exit" {
            out.push("$global:W_AI_AUTO_EXIT_CODE = 0".to_string());
            out.push("return".to_string());
            changed = true;
            continue;
        }
        if let Some(rest) = lower.strip_prefix("exit ") {
            let num = rest.trim();
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                out.push(format!("$global:W_AI_AUTO_EXIT_CODE = {}", num));
                out.push("return".to_string());
                changed = true;
                continue;
            }
        }
        out.push(line.to_string());
    }
    if !changed {
        return content.to_string();
    }
    let mut joined = out.join("\n");
    if content.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// 脚本字节构造：powershell 加 UTF-8 BOM + 输出编码前导（PS5.1 对无 BOM 文件按 ANSI/GBK 解析、
/// 重定向输出跟随控制台代码页——中文会解析报错/输出乱码）；并做顶层 exit 改写（W11，见上）。
/// bash/python 内容原样（python 编码由 PYTHONIOENCODING 环境变量控制）。
fn build_script_bytes(ctype: &str, content: &str) -> Vec<u8> {
    if ctype == "powershell" {
        let prologue = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n$OutputEncoding = [System.Text.Encoding]::UTF8\n";
        let converted = convert_powershell_exit(content);
        let mut v = vec![0xEF, 0xBB, 0xBF];
        v.extend_from_slice(prologue.as_bytes());
        v.extend_from_slice(converted.as_bytes());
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
    let exec_id = exec_id(ids);
    let op_id = op["opId"].as_str().unwrap_or("op");
    let ctype = client["type"].as_str().unwrap_or("bash");
    let content = op["content"].as_str().unwrap_or("");
    let prompt_mode = ctype == "prompt";

    let ws = normalize_workspace(workspace);
    let _ = tokio::fs::create_dir_all(&ws).await;
    let ws_abs: PathBuf = tokio::fs::canonicalize(&ws).await.unwrap_or(ws.clone());
    let ws_str = ws_abs.to_string_lossy().to_string();
    let ws_str = ws_str.strip_prefix(r"\\?\").unwrap_or(&ws_str).to_string();
    let ws_abs = PathBuf::from(ws_str);
    let ext = match ctype { "bash" => "bash", "python" => "py", "powershell" => "ps1", _ => "prompt" };
    let main_file = ws_abs.join(format!(".main-{}-{}.{}", exec_id, op_id, ext));
    let origin_file = ws_abs.join(format!(".origin-{}-{}.prompt", exec_id, op_id));
    if prompt_mode {
        let _ = tokio::fs::write(&origin_file, content.as_bytes()).await;
    }

    let scripts_dir = crate::scripts::ensure_scripts();
    let result_dir = match result_dir(ids) {
        Ok(p) => p,
        Err(e) => {
            cleanup_exec_files(&ws_abs, &exec_id);
            return ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some(e), exit_code: None, timed_out: false,
                duration_ms: now_ms() - started,
            };
        }
    };
    if let Err(e) = ensure_result_dir(&result_dir).await {
        cleanup_exec_files(&ws_abs, &exec_id);
        return ExecOutcome {
            status: "failed", outputs: json!(null), raw_output: String::new(),
            error: Some(e), exit_code: None, timed_out: false,
            duration_ms: now_ms() - started,
        };
    }
    let stdout_file = result_dir.join("stdout");
    let stderr_file = result_dir.join("stderr");
    let rc_file = result_dir.join("rc");
    let outputs_file = result_dir.join("outputs.json");

    if prompt_mode {
        let final_prompt = build_final_prompt(content, &ws_abs, &main_file, inputs, op, &outputs_file);
        let _ = tokio::fs::write(&main_file, final_prompt.as_bytes()).await;
    } else {
        let _ = tokio::fs::write(&main_file, &build_script_bytes(ctype, content)).await;
    }

    let out_names: Vec<String> = op["outputs"].as_array().map(|a| a.iter()
        .filter_map(|o| o.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .collect()).unwrap_or_default();
    let input_count = inputs.as_object().map(|o| o.len()).unwrap_or(0);

    let mut buf = String::new();
    if let Some(obj) = inputs.as_object() {
        for (k, v) in obj {
            buf.push_str(&format!("INPUT_ARGS: {}: {}\n", k, b64_encode(input_text(v).as_bytes())));
        }
    }
    if !out_names.is_empty() {
        buf.push_str(&format!("OUTPUT_NAMES: {}\n", out_names.join(",")));
    }
    let stdin_data = Some(buf);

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
            c.env("PYTHONIOENCODING", "utf-8");
            c.env("PYTHONUNBUFFERED", "1");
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

    if let Some(arr) = client["clientEnv"].as_array() {
        for e in arr {
            let name = e.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if name.is_empty() { continue; }
            cmd.env(name, e.get("value").and_then(|v| v.as_str()).unwrap_or(""));
        }
    }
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
    cmd.current_dir(&scripts_dir);
    cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.as_std_mut().process_group(0);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            cleanup_exec_files(&ws_abs, &exec_id);
            return ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some(format!("spawn 失败: {}", e)), exit_code: None, timed_out: false,
                duration_ms: now_ms() - started,
            };
        }
    };
    let pid = match child.id() {
        Some(p) if p > 0 => p,
        _ => {
            let _ = child.kill().await;
            cleanup_exec_files(&ws_abs, &exec_id);
            return ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some("无法获取子进程 PID".into()), exit_code: None, timed_out: false,
                duration_ms: now_ms() - started,
            };
        }
    };
    #[cfg(unix)]
    let pgid = Some(pid as i32);
    #[cfg(not(unix))]
    let pgid: Option<i32> = None;
    let identity = match process::probe_identity(pid, &exec_id) {
        process::ProbeResult::Found { identity, .. } => identity,
        _ => String::new(),
    };
    let meta = ProcMeta {
        exec_id: exec_id.clone(), run_id: ids.run_id.to_string(), step_id: ids.step_id.to_string(),
        activation: ids.activation, retry: ids.retry, pid, pgid, identity, started_at_ms: started,
    };
    let mut guard = match process::register(&run_dir(), &meta) {
        Ok(g) => g,
        Err(e) => {
            let still_running = child.try_wait().map(|s| s.is_none()).unwrap_or(true);
            if still_running {
                let killed = process::kill_tree_unchecked(pid, pgid).await;
                if !killed { let _ = child.kill().await; }
                let _ = tokio::time::timeout(std::time::Duration::from_secs(1), child.wait()).await;
            }
            cleanup_exec_files(&ws_abs, &exec_id);
            return ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some(format!("进程注册失败: {}", e)), exit_code: None, timed_out: false,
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
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_task = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(r) = stdout_pipe.as_mut() { let _ = r.read_to_end(&mut b).await; }
        b
    });
    let err_task = tokio::spawn(async move {
        let mut b = Vec::new();
        if let Some(r) = stderr_pipe.as_mut() { let _ = r.read_to_end(&mut b).await; }
        b
    });

    let wait = child.wait();
    let wait_res = tokio::time::timeout(std::time::Duration::from_millis(timeout_ms.max(1) as u64), wait).await;
    let outcome = match wait_res {
        Err(_) => {
            let kill = process::kill_tree(&meta).await;
            if let process::KillOutcome::Failed(reason) = &kill {
                log::warn!("exec={} 超时终止进程树失败，保留注册文件: {}", exec_id, reason);
                guard.keep();
            }
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), child.wait()).await;
            let _ = tokio::time::timeout(std::time::Duration::from_millis(300), async {
                let _ = out_task.await;
                let _ = err_task.await;
            }).await;
            let mut err = "timeout".to_string();
            if let process::KillOutcome::Failed(reason) = kill { err = format!("timeout: {}", reason); }
            ExecOutcome {
                status: "timeout", outputs: json!(null),
                raw_output: format!("Timeout after {}ms", timeout_ms),
                error: Some(err), exit_code: None, timed_out: true,
                duration_ms: now_ms() - started,
            }
        }
        Ok(Err(e)) => {
            let _ = out_task.await;
            let _ = err_task.await;
            ExecOutcome {
                status: "failed", outputs: json!(null), raw_output: String::new(),
                error: Some(format!("wait 失败: {}", e)), exit_code: None, timed_out: false,
                duration_ms: now_ms() - started,
            }
        }
        Ok(Ok(status)) => {
            let out = out_task.await.unwrap_or_default();
            let err_bytes = err_task.await.unwrap_or_default();
            let _wrapper_stderr = String::from_utf8_lossy(&err_bytes).to_string();
            let wrapper_stdout = String::from_utf8_lossy(&out).to_string();
            let cli_stdout = tokio::fs::read_to_string(&stdout_file).await.unwrap_or_default();
            let err_text = tokio::fs::read_to_string(&stderr_file).await.unwrap_or_default();
            let rc_from_file: Option<i64> = tokio::fs::read_to_string(&rc_file).await.ok()
                .and_then(|s| s.trim().parse::<i64>().ok());
            let (outputs, raw_output) = if prompt_mode {
                parse_prompt_result(client, op, &cli_stdout, &outputs_file)
            } else {
                (parse_outputs(&wrapper_stdout), cli_stdout)
            };
            let code = rc_from_file.or_else(|| status.code().map(|c| c as i64));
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

    cleanup_exec_files(&ws_abs, &exec_id);
    drop(guard);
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

/// prompt 类结果解析（crud-01 §5.5）：返回 `(outputs, raw_output)`。
/// - outputs：出参 K/V JSON 对象。声明了 outputs → `outputs_file` 权威（缺失键回退解析值，文件缺失全空）；未声明 → `{}`。
/// - raw_output：stdout 按 `outputMode`/`outputJsonPath` 的解析值（字符串直取，对象/数组序列化）；
///   只有解析不到（非合法 JSON / 路径未命中 / text 或未配置）才回退 CLI 原始 stdout。
fn parse_prompt_result(client: &Value, op: &Value, stdout: &str, outputs_file: &PathBuf) -> (Value, String) {
    let mode = client["outputMode"].as_str().unwrap_or("");
    let path = client["outputJsonPath"].as_str().unwrap_or("");

    // 步骤 1：stdout 按 outputMode/jsonPath 解析；None 表示没解析到 → rawOutput 回退 stdout 原文
    let parsed: Option<Value> = match mode {
        "json" => serde_json::from_str::<Value>(stdout.trim()).ok()
            .and_then(|root| resolve_json_path(&root, path).cloned()),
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
            if arr.is_empty() { None } else { Some(Value::Array(arr)) }
        }
        _ => None,
    };
    let structured = matches!(mode, "json" | "jsonl");

    let raw_output = match &parsed {
        Some(Value::String(s)) => s.clone(),
        Some(v) => serde_json::to_string(v).unwrap_or_default(),
        None => stdout.to_string(),
    };

    // 步骤 2：outputs = 声明出参的 K/V
    let declared: Vec<String> = op["outputs"].as_array().map(|a| {
        a.iter().filter_map(|o| o["name"].as_str().map(String::from)).collect()
    }).unwrap_or_default();
    if declared.is_empty() {
        return (json!({}), raw_output);   // 无出参定义 → 空对象；结果只在 rawOutput
    }

    let file_res: Option<Value> = std::fs::read_to_string(outputs_file).ok()
        .and_then(|s| serde_json::from_str::<Value>(s.trim()).ok());
    let fallback = parsed.unwrap_or_else(|| if structured { json!(stdout) } else { json!("") });
    let mut map = serde_json::Map::new();
    for name in &declared {
        let v = match &file_res {
            Some(f) => f.get(name).cloned().unwrap_or_else(|| fallback.clone()),
            None => json!(String::new()),
        };
        map.insert(name.clone(), v);
    }
    (Value::Object(map), raw_output)
}

#[cfg(test)]
#[path = "tests/executor.rs"]
mod tests;
