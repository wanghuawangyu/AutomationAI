# 优化界面展示 —— 技术设计

> 关联说明（2026-12-11）：本文的画布/详情界面改动由 `20261211-1751_Workflow重试锚点语义` 继续扩展（重试锚点标记与多锚点弹窗），不改变本文已确定的固定高度、滚动与换行结论。


- 需求目录：`docs/202612/20261205-2257_优化界面展示/`
- 需求文档：`proposal.md`
- 编写日期：2026-12-06
- 关联设计：`docs/202610/20261014-2008_设计CLI工作流编排器/`

> 本文只写技术设计；需求背景与验收口径以 `proposal.md` 为准。

---

## 1. 设计目标与约束

### 1.1 技术目标

1. 为 Job / Workflow / OP 三个对象提供独立、可分页、直接查库的执行历史接口，避免全量拉取 `GET /api/runs`。
2. `job_runs` 增加 `job_name` 快照，Job 删除后历史仍可展示名称。
3. 三个管理页复用同一套「详情 / 执行历史」标签组件，页面只提供列定义与数据适配。
4. 支持 `index.html?runId=&stepId=&activationSeq=&retrySeq=` 深链定位到具体运行与 step 记录。

### 1.2 既有约束

| 约束 | 说明 |
|---|---|
| 技术栈 | Rust + axum + rusqlite（SQLite WAL）；前端原生 HTML/CSS/JS，无框架、无构建步骤 |
| 数据库 | 单文件 SQLite，启动时执行 `schema.sql`（全部 `IF NOT EXISTS`）+ `ensure_column` 迁移 |
| 接口风格 | `/api/...`，统一 `ok(Value)` / `err(StatusCode, code, msg)`；字段 camelCase |
| 运行数据 | `job_runs` 一行一个 Run；`step_records` 一行一次 step 执行（run_id + step_id + activation_seq + retry_seq 唯一） |
| 前端路由 | 无前端路由框架；运行详情集中在 `index.html`，通过页面内视图切换 |
| 编码 | 源码 UTF-8；`.md` 用 LF；`.ps1` 保持 BOM + CRLF |
| 函数规模 | 单函数体不超过 120 行，超限先拆分 |

---

## 2. 总体架构

### 2.1 系统边界与上下文

```plantuml
@startuml
skinparam componentStyle rectangle

actor "用户浏览器" as Browser

package "ai-automation (Rust 单体)" {
  [静态页面\njob/workflow/op/index] as UI
  [history-tabs.js] as HT
  [axum API 层\napi/history.rs] as API
  [repo 层\nrepo/history.rs] as REPO
  [SQLite\ndata.db] as DB
  [运行引擎\nengine.rs] as ENG
}

Browser --> UI : HTTP GET 静态资源
UI --> HT : 挂载标签/历史表
HT --> API : GET 三个 history 接口
API --> REPO : 分页查询
REPO --> DB : SQL
ENG --> DB : 创建 Run 写 job_name
@enduml
```

### 2.2 关键决策

| 决策 | 结论 | 理由 |
|---|---|---|
| 历史取数 | 新增 3 个专用接口，后端 SQL 分页 | 历史量大；三类对象返回结构不同（OP 是 step 粒度） |
| 接口粒度 | `GET /api/jobs/:id/runs`、`/api/workflows/:id/runs`、`/api/ops/:id/runs` | 语义清晰、可按对象建索引、校验边界明确 |
| OP 返回结构 | 扁平字段（run + step 一次 JOIN 取齐） | 一条 SQL 完成，前端直接绑列，避免二次查询 |
| 前端组件 | 新增共享 `history-tabs.js`，配置驱动 | 三页列不同但分页/标签/空态一致，避免三份重复逻辑 |
| 刷新策略 | 每次切到“执行历史”实时请求，不缓存；不轮询 | 用户明确要求 |
| 跳转方式 | 执行历史“查看”和运行历史名称均为 `<a href>` 深链到 `index.html`；左键当前标签页，右键可新窗口 | 用户明确选择；保留浏览器原生链接能力 |
| 快照字段 | `job_runs.job_name` 落库，不在读取时 join jobs | Job 删除后 join 不到，无法恢复历史名称 |
| 空快照展示 | `jobKind=virtual` 且无名称 → “单次执行”；单次 OP/Workflow 写入对象名称；`jobKind=persistent` 且为空 → `-` | 直接运行展示对象名；避免把回填失败的持久运行误标为单次运行 |

---

## 3. 模块划分与职责

| 模块 | 文件 | 职责 | 依赖方向 |
|---|---|---|---|
| API：历史接口 | `src/api/history.rs`（新增） | 解析 `page/pageSize`、校验对象存在、调用 repo、组装统一响应；错误码映射 | → repo |
| API：路由注册 | `src/api/mod.rs` | 注册 3 条路由 | → api::history |
| Repo：历史查询 | `src/repo/history.rs`（新增） | 3 组分页 SQL + count + 行映射；只做数据访问 | → SQLite |
| Repo：Run 映射 | `src/repo/run.rs` | `run_json` 增加 `jobName` | → SQLite |
| 引擎：写入快照 | `src/engine.rs` | `create_run_for_job` 写 `job_name`；单次 OP/Workflow 写对象名称，Job 删除后的虚拟重跑/重试写 NULL | → SQLite |
| 启动迁移 | `src/main.rs` | `ensure_column(job_runs.job_name)` + 回填 | → repo::migrate |
| 表结构 | `resource/schema.sql` | 新列 + 新索引 | - |
| 前端组件 | `resource/ui/history-tabs.js`（新增） | 标签栏、历史表、分页、空态/错误态、请求竞态处理 | → fetch |
| 前端页面 | `job.html` / `workflow.html` / `op.html` | 列定义、接口地址、查看链接；把原详情 DOM 交给组件；Job 页仅移除 Target 展示列，保留 `target_name` 搜索条件，最近运行时间取 `lastRun.startedAtMs` 并与最近运行结果同源 | → history-tabs.js |
| 深链承接/OP 详情 | `resource/ui/index.html` | 解析查询参数，打开对应运行详情并定位 step；标题补 run.name、执行历史下拉并入标题行、入参/正文折叠、输出限高 420 | → 现有运行详情逻辑 |
| 运行画布 | `resource/ui/workflow-canvas.js`、`workflow-canvas.css` | 无 StepRecord 的节点增加 `no-record` 态：置灰、不可点击 | → 现有画布渲染 |

依赖方向单向：页面 → 组件 → HTTP → API → repo → DB；引擎只写库，不依赖 API。

---

## 4. 关键流程与时序

### 4.1 展开对象 → 查看执行历史

```plantuml
@startuml
actor 用户
participant "job/workflow/op.html" as Page
participant "history-tabs.js" as HT
participant "axum api/history.rs" as API
participant "repo/history.rs" as Repo
database SQLite as DB

用户 -> Page : 点击行展开
Page -> Page : 挂载 详情 / 执行历史 标签\n默认详情
用户 -> Page : 点击“执行历史”
Page -> HT : activate(history)
HT -> HT : page=1，清空旧行，显示加载态
HT -> API : GET /api/{object}/:id/runs?page=1&pageSize=5
API -> API : 校验 id 存在、page/pageSize
API -> Repo : list_xxx_runs(id, limit, offset)
Repo -> DB : SELECT ... LIMIT ? OFFSET ?
Repo -> DB : SELECT COUNT(*)
DB --> Repo : rows / total
Repo --> API : items, total
API --> HT : {items,total,page,pageSize}
HT -> Page : 渲染当前页 5 行 + 分页
@enduml
```

### 4.2 翻页

```plantuml
@startuml
actor 用户
participant "history-tabs.js" as HT
participant "api/history.rs" as API
participant "repo/history.rs" as Repo

用户 -> HT : 点击上一页/下一页
HT -> HT : 计算目标 page，禁用按钮，显示加载态
HT -> API : GET ...?page=N&pageSize=5
API -> Repo : 查询
Repo --> API : items,total
API --> HT : 响应
HT -> HT : 校验请求序号，丢弃过期响应
HT -> HT : 渲染新页
@enduml
```

### 4.3 “查看”/名称超链接与深链定位

```plantuml
@startuml
actor 用户
participant "管理页" as Page
participant "index.html" as Index
participant "api/runs" as RunsAPI
participant "运行详情视图" as Detail

用户 -> Page : 左键点击“查看”/运行名称\nPage -> Index : 原生 <a href> 当前窗口打开\nindex.html?runId=..&stepId=..&activationSeq=..&retrySeq=..
Index -> RunsAPI : GET /api/runs/:id
RunsAPI --> Index : Run（含 steps）
Index -> Index : 解析 target.kind
alt target.kind = op
  Index -> Detail : 打开 OP 执行详情
else target.kind = workflow
  Index -> Detail : 打开 Workflow 执行详情
end
Index -> Detail : 按 stepId+activation+retry 选中执行记录\n缺失则回退最新记录
@enduml
```

回退分两级：`stepId` 存在但 `(activationSeq, retrySeq)` 不匹配时，选中该 step 的最新记录；`stepId` 本身不存在时，选中该 Run 的默认（最新）step 记录。

入口统一使用真实 `<a href>`：三个管理页执行历史的“查看”由列渲染输出链接，运行历史页的名称列也输出 `index.html?runId=<runId>` 链接。左键走浏览器默认当前窗口，右键菜单可新窗口/新标签页打开；不得用 `button` + `window.location` 替代。

详情内联动：点击 Workflow 画布的 OP 节点时，以 `runId + stepId + activationSeq + retrySeq` 调用 `history.replaceState`；在节点详情切换执行记录时只改 `activationSeq/retrySeq`。当前 Run/step 始终保留，不使用 `pushState`，因此不产生额外历史记录，也不触发页面重载。

### 4.4 执行详情布局（OP / Workflow）

- 标题：`opDetailName` 取 OP 名，新增 `opDetailRunName` 取 `run.name`；无 Run 时写 `-`，最终渲染为 `执行详情: <targetname>(<run_name>)`。
- 标题行：`.detail-title-row` 使用 flex，标题与 `#opHistorySelect` 之间 `gap:2ch`，窄屏 `flex-wrap:wrap`；删除原 `#opHistorySection` 区块。
- 折叠：入参、正文各自一个 `.section.is-collapsed`；标题行 `.section-title-toggle` 点击调用 `toggleOpSection(id)`，切换 `is-collapsed` 与图标 `▶/▼`；`resetOpDetailSections()` 在每次 `openOpDetail()` 和 `switchOpHistory()` 时恢复折叠。
- 输出高度：`#opOutputBlock` 覆盖 `max-height:420px`，保留 `overflow:auto`；正文仍使用 `.pre-block` 的 280。
- 无记录节点：`openWfDetail()` 用 `lastRecordOf()` 判断，未命中时给节点加 `noRecord`；`workflow-canvas.js` 渲染 `no-record` class 并拦截点击；`index.html::onNodeClick` 再做一次防御性判断。
- 时间字段：`info-grid` 在“耗时”后新增 `opInfoStartedAt` / `opInfoFinishedAt` 与 `wfInfoStartedAt` / `wfInfoFinishedAt`。OP 取当前 `opHistoryData[idx]` 的 `startedAtMs` / `finishedAtMs`，在 `switchOpHistory()` 中同步；Workflow 取当前 `run.startedAtMs` / `run.finishedAtMs`。统一由 `fmtDetailTime()` 输出 `YYYY-MM-DD HH:mm:ss`，空值或非法值返回 `-`。

### 4.5 异常流程：对象不存在 / 参数非法

```plantuml
@startuml
participant "history-tabs.js" as HT
participant "api/history.rs" as API

HT -> API : GET ...page=0
API --> HT : 400 VALIDATION_ERROR
HT -> HT : 显示错误条 + “重试”

HT -> API : GET /api/jobs/not-exist/runs
API --> HT : 404 JOB_NOT_FOUND
HT -> HT : 显示“对象不存在或已删除”
@enduml
```

### 4.6 Workflow 画布尺寸与滚动

| 项 | 规则 |
|---|---|
| 适用范围 | Workflow 列表行内查看详情、`workflow.html` 编辑界面、`index.html` Workflow 执行详情 |
| 本次范围 | 600px 容器、1.5 倍宽 / 832px 高画布、双滚动条仅作用于 `workflow.html` 编辑界面；行内查看与执行详情沿用既有规则，不改 `index.html` 与只读画布逻辑 |
| 节点边界 | 最右边界 = 节点 `position.x` + 该节点实际宽度；OP 节点宽度由 `WFCanvas.measureNodeWidth()` 按标题计算（130~260px），Start/End 使用固定宽；最下边界 = `position.y + 46` |
| 行内查看画布宽度 | `max(.dc-scroll 可用宽度, 最右边界 + 24px)` |
| 编辑画布宽度 | `max(round(.dag-scroll 可用宽度 × 1.5), 最右边界 + 24px)` |
| 行内查看容器高度 | 固定 `400px`（`.detail-canvas`） |
| 行内查看画布高度 | `max(400, 最下边界 + 24px)`；节点占用不足 400 时保持 400，超出时画布增高、容器不变 |
| 编辑画布高度 | `max(832px, 最下边界 + 24px, 400px)`；`.dag-card` 高度固定 600px，不随画布增高 |
| 编辑/行内详情面板 | 编辑页 `.dag-wrap` 先扣除 240px OP 库和 320px 节点详情面板；行内详情 `.dc-left` 与 260px `.dc-right` 并排；画布宽度不包含右侧面板 |
| 滚动条 | `.dag-scroll` / `.dc-scroll` 隐藏原生滚动条，使用始终可见的自定义滚动条；编辑页始终显示水平条 `#dagHBar` 和垂直条 `#dagVBar`，行内查看按内容显示水平/垂直条，均支持拖动滑块和点击轨道 |
| 重算时机 | 画布首次渲染、窗口 resize（120ms 防抖）、编辑页节点面板拖拽结束、行内详情展开后再测量；展开前不渲染画布，避免容器宽度为 0 |

实现要点：

- OP 节点标题统一展示关联 OP 名称，不展示 `node_xxx` / `label` / `workflowNodeId`；OP 不存在时展示「OP 已删除」。Start / End 保持系统名称。
- OP 节点宽度按标题实际像素在 130~260px 之间自适应，超过 260px 截断并保留 `title`；连线起点、入点、拖动边界均使用实际宽度。
- 行内详情先设置 `.detail-row { display: table-row }` 与 `.detail-panel { display:block }`，再调用 `renderDcCanvas()`；否则 `clientWidth` 为 0，画布无法铺满。
- 编辑画布外层为 `.dag-viewport`（`position:relative`，右侧预留 12px 滚动条槽），`.dag-scroll` 负责双向滚动；`#dagVBar/#dagVThumb` 绝对定位于槽内，不覆盖节点详情面板。
- 自定义水平条位于 `.dag-wrap` 底部；垂直条位于 `.dag-viewport` 右侧槽内，槽宽从画布可用宽度中扣除。
- `editorCanvasSize()` 与 `dcCanvasSize()` 分别使用各自滚动容器；不得用 `window.innerWidth`，否则会覆盖右侧节点详情面板。
- 编辑页画布尺寸由 `.dag-scroll` 可视宽度的 1.5 倍、固定预设高度 832px 与节点实际边界取 `max` 决定；拖动节点不会动态改画布尺寸，拖动上限仍是当前画布边界。
- 画布超出容器时不做节点横向拉伸，直接保留持久化坐标，由滚动条查看全部节点。

---

## 5. 接口与数据契约

### 5.1 通用分页协议

请求参数（query）：

| 参数 | 类型 | 必填 | 默认 | 约束 |
|---|---|---|---|---|
| page | int | 否 | 1 | ≥ 1，否则 400 |
| pageSize | int | 否 | 5 | 1~100，否则 400 |

响应：

```json
{
  "items": [],
  "total": 0,
  "page": 1,
  "pageSize": 5
}
```

- `total` 为满足条件的总记录数；
- `page` 超出最后一页时返回空 `items`，`total` 不变，不报错；
- 时间字段统一为毫秒时间戳字符串（与现有 API 一致）。

### 5.2 `GET /api/jobs/:id/runs`

返回项：

```json
{
  "runId": "9fc52570...",
  "jobKind": "persistent",
  "jobName": "夜间构建",
  "triggeredBy": "schedule",
  "startedAtMs": "1796480270392",
  "status": "success",
  "durationMs": 7729
}
```

- 过滤：`job_runs.job_id = :id`；
- 排序：`COALESCE(started_at_ms, created_at_ms) DESC, created_at_ms DESC`；
- `jobName`：`job_name` 快照，可能为 NULL（Job 删除后的虚拟重跑/重试或历史异常数据）；单次 OP/Workflow 为对象名称；`jobKind` 用于区分虚拟单次运行与持久运行。

### 5.3 `GET /api/workflows/:id/runs`

返回项同 5.2。

- 过滤：`target_kind='workflow' AND target_id = :id`（`target_id` 存 workflowId）；
- 排序同上。

### 5.4 `GET /api/ops/:id/runs`

返回项（扁平）：

```json
{
  "runId": "9fc52570...",
  "jobKind": "persistent",
  "jobName": "夜间构建",
  "triggeredBy": "manual",
  "runStartedAtMs": "1796480270392",
  "runStatus": "success",
  "runDurationMs": 7729,
  "stepId": "abc...",
  "activationSeq": 1,
  "retrySeq": 2,
  "stepStartedAtMs": "1796480270400",
  "stepStatus": "failed",
  "stepDurationMs": 1200
}
```

- 过滤：`step_records.op_id = :id`；
- JOIN：`step_records s JOIN job_runs r ON r.run_id = s.run_id`；
- 排序：`COALESCE(s.started_at_ms, s.created_at_ms) DESC, s.activation_seq DESC, s.retry_seq DESC`；
- 一行 = 一次 step 执行记录；
- 前端列取 `step*` 字段，`run*` 字段用于跳转与 Job 名称；
- `jobName` 为空时，`jobKind=virtual` 显示“单次执行”，`jobKind=persistent` 的异常空快照显示 `-`；单次 OP/Workflow 的正常数据 `jobName` 非空，显示对象名称。

### 5.5 错误码

| HTTP | code | 语义 |
|---|---|---|
| 400 | `VALIDATION_ERROR` | `page` / `pageSize` 非法（非整数、越界） |
| 404 | `JOB_NOT_FOUND` | Job 不存在 |
| 404 | `WORKFLOW_NOT_FOUND` | Workflow 不存在 |
| 404 | `OP_NOT_FOUND` | OP 不存在 |
| 500 | `INTERNAL_ERROR` | SQLite 查询/序列化失败 |

错误响应沿用现有结构：

```json
{ "error": { "code": "JOB_NOT_FOUND", "message": "Job 不存在" } }
```

---

## 6. 数据模型与存储

### 6.1 表结构变更

```sql
-- job_runs 新增列
job_name TEXT
```

语义：

| 运行类型 | job_name |
|---|---|
| 持久 Job（manual / schedule / retry） | 运行创建时的 `jobs.name` |
| 单次 OP / Workflow（single_op / single_workflow） | 对象名称（OP/Workflow 的 `name`） |
| Job 已删除后的 rerun/retry | `NULL` |

### 6.2 索引

```sql
CREATE INDEX IF NOT EXISTS idx_runs_target
  ON job_runs(target_kind, target_id, started_at_ms);

CREATE INDEX IF NOT EXISTS idx_runs_job_started
  ON job_runs(job_id, started_at_ms);
```

- Workflow 历史：`idx_runs_target` 先按对象过滤，再排序分页；
- Job 历史：`idx_runs_job`（已有）+ `idx_runs_job_started`；
- OP 历史：`idx_steps_op(op_id)`（已有）；排序字段无索引时对匹配子集做临时排序，数据量可控。

> 未使用 `COALESCE(...)` 表达式索引：SQLite 对表达式索引的优化器支持有限，收益不明显，保持普通索引 + 小范围排序。

### 6.3 迁移

启动顺序（`src/main.rs`）：

1. `conn.execute_batch(SCHEMA)`（新库建列/索引）；
2. `repo::ensure_column(&conn, "job_runs", "job_name", "TEXT")`（老库补列）；
3. 回填：

```sql
UPDATE job_runs
SET job_name = COALESCE(
  (SELECT j.name FROM jobs j WHERE j.job_id = job_runs.job_id),
  name
)
WHERE job_kind = 'persistent'
  AND (job_name IS NULL OR job_name = '');

UPDATE job_runs
SET job_name = COALESCE(NULLIF(target_name, ''), name)
WHERE job_kind = 'virtual'
  AND triggered_by IN ('single_op', 'single_workflow')
  AND (job_name IS NULL OR job_name = '');
```

- 只在 `NULL` 或空字符串时回填，重复启动幂等；
- 单次 OP/Workflow 的虚拟运行回填对象名称；Job 删除后的重跑/重试保持 `NULL`；
- 失败不阻塞启动：记录告警日志，接口仍可读（`jobName` 为空时按 `jobKind` 规则降级展示）。

### 6.4 写入点

| 函数 | 变更 |
|---|---|
| `engine::create_run_for_job` | INSERT 增加 `job_name`，值取 `job["name"]` |
| `engine::create_virtual_run` | 单次 OP/Workflow 写对象名称；Job 删除后的 rerun/retry 写 `NULL` |

`run_rerun` / `run_retry` 复用上述两个创建函数：

- 目标 Job 仍存在 → `create_run_for_job`，快照为当前 Job 名（重跑按最新定义执行）；
- 单次 OP / Workflow → `create_virtual_run`，`job_name` 为对象名称；
- Job 已删除 → `create_virtual_run`，`job_name = NULL`，展示“单次执行”。

---

## 7. 技术选型与理由

| 候选方案 | 结论 | 理由 |
|---|---|---|
| 复用 `GET /api/runs` + 前端过滤分页 | 否决 | 全量 Run + steps 传输，历史增长后每次切标签都拉全量 |
| 单一通用接口 `/api/target-runs?kind=&id=` | 否决 | 三类返回结构不同，参数分支多；与现有资源型路由风格不一致 |
| 三个专用接口（选定） | 采用 | 语义明确、可分别加索引与校验、前端调用简单 |
| OP 返回嵌套 `{run, step}` | 否决 | 前端取值多一层，无额外收益；扁平结构一条 SQL 即可 |
| 读时 JOIN `jobs` 取名称 | 否决 | Job 删除后无法恢复历史名称，必须落快照 |
| 历史组件三页各写一份 | 否决 | 分页/空态/竞态逻辑重复，后续行为易漂移 |
| 历史组件并入 `api.js` | 否决 | `api.js` 职责是请求与计算字段，混入 DOM 渲染会失控 |
| `查看` 新标签页/抽屉 | 否决 | 用户明确要求当前标签页跳转；抽屉还需抽运行详情渲染，改动过大 |
| 自动轮询历史 | 否决 | 用户明确不自动刷新，仅切标签时实时拉取 |

---

## 8. 异常处理与降级

| 场景 | 处理 |
|---|---|
| `page/pageSize` 非整数或越界 | 400 `VALIDATION_ERROR`，不查库 |
| 对象不存在 | 404 对应 `*_NOT_FOUND` |
| 对象被删除但页面仍打开 | 切标签请求返回 404，组件显示“对象不存在或已删除”，不崩溃 |
| 分页超出末页 | 分页按钮按 `total` 计算并禁用边界；若异常请求仍返回空 `items`，显示空态并保留 `total`，不自动回退 |
| SQLite 查询失败 | 500 `INTERNAL_ERROR`；服务端 `eprintln!` 记录 SQL 上下文与错误 |
| 前端请求失败/超时 | 历史区内显示错误条 + “重试”按钮；保留标签，不清空详情 |
| 快速连续切标签/翻页 | 组件维护 `requestSeq`，只渲染最后一次请求结果 |
| 深链 `runId` 不存在 | 回到运行历史列表并提示“运行记录不存在” |
| 深链 `stepId` 不存在 | 回退该 Run 的默认（最新）step 记录 |
| 深链 `stepId` 存在但 `activationSeq/retrySeq` 不匹配 | 回退该 step 的最新记录 |
| `jobName` 为空 | `jobKind=virtual` 时显示“单次执行”；`jobKind=persistent` 的异常空快照显示 `-`；单次 OP/Workflow 正常数据为对象名称，不进入空值分支 |
| 迁移回填失败 | 启动不失败，记录 warn；`jobName` 为空时按上一行规则降级展示 |

重试与幂等：

- 三个查询接口天然只读、幂等；
- 前端“重试”重新发起同一 page 请求；
- 迁移回填可重复执行。

---

## 9. 性能与容量

### 9.1 基线

| 指标 | 目标 |
|---|---|
| 单次历史请求（本地 SQLite） | P95 < 50ms（10 万 step、1 万 run 量级） |
| 单页响应体 | < 5KB（5 行） |
| 首屏影响 | 不进列表初始化请求；仅切标签时触发 |

### 9.2 查询成本

- Job / Workflow：`COUNT(*)` + `SELECT ... LIMIT 5 OFFSET n`，走对象索引；
- OP：JOIN 后 `COUNT(*)` + 分页；`idx_steps_op` 先过滤，再对子集排序；
- 无 N+1：一次请求两条 SQL（count + page），不逐行查关联表。

### 9.3 容量与瓶颈

| 项 | 预估 | 应对 |
|---|---|---|
| Run 数 | 1 万级 | 对象索引 + LIMIT |
| step 记录 | 10 万级 | `idx_steps_op`；pageSize 上限 100 |
| 深分页 `OFFSET` | 页码很大时变慢 | 本期接受；后续可改“按 started_at 游标” |
| 并发 | 本地单用户 | SQLite WAL + 互斥连接，足够 |

---

## 10. 安全与权限

- 服务仅监听 `127.0.0.1`，无多租户与登录体系；沿用现有本地信任模型。
- 所有查询使用参数化 SQL，不拼接用户输入。
- `page/pageSize` 强校验，避免超大 pageSize 拖垮查询。
- 返回字段仅包含运行元数据（runId、Job 名、状态、耗时、step 标识），不含 inputs/outputs/rawOutput 等可能敏感的内容。
- 前端渲染统一走 `escText`/`esc`，防止 Job 名中的 HTML 注入。

---

## 11. 兼容性与迁移

| 项 | 方案 |
|---|---|
| 旧接口 | `GET /api/runs`、`/api/runs/:id` 响应只增字段 `jobName`，不删不改 |
| 旧数据库 | 启动补列 + 回填；列可空，老版本代码不受影响 |
| 旧前端 | 不依赖新接口；新页面按需调用 |
| 灰度 | 本地单体，无灰度；发布即全量 |
| 回滚 | 回滚二进制即可；`job_name` 列保留不影响旧版本读写（旧版本 INSERT 不写该列，默认 NULL） |
| 数据修复 | 回填 SQL 可重复执行；如需重建快照，清空 `job_name` 后重启 |

---

## 12. 可测性与可观测性

### 12.1 测试切入点

| 层 | 用例 |
|---|---|
| Repo 单测（内存 SQLite） | 三个查询的过滤、排序、分页、count；`jobKind` 与 `job_name` 为 NULL 的映射 |
| 迁移单测 | 老库补列、回填优先 jobs.name、删除 Job 后回退 name、空字符串回填、幂等 |
| 引擎单测 | `create_run_for_job` 写入快照；`create_virtual_run` 写 NULL |
| API 集成 | 200 正常分页；400 参数非法；404 对象不存在；空历史；超末页空 items |
| 前端 E2E | 切标签触发新请求、翻页、异常空页、错误重试；`jobKind` 空快照降级；深链定位 step（含 retry 两级回退） |
| 回归 | 现有 `cargo test`、`tests/ui` 全量 |

### 12.2 可观测性

- 沿用现有错误响应与 `service.log`；新增接口失败时打印 `method path id page pageSize` 与错误原因；
- 不引入新的 metrics/tracing 依赖；
- 前端错误在历史区内可见，不需要打开控制台。

---

## 13. 风险与待确认项（按影响排序）

| # | 风险 | 影响 | 应对 | 决策人 |
|---|---|---|---|---|
| 1 | 深链只带 `stepId` 无法区分同一 step 的多次 retry | 查看定位错误 | URL 增加 `activationSeq`、`retrySeq`；缺失时按 §8 两级回退 | 架构/前端 |
| 2 | 启动回填对超大 `job_runs` 表产生一次性写锁 | 启动变慢 | 单条 UPDATE + WAL；必要时分批（按 rowid 区间） | 后端 |
| 3 | 深分页 `OFFSET` 性能 | 历史极多时翻页变慢 | 本期接受；预留游标分页演进 | 后端 |
| 4 | `job_name` 回填使用“当前 Job 名”，与历史真实名可能不一致 | 老数据展示偏差 | 仅回填 `NULL` 或空字符串；新数据一律写创建时快照 | 产品/后端 |
| 5 | 每次切标签实时请求，弱网/大库时体验 | 加载等待 | 加载态 + 错误重试 + 请求竞态保护 | 前端 |
| 6 | 三页列定义分散，后续新增列需改三处 | 维护成本 | 列定义集中在各页顶部配置区，公共渲染统一 | 前端 |

无阻塞性待确认项；风险 1 已在设计中直接落地为 URL 参数扩展。

## 补充（2026-12-11）

### 补充 1：OP 编辑区正文固定高度

- 控件定位：`resource/ui/op.html` 的 `.field` 内实际控件为 `textarea#contentArea`；本次不更换控件类型。
- 样式规则：保留 `.field textarea` 通用样式，在 `op.html` 增加高优先级规则：

```css
#contentArea{height:540px;min-height:540px;max-height:540px;resize:none;overflow:auto}
```

- 全局 `*{box-sizing:border-box}` 已生效，`540px` 为包含 padding 与 border 的外框高度。
- 不增加 JS 自动增高/自适应逻辑；`switchType()` 只更新 label、hint、placeholder，不修改 `#contentArea` 高度。
- 内容超出时由 textarea 原生滚动，不改变 `.editor-card` 和页面滚动容器。

### 补充 2：脚本换行归一化与执行历史同步

- `resource/ui/api.js` 新增：

```js
function normalizeNewlines(s) {
  return String(s == null ? '' : s).replace(/\r\n?/g, '\n');
}
```

- 该函数只用于多行文本展示，不改变 `escText()` 的 HTML 转义职责。
- OP 管理页：`op.html::buildDetailTable()` 的正文单元格使用 `escText(normalizeNewlines(data.content || ''))`，并增加 `pre-wrap` 类；`op.html` 样式增加 `.detail-table .pre-wrap{white-space:pre-wrap;word-break:break-all}`。
- OP 执行详情：`index.html::openOpDetail()` 写入 `#opBodyBlock` 前调用 `normalizeNewlines(ctx.stepData.bodySnapshot)`；`.pre-block` 已具备 `white-space:pre-wrap` 和 `max-height:280px`，保持不变。
- 执行历史：`index.html::buildOpHistoryItems()` 的每条记录增加 `bodySnapshot`；`switchOpHistory()` 在更新入参/出参的同时更新 `#opBodyBlock`，避免正文停留在首次打开的快照。
- “查看 vX 定义”：`index.html::showOpDef()` 对 `op.content` 调用 `normalizeNewlines()` 后再拼入 `alert` 文本，不改变弹窗结构。
- 兼容性：归一化在前端展示层完成，存量 `body_snapshot` 无论 CRLF 还是 LF 都无需迁移；后端 `src/repo/run.rs::insert_step` 的写入逻辑不变。

### 补充 3：测试切入点

- `tests/ui/test_op_content_increment.py`：检查 `#contentArea` 计算高度为 `540px`、`resize:none`、内容超出时 `scrollHeight > clientHeight`；检查 OP 列表详情正文的 `white-space` 为 `pre-wrap`，CRLF/LF 均产生可见换行。
- `tests/ui/test_op_content_increment.py`：检查 OP 执行详情 `#opBodyBlock` 对 CRLF/LF 的换行；切换执行历史后正文随记录更新。

### 补充 4：Workflow 查看详情画布高度

- 本节取代 `design.md` §4.6 中“行内查看详情容器 400px”的历史口径；§4.6 原文保留，本次以本节为准。
- 布局结构：`.detail-canvas` 仍为纵向 flex 容器，顶部第一个子元素是默认工作区、入参、出参表格，随后是 `.dc-body`。本次只把 `.dc-body` 的高度与卡片高度解耦：

```css
.detail-canvas{height:auto}
.detail-canvas .dc-body{height:480px;min-height:480px;flex:0 0 480px}
```

- 顶部参数表格不设固定高度，按实际行数撑高；`.detail-canvas` 的 `height:auto` 使其总高度为“参数区实际高度 + 480px + 边框”。
- `.dc-body` 固定 `480px` 后，左侧 `.dc-left`、`.dc-scroll` 和右侧 `.dc-right` 都以 480px 为可视高度，不再参与 `flex:1` 的收缩分配。
- `dcCanvasSize()` 的最小高度由 `400` 调整为 `480`：
  \[
  canvasHeight = \max(480,\ maxY + NODE\_H + 24)
  \]
  稀疏节点时画布仍填满 480px 可视区；高节点时画布继续增长，由 `.dc-scroll` 内部滚动。
- `.dc-vbar` 继续挂在 `.dc-left` 内，高度随 480px 可视区计算；画布内容超过 480px 时显示，不改变现有拖拽同步逻辑。
- 影响面仅限 `.detail-canvas` 相关规则；`.detail-panel`、页面 `.content` 保持自然高度，参数过多时由整页滚动。
- 测试同步：`test_tc_w4_workflow_canvas_op_title_and_dynamic_size` 不再断言 `.detail-canvas == 400`，改为断言 `.dc-body == 480` 且卡片高度大于 480；新增多参数场景用例。

### 补充 5：Workflow 执行详情高节点

- `layoutExecNodes()` 在现有宽度计算之外增加 `maxY`：

```js
var maxY = 0;
maxY = Math.max(maxY, n.position.y || 0);
return {
  nodes: layout,
  width: Math.max(1, width),
  height: Math.max(400, maxY + WFCanvas.NODE_H + 24)
};
```

- `renderExecCanvas()` 把 `layout.height` 传给 `WFCanvas.render()`：

```js
WFCanvas.render(canvas, layoutNodes, currentWfEdges, Object.assign({
  width: width,
  height: layout.height,
  highlightId: currentWfHighlightId
}, execCanvasStatusOpts()));
```

- `WFCanvas.render()` 会把 `#execCanvas` 的内联高度设为传入值；`.exec-dag-scroll` 未设固定高度，会随画布高度自然撑开，`.exec-dag` 由 `min-height:420px` 继续向下增长。
- `.exec-dag-scroll` 的 `overflow-y:hidden` 保持不变：画布高度已经覆盖全部节点，纵向不再有被裁切内容；不新增纵向滚动条。
- 高度下限仍为 `400px`，与现有执行详情画布尺寸兼容；只有节点边界超过 400px 时才增长。
- 横向滚动、`syncExecHScroll()`、`.exec-dag-hbar` 和节点点击逻辑不变。

### 补充 6：测试切入点

- `tests/ui/test_workflow.py`：检查列表行内查看在 2 组和 15 组入参/出参下，`.dc-body` 始终为 `480px`，`.detail-canvas` 随参数区增高；高节点场景 `.dc-scroll` 可纵向滚动到最下节点。
- `tests/ui/test_exec.py`：创建 End 节点 `y=700` 的 Workflow 并执行，检查 `#execCanvas` 高度不小于 `746`、`.exec-dag-scroll` 高度与画布一致、End 节点完整可见。
- `tests/ui/test_exec.py`：检查执行详情 15 行入参 + 15 行出参时，`.exec-dag` 高度不因参数区变化而缩小；横向滚动仍可用。

### 补充 7：增量 3 设计（2026-12-14）

#### 7.1 编辑器入参绑定读实时草稿

- `draftWfInputNames()`：实时遍历 `#wfInputTable .pt-row`，取名称列非空值（trim、重名去重），作为「Workflow 入参」下拉数据源；`buildWorkflowInputOptions()` 改为调用它，不再读 `WORKFLOW_BY_NAME[currentWf]`。
- 根因记录：原实现读已保存数据，而入参表草稿仅在保存时收集——新建工作流（哨兵 `__new__` 无已保存数据）下拉恒为空，编辑旧工作流看不到新增入参，删除入参后下拉仍显示。
- 联动刷新：`addWorkflowInput()` 行尾、`removeParamRow()`、入参名称 `oninput`（`onWfInputRowInput`，只响应名称列）触发 `syncOnWfInputChange` → 当前选中 OP 节点且面板含绑定项时 `renderNodePanel` 重绘；节点面板重绘不触碰入参表，不打断输入焦点。
- 同步事件用 `input` 而非 `keyup`：Playwright `fill` 与输入法组合输入不触发 `keyup`，`input` 同时覆盖真实键盘与程序化赋值。

#### 7.2 保存前绑定清洗

- `doSave()` 组装 payload 前：`workflow_input` 且 `inputName` 为空或不在草稿入参名集合 → 回落 `{kind:'literal', value:''}`；其余绑定原样提交。
- 后端 `PUT /api/workflows/{id}` 全量替换本就不校验绑定，引擎 `resolve_bindings` 对缺失 `inputName` 解析为 Null——清洗收敛在前端，保证落库无悬空关系。

#### 7.3 绑定切换持久化

- `setBindingKind('workflow_input')`：`inputName` 取 `b.inputName || draftWfInputNames()[0] || ''`，与下拉视觉默认选中第一项一致；无可用入参时才为空。
- 陷阱记录：原实现置空 `inputName`，浏览器对 select 的视觉默认选中不产生 `change` 事件，用户以为已选择直接保存，7.2 清洗即把绑定回落为字面量——UI 与数据不一致是本缺陷根因。

#### 7.4 OP 行内正文限高与复制按钮

- 正文 td 内包 `.copy-wrap`（`position:relative`）+ `.detail-content-scroll`（`max-height:480px; overflow-y:auto`），`mono`/`pre-wrap` 样式靠 CSS 继承不变；初版 560px，2026-12-14 用户确认调整为 480px。
- `.copy-btn` 右上角 absolute（`top:8px;right:8px`）；`.copy-source` 类标记被复制容器（textarea 取 `value`，其余取 `textContent`——文本节点原样换行，不经渲染转换）。

#### 7.5 剪贴板复制共享实现（api.js）

- `copyTextToClipboard(text)`：写入前 `\r\n → \n` 统一；`navigator.clipboard.writeText` 优先，失败或非安全上下文（部署到 http 非 localhost）回退隐藏 textarea + `document.execCommand('copy')`。
- `copyFromWrap(btn)`：取所在 `.copy-wrap` 内 `.copy-source` 内容复制，成功按钮 1.2s 显示 `✓`（失败 `✕`）。
- 平台行为说明：Chromium 按系统惯例把 `\n` 规范化为 CRLF 写入 Windows 剪贴板，属浏览器层不可控；粘贴到记事本、VS Code 等主流编辑器换行完整保留。

#### 7.6 测试切入点

- `test_workflow.py::test_tc_w5_workflow_input_dynamic_binding`：新建添加入参 → 下拉实时可选 → 绑定 → 删除 → 下拉消失 → 保存悬空回落 → 再编辑绑定新入参，全链路 API 断言。
- `test_workflow.py::test_tc_w6_literal_to_wf_input_persist`：切 radio 不碰下拉保存 → API 为 `workflow_input/p1` → 重开面板 radio 选中 → 显式选择再保存。
- `test_op.py::test_tc_o3_op_detail_content_scroll`：200 行脚本 OP，`max=480`、内部滚动、末行完整渲染。
- `test_clipboard.py::test_tc_cp1/cp2/cp3`：`grant_permissions(['clipboard-read','clipboard-write'])` 后读剪贴板，CRLF 归一比较，行数一致。
