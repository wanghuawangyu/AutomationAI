# UT-repo：repo 模块单元测试

## 1. 基本信息

| 项 | 值 |
|---|---|
| 源文件 | `src/repo.rs` |
| 模块路径 | `crate::repo` |
| 测试文件 | `src/tests/repo.rs` |
| 锚点 | `#[cfg(test)] #[path = "tests/repo.rs"] mod tests;` |
| 用例数 | 13 |
| 覆盖项 | `ensure_column`、`insert_op` / `insert_workflow`（workspace 列）、`flip_run_running`、`finalize_run`、`txt` / `stx` / `q_map`、`workspaces`、`op_by_id` |
| 未覆盖项 | 其余 CRUD 与全字段落库（见 §7） |

## 2. 被测范围

repo 的 DB 层：存量库补列迁移、OP/Workflow 的 workspace 落库、Run 状态翻转（terminate 竞态防护）与终止收敛、JSON↔TEXT 转换、最近工作区枚举（D6）。全部使用内存 SQLite（`Connection::open_in_memory`），不触碰磁盘。

## 3. 依赖与环境

- 测试依赖：`std`、`serde_json`、`rusqlite`（主依赖复用）
- 外部资源：内存 SQLite
- 前置条件：无

## 4. 接口清单

| 编号 | 被测项 | 签名 | 可见性 | 对应用例 |
|---|---|---|---|---|
| I-1 | `ensure_column` | `fn(conn: &Connection, table: &str, column: &str, ddl: &str)` | `pub` | `ut_001` ~ `ut_002` |
| I-2 | `insert_op` | `fn(conn: &Connection, o: &Value, id: &str, version: i64, now: &str)` | `pub` | `ut_003` |
| I-3 | `insert_workflow` | `fn(conn: &Connection, wf: &Value, id: &str, version: i64, now: &str)` | `pub` | `ut_004` |
| I-4 | `flip_run_running` | `fn(conn: &Connection, run_id: &str, now: &str)` | `pub` | `ut_005` ~ `ut_008` |
| I-5 | `finalize_run` | `fn(conn: &Connection, run_id: &str, status: &str, terminated_by: Option<&str>, timeout_step: Option<&str>, timeout_op: Option<&str>)` | `pub` | `ut_008` |
| I-6 | `txt` / `stx` | `fn(v: &Value) -> Option<String>` / `fn(v: &Value) -> String` | `pub` | `ut_009` ~ `ut_010` |
| I-7 | `q_map` | `fn(row: &Row, cols: &[&str]) -> Map<String, Value>` | `pub` | `ut_011` |
| I-8 | `workspaces` | `fn(conn: &Connection, limit: i64, keyword: Option<&str>) -> Vec<String>` | `pub` | `ut_012` ~ `ut_013` |

## 5. 用例明细

### ut_001_ensure_column_adds_missing_column_with_default

- 测试目标：存量表缺列时 ALTER 补列，存量行取 DEFAULT 空串，正常路径
- 前置：内存库 `ops` 表无 `workspace` 列，含一行 `o1`
- 步骤：
    1. 调用 `ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''")`
        - 期望：执行成功
    2. 查询 `o1` 的 `workspace`
        - 期望：`""`

### ut_002_ensure_column_idempotent_and_preserves_values

- 测试目标：重复补列幂等且不改写已有值，状态/不变量
- 前置：已补列并把 `o1.workspace` 改为 `"/w1"`
- 步骤：
    1. 再次调用 `ensure_column(&conn, "ops", "workspace", "TEXT NOT NULL DEFAULT ''")`
        - 期望：不报错
    2. 查询 `o1.workspace`
        - 期望：仍为 `"/w1"`

### ut_003_insert_op_defaults_workspace_to_empty

- 测试目标：insert_op 请求未带 workspace 时落库空串，边界
- 前置：`ops` 表已补 workspace 列；op 定义 `{"name":"op-a","type":"bash","content":"echo hi"}`
- 步骤：
    1. 调用 `insert_op(&conn, &op, "oid", 1, "1")`，再调用 `op_by_id(&conn, "oid")`
        - 期望：返回对象的 `workspace == ""`

### ut_004_insert_workflow_persists_workspace

- 测试目标：insert_workflow 将定义中的 workspace 落库，正常路径
- 前置：`workflows` / `workflow_nodes` 最小表结构；wf 含 `workspace: "/wf-ws"`
- 步骤：
    1. 调用 `insert_workflow(&conn, &wf, "wid", 1, "1")`
        - 期望：执行成功
    2. 查询 `wid` 的 `workspace`
        - 期望：`"/wf-ws"`

### ut_005_flip_run_running_moves_waiting_to_running_with_started_at

- 测试目标：waiting Run 翻转为 running，并写入 started_at_ms，正常路径
- 前置：Run `r1` 状态 `waiting`
- 步骤：
    1. 调用 `flip_run_running(&conn, "r1", "1000")`
        - 期望：执行成功
    2. 查询 `status, started_at_ms`
        - 期望：`("running", "1000")`

### ut_006_flip_run_running_is_idempotent_for_running

- 测试目标：已 running 的 Run 二次翻转不重写 started_at_ms，状态/不变量
- 前置：Run `r1` 状态 waiting
- 步骤：
    1. 调用 `flip_run_running(&conn, "r1", "1000")`
        - 期望：状态变为 running
    2. 再调用 `flip_run_running(&conn, "r1", "2000")`
        - 期望：不报错
    3. 查询 `started_at_ms`
        - 期望：仍为 `"1000"`

### ut_007_flip_run_running_never_overrides_terminal_or_terminating

- 测试目标：终态与 terminating 不被翻转覆盖（防止延迟翻转复活已终止 Run），异常/竞态防护
- 前置：分别构造状态为 `cancelled`、`failed`、`timeout`、`success`、`terminating` 的库
- 步骤：
    1. 对每种状态调用 `flip_run_running(&conn, "r1", "1000")`
        - 期望：不报错
    2. 查询当前状态
        - 期望：与初始状态逐一相同

### ut_008_flip_run_running_then_finalize_yields_cancelled

- 测试目标：终止收敛链路 waiting → flip → finalize 后 Run 为 cancelled，waiting step 被级联取消，状态/不变量
- 前置：Run `r1` waiting，含 waiting step `s1`
- 步骤：
    1. 调用 `flip_run_running(&conn, "r1", "1000")`
        - 期望：Run 为 running
    2. 调用 `finalize_run(&conn, "r1", "cancelled", Some("cancelled"), None, None)`
        - 期望：执行成功
    3. 查询 Run 与 step 状态
        - 期望：均为 `"cancelled"`

### ut_009_txt_maps_null_string_and_scalar

- 测试目标：`txt` 的三态映射：null → None，字符串原样，标量转文本，边界
- 前置：无
- 步骤：
    1. 调用 `txt(&Value::Null)`
        - 期望：`None`
    2. 调用 `txt(&json!("abc"))`
        - 期望：`Some("abc")`
    3. 调用 `txt(&json!(42))` 与 `txt(&json!(true))`
        - 期望：依次为 `Some("42")`、`Some("true")`

### ut_010_stx_defaults_null_to_empty

- 测试目标：`stx` 对 null 兜底空串、字符串原样返回，边界
- 前置：无
- 步骤：
    1. 调用 `stx(&Value::Null)`
        - 期望：`""`
    2. 调用 `stx(&json!("/w"))`
        - 期望：`"/w"`

### ut_011_q_map_maps_by_name_and_missing_col_is_null

- 测试目标：按列名取值，缺失列返回 Null 且不 panic，边界
- 前置：表 `t(id TEXT, n INTEGER)` 含一行 `('x', 7)`
- 步骤：
    1. 以列清单 `["id","n","ghost"]` 调用 `q_map`
        - 期望：`id == "x"`、`n == 7`
    2. 检查不存在的列
        - 期望：`ghost == Value::Null`

### ut_012_workspaces_dedup_recent_order_excludes_empty

- 测试目标：工作区去重、按最近使用倒序、空工作区排除，正常路径
- 前置：`job_runs` 四行：`/w-a`(100)、`/w-a`(300)、`/w-b`(200)、`""`(400)
- 步骤：
    1. 调用 `workspaces(&conn, 10, None)`
        - 期望：`vec!["/w-a", "/w-b"]`（w-a 最近使用 300 > w-b 200）

### ut_013_workspaces_keyword_and_limit

- 测试目标：keyword 过滤与 limit 截断，边界
- 前置：同 `ut_012` 的 `job_runs` 数据
- 步骤：
    1. 调用 `workspaces(&conn, 10, Some("w-b"))`
        - 期望：`vec!["/w-b"]`
    2. 调用 `workspaces(&conn, 1, None)`
        - 期望：`vec!["/w-a"]`
    3. 调用 `workspaces(&conn, 10, Some("nope"))`
        - 期望：空 `Vec`

## 6. 覆盖矩阵

| 被测项 | 行覆盖关注点 | 用例 | 状态 |
|---|---|---|---|
| `ensure_column` | 补列/幂等保值 | `ut_001` ~ `ut_002` | 已覆盖 |
| workspace 落库 | op 缺省/workflow 显式 | `ut_003` ~ `ut_004` | 已覆盖 |
| `flip_run_running` / `finalize_run` | 翻转/幂等/终态防护/收敛链路 | `ut_005` ~ `ut_008` | 已覆盖 |
| `txt` / `stx` / `q_map` | 三态/兜底/缺列容错 | `ut_009` ~ `ut_011` | 已覆盖 |
| `workspaces` | 去重/倒序/排除空/过滤/limit | `ut_012` ~ `ut_013` | 已覆盖 |

## 7. 未覆盖项与风险

- 其余 CRUD（clients/ops/jobs/runs 的列表与明细）、`finalize_run` 全字段、`step_records` 读写：由 `tests/ui/` 集成用例通过真实 HTTP + SQLite 覆盖。
- 风险：内存库 schema 为手工最小集，若正式 `schema.sql` 增列而测试表未同步会漏检——迁移类用例（`ut_001`）已锚定列集，改动 schema 时需同步 `old_shape_db()`。

## 8. 运行方式

```bash
cargo test repo::tests
cargo test
```