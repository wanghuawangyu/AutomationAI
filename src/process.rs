// 进程注册、身份探测与进程树终止。
// 注册文件只用于本机 daemon 自己拉起的执行器进程；身份不匹配一律视为 PID 已复用。
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcMeta {
    pub exec_id: String,
    pub run_id: String,
    pub step_id: String,
    pub activation: i64,
    pub retry: i64,
    pub pid: u32,
    pub pgid: Option<i32>,
    pub identity: String,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum KillOutcome {
    AlreadyExited,
    Killed,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProbeResult {
    Missing,
    Found { identity: String, cmdline: String },
    Error(String),
}

#[derive(Debug, Default)]
pub struct StartupCleanup {
    pub killed: usize,
    pub already_exited: usize,
    pub failed: usize,
}

pub struct ProcGuard {
    path: PathBuf,
    keep: bool,
}

impl ProcGuard {
    /// 超时 kill 失败时保留注册文件，交给下次启动清理重试。
    pub fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for ProcGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub fn valid_exec_id(exec_id: &str) -> bool {
    !exec_id.is_empty()
        && exec_id != "."
        && exec_id != ".."
        && !exec_id.chars().any(|c| c == '/' || c == '\\' || c == '\0')
}

fn proc_dir(run_dir: &Path) -> PathBuf {
    run_dir.join(".ai_auto_proc")
}

fn meta_path(run_dir: &Path, exec_id: &str) -> Option<PathBuf> {
    if !valid_exec_id(exec_id) {
        return None;
    }
    Some(proc_dir(run_dir).join(format!("{}.json", exec_id)))
}

/// 原子写入 `<runDir>/.ai_auto_proc/<execId>.json`。
pub fn register(run_dir: &Path, meta: &ProcMeta) -> Result<ProcGuard, String> {
    let path = meta_path(run_dir, &meta.exec_id)
        .ok_or_else(|| "execId 不是合法的注册文件名".to_string())?;
    let dir = proc_dir(run_dir);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建进程注册目录失败 {}: {}", dir.display(), e))?;
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(meta).map_err(|e| format!("序列化进程注册失败: {}", e))?;
    let write = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入进程注册失败 {}: {}", tmp.display(), e));
    }
    // Windows rename 不覆盖已有目标；execId 唯一，正常不会发生。
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("提交进程注册失败 {}: {}", path.display(), e));
    }
    Ok(ProcGuard { path, keep: false })
}

pub fn read_meta(run_dir: &Path, exec_id: &str) -> Option<ProcMeta> {
    let path = meta_path(run_dir, exec_id)?;
    let text = std::fs::read_to_string(path).ok()?;
    let meta: ProcMeta = serde_json::from_str(&text).ok()?;
    if meta.exec_id != exec_id || !valid_exec_id(&meta.exec_id) {
        return None;
    }
    Some(meta)
}

#[allow(dead_code)]
pub fn read_all(run_dir: &Path) -> Vec<ProcMeta> {
    let Ok(ents) = std::fs::read_dir(proc_dir(run_dir)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in ents.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.ends_with(".json") || name.ends_with(".json.tmp") {
            continue;
        }
        let exec_id = name.trim_end_matches(".json");
        if let Some(meta) = read_meta(run_dir, exec_id) {
            out.push(meta);
        }
    }
    out
}

#[allow(dead_code)]
pub fn unregister(run_dir: &Path, exec_id: &str) {
    if let Some(path) = meta_path(run_dir, exec_id) {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
#[derive(Clone)]
enum TestProbe {
    Missing,
    Found(String),
    Error(String),
}

#[cfg(test)]
fn test_probes() -> &'static std::sync::Mutex<HashMap<u32, TestProbe>> {
    static P: OnceLock<std::sync::Mutex<HashMap<u32, TestProbe>>> = OnceLock::new();
    P.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

#[cfg(test)]
pub fn set_test_probe(pid: u32, probe: ProbeResult) {
    let v = match probe {
        ProbeResult::Missing => TestProbe::Missing,
        ProbeResult::Found { identity, .. } => TestProbe::Found(identity),
        ProbeResult::Error(e) => TestProbe::Error(e),
    };
    test_probes().lock().unwrap().insert(pid, v);
}

#[cfg(test)]
pub fn clear_test_probes() {
    test_probes().lock().unwrap().clear();
}

/// 探测进程身份；`Missing` 只表示确定不存在，其它读取/API 失败统一返回 `Error`。
pub fn probe_identity(pid: u32, exec_id: &str) -> ProbeResult {
    let _ = exec_id;
    #[cfg(test)]
    {
        if let Some(v) = test_probes().lock().unwrap().get(&pid).cloned() {
            return match v {
                TestProbe::Missing => ProbeResult::Missing,
                TestProbe::Found(identity) => ProbeResult::Found { identity, cmdline: exec_id.to_string() },
                TestProbe::Error(e) => ProbeResult::Error(e),
            };
        }
    }
    #[cfg(windows)]
    {
        probe_windows(pid)
    }
    #[cfg(unix)]
    {
        probe_unix(pid, exec_id)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (pid, exec_id);
        ProbeResult::Error("unsupported platform".into())
    }
}

#[cfg(windows)]
fn probe_windows(pid: u32) -> ProbeResult {
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, FILETIME,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return if GetLastError() == ERROR_INVALID_PARAMETER {
                ProbeResult::Missing
            } else {
                ProbeResult::Error(format!("OpenProcess failed: {}", GetLastError()))
            };
        }
        // 进程退出后句柄仍可查询创建时间；先看退出码，否则 kill 后轮询会误判存活。
        let mut exit_code = 0u32;
        if GetExitCodeProcess(handle, &mut exit_code) == 0 {
            let err = GetLastError();
            CloseHandle(handle);
            return ProbeResult::Error(format!("GetExitCodeProcess failed: {}", err));
        }
        if exit_code != STILL_ACTIVE {
            CloseHandle(handle);
            return ProbeResult::Missing;
        }
        let mut creation = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut exit = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let ok = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
        CloseHandle(handle);
        if ok == 0 {
            return ProbeResult::Error(format!("GetProcessTimes failed: {}", GetLastError()));
        }
        let identity = ((creation.dwHighDateTime as u64) << 32 | creation.dwLowDateTime as u64)
            .to_string();
        ProbeResult::Found { identity, cmdline: String::new() }
    }
}

#[cfg(unix)]
fn probe_unix(pid: u32, exec_id: &str) -> ProbeResult {
    let stat_path = format!("/proc/{}/stat", pid);
    let stat = match std::fs::read_to_string(&stat_path) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ProbeResult::Missing,
        Err(e) => return ProbeResult::Error(format!("读取 {} 失败: {}", stat_path, e)),
    };
    let Some(pos) = stat.rfind(')') else {
        return ProbeResult::Error("解析 /proc stat 失败".into());
    };
    let fields: Vec<&str> = stat[pos + 1..].split_whitespace().collect();
    // pos 之后第 1 个字段是 state(field 3)，starttime 是 field 22 → index 19。
    let Some(identity) = fields.get(19).map(|s| s.to_string()) else {
        return ProbeResult::Error("解析 /proc stat starttime 失败".into());
    };
    let cmd_path = format!("/proc/{}/cmdline", pid);
    let cmd = match std::fs::read(&cmd_path) {
        Ok(v) => String::from_utf8_lossy(&v).replace('\0', " "),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ProbeResult::Missing,
        Err(e) => return ProbeResult::Error(format!("读取 {} 失败: {}", cmd_path, e)),
    };
    let _ = exec_id;
    ProbeResult::Found { identity, cmdline: cmd }
}

fn identity_matches(meta: &ProcMeta, found: &str, cmdline: &str) -> bool {
    if meta.identity.is_empty() || meta.identity != found {
        return false;
    }
    #[cfg(unix)]
    {
        cmdline.contains(&meta.exec_id)
    }
    #[cfg(not(unix))]
    {
        let _ = cmdline;
        true
    }
}

pub async fn kill_tree(meta: &ProcMeta) -> KillOutcome {
    match probe_identity(meta.pid, &meta.exec_id) {
        ProbeResult::Missing => return KillOutcome::AlreadyExited,
        ProbeResult::Error(e) => return KillOutcome::Failed(format!("PROBE_FAILED: {}", e)),
        ProbeResult::Found { identity, cmdline } => {
            if meta.identity.is_empty() {
                return KillOutcome::Failed("IDENTITY_UNKNOWN".into());
            }
            if !identity_matches(meta, &identity, &cmdline) {
                return KillOutcome::AlreadyExited;
            }
        }
    }
    #[cfg(unix)]
    {
        kill_unix(meta).await
    }
    #[cfg(windows)]
    {
        kill_windows(meta).await
    }
    #[cfg(not(any(windows, unix)))]
    {
        KillOutcome::Failed("KILL_FAILED: unsupported platform".into())
    }
}

#[cfg(unix)]
async fn kill_unix(meta: &ProcMeta) -> KillOutcome {
    let pgid = meta.pgid.unwrap_or(meta.pid as i32);
    if pgid <= 0 {
        return KillOutcome::Failed("KILL_FAILED: 非法进程组".into());
    }
    unsafe {
        if libc::kill(-pgid, libc::SIGTERM) != 0 {
            let e = std::io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(libc::ESRCH) => KillOutcome::AlreadyExited,
                Some(libc::EPERM) => KillOutcome::Failed("PERMISSION_DENIED".into()),
                _ => KillOutcome::Failed(format!("KILL_FAILED: {}", e)),
            };
        }
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    // 父进程先退出不代表进程组已清空：孙进程可能忽略 SIGTERM，必须按组判断后再决定是否升级。
    match probe_identity(meta.pid, &meta.exec_id) {
        ProbeResult::Error(e) => return KillOutcome::Failed(format!("PROBE_FAILED: {}", e)),
        ProbeResult::Missing => {
            if !group_alive(pgid) {
                return KillOutcome::Killed;
            }
        }
        ProbeResult::Found { identity, cmdline } => {
            if !identity_matches(meta, &identity, &cmdline) && !group_alive(pgid) {
                return KillOutcome::Killed;
            }
        }
    }
    unsafe {
        if libc::kill(-pgid, libc::SIGKILL) != 0 {
            let e = std::io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(libc::ESRCH) => KillOutcome::Killed,
                Some(libc::EPERM) => KillOutcome::Failed("PERMISSION_DENIED".into()),
                _ => KillOutcome::Failed(format!("KILL_FAILED: {}", e)),
            };
        }
    }
    for _ in 0..20 {
        if !group_alive(pgid) {
            return KillOutcome::Killed;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    KillOutcome::Failed("KILL_TIMEOUT".into())
}

#[cfg(unix)]
fn group_alive(pgid: i32) -> bool {
    if pgid <= 0 {
        return false;
    }
    unsafe {
        if libc::kill(-pgid, 0) == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

#[cfg(windows)]
async fn kill_windows(meta: &ProcMeta) -> KillOutcome {
    let output = tokio::process::Command::new("taskkill")
        .args(["/PID", &meta.pid.to_string(), "/T", "/F"])
        .output()
        .await;
    let out = match output {
        Ok(o) => o,
        Err(e) => return KillOutcome::Failed(format!("KILL_FAILED: {}", e)),
    };
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    if !out.status.success() && !stderr.contains("not found") && !stderr.contains("不存在") {
        if stderr.contains("access is denied") || stderr.contains("拒绝访问") {
            return KillOutcome::Failed("PERMISSION_DENIED".into());
        }
        if matches!(probe_identity(meta.pid, &meta.exec_id), ProbeResult::Missing) {
            return KillOutcome::AlreadyExited;
        }
        return KillOutcome::Failed(format!("KILL_FAILED: taskkill exit {:?}", out.status.code()));
    }
    for _ in 0..15 {
        match probe_identity(meta.pid, &meta.exec_id) {
            ProbeResult::Missing => return KillOutcome::Killed,
            ProbeResult::Error(e) => return KillOutcome::Failed(format!("PROBE_FAILED: {}", e)),
            ProbeResult::Found { identity, .. } => {
                if identity != meta.identity {
                    return KillOutcome::Killed;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    KillOutcome::Failed("KILL_TIMEOUT".into())
}

/// 仅用于刚 spawn、注册文件写入失败且 `try_wait` 确认子进程仍存活的窗口。
/// 跳过身份校验，直接按 PID/PGID 杀进程树；返回是否确认进程已不存在。
pub async fn kill_tree_unchecked(pid: u32, pgid: Option<i32>) -> bool {
    #[cfg(unix)]
    {
        let target = -(pgid.unwrap_or(pid as i32));
        if target == 0 {
            return false;
        }
        unsafe {
            let _ = libc::kill(target, libc::SIGKILL);
        }
        for _ in 0..20 {
            unsafe {
                if libc::kill(target, 0) != 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
                {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }
    #[cfg(windows)]
    {
        let _ = pgid;
        let ok = tokio::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false);
        for _ in 0..20 {
            if matches!(probe_identity(pid, ""), ProbeResult::Missing) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = ok;
        false
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (pid, pgid);
        false
    }
}

/// 启动扫描：清理临时文件、无效注册与可确认身份的遗留进程。
pub async fn cleanup_startup(run_dir: &Path) -> StartupCleanup {
    let mut sum = StartupCleanup::default();
    let dir = proc_dir(run_dir);
    let Ok(ents) = std::fs::read_dir(&dir) else {
        return sum;
    };
    for e in ents.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.ends_with(".json.tmp") {
            let _ = std::fs::remove_file(e.path());
            continue;
        }
        if !name.ends_with(".json") {
            continue;
        }
        let exec_id = name.trim_end_matches(".json").to_string();
        let meta = match read_meta(run_dir, &exec_id) {
            Some(m) => m,
            None => {
                let _ = std::fs::remove_file(e.path());
                sum.already_exited += 1;
                continue;
            }
        };
        if meta.identity.is_empty() {
            let _ = std::fs::remove_file(e.path());
            log::warn!("启动清理：execId={} identity 为空，已删除注册文件", meta.exec_id);
            sum.already_exited += 1;
            continue;
        }
        match kill_tree(&meta).await {
            KillOutcome::Killed => {
                let _ = std::fs::remove_file(e.path());
                sum.killed += 1;
            }
            KillOutcome::AlreadyExited => {
                let _ = std::fs::remove_file(e.path());
                sum.already_exited += 1;
            }
            KillOutcome::Failed(reason) => {
                log::warn!("启动清理：execId={} 终止失败，保留注册：{}", meta.exec_id, reason);
                sum.failed += 1;
            }
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(exec_id: &str) -> ProcMeta {
        ProcMeta {
            exec_id: exec_id.into(), run_id: "r".into(), step_id: "s".into(),
            activation: 1, retry: 1, pid: 12345, pgid: Some(12345),
            identity: "abc".into(), started_at_ms: 1,
        }
    }

    #[test]
    fn proc_01_valid_exec_id() {
        assert!(valid_exec_id("run_步骤-1"));
        for bad in ["", ".", "..", "a/b", "a\\b", "a\0b"] {
            assert!(!valid_exec_id(bad), "{} 不应合法", bad);
        }
    }

    #[test]
    fn proc_02_register_roundtrip_and_guard_cleanup() {
        let root = std::env::temp_dir().join(format!("proc-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let m = meta("exec-1");
        let guard = register(&root, &m).unwrap();
        assert_eq!(read_meta(&root, "exec-1").unwrap().pid, 12345);
        drop(guard);
        assert!(read_meta(&root, "exec-1").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn proc_03_probe_branches_are_distinct() {
        set_test_probe(11, ProbeResult::Missing);
        set_test_probe(12, ProbeResult::Found { identity: "x".into(), cmdline: "e".into() });
        set_test_probe(13, ProbeResult::Error("boom".into()));
        assert_eq!(probe_identity(11, "e"), ProbeResult::Missing);
        assert!(matches!(probe_identity(12, "e"), ProbeResult::Found { .. }));
        assert!(matches!(probe_identity(13, "e"), ProbeResult::Error(_)));
        clear_test_probes();
    }

    #[tokio::test]
    async fn proc_04_empty_identity_never_kills() {
        set_test_probe(21, ProbeResult::Found { identity: "x".into(), cmdline: "e".into() });
        let mut m = meta("e");
        m.pid = 21;
        m.identity = String::new();
        assert_eq!(kill_tree(&m).await, KillOutcome::Failed("IDENTITY_UNKNOWN".into()));
        clear_test_probes();
    }
}
