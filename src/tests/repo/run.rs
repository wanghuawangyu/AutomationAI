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
