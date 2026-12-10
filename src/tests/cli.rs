//! CLI 纯逻辑单元测试：命令解析、序号判断、分页筛选、快照读写。
use super::snapshot::{self, Kind};
use super::*;
use crate::lock::{FileLock, LockError};
use crate::{fsutil, instance};
use serde_json::json;
use std::time::Duration;

#[test]
fn ut_cli_parse_groups() {
    let cli = Cli::try_parse_from(["ai-automation", "client", "list", "--page-size", "5"]).unwrap();
    assert!(matches!(cli.command, Some(Command::Client(ClientCmd::List(_)))));
    let cli = Cli::try_parse_from([
        "ai-automation", "runs", "terminate", "abc", "--force", "--base-url", "http://x",
    ])
    .unwrap();
    match cli.command {
        Some(Command::Runs(RunsCmd::Terminate(a))) => {
            assert!(a.force);
            assert_eq!(cli.global.base_url.as_deref(), Some("http://x"));
        }
        _ => panic!("命令解析错误"),
    }
}

#[test]
fn ut_cli_rejects_bad_page_size() {
    assert!(Cli::try_parse_from(["ai-automation", "op", "list", "--page-size", "0"]).is_err());
    assert!(Cli::try_parse_from(["ai-automation", "op", "list", "--page-size", "1001"]).is_err());
}

#[test]
fn ut_cli_latest_step_record() {
    let run = json!({
        "steps": [
            {"stepId": "n1", "activationSeq": 1, "retrySeq": 2},
            {"stepId": "n1", "activationSeq": 2, "retrySeq": 1},
            {"stepId": "n2", "activationSeq": 9, "retrySeq": 9}
        ]
    });
    let latest = super::commands::runs::latest_step_record(&run, "n1").unwrap();
    assert_eq!(latest["activationSeq"], 2);
    assert_eq!(latest["retrySeq"], 1);
    assert!(super::commands::runs::latest_step_record(&run, "missing").is_none());

    let single = json!({"steps": [{"stepId": "n3", "activationSeq": "3", "retrySeq": "4"}]});
    let latest = super::commands::runs::latest_step_record(&single, "n3").unwrap();
    assert_eq!(latest["activationSeq"], "3");
}

#[test]
fn ut_cli_command_tree_and_conflicts() {
    for args in [
        vec!["ai-automation", "client", "list"],
        vec!["ai-automation", "client", "import", "C:\\tmp\\a.yaml"],
        vec!["ai-automation", "op", "run", "1", "--client", "2"],
        vec!["ai-automation", "workflow", "run", "1"],
        vec!["ai-automation", "job", "enable", "1"],
        vec!["ai-automation", "runs", "list"],
        vec!["ai-automation", "runs", "get", "1", "--node", "node-1"],
        vec!["ai-automation", "install-service"],
        vec!["ai-automation", "run"],
    ] {
        assert!(Cli::try_parse_from(args).is_ok(), "应可解析");
    }
    assert!(Cli::try_parse_from([
        "ai-automation", "op", "run", "1", "--client", "2", "--inputs", "{}", "--inputs-file", "f"
    ])
    .is_err());
    assert!(Cli::try_parse_from(["ai-automation", "runs", "list", "--page", "0"]).is_err());
    assert!(Cli::try_parse_from(["ai-automation", "runs", "list", "--status", "nope"]).is_err());
}

#[test]
fn ut_cli_snapshot_filter_page_and_corruption() {
    let dir = std::env::temp_dir().join(format!("aa-cli-snap-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let items: Vec<_> = (1..=25)
        .map(|i| json!({"runId": format!("{:032x}", i), "name": format!("run-{}", i)}))
        .collect();
    snapshot::save(&dir, Kind::Runs, "http://127.0.0.1:1", json!({"status":"failed"}), &items, 25, "runId", "name").unwrap();
    assert_eq!(snapshot::resolve_index(&dir, Kind::Runs, "http://127.0.0.1:1", 21).unwrap().name, "run-21");
    assert_eq!(snapshot::resolve_index(&dir, Kind::Runs, "http://127.0.0.1:1", 0).unwrap_err().code, 7);
    assert_eq!(snapshot::resolve_index(&dir, Kind::Runs, "http://127.0.0.1:1", 26).unwrap_err().code, 7);
    std::fs::write(snapshot::snapshot_path(&dir, Kind::Runs), b"{bad").unwrap();
    assert_eq!(snapshot::resolve_index(&dir, Kind::Runs, "http://127.0.0.1:1", 1).unwrap_err().code, 1);
    std::fs::remove_file(snapshot::snapshot_path(&dir, Kind::Runs)).unwrap();
    assert_eq!(snapshot::resolve_index(&dir, Kind::Runs, "http://127.0.0.1:1", 1).unwrap_err().code, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn ut_cli_resolve_run_index_id_and_name_rejected() {
    let dir = std::env::temp_dir().join(format!("aa-run-res-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let id = "0123456789abcdef0123456789abcdef";
    snapshot::save(&dir, Kind::Runs, "http://127.0.0.1:1", json!({}), &[json!({"runId":id,"name":"deploy"})], 1, "runId", "name").unwrap();
    let api = super::http::ApiClient::new("http://127.0.0.1:1").unwrap();
    assert_eq!(super::resolve::resolve_run(&api, &dir, "1").await.unwrap(), id);
    assert_eq!(super::resolve::resolve_run(&api, &dir, id).await.unwrap(), id);
    assert_eq!(super::resolve::resolve_run(&api, &dir, "deploy").await.unwrap_err().code, 2);
    let unknown = "ffffffffffffffffffffffffffffffff";
    assert_eq!(super::resolve::resolve_run(&api, &dir, unknown).await.unwrap(), unknown);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ut_cli_index_and_id_detection() {
    assert_eq!(snapshot::is_index("12"), Some(12));
    assert_eq!(snapshot::is_index("0"), Some(0));
    assert_eq!(snapshot::is_index("123456789012"), Some(123456789012));
    assert_eq!(snapshot::is_index("12345678901234567890123456789012"), None);
    assert_eq!(snapshot::is_index("abc"), None);
    assert!(snapshot::is_id("0123456789abcdef0123456789abcdef"));
    assert!(!snapshot::is_id("0123456789abcdef"));
}

#[test]
fn ut_cli_page() {
    let items = vec![
        json!({"name":"Alpha","description":"first"}),
        json!({"name":"beta","description":"ALPHA"}),
        json!({"name":"gamma","description":""}),
    ];
    let page = page_items(items, 2, 1);
    assert_eq!(page.len(), 1);
    assert_eq!(page[0]["name"], "beta");
}

#[test]
fn ut_cli_snapshot_roundtrip_and_base_mismatch() {
    let dir = std::env::temp_dir().join(format!("aa-cli-ut-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let items = vec![
        json!({"clientId":"a","name":"A"}),
        json!({"clientId":"b","name":"B"}),
    ];
    snapshot::save(&dir, Kind::Client, "http://127.0.0.1:1", json!({"keyword":"x"}), &items, 2, "clientId", "name").unwrap();
    let item = snapshot::resolve_index(&dir, Kind::Client, "http://127.0.0.1:1", 2).unwrap();
    assert_eq!(item.id, "b");
    let err = snapshot::resolve_index(&dir, Kind::Client, "http://127.0.0.1:2", 1).unwrap_err();
    assert_eq!(err.code, 8);
    let err = snapshot::resolve_index(&dir, Kind::Client, "http://127.0.0.1:1", 3).unwrap_err();
    assert_eq!(err.code, 7);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ut_cli_file_lock_is_exclusive_and_released() {
    let dir = std::env::temp_dir().join(format!("aa-lock-ut-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.lock");
    let first = FileLock::try_acquire(&path).unwrap();
    assert!(first.is_some());
    assert!(FileLock::try_acquire(&path).unwrap().is_none());
    match FileLock::acquire(&path, Duration::from_millis(150)) {
        Err(LockError::Timeout) => {}
        _ => panic!("同一路径第二次加锁应超时"),
    }
    drop(first);
    drop(FileLock::try_acquire(&path).unwrap().expect("释放后应可再次加锁"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ut_cli_error_codes_and_render() {
    assert_eq!(CliError::usage("x").code, 2);
    assert_eq!(CliError::general("x").code, 1);
    assert_eq!(CliError::no_daemon("x").code, 3);
    assert_eq!(CliError::wait_failed("x").code, 4);
    assert_eq!(CliError::start_failed("x").code, 5);
    assert_eq!(CliError::service_failed("x").code, 6);
    assert_eq!(CliError::not_found("x").code, 7);
    assert_eq!(CliError::validation("x").code, 8);
    assert_eq!(CliError::snapshot_missing("x").code, 2);
    assert!(CliError::validation("名称冲突").render().contains("错误 [VALIDATION_ERROR]"));
    let custom = CliError::new(8, "X_CODE", "Y");
    assert_eq!(custom.kind, "X_CODE");
    assert!(custom.render().contains("[X_CODE]"));
}

#[test]
fn ut_cli_output_helpers() {
    use super::output::{b, fmt_duration, fmt_time, num, s};
    assert_eq!(s(&json!({"x": null}), "x"), "-");
    assert_eq!(s(&json!({"x": ""}), "x"), "-");
    assert_eq!(s(&json!({"x": "值"}), "x"), "值");
    assert_eq!(b(&json!({"x": true}), "x"), "是");
    assert_eq!(num(&json!({"x": "12"}), "x"), 12);
    assert_eq!(fmt_time(0), "-");
    assert_eq!(fmt_duration(500), "500ms");
    assert_eq!(fmt_duration(1500), "1.5s");
    assert_eq!(fmt_duration(65_000), "1m5s");
    assert_eq!(fmt_duration(-1), "-");
}

#[test]
fn ut_cli_write_atomic_and_instance_read() {
    let dir = std::env::temp_dir().join(format!("aa-fs-ut-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.bin");
    fsutil::write_atomic(&file, b"one").unwrap();
    fsutil::write_atomic(&file, b"two").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"two");
    assert!(fsutil::is_absolute_path(file.to_str().unwrap()));

    let info = instance::DaemonInfo {
        pid: 123,
        host: "0.0.0.0".into(),
        port: 7878,
        started_at_ms: 1,
        version: "0.1.0".into(),
    };
    assert_eq!(info.base_url(), "http://127.0.0.1:7878");
    instance::write_daemon_info(&dir, &info).unwrap();
    assert_eq!(instance::read_daemon_info(&dir).unwrap().unwrap().port, 7878);

    std::fs::write(instance::daemon_json_path(&dir), b"{broken").unwrap();
    assert!(instance::read_daemon_info(&dir).unwrap().is_none());
    instance::remove_daemon_info(&dir);
    assert!(instance::read_daemon_info(&dir).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn ut_cli_resolve_index_and_id() {
    let dir = std::env::temp_dir().join(format!("aa-resolve-ut-{}", crate::util::uuid32()));
    std::fs::create_dir_all(&dir).unwrap();
    snapshot::save(
        &dir,
        Kind::Client,
        "http://127.0.0.1:1",
        json!({}),
        &[json!({"clientId":"a","name":"A"})],
        1,
        "clientId",
        "name",
    )
    .unwrap();
    let api = super::http::ApiClient::new("http://127.0.0.1:1").unwrap();
    let id = super::resolve::resolve_entity(&api, &dir, Kind::Client, "/api/clients", "clientId", "name", "1")
        .await
        .unwrap();
    assert_eq!(id, "a");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn ut_cli_http_connection_error_maps_3() {
    let api = super::http::ApiClient::new("http://127.0.0.1:1").unwrap();
    let err = api.get("/api/system/version").await.unwrap_err();
    assert_eq!(err.code, 3);
}
