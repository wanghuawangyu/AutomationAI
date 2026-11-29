//! src/settings.rs 的单元测试。文档：src/tests/UT-settings.md
//!
//! 覆盖：load 默认值与磁盘覆盖、损坏文件兜底(.bak)、只读项强制重推导、派生 worker 池、
//! update 校验族（只读/未知/枚举/布尔/上限/免检）、reset 回默认、write_back 剥离只读项、
//! settings_json 的 __meta 元数据。每用例独立临时目录（并行安全）。

use super::*;
use std::fs;

fn temp_run_dir(tag: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!(
        "ai-auto-ut-settings-{}-{}-{}",
        std::process::id(),
        tag,
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&p).unwrap();
    p
}

/// UT-settings-001: 全新目录 load → 默认值落盘（不含只读/派生项）
#[test]
fn ut_001_load_fresh_dir_defaults_and_persists() {
    let rd = temp_run_dir("fresh");
    let s = Settings::load(&rd, 1);
    assert_eq!(s.get_num("general.poll_interval_ms"), Some(2000));
    assert_eq!(s.get_num("history.job_queue_running_max"), Some(10));
    let disk = serde_json::from_str::<Value>(&fs::read_to_string(s.path.clone()).unwrap()).unwrap();
    assert!(disk["general"].get("db_path").is_none(), "落盘剥离只读项");
    assert!(
        disk["worker"].get("worker_pool_size").is_none(),
        "落盘剥离派生项"
    );
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-002: 磁盘已有配置 → 覆盖默认（分组合并，缺项补齐）
#[test]
fn ut_002_load_merges_disk_over_defaults() {
    let rd = temp_run_dir("merge");
    fs::write(
        rd.join("ai-automation.json"),
        r#"{"general":{"poll_interval_ms":"3000"},"workflow":{"workflow_max_nodes":"50"}}"#,
    )
    .unwrap();
    let s = Settings::load(&rd, 1);
    assert_eq!(
        s.get_num("general.poll_interval_ms"),
        Some(3000),
        "磁盘覆盖"
    );
    assert_eq!(
        s.get_num("history.job_queue_running_max"),
        Some(10),
        "未覆盖项用默认补齐"
    );
    assert_eq!(s.get_num("workflow.workflow_max_nodes"), Some(50));
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-003: 损坏 JSON → 按默认启动并留 .bak
#[test]
fn ut_003_load_corrupt_file_falls_back_with_bak() {
    let rd = temp_run_dir("corrupt");
    fs::write(rd.join("ai-automation.json"), "{not-json").unwrap();
    let s = Settings::load(&rd, 1);
    assert_eq!(
        s.get_num("general.poll_interval_ms"),
        Some(2000),
        "损坏 → 默认"
    );
    assert!(rd.join("ai-automation.json.bak").exists(), "原文件备份");
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-004: 只读项不信任盘上旧值，强制按 runDir 重推导
#[test]
fn ut_004_load_forces_readonly_keys_from_rundir() {
    let rd = temp_run_dir("readonly");
    fs::write(
        rd.join("ai-automation.json"),
        r#"{"general":{"db_path":"D:\\fake\\db.sqlite","workspace_root":"D:\\fake\\ws"}}"#,
    )
    .unwrap();
    let s = Settings::load(&rd, 1);
    let rd_str = rd.to_string_lossy().replace('/', "\\");
    assert_eq!(
        s.get_str("general.db_path").unwrap(),
        format!("{}\\data\\data.db", rd_str)
    );
    assert_eq!(
        s.get_str("general.workspace_root").unwrap(),
        format!("{}\\workspaces", rd_str)
    );
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-005: derive_worker 派生池 = ceil(running_max × 1.5)
#[test]
fn ut_005_derive_worker_scales_with_running_max() {
    let mut s = Settings {
        value: defaults_json(&PathBuf::from("."), 1),
        path: PathBuf::new(),
        run_dir: PathBuf::new(),
        db_version: 1,
    };
    s.set_only("history.job_queue_running_max", "10".into());
    s.derive_worker();
    assert_eq!(s.get_num("worker.worker_pool_size"), Some(15));
    s.set_only("history.job_queue_running_max", "1".into());
    s.derive_worker();
    assert_eq!(s.get_num("worker.worker_pool_size"), Some(2), "ceil(1.5)=2");
}

/// UT-settings-006: get_str/get_num/get_bool 缺失路径 → None/false
#[test]
fn ut_006_getters_missing_paths() {
    let s = Settings {
        value: defaults_json(&PathBuf::from("."), 1),
        path: PathBuf::new(),
        run_dir: PathBuf::new(),
        db_version: 1,
    };
    assert_eq!(s.get_str("nope.x"), None);
    assert_eq!(s.get_num("general.poll_interval_ms"), Some(2000));
    assert_eq!(s.get_bool("workflow.workflow_auto_layout"), true);
    assert_eq!(s.get_bool("nope.flag"), false);
}

/// UT-settings-007: update 拒绝只读项与未知 key/分组
#[test]
fn ut_007_update_rejects_readonly_and_unknown() {
    let mut s = Settings {
        value: defaults_json(&PathBuf::from("."), 1),
        path: PathBuf::new(),
        run_dir: PathBuf::new(),
        db_version: 1,
    };
    let e = s.update(&json!({"general": {"db_path": "X"}})).unwrap_err();
    assert!(e.contains("只读配置不可修改"), "{}", e);
    let e = s.update(&json!({"nosuch": {"k": "1"}})).unwrap_err();
    assert!(e.contains("未知配置分组"), "{}", e);
    let e = s
        .update(&json!({"general": {"no_such_key": "1"}}))
        .unwrap_err();
    assert!(e.contains("未知配置项"), "{}", e);
}

/// UT-settings-008: update 枚举/布尔/非整数校验
#[test]
fn ut_008_update_rejects_enum_bool_and_non_int() {
    let mut s = Settings {
        value: defaults_json(&PathBuf::from("."), 1),
        path: PathBuf::new(),
        run_dir: PathBuf::new(),
        db_version: 1,
    };
    let e = s
        .update(&json!({"log": {"log_level": "verbose"}}))
        .unwrap_err();
    assert!(e.contains("取值非法"), "{}", e);
    let e = s
        .update(&json!({"workflow": {"workflow_auto_layout": "yes"}}))
        .unwrap_err();
    assert!(e.contains("true/false"), "{}", e);
    let e = s
        .update(&json!({"general": {"poll_interval_ms": "fast"}}))
        .unwrap_err();
    assert!(e.contains("须为整数"), "{}", e);
}

/// UT-settings-009: update 上限拦截；engine.max_loop_multiplier=0 豁免
#[test]
fn ut_009_update_enforces_limits_with_multiplier_zero_exempt() {
    let rd = temp_run_dir("limits");
    let mut s = Settings::load(&rd, 1);
    let e = s
        .update(&json!({"op": {"op_import_max_bytes": "999999999"}}))
        .unwrap_err();
    assert!(e.contains("上限"), "{}", e);
    // multiplier=0（禁用回跳上限派生）为合法豁免值
    s.update(&json!({"engine": {"max_loop_multiplier": "0"}}))
        .unwrap();
    assert_eq!(s.get_num("engine.max_loop_multiplier"), Some(0));
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-010: update 合法 → 内存生效 + 落盘（剥离只读/派生）
#[test]
fn ut_010_update_applies_and_persists_without_readonly() {
    let rd = temp_run_dir("apply");
    let mut s = Settings::load(&rd, 1);
    s.update(&json!({"general": {"poll_interval_ms": "5000"}}))
        .unwrap();
    assert_eq!(s.get_num("general.poll_interval_ms"), Some(5000));
    let disk = serde_json::from_str::<Value>(&fs::read_to_string(s.path.clone()).unwrap()).unwrap();
    assert_eq!(
        disk["general"]["poll_interval_ms"],
        json!("5000"),
        "可配置项落盘"
    );
    assert!(disk["general"].get("db_path").is_none(), "落盘剥离只读项");
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-011: reset 可配置项回默认（含派生重推导），只读项不参与
#[test]
fn ut_011_reset_restores_defaults() {
    let rd = temp_run_dir("reset");
    let mut s = Settings::load(&rd, 1);
    s.update(&json!({"general": {"poll_interval_ms": "9999"}}))
        .unwrap();
    s.reset().unwrap();
    assert_eq!(s.get_num("general.poll_interval_ms"), Some(2000), "回默认");
    assert_eq!(s.get_num("worker.worker_pool_size"), Some(15), "派生重推导");
    assert_eq!(
        s.get_str("general.db_path").unwrap().ends_with("data.db"),
        true,
        "只读项仍按 runDir"
    );
    fs::remove_dir_all(&rd).ok();
}

/// UT-settings-012: settings_json 全 string 值 + __meta（readonly/limits/enums）
#[test]
fn ut_012_settings_json_meta_metadata() {
    let s = Settings {
        value: defaults_json(&PathBuf::from("."), 7),
        path: PathBuf::new(),
        run_dir: PathBuf::new(),
        db_version: 7,
    };
    let v = settings_json(&s);
    assert_eq!(
        v["general"]["poll_interval_ms"],
        json!("2000"),
        "全部 string 值"
    );
    assert_eq!(
        v["__meta"]["readonly"].as_array().unwrap().len(),
        READONLY_KEYS.len()
    );
    assert_eq!(
        v["__meta"]["limits"]["general.poll_interval_ms"],
        json!(60000)
    );
    assert_eq!(
        v["__meta"]["enums"]["log.log_level"],
        json!(["debug", "info", "warn", "error"])
    );
}
