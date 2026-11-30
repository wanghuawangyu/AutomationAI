//! src/api/run.rs 的单元测试。文档：src/tests/api/UT-run.md
use super::*;

/// workflow 终止一律 terminating，状态/不变量
#[test]
fn ut_001_terminate_via_terminating_workflow_always_converges() {
    assert!(terminate_via_terminating("workflow", false));
    assert!(terminate_via_terminating("workflow", true));
}

/// op 终止需 running step，状态/不变量
#[test]
fn ut_002_terminate_via_terminating_op_requires_running_step() {
    assert!(
        !terminate_via_terminating("op", false),
        "op 无 running step → 瞬时 cancelled"
    );
    assert!(terminate_via_terminating("op", true));
}
