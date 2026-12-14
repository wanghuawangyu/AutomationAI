//! src/repo/run.rs 的单元测试。文档：src/tests/repo/UT-run.md
use super::*;
use crate::repo::{ensure_column, SortDirection};
use serde_json::json;
use std::collections::HashMap;

fn run_db(status: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, status TEXT, started_at_ms TEXT, updated_at_ms TEXT, terminated_by TEXT, timeout_step_id TEXT, timeout_op_name TEXT, finished_at_ms TEXT, duration_ms INTEGER, retry_from_step_ids TEXT NOT NULL DEFAULT '[]', cancel_mode TEXT, created_at_ms TEXT);
         CREATE TABLE step_records(record_id TEXT PRIMARY KEY, run_id TEXT, status TEXT, started_at_ms TEXT, created_at_ms TEXT, cancel_requested INTEGER NOT NULL DEFAULT 0, raw_output TEXT, error TEXT, finished_at_ms TEXT, duration_ms INTEGER, timed_out INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE run_retry_anchors(run_id TEXT, step_id TEXT, op_id TEXT, op_version INTEGER, op_name TEXT, status TEXT, reason TEXT, synthetic INTEGER, activation_seq INTEGER, retry_seq INTEGER, sort_order INTEGER, created_at_ms TEXT, PRIMARY KEY(run_id,step_id));
         INSERT INTO job_runs(run_id, status) VALUES('r1', '{}');
         INSERT INTO step_records(record_id, run_id, status) VALUES('s1', 'r1', 'waiting');",
        status.replace('\'', "''")
    )).unwrap();
    conn
}

/// flip waiting→running + started_at，正常路径
#[test]
fn ut_001_flip_run_running_moves_waiting_to_running_with_started_at() {
    let conn = run_db("waiting");
    flip_run_running(&conn, "r1", "1000");
    let (st, started): (String, String) = conn
        .query_row(
            "SELECT status, started_at_ms FROM job_runs WHERE run_id='r1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(st, "running");
    assert_eq!(started, "1000", "started_at_ms 应由翻转点写入");
}

/// 二次翻转不重写 started_at，状态/不变量
#[test]
fn ut_002_flip_run_running_is_idempotent_for_running() {
    let conn = run_db("waiting");
    flip_run_running(&conn, "r1", "1000");
    flip_run_running(&conn, "r1", "2000");
    let started: String = conn
        .query_row(
            "SELECT started_at_ms FROM job_runs WHERE run_id='r1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        started, "1000",
        "已 running 的 run 不得被二次翻转改写 started_at_ms"
    );
}

/// 终态/terminating 不被覆盖，异常（竞态防护）
#[test]
fn ut_003_flip_run_running_never_overrides_terminal_or_terminating() {
    for st in ["cancelled", "failed", "timeout", "success", "terminating"] {
        let conn = run_db(st);
        flip_run_running(&conn, "r1", "1000");
        let cur: String = conn
            .query_row("SELECT status FROM job_runs WHERE run_id='r1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cur, st, "状态 {} 不得被翻转覆盖", st);
    }
}

/// flip→finalize 收敛链路，状态/不变量
#[test]
fn ut_004_flip_run_running_then_finalize_yields_cancelled() {
    let conn = run_db("waiting");
    flip_run_running(&conn, "r1", "1000");
    let _ = finalize_run(&conn, "r1", "cancelled", Some("cancelled"), None, None, Some("graceful"), &[]);
    let st: String = conn
        .query_row("SELECT status FROM job_runs WHERE run_id='r1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(st, "cancelled");
    let step: String = conn
        .query_row(
            "SELECT status FROM step_records WHERE record_id='s1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(step, "cancelled");
}

fn output_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY);
         CREATE TABLE step_records(
            record_id TEXT PRIMARY KEY, run_id TEXT, step_id TEXT,
            activation_seq INTEGER, retry_seq INTEGER, status TEXT
         );
         INSERT INTO job_runs(run_id) VALUES('r1');
         INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,status)
            VALUES('s1','r1','n1',1,1,'success');
         INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,status)
            VALUES('s2','r1','n1',2,1,'running');
         INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,status)
            VALUES('s3','r1','n1',2,2,'waiting');",
    ).unwrap();
    conn
}

/// UT-REC-01：不传三元组取最新 (activation,retry) 记录，正常路径
#[test]
fn ut_rec_01_latest_record_without_triplet() {
    let conn = output_db();
    let v = step_record_for_output(&conn, "r1", "n1", None, None).unwrap();
    assert_eq!(v["recordId"], "s3");
    assert_eq!(v["activationSeq"], 2);
    assert_eq!(v["retrySeq"], 2);
}

/// UT-REC-02：完整三元组精确命中，正常路径
#[test]
fn ut_rec_02_exact_triplet() {
    let conn = output_db();
    let v = step_record_for_output(&conn, "r1", "n1", Some(2), Some(1)).unwrap();
    assert_eq!(v["recordId"], "s2");
    assert!(step_record_for_output(&conn, "r1", "n1", Some(3), Some(1)).is_none());
}

/// run_exists 只判定 Run 是否存在，正常路径
#[test]
fn ut_rec_run_exists() {
    let conn = output_db();
    assert!(run_exists(&conn, "r1"));
    assert!(!run_exists(&conn, "nope"));
}

fn flow_db(run_status: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../../resource/schema.sql")).unwrap();
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms)
         VALUES('r1','j1','virtual','single_op','op','op1',1,'OP1','OP1','{}','ws',?1,'1000','1000')",
        rusqlite::params![run_status],
    ).unwrap();
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,source,status,created_at_ms,started_at_ms)
         VALUES('s1','r1','n1',1,1,'op1',1,'OP1','step','waiting','1000',NULL)",
        [],
    ).unwrap();
    conn
}

/// start_step 条件启动：正常 waiting→running，并翻转 Run
#[test]
fn ut_ft_start_step_01_moves_waiting_to_running() {
    let conn = flow_db("waiting");
    assert!(start_step(&conn, "s1", "r1", 2000));
    let (ss, rs): (String, String) = conn.query_row(
        "SELECT s.status, r.status FROM step_records s JOIN job_runs r ON r.run_id=s.run_id WHERE s.record_id='s1'",
        [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((ss.as_str(), rs.as_str()), ("running", "running"));
}

/// start_step 对 terminating Run / 非 waiting step 返回 false 并回滚
#[test]
fn ut_ft_start_step_02_rejects_inactive_run_or_step() {
    let conn = flow_db("terminating");
    assert!(!start_step(&conn, "s1", "r1", 2000));
    let (ss, rs): (String, String) = conn.query_row(
        "SELECT s.status, r.status FROM step_records s JOIN job_runs r ON r.run_id=s.run_id WHERE s.record_id='s1'",
        [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((ss.as_str(), rs.as_str()), ("waiting", "terminating"));
}

/// finish_step 只允许 running→终态，已取消的 step 不被迟到结果覆盖
#[test]
fn ut_ft_finish_step_01_conditional_terminal_write() {
    let conn = flow_db("running");
    conn.execute("UPDATE step_records SET status='cancelled' WHERE record_id='s1'", []).unwrap();
    let n = finish_step(&conn, "s1", "success", &json!({}), "ok", Some(0), None, false, 1000, 1);
    assert_eq!(n, 0);
    let st: String = conn.query_row("SELECT status FROM step_records WHERE record_id='s1'", [], |r| r.get(0)).unwrap();
    assert_eq!(st, "cancelled");
}

/// insert_step_if_run_active：active 才插入并翻转，终态 Run 不再插入
#[test]
fn ut_ft_insert_step_if_active_01_gate() {
    let conn = flow_db("waiting");
    let op = json!({"opId":"op1","name":"OP1","version":1,"content":"echo","timeoutSeconds":60});
    let rid = insert_step_if_run_active(&conn, "r1", "n2", 1, 1, &op, None, None, "step",
        &json!({}), "ws", "waiting", "1000").unwrap();
    assert!(!rid.is_empty());
    let rs: String = conn.query_row("SELECT status FROM job_runs WHERE run_id='r1'", [], |r| r.get(0)).unwrap();
    assert_eq!(rs, "running");

    let conn2 = flow_db("cancelled");
    let rid2 = insert_step_if_run_active(&conn2, "r1", "n2", 1, 1, &op, None, None, "step",
        &json!({}), "ws", "waiting", "1000");
    assert!(rid2.is_none());
    let cnt: i64 = conn2.query_row("SELECT COUNT(*) FROM step_records WHERE run_id='r1' AND step_id='n2'", [], |r| r.get(0)).unwrap();
    assert_eq!(cnt, 0);
}

/// cancel_run_immediately：running step 写指定 error，waiting step 不写 error，Run 收敛 cancelled
#[test]
fn ut_ft_cancel_run_01_cancels_steps_and_run() {
    let conn = flow_db("running");
    conn.execute("UPDATE job_runs SET started_at_ms='1000' WHERE run_id='r1'", []).unwrap();
    conn.execute("UPDATE step_records SET status='running', started_at_ms='1000' WHERE record_id='s1'", []).unwrap();
    conn.execute("INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,source,status,created_at_ms)
                  VALUES('s2','r1','n2',1,1,'op1',1,'OP1','step','waiting','1000')", []).unwrap();
    assert!(cancel_run_immediately(&conn, "r1", "强制终止", &HashMap::new(), "force", &[]).unwrap());
    let (rs, tby, ts): (String, String, Option<String>) = conn.query_row(
        "SELECT status, terminated_by, timeout_step_id FROM job_runs WHERE run_id='r1'",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2).ok()))).unwrap();
    assert_eq!((rs.as_str(), tby.as_str(), ts), ("cancelled", "cancelled", None));
    let (s1, e1): (String, Option<String>) = conn.query_row(
        "SELECT status, error FROM step_records WHERE record_id='s1'", [], |r| Ok((r.get(0)?, r.get(1).ok()))).unwrap();
    let (s2, e2): (String, Option<String>) = conn.query_row(
        "SELECT status, error FROM step_records WHERE record_id='s2'", [], |r| Ok((r.get(0)?, r.get(1).ok()))).unwrap();
    assert_eq!((s1.as_str(), e1.as_deref()), ("cancelled", Some("强制终止")));
    assert_eq!((s2.as_str(), e2), ("cancelled", None));
    assert!(!cancel_run_immediately(&conn, "r1", "强制终止", &HashMap::new(), "force", &[]).unwrap());
}

/// cancel_run_immediately：有 CancelOutput 时回写 raw_output/error，未命中时保留空输出
#[test]
fn ut_ft_cancel_run_02_writes_partial_output() {
    let conn = flow_db("running");
    conn.execute("UPDATE job_runs SET started_at_ms='1000' WHERE run_id='r1'", []).unwrap();
    conn.execute("UPDATE step_records SET status='running', started_at_ms='1000' WHERE record_id='s1'", []).unwrap();
    conn.execute("INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,source,status,created_at_ms)
                  VALUES('s2','r1','n2',1,1,'op1',1,'OP1','step','waiting','1000')", []).unwrap();
    let mut outputs = HashMap::new();
    outputs.insert("s1".to_string(), CancelOutput {
        raw_output: Some("hello".to_string()),
        error: "warn\n强制终止".to_string(),
    });
    assert!(cancel_run_immediately(&conn, "r1", "强制终止", &outputs, "force", &[]).unwrap());
    let (raw, err): (Option<String>, Option<String>) = conn.query_row(
        "SELECT raw_output, error FROM step_records WHERE record_id='s1'", [], |r| Ok((r.get(0).ok(), r.get(1).ok()))).unwrap();
    assert_eq!(raw.as_deref(), Some("hello"));
    assert_eq!(err.as_deref(), Some("warn\n强制终止"));
    let (raw2, err2): (Option<String>, Option<String>) = conn.query_row(
        "SELECT raw_output, error FROM step_records WHERE record_id='s2'", [], |r| Ok((r.get(0).ok(), r.get(1).ok()))).unwrap();
    assert_eq!(raw2, None);
    assert_eq!(err2, None);
}


const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn list_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    for (id, status, created) in [("r1", "failed", "1000"), ("r2", "success", "2000"), ("r3", "success", "3000")] {
        conn.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms,started_at_ms,duration_ms)
             VALUES(?1,'j1','persistent',1,'job','manual','op','o1',1,'op-a','run','/ws',?2,?3,?3,?3,10)",
            rusqlite::params![id, status, created],
        ).unwrap();
    }
    conn
}

/// UT-RUN-LIST-001：服务端分页只返回当前页；total 为过滤后总数
#[test]
fn ut_list_001_list_runs_page_returns_current_page() {
    let conn = list_db();
    let (items, total) = list_runs_page(&conn, &RunFilter::default(), &ListSort::default_for("createdAt"), 2, 0).unwrap();
    assert_eq!(total, 3);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["runId"], json!("r3"), "按 created_at_ms 倒序");
    assert_eq!(items[1]["runId"], json!("r2"));
    let (items, total) = list_runs_page(&conn, &RunFilter::default(), &ListSort::default_for("createdAt"), 2, 2).unwrap();
    assert_eq!(total, 3);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["runId"], json!("r1"));
}

/// UT-RUN-LIST-002：status 过滤在 SQL 层生效，列表不含 inputs/steps
#[test]
fn ut_list_002_list_runs_page_filters_and_omits_heavy_fields() {
    let conn = list_db();
    let filter = RunFilter { status: Some("failed".into()), ..Default::default() };
    let (items, total) = list_runs_page(&conn, &filter, &ListSort::default_for("createdAt"), 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0]["runId"], json!("r1"));
    for key in ["inputs", "steps"] {
        assert!(items[0].get(key).is_none(), "列表不应返回 {key}");
    }
    assert!(items[0].get("failedStep").is_some());
    assert!(items[0].get("canRetry").is_some());
}

/// UT-RUN-LIST-003：非法枚举在过滤构造阶段拒绝
#[test]
fn ut_list_003_run_filter_rejects_invalid_enum() {
    assert!(RunFilter::from_json(&json!({"status": "unknown"})).is_err());
    assert!(RunFilter::from_json(&json!({"timeRange": "last_1y"})).is_err());
    assert!(RunFilter::from_json(&json!({"version": "v1"})).is_err());
}

/// UT-RUN-LIST-004：导出复用同一 RunFilter 口径并返回全量
#[test]
fn ut_list_004_list_runs_filtered_returns_all_matching() {
    let conn = list_db();
    let filter = RunFilter { status: Some("success".into()), ..Default::default() };
    let items = list_runs_filtered(&conn, &filter).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|v| v["status"] == json!("success")));
}

/// UT-RUN-LIST-005：导出旧排序使用 idx_runs_list_order，避免全表临时排序
#[test]
fn ut_list_005_list_order_uses_index() {
    let conn = list_db();
    let plan: Vec<String> = conn
        .prepare("EXPLAIN QUERY PLAN SELECT run_id FROM job_runs ORDER BY COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) DESC, CAST(created_at_ms AS INTEGER) DESC, run_id DESC LIMIT 10 OFFSET 0")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .filter_map(|x| x.ok())
        .collect();
    let all = plan.join("\n");
    assert!(all.contains("idx_runs_list_order"), "plan={all}");
    assert!(!all.contains("TEMP B-TREE"), "不应临时排序，plan={all}");
}

/// UT-RUN-LIST-007：名称/耗时排序；耗时为空排最后
#[test]
fn ut_list_007_list_runs_page_sorts_by_name_and_duration() {
    let conn = list_db();
    conn.execute_batch(
        "UPDATE job_runs SET name='b', duration_ms=30 WHERE run_id='r1';
         UPDATE job_runs SET name='a', duration_ms=10 WHERE run_id='r2';
         UPDATE job_runs SET name='c', duration_ms=NULL WHERE run_id='r3';",
    ).unwrap();

    let name_asc = ListSort { field: "name".into(), direction: SortDirection::Asc };
    let (items, _) = list_runs_page(&conn, &RunFilter::default(), &name_asc, 10, 0).unwrap();
    assert_eq!(items[0]["runId"], json!("r2"));
    assert_eq!(items[1]["runId"], json!("r1"));
    assert_eq!(items[2]["runId"], json!("r3"));

    let duration_asc = ListSort { field: "durationMs".into(), direction: SortDirection::Asc };
    let (items, _) = list_runs_page(&conn, &RunFilter::default(), &duration_asc, 10, 0).unwrap();
    assert_eq!(items[0]["runId"], json!("r2"));
    assert_eq!(items[1]["runId"], json!("r1"));
    assert_eq!(items[2]["runId"], json!("r3"), "空耗时排最后");
}

/// UT-RUN-LIST-008：默认创建时间排序命中 idx_runs_created
#[test]
fn ut_list_008_default_order_uses_created_index() {
    let conn = list_db();
    let plan: Vec<String> = conn
        .prepare("EXPLAIN QUERY PLAN SELECT run_id FROM job_runs ORDER BY CAST(created_at_ms AS INTEGER) DESC, run_id DESC LIMIT 10 OFFSET 0")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .filter_map(|x| x.ok())
        .collect();
    let all = plan.join("\n");
    assert!(all.contains("idx_runs_created"), "plan={all}");
    assert!(!all.contains("TEMP B-TREE"), "不应临时排序，plan={all}");
}

/// UT-RUN-LIST-006：当前页 Run 的失败/超时 step 能被批量取回
#[test]
fn ut_list_006_failed_steps_by_run_ids() {
    let conn = list_db();
    conn.execute(
        "INSERT INTO step_records(record_id,run_id,step_id,op_id,op_version,op_name,status,created_at_ms)
         VALUES('rec1','r1','s1','o1',1,'op-a','timeout','1000')",
        [],
    ).unwrap();
    let failed = failed_steps_by_run_ids(&conn, &["r1".to_string(), "r2".to_string()]).unwrap();
    assert_eq!(failed.get("r1").unwrap()["stepId"], json!("s1"));
    assert!(failed.get("r2").is_none());
}

/// Runner 单轮候选：只取 waiting，按 created_at_ms FIFO，LIMIT 生效
#[test]
fn ut_waiting_run_ids_fifo_and_limit() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT, status TEXT, created_at_ms TEXT);
         CREATE TABLE engine_events(run_id TEXT, event_type TEXT);
         INSERT INTO job_runs VALUES('r3','waiting','300');
         INSERT INTO job_runs VALUES('r1','waiting','100');
         INSERT INTO job_runs VALUES('r2','waiting','200');
         INSERT INTO job_runs VALUES('r4','running','50');
         INSERT INTO job_runs VALUES('r5','waiting','10');
         INSERT INTO engine_events VALUES('r1','engine_start');
         INSERT INTO engine_events VALUES('r2','engine_start');
         INSERT INTO engine_events VALUES('r3','engine_start');
         INSERT INTO engine_events VALUES('r4','engine_start');",
    ).unwrap();
    assert_eq!(waiting_run_ids(&conn, Some(2)), vec!["r1".to_string(), "r2".to_string()]);
    assert_eq!(waiting_run_ids(&conn, None), vec!["r1".to_string(), "r2".to_string(), "r3".to_string()]);
    assert!(waiting_run_ids(&conn, Some(0)).is_empty());
}

fn anchor(step: &str, reason: &str) -> RetryAnchor {
    RetryAnchor {
        step_id: step.into(), op_id: format!("op-{step}"), op_version: 1, op_name: format!("OP-{step}"),
        status: "failed".into(), reason: reason.into(), synthetic: false,
        activation_seq: Some(1), retry_seq: Some(1), sort_order: 0,
    }
}

/// RT-003：锚点替换与读取
#[test]
fn rt_003_replace_and_read_anchors() {
    let conn = run_db("failed");
    replace_retry_anchors(&conn, "r1", &[anchor("b", "failed_no_outgoing")]).unwrap();
    let got = retry_anchors(&conn, "r1");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["stepId"], json!("b"));
    replace_retry_anchors(&conn, "r1", &[anchor("c", "success_no_outgoing"), anchor("b", "failed_no_outgoing")]).unwrap();
    let got = retry_anchors(&conn, "r1");
    assert_eq!(got.len(), 2, "替换必须删除旧锚点");
    assert!(got.iter().any(|a| a["stepId"] == json!("b")));
    assert!(got.iter().any(|a| a["stepId"] == json!("c")));
}

/// RT-004：finalize 事务写入 Run 终态与锚点
#[test]
fn rt_004_finalize_writes_anchors() {
    let conn = run_db("running");
    let n = finalize_run(&conn, "r1", "failed", Some("error"), None, None, None, &[anchor("b", "failed_no_outgoing")]).unwrap();
    assert_eq!(n, 1);
    let (st, step): (String, String) = conn.query_row(
        "SELECT j.status, s.status FROM job_runs j JOIN step_records s ON s.run_id=j.run_id WHERE j.run_id='r1'",
        [], |r| Ok((r.get(0)?, r.get(1)?)),
    ).unwrap();
    assert_eq!((st.as_str(), step.as_str()), ("failed", "cancelled"));
    assert_eq!(retry_anchors(&conn, "r1").len(), 1);
}

/// RT-005：强制取消写入 cancel_mode 与锚点
#[test]
fn rt_005_cancel_run_immediately_writes_mode_and_anchors() {
    let conn = run_db("running");
    conn.execute("INSERT INTO step_records(record_id,run_id,status,started_at_ms,created_at_ms) VALUES('s2','r1','running','1','1')", []).unwrap();
    let ok = cancel_run_immediately(&conn, "r1", "强制终止", &HashMap::new(), "force", &[anchor("b", "cancelled_running")]).unwrap();
    assert!(ok);
    let (st, mode): (String, String) = conn.query_row("SELECT status,cancel_mode FROM job_runs WHERE run_id='r1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((st.as_str(), mode.as_str()), ("cancelled", "force"));
    let step: String = conn.query_row("SELECT status FROM step_records WHERE record_id='s2'", [], |r| r.get(0)).unwrap();
    assert_eq!(step, "cancelled");
    assert_eq!(retry_anchors(&conn, "r1")[0]["reason"], json!("cancelled_running"));
}

/// RT-006：批量锚点查询一次返回多 Run
#[test]
fn rt_006_batch_anchor_query() {
    let conn = run_db("failed");
    conn.execute("INSERT INTO job_runs(run_id,status) VALUES('r2','failed')", []).unwrap();
    replace_retry_anchors(&conn, "r1", &[anchor("b", "failed_no_outgoing")]).unwrap();
    replace_retry_anchors(&conn, "r2", &[anchor("c", "success_no_outgoing")]).unwrap();
    let map = retry_anchors_by_run_ids(&conn, &["r1".into(), "r2".into()]).unwrap();
    assert_eq!(map["r1"][0]["stepId"], json!("b"));
    assert_eq!(map["r2"][0]["stepId"], json!("c"));
}

/// RT-007：retry_from_step_ids 新数组优先、旧单值兼容
#[test]
fn rt_007_parse_retry_step_ids_compat() {
    assert_eq!(parse_retry_step_ids_value(&json!("[\"b\",\"c\"]"), &json!("b")), json!(["b", "c"]));
    assert_eq!(parse_retry_step_ids_value(&json!("[]"), &json!("b")), json!(["b"]));
    assert_eq!(parse_retry_step_ids_value(&json!("[]"), &json!("")), json!([]));
}

/// RT-008：普通取消标记 running step 的 cancel_requested
#[test]
fn rt_008_mark_cancel_requested() {
    let conn = run_db("running");
    conn.execute("INSERT INTO step_records(record_id,run_id,status) VALUES('s2','r1','running')", []).unwrap();
    assert_eq!(mark_cancel_requested(&conn, "r1").unwrap(), 1);
    let n: i64 = conn.query_row("SELECT cancel_requested FROM step_records WHERE record_id='s2'", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 1);
    let w: i64 = conn.query_row("SELECT cancel_requested FROM step_records WHERE record_id='s1'", [], |r| r.get(0)).unwrap();
    assert_eq!(w, 0);
}

/// RT-014：启动孤儿锚点清理只删无 Run 的锚点
#[test]
fn rt_014_cleanup_orphan_anchors() {
    let conn = run_db("failed");
    replace_retry_anchors(&conn, "r1", &[anchor("b", "failed_no_outgoing")]).unwrap();
    replace_retry_anchors(&conn, "lost", &[anchor("c", "failed_no_outgoing")]).unwrap();
    assert_eq!(cleanup_orphan_retry_anchors(&conn).unwrap(), 1);
    assert_eq!(retry_anchors(&conn, "r1").len(), 1);
    assert!(retry_anchors(&conn, "lost").is_empty());
}

/// RT-001：新库 schema 包含锚点表、索引与所有迁移列
#[test]
fn rt_001_schema_has_anchor_table_and_columns() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../../resource/schema.sql")).unwrap();
    let table: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='run_retry_anchors'", [], |r| r.get(0),
    ).unwrap();
    let index: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_retry_anchors_run'", [], |r| r.get(0),
    ).unwrap();
    assert_eq!((table, index), (1, 1));
    let cols = |table: &str| -> Vec<String> {
        conn.prepare(&format!("PRAGMA table_info({})", table)).unwrap()
            .query_map([], |r| r.get::<_, String>(1)).unwrap().filter_map(|x| x.ok()).collect()
    };
    for c in ["retry_from_step_ids", "cancel_mode"] { assert!(cols("job_runs").contains(&c.to_string()), "job_runs 缺 {c}"); }
    assert!(cols("step_records").contains(&"cancel_requested".to_string()));
    for c in ["run_id", "step_id", "op_id", "op_version", "op_name", "status", "reason", "synthetic", "sort_order"] {
        assert!(cols("run_retry_anchors").contains(&c.to_string()), "锚点表缺 {c}");
    }
}

/// RT-002：旧库连续迁移两次补齐默认值且不破坏数据
#[test]
fn rt_002_old_shape_migration_idempotent() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, status TEXT);
         CREATE TABLE step_records(record_id TEXT PRIMARY KEY, run_id TEXT, status TEXT);
         INSERT INTO job_runs(run_id,status) VALUES('r1','failed');
         INSERT INTO step_records(record_id,run_id,status) VALUES('s1','r1','success');",
    ).unwrap();
    for _ in 0..2 {
        ensure_column(&conn, "job_runs", "retry_from_step_ids", "TEXT NOT NULL DEFAULT '[]'");
        ensure_column(&conn, "job_runs", "cancel_mode", "TEXT");
        ensure_column(&conn, "step_records", "cancel_requested", "INTEGER NOT NULL DEFAULT 0");
    }
    let (ids, mode, cancel): (String, Option<String>, i64) = conn.query_row(
        "SELECT j.retry_from_step_ids,j.cancel_mode,s.cancel_requested FROM job_runs j JOIN step_records s ON s.run_id=j.run_id WHERE j.run_id='r1'",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).unwrap();
    assert_eq!((ids.as_str(), mode, cancel), ("[]", None, 0));
    let status: String = conn.query_row("SELECT status FROM step_records WHERE record_id='s1'", [], |r| r.get(0)).unwrap();
    assert_eq!(status, "success", "迁移不得破坏旧数据");
}

/// RT-009：删除 Run 时锚点由外键级联删除
#[test]
fn rt_009_anchor_cascade_on_run_delete() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../../resource/schema.sql")).unwrap();
    conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms)
         VALUES('r1','j1','virtual','manual','workflow','w1',1,'wf','run','/tmp','failed','0','0')", [],
    ).unwrap();
    replace_retry_anchors(&conn, "r1", &[anchor("b", "failed_no_outgoing")]).unwrap();
    conn.execute("DELETE FROM job_runs WHERE run_id='r1'", []).unwrap();
    assert!(retry_anchors(&conn, "r1").is_empty());
}

/// RT-010：同一 Run 的锚点主键冲突被拒绝
#[test]
fn rt_010_anchor_primary_key_rejects_duplicate() {
    let conn = run_db("failed");
    replace_retry_anchors(&conn, "r1", &[anchor("b", "failed_no_outgoing")]).unwrap();
    let dup = conn.execute(
        "INSERT INTO run_retry_anchors(run_id,step_id,op_id,op_name,status,reason,created_at_ms)
         VALUES('r1','b','op-b','OP-b','failed','failed_no_outgoing','0')", [],
    );
    assert!(dup.is_err());
}
