//! src/handlers.rs 的单元测试。文档：src/tests/UT-handlers.md
//!
//! 覆盖纯函数层：workspace 生效值解析（运行时继承级联）、op 节点 Client 绑定校验、
//! 终止分支判定、必填入参校验、DAG 可达性。HTTP 处理器本身（axum handler）依赖
//! App/DB 状态，由 tests/ui/ 集成用例覆盖（见 UT-handlers.md §7）。

use super::*;

// ---------- resolve_workspace：workspace 生效值解析（001~004） ----------

/// UT-handlers-001: 请求传入值优先于定义值
#[test]
fn ut_001_resolve_workspace_body_takes_priority() {
    assert_eq!(resolve_workspace(Some("/body"), "/def").unwrap(), "/body");
}

/// UT-handlers-002: 请求未传/空白 → 回退定义值
#[test]
fn ut_002_resolve_workspace_falls_back_to_definition() {
    assert_eq!(resolve_workspace(None, "/def").unwrap(), "/def");
    assert_eq!(resolve_workspace(Some(""), "/def").unwrap(), "/def");
    assert_eq!(
        resolve_workspace(Some("   "), "/def").unwrap(),
        "/def",
        "空白串视为未指定"
    );
}

/// UT-handlers-003: 皆空 → None（execute 层转为 400 VALIDATION_ERROR）
#[test]
fn ut_003_resolve_workspace_both_empty_is_none() {
    assert!(resolve_workspace(None, "").is_none());
    assert!(resolve_workspace(Some(""), "").is_none());
}

/// UT-handlers-004: 生效值 trim（请求值与定义值双向）
#[test]
fn ut_004_resolve_workspace_trims_effective_value() {
    assert_eq!(resolve_workspace(Some("  /w  "), "").unwrap(), "/w");
    assert_eq!(resolve_workspace(None, " /d ").unwrap(), "/d");
}

// ---------- client_binding_errors：op 节点 Client 绑定校验（005~007） ----------

/// UT-handlers-005: 未绑定与「绑定不存在的 Client」分别提示，含节点 label；start/end 节点跳过
#[test]
fn ut_005_client_binding_errors_reports_missing_and_unknown() {
    let nodes = json!([
        {"kind": "start", "label": "Start"},
        {"kind": "op", "label": "n1", "workflowNodeId": "id1"},
        {"kind": "op", "label": "n2", "workflowNodeId": "id2", "clientId": "deadbeefdeadbeefdeadbeefdeadbeef"},
        {"kind": "op", "label": "n3", "workflowNodeId": "id3", "clientId": "ok00000000000000000000000000000"}
    ]);
    let exists = |cid: &str| cid == "ok00000000000000000000000000000";
    let errs = client_binding_errors(&nodes, &exists);
    assert_eq!(errs.len(), 2, "{:?}", errs);
    assert!(
        errs[0].contains("未绑定 Client") && errs[0].contains("n1"),
        "{:?}",
        errs
    );
    assert!(
        errs[1].contains("Client 不存在") && errs[1].contains("n2"),
        "{:?}",
        errs
    );
}

/// UT-handlers-006: 全部绑定且存在 → 通过
#[test]
fn ut_006_client_binding_errors_passes_when_all_bound() {
    let nodes = json!([
        {"kind": "op", "label": "n1", "clientId": "ok00000000000000000000000000000"},
        {"kind": "end", "label": "End"}
    ]);
    assert!(client_binding_errors(&nodes, &|_| true).is_empty());
}

/// UT-handlers-007: 空 nodes（Null/[]）→ 通过（导入包允许未绑定的默认排布场景）
#[test]
fn ut_007_client_binding_errors_empty_nodes_ok() {
    assert!(client_binding_errors(&Value::Null, &|_| false).is_empty());
    assert!(client_binding_errors(&json!([]), &|_| false).is_empty());
}

// ---------- terminate_via_terminating：终止分支判定（008~009） ----------

/// UT-handlers-008: workflow run 一律走 terminating 收敛（首个 step 未派发也不瞬时 cancelled）
#[test]
fn ut_008_terminate_via_terminating_workflow_always_converges() {
    assert!(terminate_via_terminating("workflow", false));
    assert!(terminate_via_terminating("workflow", true));
}

/// UT-handlers-009: op run 必须有 running step 才走 terminating，否则瞬时 cancelled
#[test]
fn ut_009_terminate_via_terminating_op_requires_running_step() {
    assert!(
        !terminate_via_terminating("op", false),
        "op 无 running step → 瞬时 cancelled"
    );
    assert!(terminate_via_terminating("op", true));
}

// ---------- missing_required：必填入参校验（010~011） ----------

/// UT-handlers-010: required 且无默认且未传/空串 → 列出；有默认或非 required → 不列
#[test]
fn ut_010_missing_required_lists_unfilled_required_params() {
    let def = json!([
        {"name": "a", "required": true},
        {"name": "b", "required": true, "default": "x"},
        {"name": "c", "required": false},
        {"name": "d", "required": true}
    ]);
    let missing = missing_required(&def, &json!({"d": ""}));
    assert_eq!(
        missing,
        vec!["a", "d"],
        "b 有默认→豁免；c 非必填→跳过；d 传空串仍算未传"
    );
    assert!(missing_required(&def, &json!({"a": "1", "d": "2"})).is_empty());
}

/// UT-handlers-011: 空/非数组定义或 inputs 非 object → 不报缺参
#[test]
fn ut_011_missing_required_empty_or_malformed_defs_pass() {
    assert!(missing_required(&Value::Null, &json!({})).is_empty());
    assert!(missing_required(&json!([]), &json!({})).is_empty());
}

// ---------- reachable：DAG 可达性（012~013） ----------

fn adj(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for (f, t) in pairs {
        m.entry(f.to_string()).or_default().push(t.to_string());
    }
    m
}

/// UT-handlers-012: 链式可达 + 环不死循环；空 root → 空集合
#[test]
fn ut_012_reachable_chain_cycle_and_empty_root() {
    let g = adj(&[("s", "a"), ("a", "b"), ("b", "a"), ("a", "end")]);
    let r = reachable("s", &g);
    for n in ["s", "a", "b", "end"] {
        assert!(r.contains(n), "{:?} 应可达 {}", r, n);
    }
    assert!(reachable("", &g).is_empty(), "空 root → 空集合");
}

/// UT-handlers-013: 反向图（to_end 判定）：分叉/孤立节点不混入
#[test]
fn ut_013_reachable_reverse_graph_excludes_unrelated() {
    let g = adj(&[("end", "b"), ("b", "a"), ("x", "y")]);
    let r = reachable("end", &g);
    assert!(r.contains("end") && r.contains("b") && r.contains("a"));
    assert!(!r.contains("x") && !r.contains("y"), "孤立子图不可达");
}
