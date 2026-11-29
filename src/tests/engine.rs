//! src/engine.rs 的单元测试。文档：src/tests/UT-engine.md
//!
//! 覆盖纯函数层：cron 表达式匹配（cron_matches/field_match）、UTC 日历分量（split_local/
//! civil_from_days）、DAG 边分组（group_edges）与收敛判定（end_reached_for）、重试退避
//! （retry_backoff）。异步引擎主流程（drive_wf/drive_op）不在此测——由 tests/ui/ 集成
//! 用例覆盖（test_x5 系列）。

use super::*;
use serde_json::json;

// ---------- cron_matches / split_local（001~003） ----------

/// UT-engine-001: `* * * * *` 任意时刻均命中；字段数 ≠5 → false
#[test]
fn ut_001_cron_matches_every_minute_and_field_count() {
    let now = crate::util::now_ms();
    assert!(cron_matches("* * * * *", now), "每分钟触发");
    assert!(!cron_matches("*/2 * * *", now), "4 字段非法 → false");
    assert!(!cron_matches("* * * * * *", now), "6 字段非法 → false");
}

/// UT-engine-002: 指定分钟命中与未命中（已知 UTC 时刻 2026-01-01T00:05:00Z）
#[test]
fn ut_002_cron_matches_specific_minute() {
    let at = 1_767_225_900_000i64; // 2026-01-01 00:05:00 UTC
    assert!(cron_matches("5 * * * *", at), "第 5 分钟命中");
    assert!(!cron_matches("6 * * * *", at), "第 6 分钟不命中");
    assert!(cron_matches("*/5 * * * *", at), "步进 5 → 5 命中");
    assert!(cron_matches("0-10 * * * *", at), "范围 0-10 → 5 命中");
}

/// UT-engine-003: split_local 已知时刻的分量（UTC 口径；0=周日）
#[test]
fn ut_003_split_local_known_instant_components() {
    let (min, hour, d, mo, dow) = split_local(1_767_225_900_000i64);
    assert_eq!(
        (min, hour, d, mo, dow),
        (5, 0, 1, 1, 4),
        "2026-01-01 周四 → dow=4"
    );
}

// ---------- civil_from_days（004） ----------

/// UT-engine-004: 平年/闰年/纪元起点 → 正确日历日（0 = 1970-01-01）
#[test]
fn ut_004_civil_from_days_epoch_leap_and_normal() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29), "闰年 2 月 29");
    assert_eq!(civil_from_days(20_454), (2026, 1, 1));
}

// ---------- field_match（005~006） ----------

/// UT-engine-005: `*` / 精确 / 范围 / 步进 / 组合 / 非法值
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

/// UT-engine-006: 组合表达式的多分支短路（, 内含范围与步进）
#[test]
fn ut_006_field_match_combined_branches() {
    assert!(field_match("5,10-20,*/30", 15), "范围分支命中");
    assert!(field_match("5,10-20,*/30", 60), "步进分支命中");
    assert!(!field_match("5,10-20,*/30", 22), "全部未命中");
}

// ---------- group_edges（007~008） ----------

/// UT-engine-007: by_target / by_source 两种分组键；缺省 condition=on_success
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

/// UT-engine-008: 空边集 → 空分组
#[test]
fn ut_008_group_edges_empty() {
    assert!(group_edges(&[], true).is_empty());
}

// ---------- end_reached_for（009~010） ----------

fn tup(f: &str, t: &str) -> (String, String, String) {
    (f.to_string(), t.to_string(), "on_success".to_string())
}

/// UT-engine-009: End 收敛判定：空入边 false；全决定且 ≥1 activated → true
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

/// UT-engine-010: 双入边 AND 语义：全部决定且至少一条 activated
#[test]
fn ut_010_end_reached_for_requires_all_decided() {
    let end_in = vec![tup("a", "end"), tup("b", "end")];
    let mut st: HashMap<String, &'static str> = HashMap::new();
    st.insert("a>end".into(), "activated");
    assert!(!end_reached_for(&end_in, &st), "b 未决定");
    st.insert("b>end".into(), "dropped");
    assert!(end_reached_for(&end_in, &st), "全决定 + ≥1 activated");
}

// ---------- retry_backoff（011~012） ----------

/// UT-engine-011: constant/linear/exponential 三种退避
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

/// UT-engine-012: 缺省 interval=500、attempts<1 钳制为 1、指数封顶 2^10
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
