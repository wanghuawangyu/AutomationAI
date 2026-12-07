# UT-engine：engine 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/engine.rs` |
| 模块路径 | `crate::engine` |
| 测试文件 | `src/tests/engine.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/engine.rs"] mod tests;` |
| 用例数 | 16 |
| 覆盖项 | `cron_matches`、`split_utc`、`split_local`、`civil_from_days`、`field_match`、`group_edges`、`end_reached_for`、`retry_backoff` |
| 未覆盖项 | 异步引擎主流程 `drive_op` / `drive_wf` / `run_node_once` / `resolve_bindings`（见 §7） |

## 2. 被测范围

engine 的调度与 DAG 纯函数层：cron 表达式匹配（固定本机时区口径）、UTC/本机时区日历分量推导、边分组与 End 收敛判定、节点重试退避计算。异步状态机（Run 派发、边状态机、绑定解析）依赖 DB 与 tokio 运行时，划归集成测试，不在此文件测。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`（主依赖复用）、Windows `kernel32`（仅本机时区转换）
- 外部资源：无
- 前置条件：无；`cron_matches` 依赖本机时区，`split_utc` 的 UTC 断言与系统时区无关

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `cron_matches` | `fn(cron: &str, at_ms: i64) -> bool` | `pub` | `ut_001` ~ `ut_003c` |
| I-2 | `split_utc` | `fn(at_ms: i64) -> (i64, i64, i64, i64, i64)` | `pub` | `ut_003` |
| I-2b | `split_local` | `fn(at_ms: i64) -> (i64, i64, i64, i64, i64)` | `pub` | `ut_003b` ~ `ut_003c` |
| I-3 | `civil_from_days` | `fn(z: i64) -> (i64, i64, i64)` | 私有 | `ut_004` |
| I-4 | `field_match` | `fn(field: &str, val: i64) -> bool` | `pub` | `ut_005` ~ `ut_006` |
| I-5 | `group_edges` | `fn(edges: &[Value], by_target: bool) -> HashMap<String, Vec<(String, String, String)>>` | 私有 | `ut_007` ~ `ut_008` |
| I-6 | `end_reached_for` | `fn(end_in: &[(String, String, String)], st: &HashMap<String, &'static str>) -> bool` | 私有 | `ut_009` ~ `ut_010` |
| I-7 | `retry_backoff` | `fn(retry: &Value, attempts: i64) -> i64` | 私有 | `ut_011` ~ `ut_012` |

## 5. 用例明细

### ut_001_cron_matches_every_minute_and_field_count

- 测试目标：通配表达式对任意时刻均命中；字段数不是 5 时直接返回 false，正常路径与边界
- 前置：无
- 步骤：
    1. 取 `now = crate::util::now_ms()`，调用 `cron_matches("* * * * *", now)`
        - 期望：`true`
    2. 调用 `cron_matches("*/2 * * *", now)`
        - 期望：`false`（仅 4 个字段）
    3. 调用 `cron_matches("* * * * * *", now)`
        - 期望：`false`（6 个字段）

### ut_002_cron_matches_specific_minute

- 测试目标：指定分钟、未命中分钟、步进与范围四种形态按字段判定，正常路径
- 前置：`at = 1_767_225_900_000`（2026-01-01T00:05:00Z）
- 步骤：
    1. 调用 `cron_matches("5 * * * *", at)`
        - 期望：`true`
    2. 调用 `cron_matches("6 * * * *", at)`
        - 期望：`false`
    3. 调用 `cron_matches("*/5 * * * *", at)`
        - 期望：`true`
    4. 调用 `cron_matches("0-10 * * * *", at)`
        - 期望：`true`

### ut_003_split_utc_known_instant_components

- 测试目标：已知时刻拆分为分/时/日/月/星期分量（UTC，0=周日），边界
- 前置：`at = 1_767_225_900_000`（2026-01-01T00:05:00Z，周四）
- 步骤：
    1. 调用 `split_utc(at)`
        - 期望：返回 `(5, 0, 1, 1, 4)`

### ut_003b_split_local_matches_windows_local_time

- 测试目标：Windows 下 `split_local` 返回本机时区分量，而不是 UTC
- 前置：`at = 1_767_225_900_000`（2026-01-01T00:05:00Z）
- 步骤：
    1. 用 `SystemTimeToTzSpecificLocalTime` 计算同一时刻的系统本地分量
    2. 调用 `split_local(at)`
        - 期望：分/时/日/月与系统 API 一致

### ut_003c_cron_matches_uses_local_time

- 测试目标：`cron_matches` 使用本机时区分量，而不是 UTC
- 前置：`at = 1_767_225_900_000`
- 步骤：
    1. 从 `split_local(at)` 取分、时
    2. 调用 `cron_matches("<分> <时> * * *", at)`
        - 期望：`true`

### ut_004_civil_from_days_epoch_leap_and_normal

- 测试目标：纪元起点、闰年 2 月 29 日、普通年份的日历日换算，边界
- 前置：无
- 步骤：
    1. 调用 `civil_from_days(0)`
        - 期望：`(1970, 1, 1)`
    2. 调用 `civil_from_days(19_782)`
        - 期望：`(2024, 2, 29)`
    3. 调用 `civil_from_days(20_454)`
        - 期望：`(2026, 1, 1)`

### ut_005_field_match_forms

- 测试目标：`*`、精确值、范围、步进、组合列表、非法值的匹配口径，正常路径与边界
- 前置：无
- 步骤：
    1. 调用 `field_match("*", 59)`
        - 期望：`true`
    2. 调用 `field_match("30", 30)` 与 `field_match("30", 31)`
        - 期望：依次为 `true`、`false`
    3. 调用 `field_match("10-20", 15)`、`field_match("10-20", 10)`、`field_match("10-20", 21)`
        - 期望：依次为 `true`、`true`、`false`（含首尾）
    4. 调用 `field_match("*/15", 45)` 与 `field_match("*/15", 10)`
        - 期望：依次为 `true`、`false`
    5. 调用 `field_match("*/0", 0)`
        - 期望：`false`（步进 0 非法）
    6. 调用 `field_match("0,30", 30)` 与 `field_match("0,30", 31)`
        - 期望：依次为 `true`、`false`
    7. 调用 `field_match("abc", 0)`
        - 期望：`false`（非数字）

### ut_006_field_match_combined_branches

- 测试目标：组合表达式 `5,10-20,*/30` 中范围分支与步进分支的命中、全不命中，边界
- 前置：无
- 步骤：
    1. 调用 `field_match("5,10-20,*/30", 15)`
        - 期望：`true`（范围分支）
    2. 调用 `field_match("5,10-20,*/30", 60)`
        - 期望：`true`（步进分支）
    3. 调用 `field_match("5,10-20,*/30", 22)`
        - 期望：`false`

### ut_007_group_edges_groups_by_target_or_source

- 测试目标：按目标节点与按源节点两种分组键；缺省 `condition` 补 `on_success`，正常路径
- 前置：边集 `[{"from":"a","to":"end","condition":"on_success"}, {"from":"a","to":"b"}]`
- 步骤：
    1. 调用 `group_edges(&edges, true)`
        - 期望：`by_t["end"].len() == 1`，`by_t["b"][0] == ("a", "b", "on_success")`
    2. 调用 `group_edges(&edges, false)`
        - 期望：`by_s["a"].len() == 2`

### ut_008_group_edges_empty

- 测试目标：空边集返回空分组且不 panic，边界
- 前置：无
- 步骤：
    1. 调用 `group_edges(&[], true)`
        - 期望：`is_empty()` 为 `true`

### ut_009_end_reached_for_decision_and_activation

- 测试目标：End 收敛判定要求入边已决定且至少一条 activated；空入边恒 false，状态/不变量
- 前置：`end_in = [("a", "end", "on_success")]`
- 步骤：
    1. 在空状态 `st` 上调用 `end_reached_for(&end_in, &st)`
        - 期望：`false`（未决定）
    2. 置 `st["a>end"] = "dropped"` 后调用
        - 期望：`false`
    3. 置 `st["a>end"] = "activated"` 后调用
        - 期望：`true`
    4. 调用 `end_reached_for(&[], &st)`
        - 期望：`false`（空入边）

### ut_010_end_reached_for_requires_all_decided

- 测试目标：双入边 AND 语义，必须全部决定且至少一条 activated，状态/不变量
- 前置：`end_in = [("a","end"), ("b","end")]`
- 步骤：
    1. 仅置 `st["a>end"] = "activated"`，调用 `end_reached_for(&end_in, &st)`
        - 期望：`false`（b 未决定）
    2. 再置 `st["b>end"] = "dropped"`，再次调用
        - 期望：`true`（全决定 + ≥1 activated）

### ut_011_retry_backoff_modes

- 测试目标：constant / linear / exponential 三种退避模式的返回值，正常路径
- 前置：`interval = 500`
- 步骤：
    1. 以 `{"interval":500,"backoff":"constant"}` 调用 `retry_backoff`，attempts 取 1 与 3
        - 期望：均为 `500`（不随次数增长）
    2. 以 `{"interval":500,"backoff":"linear"}` 调用，attempts = 3
        - 期望：`1500`
    3. 以 `{"interval":500,"backoff":"exponential"}` 调用，attempts 取 1 与 3
        - 期望：依次为 `500`、`2000`（500 × 2²）

### ut_012_retry_backoff_defaults_and_caps

- 测试目标：缺省 interval 取 500、attempts < 1 钳制为 1、指数退避封顶 2¹⁰，边界
- 前置：`{"backoff":"exponential"}`（无 interval）
- 步骤：
    1. 调用 `retry_backoff(&exp, 0)`
        - 期望：`500`
    2. 调用 `retry_backoff(&exp, 99)`
        - 期望：`512_000`（500 × 1024）
    3. 以 `{"backoff":"linear"}` 调用 `retry_backoff(&lin, 0)`
        - 期望：`500`

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `cron_matches` | 通配/字段数/指定分钟/步进/范围/本机时区 | `ut_001` ~ `ut_003c` | 已覆盖 |
| `split_utc` / `split_local` / `civil_from_days` | 已知时刻分量/本机时区/纪元/闰年/普通年 | `ut_003` ~ `ut_004` | 已覆盖 |
| `field_match` | 通配/精确/范围/步进/组合/非法 | `ut_005` ~ `ut_006` | 已覆盖 |
| `group_edges` | 双分组键/默认条件/空集 | `ut_007` ~ `ut_008` | 已覆盖 |
| `end_reached_for` | 单入边四态/双入边 AND | `ut_009` ~ `ut_010` | 已覆盖 |
| `retry_backoff` | 三模式/缺省/钳制/封顶 | `ut_011` ~ `ut_012` | 已覆盖 |
| `create_run_for_job` / `create_virtual_run` | Job 名称快照/虚拟 Run 名称 | `ut_013` ~ `ut_014` | 已覆盖 |

## 7. 未覆盖项与风险

- `drive_op` / `drive_wf` / `run_node_once`：异步状态机，依赖 DB 连接、tokio 与 `LiveRun` 原子标记；由 `tests/ui/test_x5.py`（重跑/终止/重试/调度变体）端到端覆盖。
- `resolve_bindings`：需要 `App` + DB 上下文，由同一批集成用例间接覆盖。
- 风险：cron 仅实现 `*/step`、范围、逗号组合（设计口径：调度器只用 `*/1`），不支持英文月份/星期名等扩展语法——属既定设计边界。
- 本机时区转换在 Windows 下通过 `kernel32!SystemTimeToTzSpecificLocalTime` 实现（含夏令时）；非 Windows 构建退回 UTC，项目部署目标为 Windows。

## 8. 运行方式

```bash
cargo test engine::tests
cargo test
```

## 9. 2026-12-07 追加：cron 解析器改为 tokio-cron-scheduler

本节为追加说明，上方历史用例与覆盖矩阵保留原文以便追溯。

- 旧的 `cron_matches` / `field_match` / `split_utc` / `split_local` / `civil_from_days` / Windows FFI 已移除，不再作为被测接口。
- 新增 `normalize_cron(expr) -> Result<String, String>`：标准 5 字段补秒位 `0 `，6/7 字段原样返回，其他字段数报错。
- 新增 `validate_cron(expr) -> Result<String, String>`：用 `tokio_cron_scheduler::Job::new_async_tz(..., chrono::Local, ...)` 解析，成功返回归一化表达式。
- 调度器改为 `tokio_cron_scheduler::JobScheduler`；每秒与数据库对账，新增/修改 cron/启停 Job 会同步注册或移除；回调内保留 enabled、needsUpdate、在途 Run、waiting 上限检查。
- 当前 cron 用例口径：
  - `ut_001_normalize_cron_field_count`：5 字段补秒、6 字段保留、4/8 字段报错。
  - `ut_002_validate_standard_cron_forms`：通配、步进、范围、列表、英文月份/星期、6 字段均可解析；非法文本报错。
  - `ut_003_validate_cron_uses_local_timezone`：crate 计算的下一次触发落在本机时区指定小时。
- 风险边界：`tokio-cron-scheduler` 的时区偏移在 Job 创建时固化为固定偏移；本机（中国时区）无夏令时，当前不受影响。若未来部署到有夏令时的时区，需要按偏移变化重建注册。