//! src/api/workflow.rs 的单元测试。文档：src/tests/api/UT-workflow.md
use super::*;
use std::collections::HashMap;

fn adj(pairs: &[(&str, &str)]) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    for (f, t) in pairs {
        m.entry(f.to_string()).or_default().push(t.to_string());
    }
    m
}

/// 可达性：链式/环/空 root，边界
#[test]
fn ut_001_reachable_chain_cycle_and_empty_root() {
    let g = adj(&[("s", "a"), ("a", "b"), ("b", "a"), ("a", "end")]);
    let r = reachable("s", &g);
    for n in ["s", "a", "b", "end"] {
        assert!(r.contains(n), "{:?} 应可达 {}", r, n);
    }
    assert!(reachable("", &g).is_empty(), "空 root → 空集合");
}

/// 反向图孤立子图排除，正常路径
#[test]
fn ut_002_reachable_reverse_graph_excludes_unrelated() {
    let g = adj(&[("end", "b"), ("b", "a"), ("x", "y")]);
    let r = reachable("end", &g);
    assert!(r.contains("end") && r.contains("b") && r.contains("a"));
    assert!(!r.contains("x") && !r.contains("y"), "孤立子图不可达");
}
