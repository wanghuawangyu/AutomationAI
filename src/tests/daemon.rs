//! src/daemon.rs 的单元测试：日志绕接与保留数量。
use super::*;

#[test]
fn ut_daemon_001_rotate_log_zips_and_prunes_oldest() {
    let dir = std::env::temp_dir().join(format!("aa-log-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ai-automation.log");

    // 先造 3 个历史 zip（文件名按时间递增），max_files=2 应删最旧。
    for stamp in ["20260101000000000", "20260102000000000", "20260103000000000"] {
        std::fs::write(dir.join(format!("ai-automation-{}.zip", stamp)), b"old").unwrap();
    }
    std::fs::write(&path, b"current log content").unwrap();
    rotate_log(&path, 2);

    assert!(!path.exists(), "绕接成功后当前日志应被移走");
    let zips: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("ai-automation-") && n.ends_with(".zip"))
        .collect();
    assert_eq!(zips.len(), 2, "只保留最新 2 个 zip");
    assert!(!zips.contains(&"ai-automation-20260101000000000.zip".to_string()));

    let newest = zips.iter().max().unwrap();
    let f = std::fs::File::open(dir.join(newest)).unwrap();
    let mut zip = zip::ZipArchive::new(f).unwrap();
    assert_eq!(zip.len(), 1);
    let mut entry = zip.by_index(0).unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
    assert_eq!(text, "current log content");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ut_daemon_002_open_log_appends_and_creates_parent() {
    let dir = std::env::temp_dir().join(format!("aa-log-open-{}", crate::util::uuid32()));
    let path = dir.join("logs").join("ai-automation.log");
    let mut f = open_log_file(&path).unwrap();
    f.write_all(b"hello\n").unwrap();
    drop(f);
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, "hello\n");
    let _ = std::fs::remove_dir_all(&dir);
}
