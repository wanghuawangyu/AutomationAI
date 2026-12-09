# 列表排序与 Job 筛选 技术设计

## 1. 设计目标与约束

### 1.1 设计目标

- 为 Client、OP、Workflow、Job、运行历史五个列表提供统一的后端排序能力。
- 默认排序统一为创建时间降序，运行历史从开始时间降序切换为创建时间降序。
- 排序必须先作用于过滤后的全量结果，再分页，保证跨页顺序稳定。
- Job 列表增加触发方式、是否启动、最近运行结果三组后端筛选，并与现有同步状态、关键词按 AND 组合。
- 排序和筛选状态只保留在当前页面内存中，页面内操作不整页刷新。
- OP / Workflow / Job 各自的执行历史界面不改动。

### 1.2 技术约束

- 后端为 Rust + axum + SQLite，列表统一走 `repo` 层的分页查询。
- 前端为 `resource/ui/` 下的静态 HTML + 原生 JS，无 npm、无打包器，不引入构建链。
- `COUNT(*)` 与当前页查询必须在同一读事务内完成，继续使用现有 `list_*_page` 结构。
- 不新增数据库字段，不改变现有列表响应字段、分页参数、空页回退和导出语义。
- 单个函数体不超过 120 行；新增逻辑按职责拆分。
- 文档与代码使用 UTF-8 无 BOM、LF；不自动执行 `git add` / `commit` / `push`。

### 1.3 设计边界

- 不实现多列组合排序、拖拽排序、排序规则配置。
- 不实现跨页面记忆，不写 URL、`localStorage`、`sessionStorage`。
- 不改变 OP / Workflow / Job 执行历史 tab 的列、筛选、排序和分页。
- 不改变列表业务字段展示；仅运行历史“结果”表头文案改为“结果 / 耗时”。

## 2. 总体架构

### 2.1 系统上下文

```plantuml
@startuml
actor User
participant "管理页面\n(client/op/workflow/job/index)" as UI
participant "ListPage\nlist-page.js" as LP
participant "axum API\napi/*.rs" as API
participant "repo 层\nrepo/*.rs" as Repo
database "SQLite" as DB

User --> UI : 点击表头 / 修改筛选
UI --> LP : setSort / filterChanged
LP --> API : GET 列表?page&pageSize&sortBy&sortOrder&filters
API --> API : 校验分页、排序、筛选参数
API --> Repo : list_*_page(filter, sort, pageSize, offset)
Repo --> DB : COUNT + 当前页查询（同一读事务）
DB --> Repo : 结果
Repo --> API : items + total
API --> LP : JSON
LP --> UI : 重绘列表与分页
@enduml
```

### 2.2 分层职责

| 层 | 职责 | 不负责 |
| --- | --- | --- |
| 页面 HTML | 定义表头、筛选控件、容器和页面级状态 | 不拼排序 SQL，不直接发请求 |
| `list-page.js` | 分页状态机、排序状态、请求序列号、URL 参数 | 不决定业务排序字段 |
| axum API | 解析并校验 `sortBy` / `sortOrder` / Job 筛选参数，映射错误码 | 不拼 SQL 列名 |
| repo 层 | 字段白名单到固定 SQL 表达式的映射、过滤与分页查询 | 不处理 HTTP 状态码 |
| SQLite | 执行过滤、排序、分页 | 不感知页面状态 |

### 2.3 依赖方向

`resource/ui/*.html` → `list-page.js` → HTTP API → `api/*.rs` → `repo/*.rs` → `schema.sql` / SQLite。

排序字段只允许从 repo 层白名单进入 SQL；前端传入的 `sortBy` 不直接作为列名或 SQL 片段使用。

## 3. 模块划分与职责

| 模块 / 文件 | 职责 | 主要改动 |
| --- | --- | --- |
| `src/repo/query.rs` | 通用排序模型与解析 | 新增 `SortDirection`、`ListSort`、`parse_sort`、排序 SQL 生成辅助 |
| `src/repo/client.rs` | Client 列表查询 | 新增 `parse_client_sort`；`list_clients_page` / `page_client_rows` 接收排序 |
| `src/repo/op.rs` | OP 列表查询 | 新增 `parse_op_sort`；分页查询接收排序 |
| `src/repo/workflow.rs` | Workflow 列表查询 | 新增 `parse_workflow_sort`；分页查询接收排序 |
| `src/repo/job.rs` | Job 列表、筛选、最新 Run 派生 | 扩展 `JobFilter`；分页 CTE 增加 `last_run_at`；新增 `parse_job_sort` |
| `src/repo/run.rs` | 运行历史列表与导出 | 新增 `parse_run_sort`、分页排序；导出保留旧排序 |
| `src/api/client.rs` | Client 列表接口 | 解析排序，非法参数返回 400 |
| `src/api/op.rs` | OP 列表接口 | 解析排序，非法参数返回 400 |
| `src/api/workflow.rs` | Workflow 列表接口 | 解析排序，非法参数返回 400 |
| `src/api/job.rs` | Job 列表接口 | 解析排序和新增筛选参数，非法参数返回 400 |
| `src/api/run.rs` | 运行历史列表接口 | 解析排序，非法参数返回 400 |
| `resource/schema.sql` | 运行历史默认排序索引 | 新增 `idx_runs_created` |
| `resource/ui/list-page.js` | 列表状态机 | 新增排序状态、`setSort`、表头 helper、排序事件绑定 |
| `resource/ui/list-page.css` | 列表通用样式 | 新增可排序表头、排序指示器样式 |
| `resource/ui/client.html` | Client 列表 | 名称、最后更新时间表头可排序 |
| `resource/ui/op.html` | OP 列表 | 名称、最后更新时间表头可排序 |
| `resource/ui/workflow.html` | Workflow 列表 | 名称、最后更新时间表头可排序 |
| `resource/ui/job.html` | Job 列表 | 名称、最近运行时间、最后更新时间可排序；新增三组筛选 |
| `resource/ui/index.html` | 运行历史 | 名称、Target、结果 / 耗时、创建时间可排序；缓存键纳入排序 |
| `src/tests/**` | 单元与接口测试 | 覆盖排序解析、SQL 排序、Job 筛选、运行历史默认排序和导出兼容 |

## 4. 接口与数据契约

### 4.1 通用列表查询参数

五个列表接口继续使用现有 `page` / `pageSize`，新增：

| 参数 | 类型 | 取值 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `sortBy` | string | 当前接口白名单字段 | 省略 | 省略或空串表示默认创建时间降序 |
| `sortOrder` | string | `asc` / `desc` | `desc` | 空串按 `desc`；`sortBy` 省略时不影响结果 |

解析规则：

- 所有参数值先做首尾空白去除。
- `sortBy` 为空串视为未传。
- `sortOrder` 为空串视为 `desc`。
- `sortOrder` 只要出现且非空，就必须是 `asc` 或 `desc`；即使 `sortBy` 省略，非法值也返回 400。
- `sortBy` 省略时使用默认字段 `createdAt`，方向固定降序；此时 `sortOrder=asc` 不改变默认结果。
- 排序字段区分大小写，只接受下表列出的 camelCase 值。

### 4.2 排序白名单

| 接口 | 允许的 `sortBy` | 默认排序 | 唯一键兜底 |
| --- | --- | --- | --- |
| `GET /api/clients` | `createdAt`、`name`、`updatedAt` | `createdAt desc` | `client_id` |
| `GET /api/ops` | `createdAt`、`name`、`updatedAt` | `createdAt desc` | `op_id` |
| `GET /api/workflows` | `createdAt`、`name`、`updatedAt` | `createdAt desc` | `workflow_id` |
| `GET /api/jobs` | `createdAt`、`name`、`lastRunAt`、`updatedAt` | `createdAt desc` | `job_id` |
| `GET /api/runs` | `createdAt`、`name`、`targetName`、`durationMs` | `createdAt desc` | `run_id` |

### 4.3 Job 新增筛选参数

| 参数 | 类型 | 取值 | 省略含义 | 说明 |
| --- | --- | --- | --- | --- |
| `triggerKind` | string | `schedule` / `manual` | 不限制 | `schedule` 对应 cron，`manual` 对应手动 |
| `cronKeyword` | string | 任意文本 | 不限制 | 去首尾空格；只匹配定时任务的 cron 表达式片段 |
| `enabledState` | string | `yes` / `no` / `na` | 不限制 | `na` 表示手动任务不适用 |
| `lastStatus` | string | `success` / `abnormal` / `failed` / `timeout` / `waiting` / `running` / `terminating` / `cancelled` | 不限制 | `abnormal` 为聚合值 |

现有 `lastFailed` 参数继续保留：

- `lastFailed=true` 的 SQL 口径不变，仍匹配 `failed`、`timeout`、`cancelled`。
- Job 页面不再发送 `lastFailed`。
- `lastFailed` 与 `lastStatus` 同时出现时按 AND 组合；UI 不产生该组合。

### 4.4 错误码

| 场景 | HTTP | 错误码 | 语义 |
| --- | --- | --- | --- |
| `sortBy` 不在白名单 | 400 | `VALIDATION_ERROR` | 返回非法字段名 |
| `sortOrder` 非 `asc` / `desc` | 400 | `VALIDATION_ERROR` | 返回非法方向 |
| `triggerKind` / `enabledState` / `lastStatus` 非法 | 400 | `VALIDATION_ERROR` | 返回非法参数名和值 |
| 分页参数非法 | 400 | `VALIDATION_ERROR` | 沿用现有 `parse_page_query` |
| 数据库查询失败 | 500 | `INTERNAL_ERROR` | 沿用现有日志与错误文案 |

参数校验失败时不得执行 SQL；错误响应不得包含 SQL 片段或数据库内部信息。

### 4.5 响应契约

列表响应保持现有结构：

```json
{
  "items": [],
  "total": 0,
  "page": 1,
  "pageSize": 10
}
```

不新增 `sortBy` / `sortOrder` 响应字段。排序状态由前端 `ListPage` 自己维护；页面刷新后自然回到默认状态。

## 5. 数据模型与存储

### 5.1 数据模型

不新增表、不新增字段。排序和筛选全部基于现有列与 JSON 字段：

- `clients.name`、`clients.created_at_ms`、`clients.updated_at_ms`
- `ops.name`、`ops.created_at_ms`、`ops.updated_at_ms`
- `workflows.name`、`workflows.created_at_ms`、`workflows.updated_at_ms`
- `jobs.name`、`jobs.created_at_ms`、`jobs.updated_at_ms`、`jobs.enabled`、`jobs.trigger`
- `job_runs.name`、`job_runs.target_name`、`job_runs.duration_ms`、`job_runs.created_at_ms`、`job_runs.started_at_ms`

### 5.2 通用排序模型

在 `src/repo/query.rs` 增加：

- `SortDirection`：`Asc` / `Desc`，提供 `as_sql()` 返回 `ASC` / `DESC`。
- `ListSort`：保存已校验的字段名与方向。
- `parse_sort(q, allowed_fields, default_field)`：
  - 读取 `sortBy`、`sortOrder`。
  - 校验字段白名单与方向。
  - 返回 `Result<ListSort, String>`。
- `order_by_sql(expr, direction, tiebreak)`：
  - 生成 `CASE WHEN {expr} IS NULL THEN 1 ELSE 0 END ASC, {expr} {dir}, {tiebreak} {dir}`。
  - 空值始终排最后，升降序都不把空值推到第一页。
- `order_by_mapped_sql(sort, mapping, tiebreak)`：
  - `mapping` 是 `(字段名, SQL 表达式)` 的固定数组。
  - 只从 mapping 中取表达式，不接受请求值直接拼 SQL。

每个 repo 模块提供自己的解析函数，例如 `parse_client_sort`、`parse_job_sort`，把白名单固定在模块内：

```text
parse_client_sort(q) -> parse_sort(q, ["createdAt", "name", "updatedAt"], "createdAt")
```

API 层只调用对应解析函数，不重复维护字段列表。

### 5.3 排序 SQL 映射

| 列表 | `sortBy` | SQL 表达式 | 唯一键 |
| --- | --- | --- | --- |
| Client | `createdAt` | `created_at_ms` | `client_id` |
| Client | `name` | `name` | `client_id` |
| Client | `updatedAt` | `updated_at_ms` | `client_id` |
| OP | `createdAt` | `created_at_ms` | `op_id` |
| OP | `name` | `name` | `op_id` |
| OP | `updatedAt` | `updated_at_ms` | `op_id` |
| Workflow | `createdAt` | `created_at_ms` | `workflow_id` |
| Workflow | `name` | `name` | `workflow_id` |
| Workflow | `updatedAt` | `updated_at_ms` | `workflow_id` |
| Job | `createdAt` | `created_at_ms` | `job_id` |
| Job | `name` | `name` | `job_id` |
| Job | `lastRunAt` | `last_run_at`（最新 Run 的 `started_at_ms`） | `job_id` |
| Job | `updatedAt` | `updated_at_ms` | `job_id` |
| 运行历史 | `createdAt` | `created_at_ms` | `run_id` |
| 运行历史 | `name` | `name` | `run_id` |
| 运行历史 | `targetName` | `target_name` | `run_id` |
| 运行历史 | `durationMs` | `duration_ms` | `run_id` |

名称排序直接使用 SQLite 文本值，不增加 `COLLATE`，不承诺中文拼音顺序。

### 5.4 Job 最新 Run 派生

现有 `JOB_CTE` 已为每个 Job 计算 `last_status`。本次增加：

- 在分页 CTE 中增加 `last_run_at`：
  - 取该 Job 最新一条 Run 的 `started_at_ms`。
  - “最新”口径与 `last_status` 一致：`created_at_ms DESC, run_id DESC`。
  - 最新 Run 的 `started_at_ms` 为空时，`last_run_at` 为 NULL。
- `last_run_at` 只用于分页排序，不写入列表响应。
- `COUNT(*)` 查询不计算 `last_run_at`，避免为计数增加无意义的相关子查询。

分页查询结构：

```text
WITH job_rows AS (现有派生列，含 last_status),
job_page_rows AS (
  SELECT jr.*,
         (SELECT r.started_at_ms FROM job_runs r
          WHERE r.job_id = jr.job_id
          ORDER BY CAST(r.created_at_ms AS INTEGER) DESC, r.run_id DESC
          LIMIT 1) AS last_run_at
  FROM job_rows jr
  WHERE {filter}
  ORDER BY {sort_expr} {dir}, {tiebreak} {dir}
  LIMIT ? OFFSET ?
)
SELECT p.*, (最新 run_id 子查询) AS last_run_id
FROM job_page_rows p
ORDER BY {p.sort_expr} {dir}, p.{tiebreak} {dir}
```

`lastRunAt` 排序使用 `last_run_at`；其他 Job 排序仍可使用同一 CTE，`last_run_at` 仅作为额外派生列。

### 5.5 索引设计

新增：

```sql
CREATE INDEX IF NOT EXISTS idx_runs_created
ON job_runs(CAST(created_at_ms AS INTEGER) DESC, run_id DESC);
```

用途：

- 支撑运行历史新的默认排序 `created_at_ms DESC, run_id DESC`。
- 支撑排序变化后的分页查询，不强迫全表排序。

不新增 `updated_at_ms` 或 `name` 索引：现有数据量下先依赖 SQLite 排序；实现阶段用 `EXPLAIN QUERY PLAN` 检查 Job 最新 Run 与运行历史查询，若出现明显全表扫描再评估后续索引。新增索引使用 `IF NOT EXISTS`，可重复执行，不需要数据迁移。

### 5.6 事务与分页一致性

- `COUNT(*)` 使用与当前页相同的 `WHERE` 条件。
- `COUNT(*)` 与当前页查询在同一个 `TransactionBehavior::Deferred` 读事务中执行。
- 排序只作用于当前页查询；`COUNT(*)` 不受 `ORDER BY` 影响。
- 唯一键兜底保证同一排序值下分页边界稳定，避免重复行或漏行。

## 6. 关键流程与时序

### 6.1 表头排序流程

```plantuml
@startuml
actor User
participant "页面" as Page
participant "ListPage" as LP
participant "axum API" as API
participant "repo" as Repo
database SQLite as DB

User -> Page : 点击可排序表头
Page -> LP : setSort(field)
LP -> LP : 切换 sortBy / sortOrder\npage = 1
LP -> API : GET 列表 + sortBy + sortOrder
API -> API : 校验白名单与方向
alt 参数非法
  API --> LP : 400 VALIDATION_ERROR
  LP -> Page : 保留旧数据，记录 lastError
else 参数合法
  API -> Repo : list_*_page(filter, sort, pageSize, offset)
  Repo -> DB : COUNT + 当前页查询（同一事务）
  DB --> Repo : total + items
  Repo --> API : total + items
  API --> LP : 200 JSON
  LP -> Page : render(items, meta)
  Page -> Page : 重绘表头指示器、列表行、分页
end
@enduml
```

关键点：

- `setSort` 不调用 `location.reload()`，不重建页面头部、搜索框和其他筛选控件。
- 排序变化时 `page` 重置为 1。
- 翻页、修改每页数量、修改搜索或筛选时保留当前 `sortBy` / `sortOrder`。
- 浏览器刷新或重新打开页面时，`ListPage` 重新创建，排序状态自然清空。

### 6.2 排序状态机

| 当前状态 | 点击同一字段 | 点击另一字段 | 结果 |
| --- | --- | --- | --- |
| 默认（无排序） | 降序 | 降序 | 新字段降序 |
| 字段 A 降序 | 升序 | 字段 B 降序 | 旧字段清除 |
| 字段 A 升序 | 恢复默认 | 字段 B 降序 | 旧字段清除 |
| 默认（无排序） | 降序 | 降序 | 不产生升序起点 |

默认状态指 `sortBy = null`，实际请求不发送 `sortBy`，后端按创建时间降序返回。

### 6.3 Job 筛选流程

```plantuml
@startuml
actor User
participant "Job 页面" as Page
participant "ListPage" as LP
participant "GET /api/jobs" as API
participant "JobFilter" as Filter
participant "SQLite" as DB

User -> Page : 选择触发方式 / 是否启动 / 最近运行结果
Page -> Page : 更新页面级筛选状态
Page -> LP : filterChanged()
LP -> LP : page = 1
LP -> API : page + pageSize + keyword + 同步 chip + 新筛选
API -> Filter : from_query()
alt 参数非法
  API --> LP : 400 VALIDATION_ERROR
else 参数合法
  Filter -> DB : WHERE 组合条件
  DB --> Filter : total + 当前页
  API --> LP : 200 JSON
end
LP -> Page : render
@enduml
```

- 触发方式下拉的 cron 搜索输入使用短延迟防抖，避免每次按键发请求。
- 三组筛选与同步 chip、顶部关键词全部按 AND 组合。
- 任一筛选变化后页码回到第 1 页，保留当前排序。
- 无匹配时返回 `total=0`，前端渲染空列表，保留筛选控件状态。

### 6.4 Job “全部” chip 重置流程

1. 将同步状态 chip 切换为“全部”。
2. 将触发方式重置为“全部触发方式”，清空 cron 搜索词。
3. 将是否启动重置为“全部启动状态”。
4. 将最近运行结果重置为“全部运行结果”。
5. 保留顶部 Job 搜索框关键词。
6. 页码回到第 1 页，重新请求列表。

### 6.5 运行历史自动刷新

- 自动刷新继续调用 `runsList.refreshCurrent()`，使用 `requestSeq` 丢弃过期响应。
- 列表结构缓存键必须包含当前排序状态和当前页 Run ID 顺序。
- 排序变化时先清空结构缓存，再请求；响应到达后整体重绘表头和行，不能只 patch 行。
- 排序未变化且当前页 Run ID 顺序未变化时，继续使用行级 patch，只更新状态徽标和耗时，避免闪烁。

## 7. 前端设计

### 7.1 `ListPage` 状态

在 `list-page.js` 的 `state` 增加：

```text
sortBy: null
sortOrder: 'desc'
```

`snapshot()` 增加 `sortBy`、`sortOrder`，页面渲染表头时可直接读取。

`buildUrl()`：

- `sortBy` 非空时追加 `sortBy` 和 `sortOrder`。
- `sortBy` 为空时不发送这两个参数，保持默认行为。
- 现有 `buildParams()` 返回的搜索、筛选参数保持不变。

`setSort(field)`：

```text
if 当前 sortBy 为空或不是 field:
    sortBy = field
    sortOrder = 'desc'
else if 当前 sortOrder 是 desc:
    sortOrder = 'asc'
else:
    sortBy = null
    sortOrder = 'desc'
page = 1
重新请求当前列表
```

`setSort` 不修改搜索、筛选、每页数量，不调用整页刷新。

### 7.2 表头 helper

`list-page.js` 增加：

- `sortHeader(list, field, label, style)`：
  - 读取 `list.getState()`。
  - 当前字段降序：`aria-sort="descending"`，显示 `↓`。
  - 当前字段升序：`aria-sort="ascending"`，显示 `↑`。
  - 非当前字段：`aria-sort="none"`，显示中性 `↕`。
  - 生成 `<th class="th-sortable" data-sort-field="...">`，保留原有 `style`。
- `bindSort(root, list, beforeSort)`：
  - 在 `root` 上做一次事件委托，标记已绑定，避免重复监听。
  - 点击 `[data-sort-field]` 时调用 `beforeSort`，再调用 `list.setSort(field)`。
  - 键盘 `Enter` / `Space` 触发同样逻辑，阻止默认滚动。
  - `beforeSort` 用于运行历史清空结构缓存。

`sortHeader` 只用于可排序表头；不可排序表头保持原 HTML。

### 7.3 样式

新增 `resource/ui/list-page.css`：

- `.th-sortable`：手型光标、禁止文本选中、可聚焦。
- `.th-sortable:hover`：轻微背景变化。
- `.th-sortable:focus-visible`：清晰焦点环。
- `.sort-indicator`：固定宽度，避免表头文字抖动。
- `.combo-*`：Job 触发方式下拉的触发器、面板、搜索框、选项、选中态。

五个页面在 `sidebar.css` 后引入 `list-page.css`，不改变现有内联样式。

### 7.4 页面接入

| 页面 | 表头处理 |
| --- | --- |
| `client.html` | `Client名称` 使用 `name`；`最后更新时间` 使用 `updatedAt`；其余不变 |
| `op.html` | `名称` 使用 `name`；`最后更新时间` 使用 `updatedAt`；其余不变 |
| `workflow.html` | `名称` 使用 `name`；`最后更新时间` 使用 `updatedAt`；其余不变 |
| `job.html` | `名称` 使用 `name`；`最近运行时间` 使用 `lastRunAt`；`最后更新时间` 使用 `updatedAt` |
| `index.html` | `名称` 使用 `name`；`Target` 使用 `targetName`；`结果 / 耗时` 使用 `durationMs`；`创建时间` 使用 `createdAt` |

每个页面在 `ListPage.create` 后调用 `ListPage.bindSort`，绑定容器为列表容器或稳定父容器。

### 7.5 运行历史

- 表头“结果”改为“结果 / 耗时”。
- `renderRunList` 使用 `ListPage.sortHeader` 生成名称、Target、结果 / 耗时、创建时间四个表头。
- `runListStructureKey` 加入 `sortBy` 和 `sortOrder`：

```text
sortBy + '|' + sortOrder + '|' + runIds.join('|')
```

- `bindSort` 的 `beforeSort` 回调设置 `lastListStructure = null`。
- 排序变化后请求 `/api/runs`，按当前筛选和排序取当前页，不使用前端数组排序。
- 导出按钮继续使用现有筛选参数，不追加排序参数。

### 7.6 Job 筛选控件

#### 触发方式

采用自定义下拉组合控件，满足“下拉框中带搜索框”：

```text
[全部触发方式 ▾]
  ┌─────────────────────────────┐
  │ 搜索 cron 表达式             │
  │ 全部触发方式                 │
  │ cron                         │
  │ 手动                         │
  └─────────────────────────────┘
```

页面级状态：

```text
jobTriggerKind = '' | 'schedule' | 'manual'
jobCronKeyword = ''
```

交互：

- 点击触发器展开/收起面板。
- 面板内搜索框输入后，短延迟防抖，更新 `jobCronKeyword` 并请求列表。
- 选择“全部触发方式”：`jobTriggerKind=''`；搜索词保留，用于只筛定时任务的 cron 片段。
- 选择“cron”：`jobTriggerKind='schedule'`；搜索框可用。
- 选择“手动”：`jobTriggerKind='manual'`；清空 `jobCronKeyword`，禁用搜索框。
- 点击面板外部或按 `Esc` 关闭面板。
- 选中项在面板内显示选中态，触发器显示当前标签。

#### 是否启动

使用原生 `<select>`：

- 全部启动状态：`''`
- 是：`yes`
- 否：`no`
- -：`na`

#### 最近运行结果

使用原生 `<select>`，选项顺序固定：

1. 全部运行结果：`''`
2. 成功：`success`
3. 异常：`abnormal`
4. 失败：`failed`
5. 超时：`timeout`
6. 等待中：`waiting`
7. 运行中：`running`
8. 终止中：`terminating`
9. 已取消：`cancelled`

#### `buildParams`

Job 的 `buildParams` 在现有 `keyword` 和同步 chip 参数基础上追加：

```text
triggerKind = jobTriggerKind（非空时）
cronKeyword = jobCronKeyword.trim()（非空时）
enabledState = jobEnabledState（非空时）
lastStatus = jobLastStatus（非空时）
```

不再发送 `lastFailed`。

#### “全部” chip

`selectJobChip` 在 `data-filter="all"` 时执行：

- `jobChipFilter = 'all'`
- `jobTriggerKind = ''`
- `jobCronKeyword = ''`
- `jobEnabledState = ''`
- `jobLastStatus = ''`
- 重置下拉标签、选项、搜索框状态
- 保留 `jobSearch` 输入值
- 调用 `jobList.filterChanged()`

## 8. 技术选型与理由

| 决策 | 选择 | 理由 | 被否决方案 |
| --- | --- | --- | --- |
| 排序位置 | 后端 SQL 排序 | 排序必须作用于过滤后的全量结果，前端只能排当前页 | 前端对当前页数组排序 |
| 排序模型 | 共享 `ListSort` + 各模块白名单解析 | 统一参数口径，字段映射集中在 repo，避免 API 重复维护 | 每个接口手写字符串判断 |
| 排序 SQL 生成 | 固定 mapping + 参数化方向 | 防止 SQL 注入；新增字段必须显式加入白名单 | 直接把 `sortBy` 拼进 `ORDER BY` |
| 空值处理 | 统一 `CASE WHEN ... IS NULL` 排最后 | 符合需求，避免升序时空值占第一页 | 依赖数据库默认 NULL 排序 |
| 运行历史默认排序 | `created_at_ms DESC, run_id DESC` | 与“按创建时间查看执行记录”一致 | 继续使用开始时间优先 |
| 运行历史导出 | 保留旧开始时间排序 | 不改变导出语义，导出与页面排序解耦 | 导出跟随页面排序 |
| Job 最新运行时间 | 派生 `last_run_at`，不新增字段 | 不引入数据迁移，展示与排序口径一致 | 新增冗余列并维护 |
| Job 触发方式控件 | 自定义下拉 + 搜索框 | 满足下拉内搜索，且可控制禁用与清空逻辑 | 原生 `<select>` + 外部搜索框 |
| 运行历史索引 | 新增 `idx_runs_created` | 新默认排序需要索引支撑 | 完全依赖 SQLite 临时排序 |

## 9. 异常处理与降级

- 非法排序字段/方向：API 返回 400，前端保留旧列表和旧分页数据，记录 `lastError`，不破坏页面其他区域。
- 非法 Job 筛选值：API 返回 400，不执行 SQL；正常 UI 不会产生非法值。
- 数据库错误：沿用现有 500 `INTERNAL_ERROR` 和日志；前端保留旧数据。
- 空页回退：继续使用 `ListPage` 的 `emptyPagePolicy`，排序变化后页码已重置为 1，不改变现有逻辑。
- 过期响应：`requestSeq` 丢弃旧请求，避免慢响应覆盖新排序结果。
- `manual + cronKeyword`：按 AND 组合返回空列表，不静默忽略搜索词。
- 空排序值：统一排最后，不因升序或降序改变空值位置。
- 同名记录：唯一键兜底保证稳定顺序。
- 运行历史自动刷新：排序变化时清空结构缓存并整体重绘；排序未变时才允许行级 patch。
- 前端脚本异常：不引入新框架；新增逻辑保持在 `list-page.js` 和页面现有脚本内，避免影响原页面初始化。

## 10. 性能与容量

- 管理列表默认每页 10 条，最大 1000 条；排序只影响当前页查询，不把全量数据搬到前端。
- Client / OP / Workflow 的 `created_at_ms` 已有索引；名称和更新时间排序在现有数据量下由 SQLite 排序完成。
- Job 的 `last_run_at` 使用相关子查询，依赖现有 `idx_runs_job_created`。分页查询只为过滤后的行计算该列；计数查询不计算。
- 运行历史新增 `idx_runs_created`，支撑新的默认排序；旧的 `idx_runs_list_order` 继续服务导出旧排序。
- 实现阶段对 Job 最新 Run 查询和运行历史查询执行 `EXPLAIN QUERY PLAN`，确认命中 `idx_runs_job_created` / `idx_runs_created`；若未命中，记录实际计划并评估后续索引，不在本设计内擅自增加字段。
- 不引入 N+1：Job 当前页的最近运行摘要仍由 `last_runs_by_ids` 一次 IN 查询完成。

## 11. 安全与权限

- 不改变现有认证、授权和页面访问边界。
- `sortBy` 只走白名单 mapping；`sortOrder` 只接受 `asc` / `desc`；所有筛选值使用 rusqlite 参数绑定。
- 不把用户输入拼接为 SQL 标识符或排序表达式。
- 错误响应不返回 SQL、表名或数据库路径。
- 前端表头标签为静态文案；Job 搜索词只进入查询参数，不插入 HTML。
- 日志只记录查询失败，不记录完整筛选原文中的潜在敏感内容。

## 12. 兼容性与迁移

- 现有调用方不传 `sortBy` / `sortOrder` 时，五个列表保持原默认排序；运行历史除外，按需求改为创建时间降序。
- `lastFailed` 保留，旧调用方行为不变；Job 页面改用 `lastStatus`。
- 运行历史导出接口保持旧排序，不新增排序参数。
- 新增索引使用 `CREATE INDEX IF NOT EXISTS`，启动建表脚本可重复执行，不需要数据迁移。
- 前端新增 `list-page.css` 通过静态资源嵌入，不引入构建步骤；部署时随 UI 资源一起发布。
- 回滚时删除排序参数使用和前端表头绑定即可；新增索引可保留，不影响旧代码。

## 13. 可测性与可观测性

- 单元测试覆盖 `parse_sort` 的默认值、空串、非法字段、非法方向。
- repo 测试覆盖五个列表的排序顺序、空值排最后、唯一键兜底、Job 筛选组合。
- API 测试覆盖 400 错误码、合法排序、Job 新参数、`lastFailed` 兼容。
- 前端手工用例覆盖三次点击循环、页面不整页刷新、筛选保留、浏览器刷新清空、Job 下拉搜索、运行历史自动刷新。
- 现有错误日志保留；不新增指标和链路追踪，避免超出需求范围。
- 验证按 L1 `cargo check`、L2 定向测试、L3 全量回归、L4 手工界面验收分级执行。

## 14. 风险与待确认项

| 风险 | 影响 | 处理 |
| --- | --- | --- |
| Job 最新 Run 相关子查询在数据量大时变慢 | 列表响应变慢 | 使用 `idx_runs_job_created`；实现时看 `EXPLAIN QUERY PLAN`，必要时再评估索引 |
| 运行历史默认排序改变用户习惯 | 旧“开始时间优先”视图变化 | 在测试和发布说明中明确；导出顺序不变 |
| 中文名称排序不是拼音顺序 | 用户可能觉得名称排序不符合直觉 | 需求已明确按数据库文本值排序，不承诺拼音 |
| 自定义下拉的键盘与外部点击行为不完整 | 可访问性和交互异常 | 用例覆盖 Enter / Space / Esc / 外部点击；复用页面现有事件委托风格 |
| 前端缓存导致排序后仍显示旧顺序 | 运行历史显示错误 | 结构缓存键纳入排序，排序前清空缓存，排序后整体重绘 |
| `manual + cronKeyword` 组合被误认为应忽略搜索词 | 查询结果与预期不符 | 后端按 AND 返回空；测试明确覆盖 |

待确认项：无。设计所需的需求口径已在 `proposal.md`《排序口径》《Job 筛选》《运行历史排序》中确认。
