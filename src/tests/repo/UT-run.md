# UT-run：run 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo/run.rs` |
| 模块路径 | `crate::repo::run` |
| 测试文件 | `src/tests/repo/run.rs` |
| 锚点 | `#[cfg(test)] #[path = "../tests/repo/run.rs"] mod tests;` |
| 用例数 | 4 |

## 2. 被测范围

job_runs / step_records 表：运行与步骤记录读写、状态推进（含 terminate 竞态防护的 flip_run_running）。

## 3. 依赖与环境

- 测试依赖：std + serde_json
- 外部资源：内存 SQLite（无磁盘 IO）
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `flip_run_running` | `fn(&Connection, run_id, now)` | pub | `ut_001` ~ `ut_004` |
| I-2 | `run_json` / `insert_step` / `finalize_run` 等 | 状态推进 | pub | 集成覆盖 |

## 5. 用例明细

章节标题即测试函数名，与 `src/tests/repo/run.rs` 中的 `fn` 一一对应。

### ut_001_flip_run_running_moves_waiting_to_running_with_started_at
- 测试目标：flip waiting→running + started_at，正常路径
- 前置：无
- 步骤：
    1. 调用/构造：waiting 行
        - 期望：running / 1000

### ut_002_flip_run_running_is_idempotent_for_running
- 测试目标：二次翻转不重写 started_at，状态/不变量
- 前置：无
- 步骤：
    1. 调用/构造：两次 flip
        - 期望：仍为 1000

### ut_003_flip_run_running_never_overrides_terminal_or_terminating
- 测试目标：终态/terminating 不被覆盖，异常（竞态防护）
- 前置：无
- 步骤：
    1. 调用/构造：5 种状态
        - 期望：状态不变

### ut_004_flip_run_running_then_finalize_yields_cancelled
- 测试目标：flip→finalize 收敛链路，状态/不变量
- 前置：无
- 步骤：
    1. 调用/构造：waiting 行
        - 期望：cancelled；waiting step 级联取消

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `flip_run_running` | 翻转/幂等/终态防护/收敛链路 | `ut_001` ~ `ut_004` | 已覆盖 |
| 其余记录读写 | - | - | 集成覆盖（test_x5.py） |

## 7. 未覆盖项与风险

- run_json 全字段、insert_step/finish_step 细节由 tests/ui/test_runs.py、test_x5.py 覆盖。

## 8. 运行方式

```bash
cargo test crate::repo::run::tests
cargo test
```
