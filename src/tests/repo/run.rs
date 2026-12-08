//! src/repo/run.rs 的单元测试。文档：src/tests/repo/UT-run.md
use super::*;
use serde_json::json;

fn run_db(status: &str) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, status TEXT, started_at_ms TEXT, updated_at_ms TEXT, terminated_by TEXT, timeout_step_id TEXT, timeout_op_name TEXT, finished_at_ms TEXT, duration_ms INTEGER);
         CREATE TABLE step_records(record_id TEXT PRIMARY KEY, run_id TEXT, status TEXT);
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
    finalize_run(&conn, "r1", "cancelled", Some("cancelled"), None, None);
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
    assert!(cancel_run_immediately(&conn, "r1", "强制终止").unwrap());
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
    assert!(!cancel_run_immediately(&conn, "r1", "强制终止").unwrap());
}
