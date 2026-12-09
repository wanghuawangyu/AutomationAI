// daemon 实例发现：daemon.json + daemon.lock + PID/映像校验。
use crate::fsutil::write_atomic;
use crate::lock::{FileLock, LockError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInfo {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub started_at_ms: i64,
    pub version: String,
}

impl DaemonInfo {
    pub fn base_url(&self) -> String {
        let host = if self.host == "0.0.0.0" || self.host == "::" || self.host.is_empty() {
            "127.0.0.1".to_string()
        } else if self.host.contains(':') && !self.host.starts_with('[') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!("http://{}:{}", host, self.port)
    }
}

pub fn daemon_json_path(run_dir: &Path) -> PathBuf {
    run_dir.join("daemon.json")
}

pub fn daemon_lock_path(run_dir: &Path) -> PathBuf {
    run_dir.join("daemon.lock")
}

pub fn write_daemon_info(run_dir: &Path, info: &DaemonInfo) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(info).map_err(std::io::Error::other)?;
    write_atomic(&daemon_json_path(run_dir), &bytes)
}

pub fn remove_daemon_info(run_dir: &Path) {
    let _ = std::fs::remove_file(daemon_json_path(run_dir));
}

pub fn read_daemon_info(run_dir: &Path) -> Result<Option<DaemonInfo>, String> {
    let path = daemon_json_path(run_dir);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取 {} 失败: {}", path.display(), e)),
    }
}

/// 返回当前存活实例。PID 不存在、映像不匹配或 daemon.lock 空闲都视为陈旧。
pub fn live_instance(run_dir: &Path) -> Result<Option<DaemonInfo>, String> {
    let Some(info) = read_daemon_info(run_dir)? else {
        return Ok(None);
    };
    if !process_matches(info.pid) {
        return Ok(None);
    }
    match FileLock::try_acquire(&daemon_lock_path(run_dir)) {
        Ok(Some(lock)) => {
            drop(lock);
            Ok(None)
        }
        Ok(None) => Ok(Some(info)),
        Err(LockError::Io(e)) => Err(format!("检查 daemon.lock 失败: {}", e)),
        Err(LockError::Timeout) => Ok(Some(info)),
    }
}

pub fn process_matches(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    match crate::process::probe_identity(pid, "") {
        crate::process::ProbeResult::Found { .. } => image_name(pid).map(|n| image_matches(&n)).unwrap_or(false),
        _ => false,
    }
}

fn image_matches(name: &str) -> bool {
    std::path::Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("ai-automation"))
        .unwrap_or(false)
}

#[cfg(windows)]
fn image_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..size as usize]))
    }
}

#[cfg(unix)]
fn image_name(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{}/exe", pid))
        .ok()
        .map(|p| p.to_string_lossy().to_string())
}

/// start 专用：获取单实例锁。Timeout 表示已有实例。
pub fn acquire_daemon_lock(run_dir: &Path) -> Result<FileLock, LockError> {
    match FileLock::try_acquire(&daemon_lock_path(run_dir))? {
        Some(lock) => Ok(lock),
        None => Err(LockError::Timeout),
    }
}

pub fn wait_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
