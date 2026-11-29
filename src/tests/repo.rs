//! src/repo.rs 的单元测试。文档：src/tests/UT-repo.md
//!
//! 覆盖：存量库补列迁移（ensure_column）、OP/Workflow 落库含 workspace、run 状态翻转
//! （terminate 竞态防护）、JSON↔TEXT 转换（txt/stx/q_map）、最近工作区枚举（D6）。
//! CRUD 全家桶由 tests/ui/ 集成用例覆盖（见 UT-repo.md §7）。

use super::*;
use serde_json::json;

// ---------- ensure_column：存量库补列迁移（001~002） ----------

fn old_shape_db() -> Connection {
    // 模拟未含 workspace 列的存量库（其余列与 schema.sql 一致）
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE ops(op_id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE, type TEXT NOT NULL, description TEXT, content TEXT NOT NULL,
            timeout_seconds INTEGER NOT NULL DEFAULT 60, interactive INTEGER NOT NULL DEFAULT 0, version INTEGER NOT NULL DEFAULT 1,
            inputs TEXT NOT NULL DEFAULT '[]', outputs TEXT NOT NULL DEFAULT '[]', created_at_ms TEXT NOT NULL, updated_at_ms TEXT NOT NULL);
         INSERT INTO ops(op_id, name, type, content, created_at_ms, updated_at_ms) VALUES('o1', 'n1', 'bash', 'echo hi', '1', '1');",
    ).unwrap();
    conn
}

/// UT-repo-001: 缺列 → ALTER 补列，存量行落 DEFAULT ''
#[test]
fn ut_001_ensure_column_adds_missing_column_with_default() {
    let conn = old_shape_db();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let ws: String = conn
        .query_row("SELECT workspace FROM ops WHERE op_id='o1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(ws, "", "存量行应得到 DEFAULT ''");
}

/// UT-repo-002: 重复调用幂等，且不改写已有值
#[test]
fn ut_002_ensure_column_idempotent_and_preserves_values() {
    let conn = old_shape_db();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    conn.execute("UPDATE ops SET workspace='/w1' WHERE op_id='o1'", params![])
        .unwrap();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let ws: String = conn
        .query_row("SELECT workspace FROM ops WHERE op_id='o1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(ws, "/w1", "重复迁移不得改写已有值");
}

// ---------- OP / Workflow 落库含 workspace（003~004） ----------

/// UT-repo-003: insert_op 请求未带 workspace → 落库空串
#[test]
fn ut_003_insert_op_defaults_workspace_to_empty() {
    let conn = old_shape_db();
    ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''");
    let op = json!({"name": "op-a", "type": "bash", "content": "echo hi"});
    insert_op(&conn, &op, "oid", 1, "1");
    let got = op_by_id(&conn, "oid").unwrap();
    assert_eq!(
        got["workspace"],
        json!(""),
        "请求未带 workspace 时落库为空串"
    );
}

/// UT-repo-004: insert_workflow 落库 workflow.workspace
#[test]
fn ut_004_insert_workflow_persists_workspace() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE workflows(workflow_id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT, workspace TEXT NOT NULL DEFAULT '', version INTEGER, inputs TEXT, outputs TEXT, edges TEXT, created_at_ms TEXT, updated_at_ms TEXT);
         CREATE TABLE workflow_nodes(workflow_node_id TEXT PRIMARY KEY, label TEXT, workflow_id TEXT, kind TEXT, op_id TEXT, op_version INTEGER, client_id TEXT, bindings TEXT, retry TEXT, position_x REAL, position_y REAL);").unwrap();
    let wf =
        json!({"name": "wf-a", "workspace": "/wf-ws", "inputs": [], "outputs": [], "edges": []});
    insert_workflow(&conn, &wf, "wid", 1, "1");
    let ws: String = conn
        .query_row(
            "SELECT workspace FROM workflows WHERE workflow_id='wid'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ws, "/wf-ws");
}

// ---------- flip_run_running：run 状态翻转 / terminate 竞态防护（005~008） ----------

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

/// UT-repo-005: waiting → running，started_at_ms 由翻转点写入
#[test]
fn ut_005_flip_run_running_moves_waiting_to_running_with_started_at() {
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

/// UT-repo-006: 已 running 的 run 二次翻转不重写 started_at_ms（幂等）
#[test]
fn ut_006_flip_run_running_is_idempotent_for_running() {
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

/// UT-repo-007: 终态/terminating 不被翻转覆盖（handler 瞬时 finalize 后引擎侧延迟翻转不得复活）
#[test]
fn ut_007_flip_run_running_never_overrides_terminal_or_terminating() {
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

/// UT-repo-008: 终止收敛链路 waiting → flip → finalize cancelled；waiting step 被级联取消
#[test]
fn ut_008_flip_run_running_then_finalize_yields_cancelled() {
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

// ---------- txt / stx / q_map：JSON↔TEXT 转换（009~011） ----------

/// UT-repo-009: txt 的三态映射（null→None、字符串原样、标量转文本）
#[test]
fn ut_009_txt_maps_null_string_and_scalar() {
    assert_eq!(txt(&Value::Null), None);
    assert_eq!(txt(&json!("abc")), Some("abc".to_string()));
    assert_eq!(txt(&json!(42)), Some("42".to_string()));
    assert_eq!(txt(&json!(true)), Some("true".to_string()));
}

/// UT-repo-010: stx 的兜底口径（null→""、字符串原样）
#[test]
fn ut_010_stx_defaults_null_to_empty() {
    assert_eq!(stx(&Value::Null), "");
    assert_eq!(stx(&json!("/w")), "/w");
}

/// UT-repo-011: q_map 按列名取值，缺失列 → Null
#[test]
fn ut_011_q_map_maps_by_name_and_missing_col_is_null() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t(id TEXT, n INTEGER); INSERT INTO t VALUES('x', 7);")
        .unwrap();
    let m: serde_json::Map<String, Value> = conn
        .query_row("SELECT * FROM t", [], |r| {
            Ok(q_map(r, &["id", "n", "ghost"]))
        })
        .unwrap();
    assert_eq!(m["id"], json!("x"));
    assert_eq!(m["n"], json!(7));
    assert_eq!(m["ghost"], Value::Null, "不存在的列 → Null（容错不 panic）");
}

// ---------- workspaces：D6 最近工作区枚举（012~013） ----------

fn ws_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE job_runs(run_id TEXT PRIMARY KEY, workspace TEXT, created_at_ms TEXT);
         INSERT INTO job_runs VALUES('r1', '/w-a', '100');
         INSERT INTO job_runs VALUES('r2', '/w-a', '300');   -- 同工作区二次使用（更近）
         INSERT INTO job_runs VALUES('r3', '/w-b', '200');
         INSERT INTO job_runs VALUES('r4', '', '400');       -- 空工作区不入枚举",
    )
    .unwrap();
    conn
}

/// UT-repo-012: 去重 + 最近使用倒序 + 空工作区排除
#[test]
fn ut_012_workspaces_dedup_recent_order_excludes_empty() {
    let conn = ws_db();
    assert_eq!(
        workspaces(&conn, 10, None),
        vec!["/w-a", "/w-b"],
        "w-a 最近使用时间 300 > w-b 200"
    );
}

/// UT-repo-013: keyword 过滤 + limit 截断
#[test]
fn ut_013_workspaces_keyword_and_limit() {
    let conn = ws_db();
    assert_eq!(workspaces(&conn, 10, Some("w-b")), vec!["/w-b"]);
    assert_eq!(
        workspaces(&conn, 1, None),
        vec!["/w-a"],
        "limit=1 只取最近一个"
    );
    assert!(workspaces(&conn, 10, Some("nope")).is_empty());
}
