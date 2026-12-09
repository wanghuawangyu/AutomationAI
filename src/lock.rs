// 跨平台 OS 文件锁：Windows LockFileEx / Unix flock。
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum LockError {
    Timeout,
    Io(String),
}

pub struct FileLock {
    file: File,
    _path: PathBuf,
}

impl FileLock {
    pub fn acquire(path: &Path, timeout: Duration) -> Result<FileLock, LockError> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| LockError::Io(e.to_string()))?;
        let start = Instant::now();
        loop {
            match try_lock(&file) {
                Ok(true) => {
                    return Ok(FileLock { file, _path: path.to_path_buf() });
                }
                Ok(false) => {}
                Err(e) => return Err(LockError::Io(e)),
            }
            if start.elapsed() >= timeout {
                return Err(LockError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn try_acquire(path: &Path) -> Result<Option<FileLock>, LockError> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| LockError::Io(e.to_string()))?;
        match try_lock(&file) {
            Ok(true) => Ok(Some(FileLock { file, _path: path.to_path_buf() })),
            Ok(false) => Ok(None),
            Err(e) => Err(LockError::Io(e)),
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = unlock(&self.file);
    }
}

#[cfg(windows)]
fn try_lock(file: &File) -> Result<bool, String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_LOCK_VIOLATION};
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle() as _,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_LOCK_VIOLATION {
        Ok(false)
    } else {
        Err(format!("LockFileEx failed: {}", err))
    }
}

#[cfg(windows)]
fn unlock(file: &File) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::UnlockFileEx;
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        UnlockFileEx(
            file.as_raw_handle() as _,
            0,
            u32::MAX,
            u32::MAX,
            &mut ov,
        )
    };
    if ok != 0 { Ok(()) } else { Err("UnlockFileEx failed".into()) }
}

#[cfg(unix)]
fn try_lock(file: &File) -> Result<bool, String> {
    use std::os::unix::io::AsRawFd;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        Ok(true)
    } else {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
            Ok(false)
        } else {
            Err(err.to_string())
        }
    }
}

#[cfg(unix)]
fn unlock(file: &File) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
    if rc == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}
