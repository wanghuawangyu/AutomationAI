# 分页改为后端分页 - 技术设计

## 1. 设计目标与约束

### 1.1 技术目标

1. 五个管理列表（Client、OP、Workflow、Job、Runs）的列表接口只返回当前页数据，`total` 为过滤后的总数。
2. 搜索、筛选、`needsUpdate`、`lastFailed` 全部在 SQL 层完成，先过滤再 `COUNT(*)` 再 `LIMIT/OFFSET`。
3. 前端五个页面只维护当前页状态，不再保存全量数组，不再本地 `filter` / `slice`。
4. 新增轻量 options 接口，承接下拉框、名称解析、Workflow 编辑器 OP 库。
5. Workflow 编辑器按需拉取 OP 详情，节点创建、节点配置、绑定展示不依赖全量 OP。
6. Runs 自动刷新保持当前页、当前 `pageSize` 和当前筛选条件。
7. CLI 列表改走服务端分页；快照按 1000 条/页循环拉取，保留“序号基于筛选结果”的语义。

### 1.2 既有约束

- 后端：Rust + Axum 0.7 + rusqlite（bundled SQLite）+ r2d2 连接池。
- 前端：原生 HTML/CSS/JavaScript，无构建链、无前端框架。
- 数据库：SQLite，现有表结构不新增业务表；只补索引。
- 执行历史三个 tab（`src/api/history.rs`、`src/repo/history.rs`）保持现有分页与响应结构，不改默认值。
- 不改变权限模型和鉴权方式。
- 不引入游标分页、虚拟滚动、`localStorage` / `sessionStorage` / URL 参数恢复。
- 单个函数体不超过 120 行；文档与源码使用 LF、UTF-8。

### 1.3 非目标

- 不改造执行历史三个 tab 的分页。
- 不把 Runs 导出改为分页导出。
- 不新增数据库迁移脚本；索引随 `resource/schema.sql` 与启动初始化逻辑同步。

## 2. 总体架构

### 2.1 组件关系

```plantuml
@startuml
skinparam componentStyle rectangle
actor "管理页面用户" as U
actor "CLI 用户" as C
component "resource/ui/*" as UI
component "api.js + list-page.js" as FE
component "Axum API\nsrc/api/*" as API
component "Repo / SQL\nsrc/repo/*" as REPO
database "SQLite" as DB
component "CLI\nsrc/cli/*" as CLI

U --> UI
UI --> FE
FE --> API : HTTP /api/*
API --> REPO
REPO --> DB
C --> CLI
CLI --> API : HTTP /api/* (page/pageSize)
@enduml
```

### 2.2 请求主链路

```plantuml
@startuml
actor User
participant "页面/列表控制器" as Page
participant "API handler" as Api
participant "Repo" as Repo
database SQLite as DB

User -> Page : 翻页 / 搜索 / 改 pageSize
Page -> Api : GET /api/<resource>?page&pageSize&filters
Api -> Api : parse_page_query + parse_filter
Api -> Repo : list_<resource>_page(filter, page, pageSize)
Repo -> DB : BEGIN (Deferred)
Repo -> DB : SELECT COUNT(*) ... WHERE ...
Repo -> DB : SELECT ... WHERE ... ORDER BY ... LIMIT ? OFFSET ?
DB --> Repo : total + rows
Repo -> DB : COMMIT
Repo --> Api : (items, total)
Api -> Api : 批量补派生字段
Api --> Page : {items,total,page,pageSize}
Page -> Page : 更新表格 / 分页条 / 空态
@enduml
```

### 2.3 依赖方向

- `src/api/*` 依赖 `src/api/paging.rs`、`src/repo/*`。
- `src/repo/*` 依赖 `src/repo/query.rs`、`rusqlite`，不依赖 `src/api/*`。
- `resource/ui/list-page.js` 只依赖 `mockFetch` / `fetch`，不依赖具体页面。
- 页面脚本依赖 `list-page.js` 和 `api.js`。
- CLI 只依赖 HTTP 接口，不直接访问数据库。

## 3. 模块划分与职责

| 模块 | 职责 | 关键产出 |
| --- | --- | --- |
| `src/api/paging.rs` | 统一解析 `page/pageSize`、校验、生成分页响应 | `PageQuery`、`parse_page_query`、`parse_options_query`、`page_json` |
| `src/repo/query.rs` | 统一 WHERE 构造与参数收集，避免各列表重复拼 SQL | `SqlFilter`（`eq`/`keyword`/`raw`/`where_sql`）、`parse_bool_param` |
| `src/repo/client.rs` | Client 过滤、分页、options | `ClientFilter`、`list_clients_page`、`list_clients_options` |
| `src/repo/op.rs` | OP 过滤、分页、options | `OpFilter`、`list_ops_page`、`list_ops_options` |
| `src/repo/workflow.rs` | Workflow 过滤、`needsUpdate` 计算、分页、options | `WorkflowFilter`、`list_workflows_page`、`list_workflows_options` |
| `src/repo/job.rs` | Job 过滤、`targetName`/`needsUpdate`/`lastFailed`/`lastRun`、分页、options | `JobFilter`、`list_jobs_page`、`last_runs_by_ids`、`list_jobs_options` |
| `src/repo/run.rs` | Run 过滤、分页摘要、导出全量、失败步骤与重试上下文批量查询 | `RunFilter`、`list_runs_page`、`list_runs_filtered`、`failed_steps_by_run_ids`、`retry_context_by_ids` |
| `src/api/client.rs` 等五个 handler | 参数解析、错误映射、调用 repo、派生字段补齐 | `clients_list`、`ops_list`、`workflows_list`、`jobs_list`、`runs_list`、`*_options` |
| `src/api/run.rs` | Runs 列表/导出共用 `RunFilter`；列表批量补 `canRetry` | `runs_list`、`runs_export` |
| `resource/ui/list-page.js` | 通用列表状态机：请求、序列号、分页、pageSize、空态 | `ListPage.create` |
| `resource/ui/api.js` | options 缓存、详情缓存、派生字段读取 | `ensure*`、`CLIENT_BY_ID`、`OP_BY_ID` 等 |
| `resource/ui/client.html` 等五个页面 | 只渲染当前页、绑定筛选控件、调用 `ListPage` | 页面状态与 DOM 更新 |
| `resource/ui/workflow.html` | OP 库服务端搜索/翻页、拖拽后拉详情 | `renderOpLib`、`createNode` |
| `src/cli/http.rs` | 带 query 的 GET 封装 | `ApiClient::get_query` |
| `src/cli/commands/entity.rs` / `runs.rs` | 服务端分页、快照循环拉取 | `fetch_all_pages` |
| `src/cli/resolve.rs` | options 名称解析 | `resolve_entity` |

## 4. 接口与数据契约

### 4.1 分页参数

`PageQuery`：

| 字段 | 类型 | 默认值 | 校验 |
| --- | --- | --- | --- |
| `page` | `i64` | `1` | 缺省或空串按默认；必须是 ≥1 的整数 |
| `pageSize` | `i64` | 管理列表 `10`，options `1000` | 缺省或空串按默认；必须是 1~1000 的整数 |

解析规则：

- 只识别 `pageSize`；`page_size` 不作为别名，传了也不会生效。
- `page=0`、`pageSize=0`、`pageSize=1001`、非数字、负数 → `400 VALIDATION_ERROR`。
- `offset` 使用 `checked_mul` / `checked_add`，溢出返回 `400 VALIDATION_ERROR`。
- `page` 超过最后一页不报错，返回 `200` + 空 `items` + 原 `total`。

响应：

```json
{
  "items": [],
  "total": 0,
  "page": 1,
  "pageSize": 10
}
```

`total` 是当前筛选条件下的总条数；`items` 长度不超过 `pageSize`；`page`、`pageSize` 回显生效值。

### 4.2 列表接口

| 方法 | 路径 | 分页 | 筛选参数 | 主要返回字段 |
| --- | --- | --- | --- | --- |
| GET | `/api/clients` | `page/pageSize` | `keyword`、`type` | Client 完整行 |
| GET | `/api/ops` | `page/pageSize` | `keyword` | `opId/name/type/description/version/timeoutSeconds/updatedAtMs` |
| GET | `/api/workflows` | `page/pageSize` | `keyword`、`needsUpdate` | `workflowId/name/description/version/inputCount/outputCount/nodeCount/needsUpdate/createdAtMs/updatedAtMs` |
| GET | `/api/jobs` | `page/pageSize` | `keyword`、`needsUpdate`、`lastFailed` | Job 摘要 + `targetName/needsUpdate/lastRun` |
| GET | `/api/runs` | `page/pageSize` | 见 4.4 | Run 摘要 + `failedStep/canRetry/canRetryReason` |

#### OP 列表字段收敛

管理列表不再返回 `content/workspace/inputs/outputs`。原因：

- 列表只展示名称、类型、版本、描述、超时。
- `inputs/outputs` 是 OP 库与节点绑定的职责，由 options 与详情接口承接。
- 避免每页 1000 条时把大 JSON 带入列表响应。

#### Job 列表字段

Job 列表项包含：

- `jobId/name/description/kind/version/target/workspace/trigger/concurrency/enabled/createdAtMs/updatedAtMs`
- `targetName`：服务端按 `target.kind` 关联 OP/Workflow 名称；找不到返回 `(已删除)`。
- `needsUpdate`：服务端计算。
- `lastRun`：最近一次 Run 的 5 字段摘要，无运行时为 `null`。

`lastRun` 固定结构：

```json
{
  "runId": "…",
  "status": "failed",
  "startedAtMs": "…",
  "finishedAtMs": "…",
  "durationMs": 1234
}
```

#### Runs 列表字段

Runs 列表项不再返回 `steps`，包含：

- `runId/name/jobId/jobKind/jobVersion/jobName/triggeredBy/target/workspace/status/terminatedBy/timeoutStepId/timeoutOpName/retryFromRunId/retryFromStepId/startedAtMs/finishedAtMs/durationMs/createdAtMs/updatedAtMs`
- `target`：保持现有结构 `{kind,opId,opVersion,workflowId,workflowVersion,name}`。
- `failedStep`：最后一条 `failed` / `timeout` 步骤摘要，无失败时为 `null`：

```json
{
  "stepId": "step_2",
  "opName": "build"
}
```

- `canRetry`、`canRetryReason`：服务端按当前页批量计算。

`failedStep` 只用于列表“失败节点”列与 `canRetry` 判定，不替代 Run 详情的完整 `steps`。

### 4.3 options 接口

| 方法 | 路径 | 默认 pageSize | 允许筛选 | 返回字段 |
| --- | --- | --- | --- | --- |
| GET | `/api/clients/options` | 1000 | `keyword`、`type` | `clientId/name/type` |
| GET | `/api/ops/options` | 1000 | `keyword`、`type` | `opId/name/type/version` |
| GET | `/api/workflows/options` | 1000 | `keyword`、`needsUpdate` | `workflowId/name/version/needsUpdate` |
| GET | `/api/jobs/options` | 1000 | `keyword`、`needsUpdate`、`enabled` | `jobId/name/version/enabled/targetKind` |

约束：

- options 不返回描述、脚本、`inputs`、`outputs`、`lastRun`。
- options 响应结构与列表一致：`{items,total,page,pageSize}`。
- 路由注册必须在 `/:id` 之前，静态 `/options` 不能被 `/:id` 捕获。

### 4.4 Runs 筛选参数

| 参数 | 取值 | 语义 |
| --- | --- | --- |
| `status` | `waiting/running/terminating/success/failed/cancelled/timeout` | 精确匹配 |
| `targetKind` | `op/workflow` | 精确匹配 |
| `jobKind` | `persistent/virtual` | 精确匹配 |
| `triggeredBy` | `manual/schedule/single_op/single_workflow/retry` | 精确匹配 |
| `workspace` | 字符串 | 精确匹配 |
| `version` | 数字字符串 | 精确匹配 `jobVersion`；`jobVersion` 为空的虚拟 Run 不匹配 |
| `timeRange` | `last_1h/last_24h/last_2d/last_3d/last_5d/last_30d` | 服务端 `now_ms()` 计算；`startedAtMs` 为空不匹配 |
| `keyword` | 字符串 | 不区分大小写包含匹配 `name`、`target_name` |

`needsUpdate` 规则：

- 缺省或空串：不过滤。
- `true`：只返回需要更新的记录。
- `false`：只返回不需要更新的记录。
- 其他值：`400 VALIDATION_ERROR`。

`lastFailed` 规则：

- 缺省或空串：不过滤。
- `true`：只返回最近一次运行状态为 `failed` / `timeout` / `cancelled` 的 Job。
- `false`：不过滤（保持与“只看失败”语义一致，不额外表达“只看未失败”）。
- 其他值：`400 VALIDATION_ERROR`。

`enabled` 规则：

- 缺省或空串：不过滤。
- `true`：只返回启用 Job。
- `false`：只返回停用 Job。
- 其他值：`400 VALIDATION_ERROR`。

### 4.5 错误码

| HTTP | code | 场景 |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | `page/pageSize` 非法、枚举非法、`needsUpdate/lastFailed/enabled` 非法、`version` 非数字、offset 溢出 |
| 404 | `CLIENT_NOT_FOUND` / `OP_NOT_FOUND` / `WORKFLOW_NOT_FOUND` / `JOB_NOT_FOUND` / `RUN_NOT_FOUND` | 详情接口对象不存在 |
| 500 | `INTERNAL_ERROR` | 数据库查询失败、序列化失败 |

列表查询失败统一返回 `500 INTERNAL_ERROR`，不把数据库错误文本直接暴露给前端；详细错误写日志。

## 5. 数据层设计

### 5.1 通用过滤构造

`src/repo/query.rs` 提供轻量 `SqlFilter`：

```rust
pub struct SqlFilter {
    pub clauses: Vec<String>,
    pub params: Vec<rusqlite::types::Value>,
}

impl SqlFilter {
    pub fn eq(&mut self, col: &str, val: Option<&str>);
    pub fn keyword(&mut self, cols: &[&str], kw: Option<&str>);
    pub fn raw(&mut self, clause: &str, params: Vec<Value>);
    pub fn where_sql(&self) -> String; // 空时返回 "1=1"
}
```

`keyword` 生成：

```sql
instr(lower(COALESCE(col, '')), lower(?)) > 0
```

每个参与匹配的列各绑定一次参数，避免 `LIKE` 通配符转义问题。`lower` 对 ASCII 大小写生效，对中文无影响。

### 5.2 Client

- `ClientFilter { keyword, client_type }`。
- `WHERE`：
  - `keyword` 匹配 `name`、`type`、`binary_path`。
  - `type` 精确匹配。
- `ORDER BY created_at_ms DESC, client_id DESC`。
- 分页 SQL 投影完整行。
- options SQL 只投影 `client_id,name,type`，排序同上。

### 5.3 OP

- `OpFilter { keyword, op_type: Option<String> }`。
- 列表 `/api/ops` 只使用 `keyword`；`type` 仅供 options 使用，若后续列表新增类型筛选再开放。
- `WHERE`：
  - `keyword` 匹配 `name`、`type`、`description`。
  - `type` 精确匹配。
- `ORDER BY created_at_ms DESC, op_id DESC`。
- 列表 SQL 只投影 `op_id,name,type,description,version,timeout_seconds,updated_at_ms`。
- options SQL 只投影 `op_id,name,type,version`。

### 5.4 Workflow

- `WorkflowFilter { keyword, needs_update: Option<bool> }`。
- `needs_update` 表达式：

```sql
EXISTS(
  SELECT 1 FROM workflow_nodes n
  LEFT JOIN ops o ON o.op_id = n.op_id
  WHERE n.workflow_id = w.workflow_id
    AND n.kind = 'op'
    AND (o.op_id IS NULL OR o.version <> n.op_version)
)
```

- 列表 SQL 在 `SELECT` 中复用同一表达式作为 `needs_update`，在 `WHERE` 中按 `needs_update` 过滤。
- `keyword` 匹配 `w.name`、`w.description`。
- `node_count`：

```sql
(SELECT COUNT(*) FROM workflow_nodes n
 WHERE n.workflow_id = w.workflow_id AND n.kind = 'op')
```

- `inputCount` / `outputCount` 继续从 `inputs/outputs` JSON 文本解析；列表只读这两个小字段。
- `ORDER BY w.created_at_ms DESC, w.workflow_id DESC`。

### 5.5 Job

Job 列表使用 CTE 先计算派生列，再分页：

```sql
WITH job_rows AS (
  SELECT
    j.*,
    CASE json_extract(j.target, '$.kind')
      WHEN 'op' THEN (
        SELECT name FROM ops WHERE op_id = json_extract(j.target, '$.opId')
      )
      WHEN 'workflow' THEN (
        SELECT name FROM workflows
        WHERE workflow_id = json_extract(j.target, '$.workflowId')
      )
    END AS target_name,
    CASE json_extract(j.target, '$.kind')
      WHEN 'op' THEN COALESCE((
        SELECT version FROM ops WHERE op_id = json_extract(j.target, '$.opId')
      ), -1) <> json_extract(j.target, '$.opVersion')
      WHEN 'workflow' THEN (
        COALESCE((
          SELECT version FROM workflows
          WHERE workflow_id = json_extract(j.target, '$.workflowId')
        ), -1) <> json_extract(j.target, '$.workflowVersion')
        OR EXISTS(
          SELECT 1 FROM workflow_nodes n
          LEFT JOIN ops o ON o.op_id = n.op_id
          WHERE n.workflow_id = json_extract(j.target, '$.workflowId')
            AND n.kind = 'op'
            AND (o.op_id IS NULL OR o.version <> n.op_version)
        )
      )
      ELSE 1
    END AS needs_update,
    (
      SELECT r.status FROM job_runs r
      WHERE r.job_id = j.job_id
      ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC
      LIMIT 1
    ) AS last_status
  FROM jobs j
),
page_rows AS (
  SELECT * FROM job_rows
  WHERE 1=1
    AND (... keyword ...)
    AND (... needs_update ...)
    AND (... last_status IN ('failed','timeout','cancelled') ...)
  ORDER BY created_at_ms DESC, job_id DESC
  LIMIT ? OFFSET ?
)
SELECT p.*,
  (
    SELECT r.run_id FROM job_runs r
    WHERE r.job_id = p.job_id
    ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC
    LIMIT 1
  ) AS last_run_id
FROM page_rows p
```

说明：

- `JobFilter { keyword, needs_update: Option<bool>, last_failed: Option<bool>, enabled: Option<bool> }`。
- `keyword` 匹配 `j.name`、`target_name`、`j.description`；`needsUpdate` 过滤 `needs_update`；`lastFailed` 过滤 `last_status`；`enabled` 仅供 options 使用，列表接口不解析。
- `last_status` 用于 `lastFailed` 过滤，必须在分页前计算；`last_run_id` 只在 `page_rows` 之后取，保证 `Job.lastRun` 只对当前页计算。
- `target_name` 为 `NULL` 时输出 `"(已删除)"`。
- `last_status` 为 `NULL` 时 `lastFailed=true` 不匹配。
- `COUNT(*)` 使用 `job_rows` + 同一套 `WHERE`（不含 `LIMIT/OFFSET`）。
- 分页查询返回 `last_run_id`；API 层按当前页 ID 批量调用 `last_runs_by_ids` 补 `lastRun`：

```sql
SELECT run_id,status,started_at_ms,finished_at_ms,duration_ms
FROM job_runs
WHERE run_id IN (?, ?, ...)
```

- `last_runs_by_ids` 结果按 `run_id` 建 map，按当前页顺序回填，禁止逐 Job 查询。
- options 只查 `job_id,name,version,enabled,json_extract(target,'$.kind') AS target_kind`，不计算 `lastRun`；`enabled` 与 `needsUpdate` 在 `WHERE` 中过滤，`lastFailed` 不用于 options。

### 5.6 Runs

`RunFilter`：

```rust
pub struct RunFilter {
    pub status: Option<String>,
    pub target_kind: Option<String>,
    pub job_kind: Option<String>,
    pub triggered_by: Option<String>,
    pub workspace: Option<String>,
    pub version: Option<String>,
    pub time_range: Option<String>,
    pub keyword: Option<String>,
}
```

- `from_query(&HashMap<String,String>) -> Result<Self, String>`：列表使用。
- `from_json(&Value) -> Result<Self, String>`：导出使用。
- `to_filter(&self, now_ms: i64) -> SqlFilter`：生成 WHERE。

`WHERE` 规则：

```sql
status = ?
target_kind = ?
job_kind = ?
triggered_by = ?
workspace = ?
CAST(job_version AS TEXT) = ?          -- job_version IS NOT NULL
CAST(started_at_ms AS INTEGER) >= ?    -- started_at_ms IS NOT NULL
instr(lower(name), lower(?)) > 0 OR instr(lower(target_name), lower(?)) > 0
```

`ORDER BY COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) DESC,
          CAST(created_at_ms AS INTEGER) DESC,
          run_id DESC`

`list_runs_page`：

1. 在同一读事务内执行 `COUNT(*)` 与分页 SELECT。
2. SELECT 只取列表字段，不取 `inputs`，不查 `step_records`。
3. 返回 `(Vec<Value>, i64)`。

`list_runs_filtered`：

1. 复用 `RunFilter` 的 WHERE。
2. 按同一排序取全量 `run_id`，逐条 `run_by_id` 取完整 `steps`。
3. 仅供 `POST /api/runs/export` 使用；导出响应仍返回 `count`、`detailCount`。

`failed_steps_by_run_ids`：

```sql
SELECT run_id, step_id, op_name
FROM (
  SELECT run_id, step_id, op_name,
         ROW_NUMBER() OVER (
           PARTITION BY run_id
           ORDER BY CAST(created_at_ms AS INTEGER) DESC,
                    activation_seq DESC,
                    retry_seq DESC
         ) AS rn
  FROM step_records
  WHERE run_id IN (?, ?, ...)
    AND status IN ('failed', 'timeout')
) t
WHERE rn = 1
```

- 返回按 `run_id` 索引的 map；列表项无记录时 `failedStep=null`。
- `canRetry` 判定使用 `failedStep != null` 作为“存在失败步骤”。

`retry_context_by_ids`：

```rust
pub fn retry_context_by_ids(
    conn: &Connection,
    wf_ids: &[String],
    job_ids: &[String],
) -> (HashMap<String, Value>, HashMap<String, Value>)
```

- 一次查询当前页涉及的 Workflow 摘要（`workflow_id IN (...)`）与 Job 摘要（`job_id IN (...)`）。
- 返回两个 map；不存在的 ID 不在 map 中。
- `runs_list` 只调用一次，禁止逐条 `wf_by_id` / `job_by_id`。

`canRetry` 计算：

1. 状态必须是 `success/failed/timeout/cancelled`。
2. `target.kind` 必须是 `workflow`。
3. 从 `retry_context_by_ids` 取 Workflow 摘要，不存在 → 失败。
4. Workflow `needsUpdate=true` → 失败。
5. 从 `retry_context_by_ids` 取 Job 摘要，Job 存在且 `needsUpdate=true` → 失败。
6. Workflow 版本与 `target.workflowVersion` 不一致 → 失败。
7. `failedStep == null` → 失败。
8. 以上通过 → `canRetry=true`。

### 5.7 事务与一致性

- 每个分页查询在同一个 `rusqlite::Connection` 上开启 `TransactionBehavior::Deferred` 读事务。
- `COUNT(*)` 与 `SELECT ... LIMIT/OFFSET` 在同一事务内执行，提交后返回。
- 不在 `COUNT(*)` 和分页 SELECT 之间插入任何写操作。
- `db(&app, ...)` 已经保证一次闭包使用同一个连接；repo 内部再开事务，不跨连接。

### 5.8 索引设计

新增索引（`resource/schema.sql` 与启动初始化逻辑同步）：

```sql
CREATE INDEX IF NOT EXISTS idx_clients_created ON clients(created_at_ms DESC, client_id DESC);
CREATE INDEX IF NOT EXISTS idx_ops_created ON ops(created_at_ms DESC, op_id DESC);
CREATE INDEX IF NOT EXISTS idx_workflows_created ON workflows(created_at_ms DESC, workflow_id DESC);
CREATE INDEX IF NOT EXISTS idx_jobs_created ON jobs(created_at_ms DESC, job_id DESC);
CREATE INDEX IF NOT EXISTS idx_runs_job_created ON job_runs(job_id, CAST(created_at_ms AS INTEGER) DESC, run_id DESC);
CREATE INDEX IF NOT EXISTS idx_runs_list_order ON job_runs(
  COALESCE(CAST(started_at_ms AS INTEGER), CAST(created_at_ms AS INTEGER)) DESC,
  CAST(created_at_ms AS INTEGER) DESC,
  run_id DESC
);
CREATE INDEX IF NOT EXISTS idx_steps_run_status ON step_records(run_id, status);
```

说明：

- `idx_runs_job_created` 覆盖 Job 最近一次运行的 `job_id + CAST(created_at_ms)` 排序。
- `idx_runs_list_order` 覆盖 Runs 列表的 `COALESCE(started_at_ms, created_at_ms)` 排序。
- `idx_steps_run_status` 覆盖 Runs 列表批量取失败步骤。
- `idx_*_created` 覆盖各管理列表的 `created_at_ms DESC + 主键 DESC` 排序。
- 现有 `idx_clients_type`、`idx_ops_type`、`idx_ops_name`、`idx_workflows_name`、`idx_jobs_enabled`、`idx_jobs_name` 保留。
- 用 `EXPLAIN QUERY PLAN` 验证：分页查询应命中上述索引，不出现 `SCAN` 全表扫描；如果 SQLite 选择全表扫描，按实际计划调整索引列顺序。

## 6. 前端设计

### 6.1 通用列表控制器 `list-page.js`

```js
var clientList = ListPage.create({
  endpoint: '/api/clients',
  defaultPageSize: 10,
  filterIds: ['clientSearch'],
  buildParams: function () {
    return { keyword: document.getElementById('clientSearch').value.trim() };
  },
  render: renderClientRows,
  onState: renderClientPager
});
```

说明：

- `filterIds` 只放标准表单控件（`input` / `select`）。chip 按钮（Workflow、Job）不放入 `filterIds`，点击后更新页面自己的 chip 状态再调用 `ListPage.filterChanged()`。
- `buildParams` 除读取 `filterIds` 外，也读取页面自己的 chip 状态，保证 `refreshCurrent()` 能带回当前 chip 筛选。
- `onState` 不是必须项；页面需要统一更新分页条时可传。`render(items, meta)` 负责表格，`onState(meta)` 负责分页条、总数和空态；两者都收到 `{page,pageSize,total,items}`。
- 文本搜索输入防抖 300ms 后调用 `filterChanged()`；`select` / chip 变化立即调用。

控制器状态：

```js
{
  page: 1,
  pageSize: 10,
  total: 0,
  items: [],
  requestSeq: 0,
  loading: false,
  lastError: null,
  emptyPagePolicy: 'previous'
}
```

- `emptyPagePolicy`：管理列表默认 `previous`（回退一页）；Runs 配置为 `last`（收敛到最后一页）。

公开方法：

| 方法 | 行为 |
| --- | --- |
| `reload({resetPage})` | 组装参数，`resetPage=true` 时 `page=1`；发请求 |
| `refreshCurrent()` | 保持 `page/pageSize/筛选`，重新请求当前页 |
| `setPage(page)` | 设置页码并请求 |
| `setPageSize(size)` | 设置 `pageSize`，`page=1`，请求 |
| `filterChanged()` | 筛选变化，`page=1`，请求 |
| `getState()` | 返回当前状态快照 |
| `handleEmptyPage(total)` | 当前页为空且 `page>1` 时按 `emptyPagePolicy` 回退一页或收敛到最后一页，并重请求 |

请求流程：

1. `requestSeq += 1`，记录 `seq`。
2. `URLSearchParams` 写入 `page`、`pageSize`、`buildParams()` 的非空值。
3. `mockFetch(url)`。
4. 响应返回时若 `seq !== requestSeq`，丢弃。
5. 若 `resp.error`，设置 `lastError`，渲染错误态，不清空旧数据。
6. 若 `items.length === 0 && page > 1`，按 `emptyPagePolicy` 回退一页或收敛到最后一页，重请求一次；只重试一次。
7. 更新 `items/total/page/pageSize`，调用 `render` 与 `onState`。

### 6.2 页面改造

| 页面 | 删除的本地状态 | 新状态 | 关键改动 |
| --- | --- | --- | --- |
| `client.html` | `allClients`、`fetchedClients`、本地 `applyClientFilters`、`slice` | `clientList` | 搜索走服务端；如页面后续新增类型筛选，再传 `type`；分页条由 `clientList` 驱动 |
| `op.html` | `allOps`、`fetchedOps`、本地 `applyOpFilters` | `opList` | 列表只渲染当前页；详情按 `opId` 拉 |
| `workflow.html` | `allWorkflows`、`fetchedWorkflows`、本地 `applyWorkflowFilters` | `workflowList` | 列表/编辑器分离；`selectWfChip` 更新 `wfChipFilter` 后调用 `workflowList.filterChanged()`；`needs_update→needsUpdate=true`、`synced→needsUpdate=false`、`all→不传` |
| `job.html` | `allJobs`、`fetchedJobs`、本地 `applyJobFilters` | `jobList` | 下拉框走 options；列表 `targetName/lastRun` 用服务端字段；`selectJobChip` 更新 `jobChipFilter` 后调用 `jobList.filterChanged()`；`needs_update→needsUpdate=true`、`synced→needsUpdate=false`、`all→不传`；`last_failed→lastFailed=true`，其余 chip 不传 `lastFailed`；选择 OP 时先 `ensureOpDetail` 再渲染入参 |
| `index.html` | `allRuns`、`fetchedRuns`、本地 `applyFilters` | `runsList` | 自动刷新保持状态；失败节点用 `failedStep` |

控制器配置：

| 控制器 | endpoint | 默认 pageSize | filterIds | 额外参数 |
| --- | --- | --- | --- | --- |
| `clientList` | `/api/clients` | 10 | `clientSearch` | 无 |
| `opList` | `/api/ops` | 10 | `opSearch` | 无 |
| `workflowList` | `/api/workflows` | 10 | `wfSearch` | chip 状态映射 `needsUpdate` |
| `jobList` | `/api/jobs` | 10 | `jobSearch` | chip 状态映射 `needsUpdate/lastFailed` |
| `runsList` | `/api/runs` | 10 | 见 6.5 | 无 |
| `opLibList` | `/api/ops/options` | 1000 | `opLibSearch` | 无 |

### 6.3 `api.js` 缓存改造

`api.js` 保留函数名，改变语义，减少页面改动：

| 旧语义 | 新语义 |
| --- | --- |
| `CLIENTS/OPS/WORKFLOWS/JOBS` 全量列表 | options 轻量缓存（默认 1000 条） |
| `RUNS` 全量列表 | 删除全量缓存；Runs 页只维护当前页 |
| `__listLoaded` | `__optionsLoaded` |
| `ensureClients()` 拉 `/api/clients` | 拉 `/api/clients/options?page=1&pageSize=1000` |
| `ensureOps()` 拉 `/api/ops` | 拉 `/api/ops/options?page=1&pageSize=1000` |
| `ensureWorkflows()` / `ensureJobs()` | 对应 options |
| `__refreshCache` 对 GET 列表 refill | 不再因列表请求 refill；只处理 options 和详情 |
| `targetNameOf` 依赖 OP/Workflow 全量 | 优先 `job.targetName` |
| `lastRunSummaryOf` 依赖 `RUNS` | 优先 `job.lastRun` |
| `canRetryOf` 依赖 `RUNS` | 优先 `run.canRetry`；详情仍可调 `/can-retry` |
| `failedStepOf` 依赖 `run.steps` | 优先 `run.failedStep`；详情回退 `run.steps` |

缓存规则：

- `CLIENTS/OPS/WORKFLOWS/JOBS` 只保存 options 轻量项或详情项，均不是“全量权威集合”。
- `OP_BY_ID`、`WORKFLOW_BY_ID`、`JOB_BY_ID`、`CLIENT_BY_ID` 保持“已知实体”语义；详情响应 upsert。
- `RUN_BY_ID` 只保存已加载的 Run 详情，不再由列表填充。
- `__refreshCache` 先取 `pathname = path.split('?')[0]`，再用 `pathname` 做路由匹配与 `parts` 拆分；带 query 的 `/api/ops/options?page=1...` 必须能正确 refill。
- `__refreshCache` 对 `GET /api/ops/options` 等 options 路径调用 `__refill`；对详情路径调用 `__upsert`；对列表路径不处理。
- `targetExists` 改为：若 options 未加载返回 `true`，避免错误否定；若已加载则按 map 判断。

### 6.4 Workflow 编辑器

#### OP 库

- `OP_LIB` 不再等于 `OPS`；改为 `opLibList` 的 `items`。
- `opLibList` 使用独立 `ListPage.create({ endpoint: '/api/ops/options', defaultPageSize: 1000, ... })`，不与主列表共享页码。
- 初始请求 `/api/ops/options?page=1&pageSize=1000&keyword=`。
- 搜索框 `oninput` 防抖 300ms，调用 `opLibList.filterChanged()`，`page=1`。
- 上一页/下一页调用 `opLibList.setPage`；分页条展示 `total`。
- 拖拽数据只使用 `op.opId/name/type/version`。

#### 拖拽创建

```js
canvas.addEventListener('drop', function (e) {
  if (!dragOp) return;
  var op = dragOp;
  dragOp = null;
  ensureOpDetail(op.opId).then(function (detail) {
    createNode(detail, x, y);
  }).catch(function () {
    showToast('加载 OP 详情失败，未创建节点');
  });
});
```

- 异步加载期间可显示 `showToast('正在加载 OP…')`，不阻塞画布。
- 详情加载失败不创建半成品节点。

#### 打开编辑器/详情

- `openEditor(workflowId)`：先 `ensureWorkflowDetail(workflowId)`，再收集 `nodes[].opId` 去重，`Promise.all` 拉详情。
- 全部详情就绪后再 `renderCanvas`，避免 `OP_BY_ID[n.opId]` 为空导致超时/入参显示缺失。
- 已引用但不在当前 OP 库页的 OP，通过 `ensureOpDetail(opId)` 单独拉取并缓存。
- `refreshOutdatedNodes`、`nodeOpTitle`、节点配置、输出选择统一从 `OP_BY_ID` 详情读取。
- `validateWorkflowOf` 在详情未齐时先拉详情，再执行本地校验；保存失败时仍以后端校验为准。

### 6.5 Runs 页面

#### 状态

```js
var runsList = ListPage.create({
  endpoint: '/api/runs',
  defaultPageSize: 10,
  emptyPagePolicy: 'last',
  filterIds: ['searchInput', 'typeFilter', 'sourceFilter', 'triggerFilter', 'statusFilter', 'workspaceFilter', 'versionFilter', 'timeFilter'],
  buildParams: currentRunFilters,
  render: renderRunRows,
  onState: renderRunPager
});
```

参数映射：

| 控件 id | 请求参数 |
| --- | --- |
| `searchInput` | `keyword` |
| `typeFilter` | `targetKind` |
| `sourceFilter` | `jobKind` |
| `triggerFilter` | `triggeredBy` |
| `statusFilter` | `status` |
| `workspaceFilter` | `workspace` |
| `versionFilter` | `version` |
| `timeFilter` | `timeRange` |

#### 刷新

- 手动刷新按钮 → `runsList.refreshCurrent()`。
- 自动刷新定时器 → `runsList.refreshCurrent()`。
- 搜索/筛选变化 → `runsList.filterChanged()`。
- 翻页 → `runsList.setPage(page)`。
- 改 `pageSize` → `runsList.setPageSize(size)`。
- 刷新不重建筛选控件，不重置 `lastListStructure`。

#### 当前页收敛

`ListPage.reload` 在响应后执行：

```js
var totalPages = Math.max(1, Math.ceil(total / pageSize));
if (items.length === 0 && page > totalPages) {
  page = totalPages;
  return reload({ resetPage: false, _retry: true });
}
```

- 只自动重试一次，避免死循环。
- 第 3 页总数变少到只剩 2 页时，收敛到第 2 页并请求第 2 页数据。
- Runs 自动/手动刷新走“收敛到最后一页”；通用删除导致的空页仍按 6.1 回退一页。

#### 结构对比

- 当前页 `runId` 列表不变：只更新行内 `status/duration/finishedAt/canRetry` 等字段。
- 当前页 `runId` 列表变化：重绘表格。
- 不再使用全量 `RUNS` 做 `lastListStructure`。

#### 导出

- 导出弹窗展示当前筛选的 `total`（Run 条数）。
- 明细条数不在前端预计算；导出完成后使用后端返回的 `count`、`detailCount` 更新文件名与提示。
- `POST /api/runs/export` 继续全量导出，filters 与列表同源。

#### 深链

- `?runId=...` 直接打开详情：`mockFetch('/api/runs/'+encodeURIComponent(id))`，不扫描 `RUNS`。
- 返回列表时使用初始 `page=1&pageSize=10` 与空筛选。

### 6.6 下拉框与名称解析

- Client 选择器：`ensureClients()` → `/api/clients/options?pageSize=1000`。
- OP 选择器：`ensureOps()` → `/api/ops/options?pageSize=1000`。
- Workflow 选择器：`ensureWorkflows()` → `/api/workflows/options?pageSize=1000`。
- Job 选择器：`ensureJobs()` → `/api/jobs/options?pageSize=1000`。
- 需要入参、出参、超时、节点等详情时，按 ID 调详情接口。
- 名称解析未命中 options 时，带 `keyword` 再查 options；仍不唯一则报错，不猜。
- options `total` 超过 1000 时提示“结果超过 1000 条，请输入关键词缩小范围”，不静默截断。

## 7. CLI 设计

### 7.1 HTTP query

`src/cli/http.rs` 增加：

```rust
pub fn get_query(&self, path: &str, params: &[(&str, String)]) -> Result<Value, String>
```

- 使用 `url::form_urlencoded` 或 `reqwest::Url::parse_with_params` 构造 query。
- 空值参数不拼接。
- 失败返回明确错误文本，包含 path 和状态码。

### 7.2 列表分页与快照

`src/cli/commands/entity.rs::list` 与 `runs.rs::list` 共用：

```rust
const SNAPSHOT_PAGE_SIZE: u32 = 1000;

fn fetch_all_pages(api: &ApiClient, path: &str, filters: &[(String, String)])
    -> Result<(Vec<Value>, i64), String>
```

流程：

1. 请求 `page=1&pageSize=1000` + filters。
2. 读取 `items/total/page/pageSize`。
3. `total` 为 0 时直接返回空。
4. 循环 `page=2..`，直到累计条数达到 `total`。
5. 每页校验 `items.len() <= pageSize`，否则报接口违约。
6. 返回全量筛选结果与 `total`。

快照：

- `snapshot::save(kind, base_url, filters, items)` 保存筛选后的全量顺序。
- 快照 `total` 使用接口 `total`，不是累计数组长度；两者不一致时报错。
- 序号从 1 开始，基于快照顺序，翻页稳定。

终端展示：

- 无 `--page`：按 `page=1` 展示第 1 页；entity list 默认 `pageSize=10`，runs list 默认 `pageSize=20`。
- 有 `--page`：从快照取目标页，`pageSize` 使用用户值；未传 `--page-size` 时用默认值。
- `runs list --all`：显式要求展示全部匹配项时，取快照全部；`--page-size` 仍受 1~1000 限制。
- 除 `--all` 外，终端不展示快照全量。
- 不再调用 `filter_items`、`matches`、`sort` 做本地筛选/排序。

### 7.3 名称解析

`src/cli/resolve.rs::resolve_entity`：

1. 纯数字 → 查快照序号，命中返回。
2. 32 位十六进制 → 视为 ID，直接返回。
3. 其他 → 调 options 接口 `keyword=输入&pageSize=1000`，按 `name` 精确匹配。
4. 精确匹配 0 条 → `ENTITY_NOT_FOUND`。
5. 精确匹配多条 → `ENTITY_AMBIGUOUS`，提示使用 ID。
6. 仍支持快照优先：快照内按名称精确匹配，命中返回。

### 7.4 CLI 输出

- 列表 JSON 输出增加 `page`、`pageSize`、`total`。
- 删除 `page_size` 字段。
- 文本输出格式保持现有列，不新增全量提示。

## 8. 关键流程与时序

### 8.1 列表分页

```plantuml
@startuml
actor User
participant "页面" as Page
participant "ListPage" as LP
participant "API" as API
participant "Repo" as Repo
database DB as DB

User -> Page : 点击下一页
Page -> LP : setPage(2)
LP -> LP : requestSeq++
LP -> API : GET /api/clients?page=2&pageSize=10&keyword=...
API -> Repo : list_clients_page(filter,2,10)
Repo -> DB : BEGIN
Repo -> DB : COUNT(*) WHERE ...
Repo -> DB : SELECT ... LIMIT 10 OFFSET 10
DB --> Repo : total, rows
Repo -> DB : COMMIT
Repo --> API : (rows,total)
API --> LP : {items,total,page:2,pageSize:10}
LP -> LP : seq 校验
LP -> Page : render(items)
Page --> User : 只渲染 10 行
@enduml
```

### 8.2 Runs 自动刷新

```plantuml
@startuml
participant "定时器" as Timer
participant "runsList" as List
participant "API" as API

Timer -> List : refreshCurrent()
List -> List : 读取当前 page/pageSize/筛选控件
List -> List : requestSeq++
List -> API : GET /api/runs?page=3&pageSize=50&status=failed...
API --> List : {items,total,page:3,pageSize:50}
alt seq 不是最新
  List -> List : 丢弃响应
else 当前页不存在
  List -> List : page=totalPages
  List -> API : GET 最后一页
else 正常
  List -> List : 更新 items/total
end
List -> List : Run ID 列表未变则 patch 行内，否则重绘
@enduml
```

### 8.3 Workflow 拖拽创建

```plantuml
@startuml
actor User
participant "OP 库" as Lib
participant "workflow.html" as Page
participant "API" as API

User -> Lib : 拖动 OP（轻量项）
User -> Page : drop 到画布
Page -> API : GET /api/ops/{opId}
API --> Page : 完整 OP（inputs/outputs/timeoutSeconds）
Page -> Page : createNode(detail, x, y)
Page -> Page : 生成 bindings
Page --> User : 节点出现
@enduml
```

## 9. 技术选型与理由

| 决策 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 分页方式 | Offset (`LIMIT/OFFSET`) | 现有契约有页码，支持跳页；数据量在 SQLite 可控范围 | 游标分页：无法直接跳页，改动面大 |
| 过滤位置 | SQL `WHERE` | `COUNT(*)` 与分页同源，避免全量传输 | 前端过滤：违反本需求；后端内存过滤：仍全量读库 |
| 分页模块 | 新建 `src/api/paging.rs` | 五个列表统一校验与响应，删除伪分页函数 | 复用 `history.rs::page_args`：默认值和上限不同，耦合 |
| 筛选构造 | `src/repo/query.rs::SqlFilter` | 列表/options/导出共用，避免三套口径 | 每个函数手写 SQL：重复、易漂移 |
| Job 派生字段 | CTE + 批量补 `lastRun` | `needsUpdate/lastFailed` 必须分页前过滤；`lastRun` 只需当前页 | 逐 Job 查询：N+1；全量加载：内存浪费 |
| Run 列表 | 摘要 + `failedStep` | 列表不需要 `steps`；失败节点列可独立满足 | 返回完整 `steps`：响应体过大 |
| Runs 导出 | 复用 `RunFilter` + 全量 `run_by_id` | 保持全量导出，同时与列表同口径 | 另写一套过滤：口径漂移 |
| 前端分页 | 共享 `list-page.js` | 五个页面行为一致，减少重复 | 每页各写一套：易分叉 |
| OP 库 | options + 详情缓存 | 1000 条/页只取轻量字段；节点按需拉详情 | 全量 OP：违反严格分页 |
| Runs 导出条数 | 使用 `total` + 导出响应 | 不在前端预计算明细，避免全量拉取 | 新增 preview 接口：超出本需求 |
| CLI 快照 | 1000/页循环拉取 | 保留序号语义，后端仍严格分页 | 一次 `pageSize=total`：超过 1000 被拒 |

## 10. 异常处理与降级

| 场景 | 处理 |
| --- | --- |
| `page/pageSize` 非法 | 400 `VALIDATION_ERROR`，不进入 repo |
| 枚举值非法 | 400 `VALIDATION_ERROR`，错误信息包含参数名 |
| `version` 非数字 | 400 `VALIDATION_ERROR` |
| offset 溢出 | 400 `VALIDATION_ERROR` |
| 页码越界 | 200 + 空 `items` + 原 `total`；前端按空态展示 |
| 数据库查询失败 | 500 `INTERNAL_ERROR`；日志记录 SQL 上下文，不回显数据库错误 |
| 前端请求失败 | 列表显示错误态与重试按钮；保留旧数据，不静默当空列表 |
| 旧请求晚到 | `requestSeq` 不匹配直接丢弃 |
| 当前页被删除空 | 自动回退一页，只重试一次 |
| OP 详情加载失败 | Toast 提示；不创建半成品节点；保留拖拽前状态 |
| Workflow 详情节点 OP 缺失 | 节点显示 `(已删除)`/opId；不阻断画布打开；保存时按后端校验 |
| Job target 被删除 | `targetName="(已删除)"`；`needsUpdate=true`；`lastRun` 正常展示 |
| Runs 目标被删除 | `canRetry=false` 并给出原因；重跑由后端 404 兜底 |
| 导出失败 | 错误 Toast；保留当前筛选与分页，不清空 |
| options 超过 1000 条 | 前端提示“结果超过 1000 条，请输入关键词缩小范围”；不静默截断 |

## 11. 性能与容量

- 单页上限 1000，管理列表默认 10；响应体上限由 `pageSize` 控制。
- 每个列表请求的 DB 查询次数：
  - Client/OP/Workflow：1 次 COUNT + 1 次分页 SELECT。
  - Job：1 次 COUNT + 1 次分页 SELECT + 1 次 `lastRun` 批量查询。
  - Runs：1 次 COUNT + 1 次分页 SELECT + 1 次失败步骤批量 + 1 次 Workflow 批量 + 1 次 Job 批量。
- 禁止逐条查询 `lastRun`、`canRetry`、`needsUpdate`。
- `COUNT(*)` 与分页查询同事务，避免总数与当前页不一致。
- 用 `EXPLAIN QUERY PLAN` 检查：
  - `clients/ops/workflows/jobs` 按 `created_at_ms` 排序使用索引。
  - `job_runs(job_id, CAST(created_at_ms))` 覆盖 Job 最近运行。
  - `job_runs` 排序表达式索引覆盖 Runs 列表排序。
  - `step_records(run_id, status)` 覆盖失败步骤。
- 容量基线：以现有测试数据与生产快照为基线；10 万级 `job_runs` 下单页查询不出现全表扫描。若执行计划仍全表扫描，按实际计划调整索引列顺序或增加覆盖索引。
- CLI 快照内存为 `O(total)`，属于快照语义的必要成本；单页仍 1000，避免单次响应过大。

## 12. 安全与权限

- 不改变认证、授权和路由鉴权方式。
- 所有筛选参数使用 rusqlite 参数绑定，不拼接用户输入。
- 动态 SQL 只允许静态列名和白名单子句；枚举值先校验再绑定。
- options 返回字段少于列表，不扩大数据可见范围。
- 错误响应不返回数据库路径、SQL 文本、堆栈。
- `keyword` 仅用于 `instr` 包含匹配，不解释为 SQL 或 LIKE 模式。

## 13. 兼容性与迁移

### 13.1 破坏性变更

- 请求只接受 `pageSize`，不再接受 `page_size`。
- 五个列表不再返回无界全量；旧前端、旧 CLI、旧测试必须同批更新。
- OP 列表不再返回 `inputs/outputs`；依赖这些字段的调用方改走详情或 options。
- Runs 列表不再返回 `steps`；依赖 `steps` 的调用方改走 Run 详情或 `failedStep`。

### 13.2 发布顺序

1. 后端：分页模块、repo、五个 handler、options 路由、索引。
2. 前端：`list-page.js`、`api.js`、五个页面、Workflow 编辑器、Runs 刷新。
3. CLI：`get_query`、分页快照、名称解析。
4. 测试与文档：单元/接口/UI/CLI 回归，接口文档改 `pageSize`。

后端与前端/CLI 必须同一版本发布，不支持新旧混跑。

### 13.3 数据迁移

- 无业务数据迁移。
- 索引使用 `CREATE INDEX IF NOT EXISTS`，启动时幂等创建。
- 回滚：回退本次提交即可；新增索引可保留，不影响旧版本。

### 13.4 灰度与回滚

- 本项目为本地/单实例工具，不做灰度。
- 回滚检查点：后端接口测试通过、UI 分组测试通过、CLI 集成测试通过。
- 若上线后发现分页口径错误，回退到上一提交；数据库索引无需删除。

## 14. 可测性与可观测性

### 14.1 测试切入点

- `src/api/paging.rs`：`page/pageSize` 默认值、边界、非法值、offset 溢出。
- `src/repo/*`：每个列表的过滤、`COUNT`、分页、排序稳定性、options 字段裁剪。
- `src/api/*`：五个列表响应结构、options 路由不被 `/:id` 捕获、错误码。
- `resource/ui/*`：请求 URL 带 `page/pageSize/筛选`、DOM 行数与当前页一致、刷新保持状态。
- `src/cli/*`：请求参数、快照循环、序号稳定、options 名称解析。

### 14.2 日志

- 沿用现有 `tower-http` TraceLayer 和 `log`。
- 列表解析失败记录 `warn`，包含参数名和值，不记录敏感数据。
- 数据库查询失败记录 `error`，包含资源名、page、pageSize、filter 键，不记录完整 SQL 参数值。
- 不新增指标系统；以现有日志和测试作为可观测性手段。

### 14.3 验证命令

- `cargo test`
- `cargo test --test <ui/cli 测试目标>`（按项目现有测试组织）
- UI 分组执行：`pytest tests/ui -k <group>`（按项目现有脚本）
- `EXPLAIN QUERY PLAN` 手工核对索引

## 15. 风险与待确认项

| 风险 | 影响 | 应对 | 决策人 |
| --- | --- | --- | --- |
| 严格分页破坏旧调用 | CLI、测试、下拉框拿不到数据 | 同批改造全部调用方；接口文档同步；不保留无界响应 | 开发 |
| 筛选与分页顺序错误 | `total` 与 `items` 不一致 | 统一 `SqlFilter`；先 WHERE 再 COUNT/LIMIT；筛选后分页测试 | 开发 |
| Job CTE 子查询慢 | Job 列表响应变慢 | 补 `job_runs(job_id, CAST(created_at_ms))` 表达式索引；`EXPLAIN` 验证；必要时拆批量查询 | 开发 |
| Runs 批量补字段出现 N+1 | 每页多次查询 | 按当前页 ID 批量查询；禁止逐条 `run_by_id` | 开发 |
| Runs 自动刷新覆盖用户操作 | 筛选清空、页码跳回 | `requestSeq`；刷新参数从控件读取；不重建控件 | 开发 |
| 页码漂移 | 新数据插入后同页内容变化 | 排序追加唯一键；产品明确保留页码语义 | 产品/开发 |
| 测试依赖全量列表 | 大量 UI 用例失败 | 测试辅助改 `pageSize=1000` 或逐页聚合 | 测试 |
| Workflow 编辑器依赖全量 OP | 节点绑定缺失 | options + 详情缓存 + 打开编辑器预取 | 开发 |
| 1000 条页面上限 | 超过 1000 条无法一次展示 | OP 库翻页；下拉框关键词缩小范围 | 产品/开发 |
| `page_size` 旧调用 | 旧客户端参数被忽略 | 文档明确破坏性变更；同批升级 | 开发 |

待确认项：无。Runs 导出条数展示已按“列表用 `total`、导出后用后端 `count/detailCount`”确认。

## 16. 设计决策记录

| 编号 | 决策 | 结论 | 理由 |
| --- | --- | --- | --- |
| ADR-01 | 分页方式 | Offset 分页 | 支持页码跳转，符合现有契约 |
| ADR-02 | 分页模块 | 新建 `src/api/paging.rs` | 统一校验与响应，避免复制 history 默认值 |
| ADR-03 | 筛选构造 | `SqlFilter` + 每资源 Filter | 列表/options/导出共用，减少口径漂移 |
| ADR-04 | Runs 列表 | 摘要 + `failedStep` | 不返回 `steps`，满足失败节点与重试判定 |
| ADR-05 | 前端状态 | `list-page.js` 统一控制器 | 五页行为一致，序列号/空页回退集中实现 |
| ADR-06 | OP 数据 | options 轻量 + 详情缓存 | 严格分页与编辑器详情兼得 |
| ADR-07 | CLI 快照 | 1000/页循环拉取 | 保留序号语义，不要求后端无界响应 |
| ADR-08 | Runs 导出条数 | 使用 `total` + 导出响应 | 避免前端为展示条数拉全量 |
