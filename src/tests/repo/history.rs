//! src/repo/history.rs 的单元测试
use super::*;
use rusqlite::Connection;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn.execute_batch(
        "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,created_at_ms,updated_at_ms,started_at_ms,duration_ms)
         VALUES
         ('r1','j1','persistent',1,'J1','manual','op','op1',1,'OP1','run1','{}','ws','success','900','900','1000',10),
         ('r2','j1','persistent',1,'','schedule','op','op1',1,'OP1','run2','{}','ws','failed','2000','2000',NULL,20),
         ('r3','j2','persistent',1,'J2','manual','workflow','w1',1,'WF1','run3','{}','ws','success','3000','3000','3000',30);
         INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,status,inputs,created_at_ms,started_at_ms,duration_ms)
         VALUES
         ('s1','r1','st1',1,1,'op1',1,'OP1','success','{}','900','1000',10),
         ('s2','r3','st2',2,1,'op1',1,'OP1','success','{}','1900','2000',20),
         ('s3','r2','st3',3,1,'op1',1,'OP1','failed','{}','2500',NULL,30),
         ('s4','r1','st4',1,1,'op2',1,'OP2','success','{}','2600','2600',5);",
    ).unwrap();
    conn
}

#[test]
fn ut_001_job_runs_page_filters_sorts_and_paginates() {
    let c = db();
    let (items, total) = job_runs_page(&c, "j1", 1, 5);
    assert_eq!(total, 2);
    assert_eq!(items.len(), 2);
    // started_at 为空时回退 created_at：r2(2000) 在 r1(1000) 前
    assert_eq!(items[0]["runId"], "r2");
    assert_eq!(items[1]["runId"], "r1");
    assert_eq!(items[0]["jobName"], "");
    assert_eq!(items[0]["jobKind"], "persistent");

    let (page2, total2) = job_runs_page(&c, "j1", 2, 1);
    assert_eq!(total2, 2);
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0]["runId"], "r1");
}

#[test]
fn ut_002_workflow_runs_page_filters_target_snapshot() {
    let c = db();
    let (items, total) = workflow_runs_page(&c, "w1", 1, 5);
    assert_eq!(total, 1);
    assert_eq!(items[0]["runId"], "r3");
    assert_eq!(items[0]["jobName"], "J2");

    let (empty, total0) = workflow_runs_page(&c, "missing", 1, 5);
    assert_eq!(total0, 0);
    assert!(empty.is_empty());
}

#[test]
fn ut_003_op_runs_page_flattens_fields_and_orders() {
    let c = db();
    let (items, total) = op_runs_page(&c, "op1", 1, 10);
    assert_eq!(total, 3);
    // step 开始时间：s3(NULL→created 2500) > s2(2000) > s1(1000)
    assert_eq!(items[0]["runId"], "r2");
    assert_eq!(items[0]["stepId"], "st3");
    assert_eq!(items[0]["activationSeq"], 3);
    assert_eq!(items[0]["runStatus"], "failed");
    assert_eq!(items[0]["stepStatus"], "failed");
    assert_eq!(items[0]["jobName"], "");
    assert_eq!(items[0]["jobKind"], "persistent");
    assert_eq!(items[1]["runId"], "r3");
    assert_eq!(items[2]["runId"], "r1");
}

#[test]
fn ut_004_schema_has_job_name_and_history_indexes() {
    let c = db();
    let has_col: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('job_runs') WHERE name='job_name'",
        [], |r| r.get(0)).unwrap();
    assert_eq!(has_col, 1);
    for idx in ["idx_runs_target", "idx_runs_job_started"] {
        let n: i64 = c.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
            rusqlite::params![idx], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "缺少索引 {}", idx);
    }
}
