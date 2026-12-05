// 包装脚本 run.xxx（crud-01 §5.5）：源码位于仓库 `resource/scripts/`，编译期嵌入二进制；
// 运行期还原到 exe 同级 `.automation/scripts/`。签名固定 5 个参数：
//   run.xxx <workspace> <main_file> <stdout_file> <stderr_file> <rc_file>
// 执行时第一层子进程 cwd = 本脚本目录，脚本内部再 cd 到 workspace 执行用户脚本。
use std::path::{Path, PathBuf};

pub const RUN_BASH: &str = include_str!("../resource/scripts/run.bash");
pub const RUN_PY: &str = include_str!("../resource/scripts/run.py");
pub const RUN_PS1: &str = include_str!("../resource/scripts/run.ps1");
pub const RUN_PROMPT_BASH: &str = include_str!("../resource/scripts/run.prompt.bash");
pub const RUN_PROMPT_PS1: &str = include_str!("../resource/scripts/run.prompt.ps1");

/// 运行期还原目录：`<exe 同级>/.automation/scripts`
pub fn resource_scripts_dir() -> PathBuf {
    let exe_dir = std::env::current_exe().ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    exe_dir.join(".automation").join("scripts")
}

/// 启动时（重新）把内嵌脚本还原到磁盘，返回脚本目录
pub fn ensure_scripts() -> PathBuf {
    let dir = resource_scripts_dir();
    write_scripts(&dir)
}

fn write_scripts(dir: &Path) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    for (name, body) in [
        ("run.bash", RUN_BASH),
        ("run.py", RUN_PY),
        ("run.ps1", RUN_PS1),
        ("run.prompt.bash", RUN_PROMPT_BASH),
        ("run.prompt.ps1", RUN_PROMPT_PS1),
    ] {
        let _ = std::fs::write(dir.join(name), encode_script(name, body));
    }
    dir.to_path_buf()
}

/// 按脚本类型生成待落盘的字节：Windows 脚本 CRLF，`.ps1` 另加 UTF-8 BOM（PowerShell 5.1
/// 对无 BOM 文件按 ANSI 解析，中文会乱码）。include_str! 会把源文件内容规整为 LF 并保留 BOM，
/// 故这里先剥 BOM、统一 LF，再按目标重建，保证落盘结果只有一份 BOM、换行符合规范。
fn encode_script(name: &str, body: &str) -> Vec<u8> {
    let text = body.strip_prefix('\u{feff}').unwrap_or(body).replace("\r\n", "\n");
    let is_win_script = name.ends_with(".ps1") || name.ends_with(".bat") || name.ends_with(".cmd");
    let text = if is_win_script { text.replace('\n', "\r\n") } else { text };
    let mut bytes = Vec::with_capacity(text.len() + 3);
    if name.ends_with(".ps1") { bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]); }
    bytes.extend_from_slice(text.as_bytes());
    bytes
}
