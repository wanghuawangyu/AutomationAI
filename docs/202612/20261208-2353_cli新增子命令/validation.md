# 增量校验记录

## 2026-12-10 `runs get --node` 运行中结果补充

### 实现落点

| 模块 | 实现 | 结论 |
| --- | --- | --- |
| CLI 入口 | `runs get --node` 先校验 step 存在，再调用 step 记录查询接口 | 完成 |
| 状态判定 | `GET /api/runs/{runId}/steps/{stepId}` 取记录，按 `(activationSeq, retrySeq)` 最大记录判定状态 | 完成 |
| 运行中读取 | `waiting/running` 调 `GET /api/runs/{runId}/steps/{stepId}/output`，从 offset 0 读到当前 EOF | 完成 |
| 404/终态回退 | `OUTPUT_NOT_FOUND` 或实时接口返回终态时，再调 step 记录查询接口取最终记录 | 完成 |
| 终态读取 | 非 `waiting/running` 直接使用首次 step 记录查询结果，不请求实时接口 | 完成 |
| 统一输出 | `{runId, step, status, activationSeq, retrySeq, result, stderr, hasMore, records}`，不返回 `source/live` | 完成 |
| 测试 | `latest_step_record` 单测；运行中实时输出、完成后 step 记录回退集成测试 | 完成 |
| 文档/Skill | proposal、design、tasks、use-case、test-case、`skills/ai-automation-cli/SKILL.md` 同步 | 完成 |

### 关键口径

- CLI 全程通过 HTTP 接口查询，不直接读取 SQLite。
- 状态来自 step 记录查询接口，不从 Run 详情推断。
- 运行中 `result` 为实时 stdout；终态 `result` 为记录 `rawOutput`。
- 终态 `stderr` 固定 `null`，因为 `step_records` 不单独保存 stderr；错误信息保留在 `records[].error`。
- `records` 始终存在：运行中为空数组，终态为完整记录列表。
- 错误码不变：`RUN_NOT_FOUND` / `STEP_NOT_FOUND` 退出 7，参数错误退出 8，5xx 退出 1。

### 验证记录

| 范围 | 命令 | 结果 |
| --- | --- | --- |
| 全目标编译 | `cargo check --all-targets` | 通过，`Finished dev profile ... in 3.69s` |
| 单测 | `cargo test ut_cli_latest_step_record -- --nocapture` | 1 passed |
| 可执行文件构建 | `cargo build` | 通过 |
| CLI 集成 | `pytest test_cli.py -k "test_cli_runs_node_and_name_rejected or test_cli_runs_node_live_then_db" -q` | 2 passed |
| CLI 全量 | `pytest test_cli.py -q` | 31 passed |
| Rust 全量测试 | `cargo test` | 259 passed，1 ignored，0 failed |

说明：首次全量 `cargo test` 出现 1 个既有实时写盘用例 `executor::tests::wrapper_live::wr_prompt_03_bash_incremental_while_running` 瞬时失败；单独重跑该用例通过，随后全量重跑 259 passed，确认与本次 CLI 改动无关。

### 代码审查

- 无后端接口、数据库字段、前端页面改动。
- 未直接访问 SQLite；所有数据通过 `ApiClient` 的 HTTP 接口获取。
- 实时读取最多 1024 轮，达到上限保留 `hasMore=true`。
- 运行中查询固定 `activationSeq/retrySeq`，避免读取期间切到另一条记录。
- 实时接口 404 不暴露给用户；终态竞态会重新查 step 记录。
- `runs get` 无 `--node` 的输出未改；`runs get --node` 保留 `records`，新增字段为向后兼容加字段。

### 结论

- 阻断项：0。
- 建议项：0。
- 待确认项：0。
- 本次增量已完成实现、测试、文档与 Skill 同步；未执行 git commit/push。
