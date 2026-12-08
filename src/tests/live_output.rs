//! src/live_output.rs 的单元测试。文档：docs/202612/20261207-2346_执行中的任务支持实时回显/test-case.md §3.2/§3.3
use super::*;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!(
        "ai-live-ut-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn write_file(dir: &std::path::Path, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.join("stream");
    let mut f = std::fs::File::create(&p).unwrap();
    f.write_all(bytes).unwrap();
    f.flush().unwrap();
    p
}

fn append_file(path: &std::path::Path, bytes: &[u8]) {
    let mut f = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(bytes).unwrap();
    f.flush().unwrap();
}

#[tokio::test]
async fn ut_off_01_first_read() {
    let d = temp_dir();
    let p = write_file(&d, b"abc");
    let c = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert_eq!(c.text, "abc");
    assert_eq!(c.next_offset, 3);
    assert!(!c.has_more);
    assert!(!c.reset);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_off_02_incremental_read() {
    let d = temp_dir();
    let p = write_file(&d, b"abc");
    append_file(&p, b"def");
    let c = read_stream(&p, 3, READ_CAP).await.unwrap();
    assert_eq!(c.text, "def");
    assert_eq!(c.next_offset, 6);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_off_03_no_new_data() {
    let d = temp_dir();
    let p = write_file(&d, b"abc");
    let c = read_stream(&p, 3, READ_CAP).await.unwrap();
    assert_eq!(c.text, "");
    assert_eq!(c.next_offset, 3);
    assert!(!c.has_more);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_off_04_cap_64k_and_continue_without_repeat() {
    let d = temp_dir();
    let body = "x".repeat(100 * 1024);
    let p = write_file(&d, body.as_bytes());
    let c1 = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert_eq!(c1.text.len(), READ_CAP);
    assert!(c1.has_more);
    let c2 = read_stream(&p, c1.next_offset, READ_CAP).await.unwrap();
    assert_eq!(c2.next_offset as usize, body.len());
    assert_eq!(format!("{}{}", c1.text, c2.text), body);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_off_05_offset_out_of_range_resets() {
    let d = temp_dir();
    let p = write_file(&d, b"new");
    let c = read_stream(&p, 99, READ_CAP).await.unwrap();
    assert!(c.reset);
    assert_eq!(c.text, "new");
    assert_eq!(c.next_offset, 3);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_off_06_missing_file_is_empty() {
    let d = temp_dir();
    let c = read_stream(&d.join("nope"), 7, READ_CAP).await.unwrap();
    assert_eq!(c.text, "");
    assert_eq!(c.next_offset, 7);
    assert!(!c.has_more);
    assert!(!c.reset);
    std::fs::remove_dir_all(&d).ok();
}

#[cfg(windows)]
#[tokio::test]
async fn ut_off_07_io_error_is_reported() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = temp_dir();
    let p = write_file(&d, b"locked");
    let _exclusive = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&p)
        .unwrap();
    let err = read_stream(&p, 0, READ_CAP).await.unwrap_err();
    assert!(matches!(err, ReadError::Io(_)));
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_utf8_01_chinese_across_cap_boundary() {
    let d = temp_dir();
    let mut bytes = vec![b'a'; READ_CAP - 1];
    bytes.extend_from_slice("中".as_bytes());
    bytes.push(b'b');
    let p = write_file(&d, &bytes);
    let c1 = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert!(!c1.text.contains('\u{FFFD}'));
    assert_eq!(c1.text.len(), READ_CAP - 1);
    let c2 = read_stream(&p, c1.next_offset, READ_CAP).await.unwrap();
    assert_eq!(c2.text, "中b");
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_utf8_02_emoji_not_split() {
    let d = temp_dir();
    let p = write_file(&d, "😀".as_bytes());
    let c = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert_eq!(c.text, "😀");
    assert_eq!(c.next_offset, 4);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_utf8_03_offset_inside_char_advances() {
    let d = temp_dir();
    let p = write_file(&d, "中a".as_bytes());
    let c = read_stream(&p, 1, READ_CAP).await.unwrap();
    assert_eq!(c.text, "\u{FFFD}a");
    assert_eq!(c.next_offset, 4);
    std::fs::remove_dir_all(&d).ok();
}

#[tokio::test]
async fn ut_utf8_04_trailing_incomplete_not_consumed() {
    let d = temp_dir();
    let full = "中".as_bytes();
    let p = write_file(&d, &full[..2]);
    let c1 = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert_eq!(c1.text, "");
    assert_eq!(c1.next_offset, 0);
    append_file(&p, &full[2..]);
    let c2 = read_stream(&p, 0, READ_CAP).await.unwrap();
    assert_eq!(c2.text, "中");
    assert_eq!(c2.next_offset, 3);
    std::fs::remove_dir_all(&d).ok();
}

/// T6.1 UT-LIVE-30S：真实 executor 执行 30 秒 Python 脚本，500ms 轮询结果目录。
/// 默认忽略，按需运行：
/// `cargo test ut_live_30s -- --ignored --nocapture --test-threads=1`
#[tokio::test]
#[ignore = "long-test: 30s 真实 executor 实时读取重点用例"]
async fn ut_live_30s_streams_grow_during_run() {
    use crate::executor::{self, ExecIds};
    use serde_json::json;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    // 本机系统级 PYTHONHOME 可能指向错误前缀；测试进程内移除，避免污染真实 Python 子进程。
    std::env::remove_var("PYTHONHOME");
    std::env::remove_var("PYTHONPATH");

    let root = temp_dir();
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    executor::set_run_dir(root.clone());

    let run_id = "ut-live-30s".to_string();
    let step_id = "step".to_string();
    let ids_path = ExecIds {
        run_id: &run_id,
        step_id: &step_id,
        activation: 1,
        retry: 1,
    };
    let result_dir = executor::result_dir(&ids_path).unwrap();
    let out_path = result_dir.join("stdout");
    let err_path = result_dir.join("stderr");

    let python = if cfg!(windows) {
        let preferred = PathBuf::from(r"C:\develop\Python312\python.exe");
        if preferred.exists() {
            preferred
        } else {
            PathBuf::from("python")
        }
    } else {
        PathBuf::from("python3")
    };
    let client = json!({
        "type": "python",
        "binaryPath": python.to_string_lossy(),
        "clientEnv": [],
        "outputMode": "",
        "outputJsonPath": ""
    });
    let op = json!({
        "opId": "ut-live-30s",
        "name": "ut-live-30s",
        "version": 1,
        "content": r#"import sys, time
for i in range(1, 31):
    print(f"out-{i}", flush=True)
    print(f"err-{i}", file=sys.stderr, flush=True)
    time.sleep(1)
"#,
        "outputs": []
    });

    let started = Instant::now();
    let handle = tokio::spawn(async move {
        let ids = ExecIds {
            run_id: &run_id,
            step_id: &step_id,
            activation: 1,
            retry: 1,
        };
        executor::execute(&client, &op, &json!({}), &workspace, 60_000, &ids).await
    });

    let mut out_offset = 0u64;
    let mut err_offset = 0u64;
    let mut out_all = String::new();
    let mut err_all = String::new();
    let mut out_first: HashMap<usize, u128> = HashMap::new();
    let mut err_first: HashMap<usize, u128> = HashMap::new();
    let line_is = |text: &str, prefix: &str, i: usize| {
        let want = format!("{prefix}-{i}");
        text.lines()
            .any(|line| line.trim_end_matches('\r') == want.as_str())
    };
    let line_count = |text: &str, prefix: &str, i: usize| {
        let want = format!("{prefix}-{i}");
        text.lines()
            .filter(|line| line.trim_end_matches('\r') == want.as_str())
            .count()
    };
    let mut finished_at: Option<Instant> = None;
    let mut finished_elapsed: Option<Duration> = None;
    let mut seen_before_exit: HashSet<usize> = HashSet::new();

    loop {
        let co = read_stream(&out_path, out_offset, READ_CAP).await.unwrap();
        let ce = read_stream(&err_path, err_offset, READ_CAP).await.unwrap();
        assert!(!co.reset && !ce.reset, "正常执行期间不应触发 reset");
        assert!(
            co.next_offset >= out_offset && ce.next_offset >= err_offset,
            "offset 必须单调递增"
        );
        out_offset = co.next_offset;
        err_offset = ce.next_offset;
        out_all.push_str(&co.text);
        err_all.push_str(&ce.text);

        let now_ms = started.elapsed().as_millis();
        for i in 1..=30 {
            if line_is(&out_all, "out", i) {
                out_first.entry(i).or_insert(now_ms);
            }
            if line_is(&err_all, "err", i) {
                err_first.entry(i).or_insert(now_ms);
            }
        }

        if finished_at.is_none() && handle.is_finished() {
            finished_at = Some(Instant::now());
            finished_elapsed = Some(started.elapsed());
            seen_before_exit = (1..=30)
                .filter(|i| out_first.contains_key(i) && err_first.contains_key(i))
                .collect();
        }
        if finished_at.is_some() && out_first.len() >= 30 && err_first.len() >= 30 {
            break;
        }
        // 进程已退出且再等 2s 仍没有新内容：跳出循环，保留现场给后面的断言/诊断。
        if let Some(fin) = finished_elapsed {
            if started.elapsed() > fin + Duration::from_secs(2)
                && co.text.is_empty()
                && ce.text.is_empty()
            {
                break;
            }
        }
        if started.elapsed() > Duration::from_secs(45) {
            let outcome = handle.await.unwrap();
            panic!(
                "30s 用例超时：out={} err={} finished={} status={} error={:?} dir={}",
                out_first.len(),
                err_first.len(),
                finished_at.is_some(),
                outcome.status,
                outcome.error,
                result_dir.display()
            );
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let outcome = handle.await.unwrap();
    if outcome.status != "success" || out_first.len() < 30 || err_first.len() < 30 {
        eprintln!(
            "executor 诊断：status={} exit={:?} timed_out={} error={:?} result_dir={}",
            outcome.status,
            outcome.exit_code,
            outcome.timed_out,
            outcome.error,
            result_dir.display()
        );
        if let Ok(rd) = std::fs::read_dir(&result_dir) {
            for e in rd.flatten() {
                eprintln!("result file: {}", e.path().display());
            }
        }
    }
    assert_eq!(
        outcome.status, "success",
        "真实执行器状态：{}，error={:?}",
        outcome.status, outcome.error
    );
    assert_eq!(outcome.exit_code, Some(0), "退出码应为 0");

    assert!(
        out_first.contains_key(&1),
        "任务启动后 3s 内 stdout 必须出现首个计数"
    );
    assert!(
        err_first.contains_key(&1),
        "任务启动后 3s 内 stderr 必须出现首个计数"
    );
    assert!(
        out_first[&1] <= 3_000,
        "stdout 首计数在 {}ms 才可见，超过 3s",
        out_first[&1]
    );
    assert!(
        err_first[&1] <= 3_000,
        "stderr 首计数在 {}ms 才可见，超过 3s",
        err_first[&1]
    );

    for i in 1..=30 {
        assert!(out_first.contains_key(&i), "stdout 缺少计数 out-{i}");
        assert!(err_first.contains_key(&i), "stderr 缺少计数 err-{i}");
        let deadline = (i as u128 + 2) * 1_000;
        assert!(
            out_first[&i] <= deadline,
            "out-{i} 在 {}ms 才可见，超过 i+2s",
            out_first[&i]
        );
        assert!(
            err_first[&i] <= deadline,
            "err-{i} 在 {}ms 才可见，超过 i+2s",
            err_first[&i]
        );
    }

    for i in 1..=30 {
        assert_eq!(
            line_count(&out_all, "out", i),
            1,
            "stdout out-{i} 重复或缺失"
        );
        assert_eq!(
            line_count(&err_all, "err", i),
            1,
            "stderr err-{i} 重复或缺失"
        );
    }
    assert!(
        seen_before_exit.len() >= 25,
        "退出前两路都读到的计数不足 25，实际 {}",
        seen_before_exit.len()
    );
    assert_eq!(
        out_offset as usize,
        out_all.len(),
        "stdout 最终 offset 应等于累计字节数"
    );
    assert_eq!(
        err_offset as usize,
        err_all.len(),
        "stderr 最终 offset 应等于累计字节数"
    );

    if out_first.len() < 30 || err_first.len() < 30 || seen_before_exit.len() < 25 {
        eprintln!("计数\tstdout首次可见(ms)\tstderr首次可见(ms)\t退出前两路可见");
        for i in 1..=30 {
            eprintln!(
                "{i}\t{:?}\t{:?}\t{}",
                out_first.get(&i),
                err_first.get(&i),
                seen_before_exit.contains(&i)
            );
        }
    }

    std::fs::remove_dir_all(&root).ok();
}
