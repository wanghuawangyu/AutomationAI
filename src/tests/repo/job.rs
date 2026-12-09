//! src/repo/job.rs 的单元测试。文档：src/tests/repo/UT-job.md
use super::*;
use crate::repo::insert_op;
use crate::repo::SortDirection;
use serde_json::json;

const SCHEMA: &str = include_str!("../../../resource/schema.sql");

fn mem_schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn seed_job(conn: &Connection, id: &str, name: &str, op_id: &str) {
    insert_job(
        conn,
        &json!({"name": name, "target": {"kind": "op", "opId": op_id, "opVersion": 1},
                "workspace": "/ws", "inputs": {"x": "1"}, "trigger": {"kind": "manual"},
                "concurrency": "skip", "enabled": true}),
        id,
        1,
        "1000",
    );
}

fn insert_run(conn: &Connection, run_id: &str, job_id: &str, status: &str, created: &str) {
    conn.execute(
        "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,target_kind,target_id,target_version,target_name,name,workspace,status,created_at_ms,updated_at_ms,started_at_ms,duration_ms)
         VALUES(?1,?2,'persistent',1,'job','manual','op','o1',1,'op-a','run','/ws',?3,?4,?4,?4,10)",
        params![run_id, job_id, status, created],
    )
    .unwrap();
}

/// UT-JOB-001：列表返回 targetName/needsUpdate/lastRun，且不含 inputs
#[test]
fn ut_001_list_jobs_page_returns_derived_fields_without_inputs() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    insert_run(&conn, "r1", "j1", "failed", "1000");
    let (items, total) = list_jobs_page(&conn, &JobFilter::default(), &ListSort::default_for("createdAt"), 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0]["targetName"], json!("op-a"));
    assert_eq!(items[0]["needsUpdate"], json!(false));
    assert_eq!(items[0]["lastRun"]["runId"], json!("r1"));
    assert_eq!(items[0]["lastRun"]["status"], json!("failed"));
    assert!(items[0].get("inputs").is_none(), "列表不应返回 inputs");
}

/// UT-JOB-002：lastFailed/needsUpdate 在 CTE 层过滤后再分页
#[test]
fn ut_002_list_jobs_page_filters_before_paging() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    insert_run(&conn, "r1", "j1", "failed", "1000");
    let failed = JobFilter { last_failed: Some(true), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &failed, &ListSort::default_for("createdAt"), 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items.len(), 1);
    let healthy = JobFilter { last_failed: Some(false), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &healthy, &ListSort::default_for("createdAt"), 10, 0).unwrap();
    assert_eq!(total, 1, "lastFailed=false 表示不按失败过滤");
    assert_eq!(items.len(), 1);
}

/// UT-JOB-003：options 只返回选择字段；enabled 仅在 options 生效
#[test]
fn ut_003_list_jobs_options_projects_minimal_fields() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job(&conn, "j1", "job-a", "o1");
    let (items, total) = list_jobs_options(&conn, &JobFilter::default(), 1000, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(
        items[0],
        json!({"jobId": "j1", "name": "job-a", "version": 1, "enabled": true, "targetKind": "op"})
    );
    let disabled = JobFilter { enabled: Some(false), ..Default::default() };
    assert_eq!(list_jobs_options(&conn, &disabled, 1000, 0).unwrap().1, 0);
}

fn seed_job_full(
    conn: &Connection,
    id: &str,
    name: &str,
    trigger: Value,
    enabled: bool,
    created: &str,
) {
    insert_job(
        conn,
        &json!({"name": name, "target": {"kind": "op", "opId": "o1", "opVersion": 1},
                "workspace": "/ws", "inputs": {}, "trigger": trigger,
                "concurrency": "skip", "enabled": enabled}),
        id,
        1,
        created,
    );
}

fn set_created(conn: &Connection, job_id: &str, created: &str) {
    conn.execute(
        "UPDATE jobs SET created_at_ms=?2 WHERE job_id=?1",
        params![job_id, created],
    )
    .unwrap();
}

/// UT-JOB-004：名称/最近运行时间排序，最近运行时间为空排最后
#[test]
fn ut_004_list_jobs_page_sorts_by_name_and_last_run() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job_full(&conn, "j1", "job-b", json!({"kind": "manual"}), true, "2000");
    seed_job_full(&conn, "j2", "job-a", json!({"kind": "manual"}), true, "3000");
    insert_run(&conn, "r1", "j1", "success", "4000");

    let name_asc = ListSort { field: "name".into(), direction: SortDirection::Asc };
    let (items, _) = list_jobs_page(&conn, &JobFilter::default(), &name_asc, 10, 0).unwrap();
    assert_eq!(items[0]["jobId"], json!("j2"), "job-a 升序在前");

    let last_desc = ListSort { field: "lastRunAt".into(), direction: SortDirection::Desc };
    let (items, _) = list_jobs_page(&conn, &JobFilter::default(), &last_desc, 10, 0).unwrap();
    assert_eq!(items[0]["jobId"], json!("j1"), "有最近运行时间的在前");
    assert_eq!(items[1]["jobId"], json!("j2"), "空值排最后");
}

/// UT-JOB-005：触发方式/cron 片段/是否启动/最近运行结果按 AND 组合
#[test]
fn ut_005_list_jobs_page_filters_trigger_cron_enabled_and_status() {
    let conn = mem_schema();
    insert_op(&conn, &json!({"name": "op-a", "type": "bash", "content": "echo hi"}), "o1", 1, "1000");
    seed_job_full(&conn, "j1", "job-9", json!({"kind": "schedule", "cron": "0 9 * * *"}), true, "1000");
    seed_job_full(&conn, "j2", "job-18", json!({"kind": "schedule", "cron": "0 18 * * *"}), false, "2000");
    seed_job_full(&conn, "j3", "job-manual", json!({"kind": "manual"}), true, "3000");
    insert_run(&conn, "r1", "j1", "failed", "4000");
    insert_run(&conn, "r2", "j2", "success", "5000");
    insert_run(&conn, "r3", "j3", "cancelled", "6000");
    set_created(&conn, "j1", "1000");
    set_created(&conn, "j2", "2000");
    set_created(&conn, "j3", "3000");

    let sort = ListSort::default_for("createdAt");
    let schedule = JobFilter { trigger_kind: Some("schedule".into()), ..Default::default() };
    assert_eq!(list_jobs_page(&conn, &schedule, &sort, 10, 0).unwrap().1, 2);
    let manual = JobFilter { trigger_kind: Some("manual".into()), ..Default::default() };
    assert_eq!(list_jobs_page(&conn, &manual, &sort, 10, 0).unwrap().1, 1);

    let cron = JobFilter { cron_keyword: Some("18".into()), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &cron, &sort, 10, 0).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0]["jobId"], json!("j2"), "cron 片段大小写不敏感且只匹配定时任务");

    let yes = JobFilter { enabled_state: Some("yes".into()), ..Default::default() };
    assert_eq!(list_jobs_page(&conn, &yes, &sort, 10, 0).unwrap().1, 1);
    let no = JobFilter { enabled_state: Some("no".into()), ..Default::default() };
    assert_eq!(list_jobs_page(&conn, &no, &sort, 10, 0).unwrap().1, 1);
    let na = JobFilter { enabled_state: Some("na".into()), ..Default::default() };
    assert_eq!(list_jobs_page(&conn, &na, &sort, 10, 0).unwrap().1, 1);

    let abnormal = JobFilter { last_status: Some("abnormal".into()), ..Default::default() };
    let (items, total) = list_jobs_page(&conn, &abnormal, &sort, 10, 0).unwrap();
    assert_eq!(total, 2, "失败与已取消都属于异常");
    assert!(items.iter().all(|v| v["jobId"] != json!("j2")));

    let manual_with_cron = JobFilter {
        trigger_kind: Some("manual".into()),
        cron_keyword: Some("0".into()),
        ..Default::default()
    };
    assert_eq!(list_jobs_page(&conn, &manual_with_cron, &sort, 10, 0).unwrap().1, 0);
}

/// UT-JOB-006：非法筛选值在构造阶段拒绝
#[test]
fn ut_006_job_filter_rejects_invalid_enum() {
    let q = std::collections::HashMap::from([
        ("triggerKind".to_string(), "cron".to_string()),
    ]);
    assert!(JobFilter::from_query(&q, false).is_err());
    let q = std::collections::HashMap::from([
        ("lastStatus".to_string(), "unknown".to_string()),
    ]);
    assert!(JobFilter::from_query(&q, false).is_err());
    let q = std::collections::HashMap::from([
        ("enabledState".to_string(), "true".to_string()),
    ]);
    assert!(JobFilter::from_query(&q, false).is_err());
}
