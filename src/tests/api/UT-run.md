# UT-run：run 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/api/run.rs` |
| 模块路径 | `crate::api::run` |
| 测试文件 | `src/tests/api/run.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/api/run.rs"] mod tests;` |
| 用例数 | 2 |

## 2. 被测范围

运行历史 API（runs list/get/status/steps/terminate/rerun/retry/export）。纯函数层仅 terminate 分支判定；其余处理器需 App/DB。

## 3. 依赖与环境

- 测试依赖：std + serde_json（serde_json 经 super::* 传入）
- 外部资源：无
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `terminate_via_terminating` | `fn(&str, bool) -> bool` | 私有 | `ut_001` ~ `ut_002` |
| I-2 | `can_retry_check` / `copy_success_steps` / 各 handler | 业务/HTTP | 私有/pub | 集成覆盖 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/api/run.rs` 中的 `fn` 一一对应。

### ut_001_terminate_via_terminating_workflow_always_converges
- 测试目标：workflow 终止一律 terminating，状态/不变量
- 前置：无
- 步骤：
    1. 调用/构造：target_kind=workflow
        - 期望：恒 true

### ut_002_terminate_via_terminating_op_requires_running_step
- 测试目标：op 终止需 running step，状态/不变量
- 前置：无
- 步骤：
    1. 调用/构造：target_kind=op × has_running
        - 期望：false/true

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `terminate_via_terminating` | workflow 恒收敛、op 条件收敛 | `ut_001` ~ `ut_002` | 已覆盖 |
| 其余 | — | — | 集成覆盖（test_x5.py/test_runs.py） |

## 7. 未覆盖项与风险

- can_retry_check/copy_success_steps 需 DB 状态，由 tests/ui/test_x5.py 覆盖。

## 8. 运行方式

```bash
cargo test api::run::tests
cargo test
```
