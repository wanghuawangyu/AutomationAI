//! src/api/utils.rs 的单元测试。文档：src/tests/api/UT-utils.md
use super::*;
use serde_json::json;

/// workspace 请求值优先，正常路径
#[test]
fn ut_001_resolve_workspace_body_takes_priority() {
    assert_eq!(resolve_workspace(Some("/body"), "/def").unwrap(), "/body");
}

/// 未传/空白回退定义值，边界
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

/// 皆空 → None，异常
#[test]
fn ut_003_resolve_workspace_both_empty_is_none() {
    assert!(resolve_workspace(None, "").is_none());
    assert!(resolve_workspace(Some(""), "").is_none());
}

/// 生效值 trim，边界
#[test]
fn ut_004_resolve_workspace_trims_effective_value() {
    assert_eq!(resolve_workspace(Some("  /w  "), "").unwrap(), "/w");
    assert_eq!(resolve_workspace(None, " /d ").unwrap(), "/d");
}

// ---------- client_binding_errors：op 节点 Client 绑定校验 ----------

/// Client 绑定缺失/不存在分别提示，正常路径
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

/// 全绑定 → 通过，正常路径
#[test]
fn ut_006_client_binding_errors_passes_when_all_bound() {
    let nodes = json!([
        {"kind": "op", "label": "n1", "clientId": "ok00000000000000000000000000000"},
        {"kind": "end", "label": "End"}
    ]);
    assert!(client_binding_errors(&nodes, &|_| true).is_empty());
}

/// 空 nodes → 通过，边界
#[test]
fn ut_007_client_binding_errors_empty_nodes_ok() {
    assert!(client_binding_errors(&Value::Null, &|_| false).is_empty());
    assert!(client_binding_errors(&json!([]), &|_| false).is_empty());
}

// ---------- terminate_via_terminating：终止分支判定 ----------

/// 必填入参缺失清单，正常路径
#[test]
fn ut_008_missing_required_lists_unfilled_required_params() {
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

/// 空/畸形定义 → 不报缺，边界
#[test]
fn ut_009_missing_required_empty_or_malformed_defs_pass() {
    assert!(missing_required(&Value::Null, &json!({})).is_empty());
    assert!(missing_required(&json!([]), &json!({})).is_empty());
}
