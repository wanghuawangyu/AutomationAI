//! src/engine.rs 的单元测试。文档：src/tests/UT-engine.md
//!
//! 覆盖纯函数层：cron 归一化与 crate 校验（normalize_cron/validate_cron）、DAG 边分组
//! （group_edges）与收敛判定（end_reached_for）、重试退避（retry_backoff）。异步引擎主流程
//! （drive_wf/drive_op）不在此测——由 tests/ui/ 集成用例覆盖（test_x5 系列）。

use super::*;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;

const SCHEMA: &str = include_str!("../../resource/schema.sql");

fn test_app() -> App {
    let db = r2d2::Pool::builder()
        .max_size(1)
        .build(r2d2_sqlite::SqliteConnectionManager::memory())
        .unwrap();
    {
        let conn = db.get().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO ops(op_id,name,type,content,workspace,version,created_at_ms,updated_at_ms)
             VALUES('op1','OP1','bash','echo hi','ws',1,'1','1')", []).unwrap();
    }
    App {
        db,
        settings: Mutex::new(crate::settings::Settings {
            value: json!({}), path: PathBuf::new(), run_dir: PathBuf::new(), db_version: 1,
        }),
        run_dir: PathBuf::new(),
        static_dir: PathBuf::new(),
        live: Mutex::new(HashMap::new()),
        force_inflight: tokio::sync::Mutex::new(HashSet::new()),
        runner_notify: std::sync::Arc::new(tokio::sync::Notify::new()),
        runner_active: Mutex::new(std::collections::HashSet::new()),
        worker_sem: std::sync::Arc::new(tokio::sync::Semaphore::new(64)),
        started_at: 1,
        shutdown: tokio::sync::watch::channel(false).0,
    }
}

/// UT-ENG-015：调度器上限按 jobId 稳定截断，limit=0 时全部不注册
#[test]
fn ut_015_scheduler_cap_is_stable_and_counts_skipped() {
    let mut desired = HashMap::new();
    for id in ["c", "a", "b"] {
        desired.insert(id.to_string(), ("* * * * * *".to_string(), "* * * * * *".to_string()));
    }
    let (kept, over) = cap_desired(desired.clone(), 2);
    assert_eq!(over, 1);
    assert_eq!(kept.keys().cloned().collect::<Vec<_>>().len(), 2);
    assert!(kept.contains_key("a") && kept.contains_key("b"));
    let (none, over0) = cap_desired(desired, 0);
    assert!(none.is_empty());
    assert_eq!(over0, 3);
}

#[test]
fn ut_013_create_run_for_job_writes_job_name_snapshot() {    let app = test_app();
    let job = json!({"jobId":"j1","name":"Job 快照","version":3,
        "target":{"kind":"op","opId":"op1","clientId":null},"inputs":{},"workspace":"ws"});
    let run_id = create_run_for_job(&app, &job, "manual").unwrap();
    let run = crate::repo::run_by_id(&app.db.get().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobKind"], "persistent");
    assert_eq!(run["jobName"], "Job 快照");
}

#[test]
fn ut_014_create_virtual_run_uses_target_name_for_direct_runs() {
    let app = test_app();
    let op = json!({"opId":"op1","name":"OP1","version":1});
    let run_id = create_virtual_run(&app, "op", &op, &json!({}), "ws", None, "single_op").unwrap();
    let run = crate::repo::run_by_id(&app.db.get().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobKind"], "virtual");
    assert_eq!(run["jobName"], "OP1");

    let wf = json!({"workflowId":"wf1","name":"WF1","version":1});
    let run_id = create_virtual_run(&app, "workflow", &wf, &json!({}), "ws", None, "single_workflow").unwrap();
    let run = crate::repo::run_by_id(&app.db.get().unwrap(), &run_id).unwrap();
    assert_eq!(run["jobName"], "WF1");

    // Job 已删除后的 rerun/retry 仍保持空快照
    let run_id = create_virtual_run(&app, "workflow", &wf, &json!({}), "ws", None, "retry").unwrap();
    let run = crate::repo::run_by_id(&app.db.get().unwrap(), &run_id).unwrap();
    assert!(run["jobName"].is_null(), "Job 删除后的虚拟重跑不应冒用对象名");
}

/// begin_force 只占位；arm_force 先 pending 再 cancel；end_force 不清 pending
#[tokio::test]
async fn ut_ft_force_01_state_machine() {
    let app = test_app();
    assert!(app.begin_force("r1").await);
    assert!(!app.begin_force("r1").await);
    assert!(!app.force_pending("r1"));
    app.end_force("r1").await;
    assert!(app.begin_force("r1").await);
    app.arm_force("r1");
    let live = app.live_of("r1");
    assert!(app.force_pending("r1"));
    assert!(live.cancel.load(Ordering::SeqCst));
    assert_eq!(*live.reason.lock().unwrap(), Some("force"));
    app.end_force("r1").await;
    assert!(app.force_pending("r1"), "end_force 不得清除 pending");
}

/// engine_finalize 在 force_pending 时放弃写入终态
#[tokio::test]
async fn ut_ft_force_02_finalize_is_suppressed() {
    let app = test_app();
    let op = json!({"opId":"op1","name":"OP1","version":1});
    let run_id = create_virtual_run(&app, "op", &op, &json!({}), "ws", None, "single_op").unwrap();
    let live = app.live_of(&run_id);
    app.arm_force(&run_id);
    let n = engine_finalize(&app, &live, &run_id, "success", None, None, None).await;
    assert_eq!(n, 0);
    let run = crate::repo::run_by_id(&app.db.get().unwrap(), &run_id).unwrap();
    assert_eq!(run["status"], "waiting");
}

// ---------- cron normalize / validate（tokio-cron-scheduler） ----------

/// 标准 5 字段补秒位；6 字段原样保留；字段数非法报错
#[test]
fn ut_001_normalize_cron_field_count() {
    assert_eq!(normalize_cron("7 16 * * *").unwrap(), "0 7 16 * * *");
    assert_eq!(normalize_cron("0 7 16 * * *").unwrap(), "0 7 16 * * *");
    assert!(normalize_cron("* * * *").is_err(), "4 字段非法");
    assert!(normalize_cron("* * * * * * * *").is_err(), "8 字段非法");
}

/// 使用 crate 解析标准 cron：步进、范围、列表、英文月份/星期
#[test]
fn ut_002_validate_standard_cron_forms() {
    for cron in [
        "* * * * *",
        "*/5 9-18 * * 1-5",
        "0 9 * JAN MON-FRI",
        "0 7 16 * * *",
    ] {
        assert!(validate_cron(cron).is_ok(), "应接受标准表达式: {cron}");
    }
    assert!(validate_cron("not a cron").is_err());
}

/// 校验通过后，crate 计算出的下一次触发仍落在本机时区的指定小时
#[test]
fn ut_003_validate_cron_uses_local_timezone() {
    use chrono::{Local, TimeZone, Timelike, Utc};

    let mut job = Job::new_async_tz("0 0 4 * * *", Local, |_, _| Box::pin(async {})).unwrap();
    let data = job.job_data().unwrap();
    let next = Utc
        .timestamp_opt(data.next_tick as i64, 0)
        .unwrap()
        .with_timezone(&Local);
    assert_eq!(next.hour(), 4, "cron 必须按本机时区计算（而不是 UTC）");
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

/// waiting 上限在 DB 锁内检查：达到上限后创建返回 None，不产生第二条 waiting
#[test]
fn ut_016_waiting_max_is_enforced_atomically() {
    let app = test_app();
    app.settings.lock().unwrap().value = json!({"history":{"job_queue_waiting_max":"1"}});
    let op = json!({"opId":"op1","name":"OP1","version":1,"workspace":"ws","type":"bash"});
    let first = create_virtual_run(&app, "op", &op, &json!({}), "ws", None, "single_op");
    assert!(first.is_some());
    let second = create_virtual_run(&app, "op", &op, &json!({}), "ws", None, "single_op");
    assert!(second.is_none(), "waiting 已达上限应拒绝创建");
    let waiting: i64 = app.db.get().unwrap()
        .query_row("SELECT COUNT(*) FROM job_runs WHERE status='waiting'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(waiting, 1);
}
