// 实时输出增量读取：按字节 offset 读取 stdout/stderr 临时文件。
// 只负责文件读取与 UTF-8 边界处理，不依赖数据库/API。
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

pub const READ_CAP: usize = 64 * 1024;

#[derive(Debug)]
pub struct StreamChunk {
    pub text: String,
    pub next_offset: u64,
    pub has_more: bool,
    pub reset: bool,
}

#[derive(Debug)]
pub enum ReadError {
    Io(std::io::Error),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Io(e) => write!(f, "读取失败: {}", e),
        }
    }
}

impl std::error::Error for ReadError {}

fn empty(offset: u64) -> StreamChunk {
    StreamChunk { text: String::new(), next_offset: offset, has_more: false, reset: false }
}

#[cfg(windows)]
fn open_shared(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_SHARE_DELETE: u32 = 0x0000_0004;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

#[cfg(not(windows))]
fn open_shared(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

/// 校验 offset 是否落在 UTF-8 字符边界；非边界时返回需要跳过的连续 continuation 字节数。
fn leading_continuation_len(buf: &[u8]) -> usize {
    let mut n = 0;
    while n < buf.len() && (buf[n] & 0xC0) == 0x80 {
        n += 1;
    }
    n
}

/// cap 截断后的文本解码：保证不返回半个 UTF-8 字符；offset 落在字符中间时用替换字符并前进。
/// 返回 (text, consumed_bytes)。
fn decode_chunk(buf: &[u8]) -> (String, usize) {
    if buf.is_empty() {
        return (String::new(), 0);
    }
    let lead = leading_continuation_len(buf);
    let mut text = String::new();
    if lead > 0 {
        // offset 落在字符中间：生成一个替换字符，并从下一个字符起始处继续解码。
        text.push('\u{FFFD}');
    }
    if lead >= buf.len() {
        // 整个窗口都是 continuation 字节：只消费这些字节，避免原地死循环。
        return (text, lead);
    }
    let rest = &buf[lead..];
    match std::str::from_utf8(rest) {
        Ok(s) => {
            text.push_str(s);
            (text, buf.len())
        }
        Err(e) => {
            let valid = e.valid_up_to();
            if valid > 0 {
                text.push_str(unsafe { std::str::from_utf8_unchecked(&rest[..valid]) });
            }
            if let Some(bad_len) = e.error_len() {
                // 非法字节：用替换字符吃掉，保证 next_offset 前进。
                text.push('\u{FFFD}');
                (text, lead + valid + bad_len)
            } else {
                // 末尾不完整字符：不消费未完成字节，留给下一轮。
                (text, lead + valid)
            }
        }
    }
}

/// 读取一路增量。文件不存在时返回空 chunk（不视为错误）。
pub async fn read_stream(path: &Path, offset: u64, cap: usize) -> Result<StreamChunk, ReadError> {
    let cap = cap.max(1);
    let mut file = match open_shared(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(empty(offset)),
        Err(e) => return Err(ReadError::Io(e)),
    };
    let len = file.metadata().map_err(ReadError::Io)?.len();
    let reset = offset > len;
    let start = if reset { 0 } else { offset };
    if start >= len {
        return Ok(StreamChunk { text: String::new(), next_offset: start, has_more: false, reset });
    }
    file.seek(SeekFrom::Start(start)).map_err(ReadError::Io)?;
    let want = ((len - start) as usize).min(cap);
    let mut buf = vec![0u8; want];
    let mut got = 0usize;
    while got < want {
        match file.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(ReadError::Io(e)),
        }
    }
    buf.truncate(got);
    let (text, consumed) = decode_chunk(&buf);
    let next_offset = start + consumed as u64;
    // 只有不完整字符、没有任何输出时不要触发立即续读，等待下一轮文件增长。
    let has_more = next_offset < len && !(text.is_empty() && consumed == 0);
    Ok(StreamChunk { text, next_offset, has_more, reset })
}

#[cfg(test)]
#[path = "tests/live_output.rs"]
mod tests;
