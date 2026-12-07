//! src/engine.rs 的单元测试。文档：src/tests/UT-engine.md
//!
//! 覆盖纯函数层：cron 表达式匹配（cron_matches/field_match）、UTC/本机时区日历分量（split_utc/
//! split_local/civil_from_days）、DAG 边分组（group_edges）与收敛判定（end_reached_for）、重试退避
//! （retry_backoff）。异步引擎主流程（drive_wf/drive_op）不在此测——由 tests/ui/ 集成
//! 用例覆盖（test_x5 系列）。

use super::*;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;

const SCHEMA: &str = include_str!("../../resource/schema.sql");

fn test_app() -> App {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute(
        "INSERT INTO ops(op_id,name,type,content,workspace,version,created_at_ms,updated_at_ms)
         VALUES('op1','OP1','bash','echo hi','ws',1,'1','1')", []).unwrap();
    App {
        db: Mutex::new(conn),
        settings: Mutex::new(crate::settings::Settings {
            value: json!({}), path: PathBuf::new(), run_dir: PathBuf::new(), db_version: 1,
        }),
        run_dir: PathBuf::new(),
        static_dir: PathBuf::new(),
        live: Mutex::new(HashMap::new()),
        started_at: 1,
        fired: Mutex::new(HashSet::new()),
    }
}

#[test]
fn ut_013_create_run_for_job_writes_job_name_snapshot() {
    let app = test_app();
    let job = json!({"jobId":"j1","name":"Job 快照","version":3,
        "target":{"kind":"op","opId":"op1","clientId":null},"inputs":{},"workspace":"ws"});
    let run_id = create_run_for_job(&app, &job, "manual").unwrap();
    let run = crate::repo::run_by_id(&app.db.lock().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobKind"], "persistent");
    assert_eq!(run["jobName"], "Job 快照");
}

#[test]
fn ut_014_create_virtual_run_uses_target_name_for_direct_runs() {
    let app = test_app();
    let op = json!({"opId":"op1","name":"OP1","version":1});
    let run_id = create_virtual_run(&app, "op", &op, &json!({}), "ws", None, "single_op").unwrap();
    let run = crate::repo::run_by_id(&app.db.lock().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobKind"], "virtual");
    assert_eq!(run["jobName"], "OP1");

    let wf = json!({"workflowId":"wf1","name":"WF1","version":1});
    let run_id = create_virtual_run(&app, "workflow", &wf, &json!({}), "ws", None, "single_workflow").unwrap();
    let run = crate::repo::run_by_id(&app.db.lock().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobName"], "WF1");

    // Job 已删除后的 rerun/retry 仍保持空快照
    let run_id = create_virtual_run(&app, "workflow", &wf, &json!({}), "ws", None, "retry").unwrap();
    let run = crate::repo::run_by_id(&app.db.lock().unwrap(), &run_id).unwrap();
    assert!(run["jobName"].is_null(), "Job 删除后的虚拟重跑不应冒用对象名");
}

// ---------- cron_matches / split_local ----------

/// 通配表达式对任意时刻均命中；字段数不是 5 时直接返回 false，正常路径与边界
#[test]
fn ut_001_cron_matches_every_minute_and_field_count() {
    let now = crate::util::now_ms();
    assert!(cron_matches("* * * * *", now), "每分钟触发");
    assert!(!cron_matches("*/2 * * *", now), "4 字段非法 → false");
    assert!(!cron_matches("* * * * * *", now), "6 字段非法 → false");
}

/// 指定分钟、未命中分钟、步进与范围四种形态按字段判定，正常路径
#[test]
fn ut_002_cron_matches_specific_minute() {
    let at = 1_767_225_900_000i64; // 2026-01-01 00:05:00 UTC
    assert!(cron_matches("5 * * * *", at), "第 5 分钟命中");
    assert!(!cron_matches("6 * * * *", at), "第 6 分钟不命中");
    assert!(cron_matches("*/5 * * * *", at), "步进 5 → 5 命中");
    assert!(cron_matches("0-10 * * * *", at), "范围 0-10 → 5 命中");
}

/// 已知时刻拆分为分/时/日/月/星期分量（UTC，0=周日），边界
#[test]
fn ut_003_split_utc_known_instant_components() {
    let (min, hour, d, mo, dow) = split_utc(1_767_225_900_000i64);
    assert_eq!(
        (min, hour, d, mo, dow),
        (5, 0, 1, 1, 4),
        "2026-01-01 周四 → dow=4"
    );
}

/// Windows 下 split_local 必须返回本机时区分量，而不是 UTC；用系统 API 对照固定时刻
#[cfg(windows)]
#[test]
fn ut_003b_split_local_matches_windows_local_time() {
    use crate::engine::{SystemTimeToTzSpecificLocalTime, WinSystemTime};

    // 2026-01-01 00:05:00 UTC
    let at = 1_767_225_900_000i64;
    let utc = WinSystemTime {
        w_year: 2026,
        w_month: 1,
        w_day_of_week: 0,
        w_day: 1,
        w_hour: 0,
        w_minute: 5,
        w_second: 0,
        w_milliseconds: 0,
    };
    let mut local: WinSystemTime = unsafe { std::mem::zeroed() };
    let ok = unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) };
    assert!(ok != 0, "SystemTimeToTzSpecificLocalTime 失败");

    let (min, hour, d, mo, _) = split_local(at);
    assert_eq!(
        (min, hour, d, mo),
        (
            local.w_minute as i64,
            local.w_hour as i64,
            local.w_day as i64,
            local.w_month as i64,
        ),
        "cron 必须按本机时区计算"
    );
}

/// cron_matches 必须使用本机时区分量，而不是 UTC
#[test]
fn ut_003c_cron_matches_uses_local_time() {
    let at = 1_767_225_900_000i64;
    let (min, hour, _, _, _) = split_local(at);
    assert!(
        cron_matches(&format!("{} {} * * *", min, hour), at),
        "cron 表达式应命中本机时区的时分"
    );
}

// ---------- civil_from_days ----------

/// 纪元起点、闰年 2 月 29 日、普通年份的日历日换算，边界
#[test]
fn ut_004_civil_from_days_epoch_leap_and_normal() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29), "闰年 2 月 29");
    assert_eq!(civil_from_days(20_454), (2026, 1, 1));
}

// ---------- field_match ----------

/// `*`、精确值、范围、步进、组合列表、非法值的匹配口径，正常路径与边界
#[test]
fn ut_005_field_match_forms() {
    assert!(field_match("*", 59));
    assert!(field_match("30", 30) && !field_match("30", 31));
    assert!(field_match("10-20", 15) && field_match("10-20", 10) && !field_match("10-20", 21));
    assert!(field_match("*/15", 45) && !field_match("*/15", 10));
    assert!(!field_match("*/0", 0), "步进 0 非法 → false（n>0 守卫）");
    assert!(field_match("0,30", 30) && !field_match("0,30", 31));
    assert!(!field_match("abc", 0), "非数字 → false");
}

/// 组合表达式 `5,10-20,*/30` 中范围分支与步进分支的命中、全不命中，边界
#[test]
fn ut_006_field_match_combined_branches() {
    assert!(field_match("5,10-20,*/30", 15), "范围分支命中");
    assert!(field_match("5,10-20,*/30", 60), "步进分支命中");
    assert!(!field_match("5,10-20,*/30", 22), "全部未命中");
}

// ---------- group_edges ----------

/// 按目标节点与按源节点两种分组键；缺省 `condition` 补 `on_success`，正常路径
#[test]
fn ut_007_group_edges_groups_by_target_or_source() {
    let edges = json!([
        {"from": "a", "to": "end", "condition": "on_success"},
        {"from": "a", "to": "b"}
    ]);
    let edges: Vec<Value> = edges.as_array().unwrap().clone();
    let by_t = group_edges(&edges, true);
    assert_eq!(by_t["end"].len(), 1);
    assert_eq!(
        by_t["b"][0],
        ("a".to_string(), "b".to_string(), "on_success".to_string()),
        "缺 condition 默认 on_success"
    );
    let by_s = group_edges(&edges, false);
    assert_eq!(by_s["a"].len(), 2);
}

/// 空边集返回空分组且不 panic，边界
#[test]
fn ut_008_group_edges_empty() {
    assert!(group_edges(&[], true).is_empty());
}

// ---------- end_reached_for ----------

fn tup(f: &str, t: &str) -> (String, String, String) {
    (f.to_string(), t.to_string(), "on_success".to_string())
}

/// End 收敛判定要求入边已决定且至少一条 activated；空入边恒 false，状态/不变量
#[test]
fn ut_009_end_reached_for_decision_and_activation() {
    let end_in = vec![tup("a", "end")];
    let mut st: HashMap<String, &'static str> = HashMap::new();
    assert!(!end_reached_for(&end_in, &st), "未决定 → false");
    st.insert("a>end".into(), "dropped");
    assert!(!end_reached_for(&end_in, &st), "已决定但 dropped → false");
    st.insert("a>end".into(), "activated");
    assert!(end_reached_for(&end_in, &st));
    assert!(!end_reached_for(&[], &st), "空入边 → false");
}

/// 双入边 AND 语义，必须全部决定且至少一条 activated，状态/不变量
#[test]
fn ut_010_end_reached_for_requires_all_decided() {
    let end_in = vec![tup("a", "end"), tup("b", "end")];
    let mut st: HashMap<String, &'static str> = HashMap::new();
    st.insert("a>end".into(), "activated");
    assert!(!end_reached_for(&end_in, &st), "b 未决定");
    st.insert("b>end".into(), "dropped");
    assert!(end_reached_for(&end_in, &st), "全决定 + ≥1 activated");
}

// ---------- retry_backoff ----------

/// constant / linear / exponential 三种退避模式的返回值，正常路径
#[test]
fn ut_011_retry_backoff_modes() {
    let r = json!({"interval": 500, "backoff": "constant"});
    assert_eq!(retry_backoff(&r, 1), 500);
    assert_eq!(retry_backoff(&r, 3), 500, "constant 不随次数增长");
    let lin = json!({"interval": 500, "backoff": "linear"});
    assert_eq!(retry_backoff(&lin, 3), 1500);
    let exp = json!({"interval": 500, "backoff": "exponential"});
    assert_eq!(retry_backoff(&exp, 1), 500);
    assert_eq!(retry_backoff(&exp, 3), 2000, "500 × 2^2");
}

/// 缺省 interval 取 500、attempts < 1 钳制为 1、指数退避封顶 2¹⁰，边界
#[test]
fn ut_012_retry_backoff_defaults_and_caps() {
    let exp = json!({"backoff": "exponential"});
    assert_eq!(
        retry_backoff(&exp, 0),
        500,
        "attempts 钳制 ≥1 且缺省 interval=500"
    );
    let big = retry_backoff(&exp, 99);
    assert_eq!(big, 500 * 1024, "指数封顶 2^10");
    let lin = json!({"backoff": "linear"});
    assert_eq!(retry_backoff(&lin, 0), 500, "linear attempts 钳制 ≥1");
}
